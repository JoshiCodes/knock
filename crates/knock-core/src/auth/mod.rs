//! Auth is never a black box: every auth type returns an [`AuthDebug`] that
//! says what was computed, what was attached and where it came from.

mod digest;
pub(crate) mod jwt;
mod oauth1;
mod sigv4;
mod simple;
pub mod tls;

pub use digest::respond as digest_respond;

/// Resolves an auth config field: (value, names of undefined variables).
pub(crate) type Res<'a> = dyn Fn(&str) -> (String, Vec<String>) + 'a;

use crate::model::{Auth, AuthConfig};
use crate::prepare::{EffectiveAuth, Prepared};
use crate::vars::Resolver;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepStatus {
    Ok,
    Error,
    Skipped,
    Pending,
    Warning,
}

/// One HTTP exchange made as part of an auth flow, in full.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Exchange {
    pub method: String,
    pub url: String,
    pub request_headers: Vec<(String, String)>,
    pub request_body: String,
    pub status: Option<u16>,
    pub response_headers: Vec<(String, String)>,
    pub response_body: String,
    pub curl: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    pub title: String,
    pub status: StepStatus,
    pub at: chrono::DateTime<chrono::Utc>,
    pub duration_ms: f64,
    /// One line shown next to the title.
    pub summary: String,
    /// What went wrong and what to do about it.
    pub hint: Option<String>,
    pub exchange: Option<Exchange>,
    /// Free-form structured data (parsed URL params, decoded token, …).
    pub data: serde_json::Value,
}

impl Step {
    pub fn new(id: &str, title: &str, status: StepStatus, summary: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            status,
            at: chrono::Utc::now(),
            duration_ms: 0.0,
            summary: summary.into(),
            hint: None,
            exchange: None,
            data: serde_json::Value::Null,
        }
    }
    pub fn hint(mut self, h: impl Into<String>) -> Self {
        self.hint = Some(h.into());
        self
    }
    pub fn data(mut self, d: serde_json::Value) -> Self {
        self.data = d;
        self
    }
    pub fn took(mut self, since: std::time::Instant) -> Self {
        self.duration_ms = since.elapsed().as_secs_f64() * 1000.0;
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sent {
    /// header, query, cookie or body
    pub location: String,
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuthDebug {
    pub kind: String,
    pub origin: Option<String>,
    pub source: Option<String>,
    pub steps: Vec<Step>,
    pub sent: Vec<Sent>,
    pub warnings: Vec<String>,
    /// Id of the OAuth flow log entry, if a flow ran.
    pub flow_id: Option<String>,
}

impl AuthDebug {
    pub fn failed(&self) -> bool {
        self.steps.iter().any(|s| s.status == StepStatus::Error)
    }
}

/// Hooks for auth types that need more than the request itself (OAuth token
/// store and browser, signing keys from the keyring, …). Implemented by the
/// app and the CLI.
#[allow(async_fn_in_trait)]
pub trait AuthHost: Send + Sync {
    /// Returns an access token for an OAuth2 config, refreshing or logging in
    /// as needed, plus the steps it took.
    fn oauth2_token(
        &self,
        cfg: &AuthConfig,
        resolver: &Resolver,
        force_refresh: bool,
    ) -> futures_util::future::BoxFuture<'_, OauthResult>;
}

#[derive(Debug, Clone, Default)]
pub struct OauthResult {
    pub token: Option<String>,
    pub steps: Vec<Step>,
    pub flow_id: Option<String>,
    pub warnings: Vec<String>,
}

/// Attaches the effective auth to a prepared request. Errors are reported as
/// failed steps inside the returned debug info, not as `Err`, so the UI can
/// show where it broke.
pub async fn apply(
    eff: &EffectiveAuth,
    p: &mut Prepared,
    resolver: &Resolver,
    host: Option<&dyn AuthHost>,
    force_refresh: bool,
    root: &std::path::Path,
) -> AuthDebug {
    let mut dbg = AuthDebug {
        origin: Some(format!("{:?}", eff.origin).to_lowercase()),
        source: Some(eff.source.clone()),
        ..Default::default()
    };
    let cfg = match &eff.auth {
        Auth::Inherit | Auth::None => {
            dbg.kind = "none".into();
            return dbg;
        }
        Auth::Config(c) => c,
    };
    dbg.kind = cfg.kind.clone();
    let res = |key: &str| -> (String, Vec<String>) {
        let r = resolver.resolve(cfg.str(key).unwrap_or_default());
        (r.value, r.missing)
    };
    match cfg.kind.as_str() {
        "basic" => simple::basic(cfg, p, &res, &mut dbg),
        "bearer" => simple::bearer(cfg, p, &res, &mut dbg),
        "apikey" => simple::apikey(cfg, p, &res, &mut dbg),
        "digest" => dbg.steps.push(
            Step::new("challenge", "Wait for server challenge", StepStatus::Pending, "sent without credentials first; the 401 challenge decides the digest")
        ),
        "jwt" => jwt::apply(cfg, p, &res, root, &mut dbg),
        "awsv4" => sigv4::apply(cfg, p, &res, &mut dbg),
        "oauth1" => oauth1::apply(cfg, p, &res, root, &mut dbg),
        "oauth2" | "oidc" => {
            let Some(host) = host else {
                dbg.steps.push(Step::new("token", "Get token", StepStatus::Error, "OAuth is not available here"));
                return dbg;
            };
            let out = host.oauth2_token(cfg, resolver, force_refresh).await;
            dbg.steps.extend(out.steps);
            dbg.warnings.extend(out.warnings);
            dbg.flow_id = out.flow_id;
            if let Some(token) = out.token {
                simple::attach_token(cfg, p, &token, &mut dbg);
            }
        }
        other => {
            dbg.steps.push(Step::new(
                "apply",
                "Apply auth",
                StepStatus::Error,
                format!("auth type '{other}' is not supported"),
            ));
        }
    }
    for s in &dbg.sent {
        resolver.note_secret(&s.value);
    }
    dbg
}
