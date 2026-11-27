//! One request, start to finish: resolve, authenticate, send, check. The GUI,
//! the runner and the CLI all go through [`execute`].

use crate::auth::{self, AuthDebug, AuthHost};
use crate::checks::{run_asserts, run_extracts, AssertResult, Extracted};
use crate::http::{Engine, Response, TransportOptions};
use crate::model::*;
use crate::prepare::{prepare, Prepared, PreparedBody, RequestContext};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct SentRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunOutput {
    pub request: Option<SentRequest>,
    pub response: Option<Response>,
    pub auth: AuthDebug,
    pub asserts: Vec<AssertResult>,
    pub extracted: Vec<Extracted>,
    pub error: Option<String>,
    pub missing: Vec<String>,
    /// The request was sent a second time after refreshing an expired token.
    pub retried: bool,
    /// Cookie jar the request used, if any.
    pub jar: Option<String>,
}

impl RunOutput {
    pub fn passed(&self) -> bool {
        self.error.is_none() && self.asserts.iter().all(|a| a.passed)
    }
}

pub fn transport_for(ctx: &RequestContext, url: &str) -> TransportOptions {
    let s = &ctx.collection_settings;
    let r = &ctx.resolver;
    let mut t = TransportOptions::default();
    if let Some(p) = &s.proxy {
        t.proxy_mode = p.mode;
        t.proxy_url = p.url.as_ref().map(|u| r.apply(u));
        t.no_proxy = p.no_proxy.as_ref().map(|u| r.apply(u));
    }
    t.ca_bundle = s.ca_bundle.as_ref().map(|p| ctx.root.join(r.apply(p)));
    if let Ok(u) = url::Url::parse(url) {
        let host = u.host_str().unwrap_or_default();
        let with_port = format!("{host}:{}", u.port_or_known_default().unwrap_or(0));
        if let Some(c) = s.client_certs.iter().find(|c| c.host == host || c.host == with_port) {
            let mut pem = Vec::new();
            for f in [&c.cert, &c.key].into_iter().flatten() {
                if let Ok(b) = std::fs::read(ctx.root.join(r.apply(f))) {
                    pem.extend(b);
                    pem.push(b'\n');
                }
            }
            if pem.is_empty() {
                if let Some(p12) = &c.pkcs12 {
                    let pass = c.passphrase.as_deref().map(|x| r.apply(x)).unwrap_or_default();
                    match std::fs::read(ctx.root.join(r.apply(p12)))
                        .map_err(anyhow::Error::from)
                        .and_then(|der| auth::tls::pkcs12_to_pem(&der, &pass))
                    {
                        Ok(p) => pem = p,
                        Err(e) => tracing::warn!("client certificate {}: {e:#}", c.host),
                    }
                }
            }
            if !pem.is_empty() {
                t.identity_pem = Some(pem);
            }
        }
    }
    t
}

fn sent(p: &Prepared) -> SentRequest {
    SentRequest {
        method: p.method.clone(),
        url: p.url.clone(),
        headers: p.headers.clone(),
        body: match &p.body {
            PreparedBody::None => String::new(),
            PreparedBody::Bytes { preview, .. } => preview.clone(),
            PreparedBody::Multipart { parts } => parts
                .iter()
                .map(|x| match &x.file {
                    Some(f) => format!("{}=@{}", x.name, f.display()),
                    None => format!("{}={}", x.name, x.value.clone().unwrap_or_default()),
                })
                .collect::<Vec<_>>()
                .join("\n"),
        },
    }
}

pub async fn execute(
    engine: &Engine,
    req: &Request,
    ctx: &RequestContext,
    host: Option<&dyn AuthHost>,
) -> RunOutput {
    let mut out = RunOutput {
        request: None,
        response: None,
        auth: AuthDebug::default(),
        asserts: Vec::new(),
        extracted: Vec::new(),
        error: None,
        missing: Vec::new(),
        retried: false,
        jar: if req.settings.cookies { ctx.jar.clone() } else { None },
    };
    let base = match prepare(req, ctx) {
        Ok(p) => p,
        Err(e) => {
            out.error = Some(format!("{e:#}"));
            return out;
        }
    };
    out.missing = base.missing.clone();

    let is_oauth = matches!(&ctx.auth.auth, Auth::Config(c) if c.kind == "oauth2" || c.kind == "oidc");
    let is_digest = matches!(&ctx.auth.auth, Auth::Config(c) if c.kind == "digest");
    let mut force_refresh = false;
    loop {
        let mut p = base.clone();
        out.auth = auth::apply(&ctx.auth, &mut p, &ctx.resolver, host, force_refresh, &ctx.root).await;
        out.request = Some(sent(&p));
        if out.auth.failed() {
            out.error = Some("authentication failed, see the Auth tab".into());
            return out;
        }
        let transport = transport_for(ctx, &p.url);
        let jar = ctx.jar.as_deref();
        match engine.send(&p, &transport, jar).await {
            Ok(resp) if is_digest && resp.status == 401 => {
                let challenge = resp
                    .headers
                    .iter()
                    .filter(|(k, _)| k.eq_ignore_ascii_case("www-authenticate"))
                    .map(|(_, v)| v.as_str())
                    .find(|v| v.trim_start().to_ascii_lowercase().starts_with("digest"));
                let Some(challenge) = challenge else {
                    out.auth.steps.push(
                        auth::Step::new("challenge", "Read server challenge", auth::StepStatus::Error, "the 401 response has no Digest challenge")
                            .hint("The server does not ask for Digest auth. Check the WWW-Authenticate header in the response, it names the scheme the server wants."),
                    );
                    out.asserts = run_asserts(&req.assert, &resp);
                    out.response = Some(resp);
                    return out;
                };
                let challenge = challenge.to_string();
                if let Some(Auth::Config(cfg)) = Some(&ctx.auth.auth) {
                    let resolver = &ctx.resolver;
                    let res = |key: &str| -> (String, Vec<String>) {
                        let r = resolver.resolve(cfg.str(key).unwrap_or_default());
                        (r.value, r.missing)
                    };
                    let mut p2 = p.clone();
                    let mut dbg = out.auth.clone();
                    dbg.steps.retain(|s| s.id != "challenge");
                    if !auth::digest_respond(cfg, &mut p2, &challenge, &res, &mut dbg) {
                        out.auth = dbg;
                        out.error = Some("authentication failed, see the Auth tab".into());
                        out.response = Some(resp);
                        return out;
                    }
                    for s in &dbg.sent {
                        ctx.resolver.note_secret(&s.value);
                    }
                    out.auth = dbg;
                    out.request = Some(sent(&p2));
                    match engine.send(&p2, &transport, jar).await {
                        Ok(resp) => {
                            if resp.status == 401 {
                                out.auth.steps.push(
                                    auth::Step::new("verify", "Server checks digest", auth::StepStatus::Error, "still 401 after answering the challenge")
                                        .hint("Wrong username or password, or the server wants a different algorithm or qop. Compare realm and algorithm in the steps above with the server's configuration."),
                                );
                            }
                            out.asserts = run_asserts(&req.assert, &resp);
                            out.extracted = run_extracts(&req.extract, &resp);
                            out.response = Some(resp);
                        }
                        Err(e) => out.error = Some(format!("{e:#}")),
                    }
                }
                return out;
            }
            Ok(resp) => {
                if resp.status == 401 && is_oauth && !force_refresh && req.settings.retry_on_401 {
                    force_refresh = true;
                    out.retried = true;
                    continue;
                }
                if !out.auth.kind.is_empty() && out.auth.kind != "none" {
                    out.auth.steps.push(send_step(&out.auth, resp.status));
                }
                out.asserts = run_asserts(&req.assert, &resp);
                out.extracted = run_extracts(&req.extract, &resp);
                out.response = Some(resp);
            }
            Err(e) => out.error = Some(format!("{e:#}")),
        }
        return out;
    }
}

/// Last step of every auth timeline: did the API accept what was sent?
fn send_step(dbg: &AuthDebug, status: u16) -> auth::Step {
    use auth::{Step, StepStatus};
    if status != 401 && status != 403 {
        return Step::new("send", "Send request", StepStatus::Ok, format!("HTTP {status}"));
    }
    let sent = dbg
        .sent
        .iter()
        .map(|s| {
            let v = if s.value.len() > 24 { format!("{}…", &s.value[..s.value.char_indices().nth(24).map(|x| x.0).unwrap_or(s.value.len())]) } else { s.value.clone() };
            format!("{} {}: {v}", s.location, s.name)
        })
        .collect::<Vec<_>>()
        .join(", ");
    let mut hint = format!("Sent {sent}.\n");
    if dbg.kind == "oauth2" || dbg.kind == "oidc" {
        hint.push_str("The token was accepted by the provider but not by this API. Check in the token inspector that aud names this API and the needed scope is granted, and that the prefix (Bearer) is what the API expects.");
        if status == 401 {
            hint.push_str(" knock already tried one refresh if retry on 401 is on.");
        }
    } else if status == 403 {
        hint.push_str("403 means the credentials were understood but lack permission for this resource.");
    } else {
        hint.push_str("Check the credentials and that the API expects this auth type. The response's WWW-Authenticate header names the scheme it wants.");
    }
    Step::new("send", "Send request", StepStatus::Error, format!("HTTP {status}: the API rejected the credentials")).hint(hint)
}
