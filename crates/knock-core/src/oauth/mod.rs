//! OAuth 2.0 and OpenID Connect. Every step of a flow is recorded so the
//! auth debugger can show exactly where and why it failed.

pub mod assertion;
pub mod config;
pub mod diagnose;
pub mod http;
pub mod idtoken;
mod jwks;
pub mod loopback;

use crate::auth::{Step, StepStatus};
use base64::Engine;
use config::{ClientAuth, Grant, OauthConfig, RedirectMode};
use futures_util::future::BoxFuture;
use http::{Http, Reply};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

/// Refresh when the token has less than this many seconds left.
pub const REFRESH_SKEW: i64 = 30;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Metadata {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub userinfo_endpoint: String,
    pub jwks_uri: String,
    pub revocation_endpoint: String,
    pub introspection_endpoint: String,
    pub end_session_endpoint: String,
    pub device_authorization_endpoint: String,
    pub scopes_supported: Vec<String>,
    pub grant_types_supported: Vec<String>,
    pub code_challenge_methods: Vec<String>,
    pub token_endpoint_auth_methods: Vec<String>,
    pub prompt_values_supported: Vec<String>,
}

impl Metadata {
    fn from_json(v: &Value) -> Self {
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
        let l = |k: &str| -> Vec<String> {
            v.get(k)
                .and_then(|x| x.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default()
        };
        Self {
            issuer: s("issuer"),
            authorization_endpoint: s("authorization_endpoint"),
            token_endpoint: s("token_endpoint"),
            userinfo_endpoint: s("userinfo_endpoint"),
            jwks_uri: s("jwks_uri"),
            revocation_endpoint: s("revocation_endpoint"),
            introspection_endpoint: s("introspection_endpoint"),
            end_session_endpoint: s("end_session_endpoint"),
            device_authorization_endpoint: s("device_authorization_endpoint"),
            scopes_supported: l("scopes_supported"),
            grant_types_supported: l("grant_types_supported"),
            code_challenge_methods: l("code_challenge_methods_supported"),
            token_endpoint_auth_methods: l("token_endpoint_auth_methods_supported"),
            prompt_values_supported: l("prompt_values_supported"),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TokenSet {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub id_token: Option<String>,
    #[serde(default)]
    pub token_type: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    /// Unix seconds.
    #[serde(default)]
    pub expires_at: Option<i64>,
    pub obtained_at: i64,
    #[serde(default)]
    pub skew: Option<i64>,
}

impl TokenSet {
    pub fn seconds_left(&self) -> Option<i64> {
        self.expires_at.map(|e| e - chrono::Utc::now().timestamp())
    }
    pub fn fresh(&self) -> bool {
        self.seconds_left().is_none_or(|s| s > REFRESH_SKEW)
    }
    fn tokens_map(&self) -> Value {
        let mut m = serde_json::Map::new();
        m.insert("access_token".into(), Value::String(self.access_token.clone()));
        if let Some(t) = &self.id_token {
            m.insert("id_token".into(), Value::String(t.clone()));
        }
        if let Some(t) = &self.refresh_token {
            m.insert("refresh_token".into(), Value::String(t.clone()));
        }
        json!({ "tokens": m })
    }
}

/// What the app or CLI provides to a flow.
pub trait FlowHooks: Send + Sync {
    fn interactive(&self) -> bool;
    fn open_browser(&self, url: &str) -> Result<(), String>;
    /// Custom scheme and manual mode: resolves with the callback URL (or a pasted code).
    fn wait_external(&self) -> BoxFuture<'static, Option<String>>;
    /// Live progress while a step is still running (listener up, waiting for user).
    fn progress(&self, step: &Step);
    fn device_prompt(&self, verification_uri: &str, user_code: &str, complete_uri: Option<&str>);
    fn load_token(&self, key: &str) -> Option<TokenSet>;
    fn save_token(&self, key: &str, t: &TokenSet);
    fn delete_token(&self, key: &str);
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct FlowResult {
    pub token: Option<String>,
    pub tokens: Option<TokenSet>,
    pub steps: Vec<Step>,
    pub warnings: Vec<String>,
}

static DISCOVERY: Mutex<Option<HashMap<String, (Instant, Metadata)>>> = Mutex::new(None);

struct Flow<'a> {
    cfg: &'a OauthConfig,
    hooks: &'a dyn FlowHooks,
    http: Http,
    steps: Vec<Step>,
    warnings: Vec<String>,
    meta: Option<Metadata>,
}

impl<'a> Flow<'a> {
    fn push(&mut self, s: Step) -> bool {
        let ok = s.status != StepStatus::Error;
        self.hooks.progress(&s);
        self.steps.push(s);
        ok
    }

    fn fail(mut self, s: Step) -> FlowResult {
        self.push(s);
        FlowResult { steps: self.steps, warnings: self.warnings, ..Default::default() }
    }

    fn done(self, t: TokenSet) -> FlowResult {
        let token = if self.cfg.use_id_token { t.id_token.clone() } else { Some(t.access_token.clone()) };
        FlowResult { token, tokens: Some(t), steps: self.steps, warnings: self.warnings }
    }

    fn check_config(&mut self) -> bool {
        let c = self.cfg;
        let t = Instant::now();
        let mut problems = Vec::new();
        if c.client_id.is_empty() {
            problems.push("client id is empty".to_string());
        }
        if c.issuer.is_empty() && c.token_url.is_empty() {
            problems.push("neither an issuer (for discovery) nor a token URL is set".to_string());
        }
        if c.grant == Grant::AuthorizationCode && c.issuer.is_empty() && c.authorize_url.is_empty() {
            problems.push("the authorization code flow needs an authorize URL or an issuer".to_string());
        }
        // An undefined variable leaves `{{BASE}}` in a URL; fail here with the
        // reason instead of sending a request to a broken address.
        for (label, v) in [
            ("issuer", &c.issuer),
            ("authorize URL", &c.authorize_url),
            ("token URL", &c.token_url),
            ("device URL", &c.device_url),
            ("client id", &c.client_id),
        ] {
            if let Some(start) = v.find("{{") {
                let name = v[start + 2..].split("}}").next().unwrap_or("").trim();
                problems.push(format!(
                    "the {label} uses {{{{{name}}}}}, which is not defined. Pick the environment that defines it (Ctrl+E) or define it in the collection"
                ));
            }
        }
        if c.grant == Grant::Password && c.username.is_empty() {
            problems.push("username is empty".to_string());
        }
        if c.redirect_mode == RedirectMode::Manual && c.grant == Grant::AuthorizationCode && c.manual_redirect_uri.is_empty() {
            problems.push("manual redirect mode needs the redirect URI you registered".to_string());
        }
        if !c.missing.is_empty() {
            self.warnings.push(format!(
                "undefined variables in the OAuth settings: {}",
                c.missing.iter().map(|m| format!("{{{{{m}}}}}")).collect::<Vec<_>>().join(", ")
            ));
        }
        if c.redirect_mode == RedirectMode::Loopback && c.redirect_host == "localhost" {
            self.warnings.push("The redirect URI uses localhost. Many providers compare exactly; 127.0.0.1 is the safer choice (RFC 8252).".into());
        }
        let data = json!({
            "grant": c.grant,
            "client_id": c.client_id,
            "client_auth": c.client_auth,
            "scopes": c.scopes,
            "redirect_uri": c.redirect_uri(),
            "pkce": c.pkce,
        });
        if problems.is_empty() {
            self.push(Step::new("config", "Check config", StepStatus::Ok, format!("{:?} grant, client {}", c.grant, c.client_id)).data(data).took(t))
        } else {
            self.push(
                Step::new("config", "Check config", StepStatus::Error, problems.join("; "))
                    .hint("Fill in the missing fields in the OAuth settings of this request, folder or collection.")
                    .data(data),
            )
        }
    }

    async fn discover(&mut self) -> bool {
        let c = self.cfg;
        if c.issuer.is_empty() {
            self.push(Step::new("discovery", "Discovery", StepStatus::Skipped, "no issuer set, using the endpoints entered by hand"));
            return true;
        }
        if let Some((at, m)) = DISCOVERY.lock().unwrap().get_or_insert_with(HashMap::new).get(&c.issuer) {
            if at.elapsed().as_secs() < 3600 {
                self.meta = Some(m.clone());
                self.push(Step::new("discovery", "Discovery", StepStatus::Skipped, "using the discovery document fetched earlier (cached for an hour)").data(serde_json::to_value(m).unwrap_or_default()));
                return true;
            }
        }
        let t = Instant::now();
        let mut tried = Vec::new();
        for suffix in ["/.well-known/openid-configuration", "/.well-known/oauth-authorization-server"] {
            let url = format!("{}{suffix}", c.issuer);
            match self.http.get(&url, None).await {
                Ok(Reply { status: 200, json: Some(v), exchange, .. }) => {
                    let m = Metadata::from_json(&v);
                    let mut st = Step::new("discovery", "Discovery", StepStatus::Ok, format!("found {}", url)).took(t);
                    st.exchange = Some(exchange);
                    st.data = serde_json::to_value(&m).unwrap_or_default();
                    if !m.issuer.is_empty() && m.issuer.trim_end_matches('/') != c.issuer {
                        self.warnings.push(format!(
                            "The discovery document says issuer \"{}\", the config says \"{}\". ID token validation will fail on iss.",
                            m.issuer, c.issuer
                        ));
                    }
                    DISCOVERY.lock().unwrap().get_or_insert_with(HashMap::new).insert(c.issuer.clone(), (Instant::now(), m.clone()));
                    self.meta = Some(m);
                    return self.push(st);
                }
                Ok(r) => tried.push((url, format!("HTTP {}", r.status), Some(r.exchange))),
                Err((ex, e)) => {
                    let mut st = Step::new("discovery", "Discovery", StepStatus::Error, format!("{url}: {e}"))
                        .hint(diagnose::connect_error("discovery endpoint", &e))
                        .took(t);
                    st.exchange = Some(ex);
                    return self.push(st);
                }
            }
        }
        let summary = tried.iter().map(|(u, s, _)| format!("{u} → {s}")).collect::<Vec<_>>().join("; ");
        let mut st = Step::new("discovery", "Discovery", StepStatus::Error, "no discovery document found")
            .hint(format!(
                "Tried {summary}.\nCheck the issuer URL (for Keycloak: https://host/realms/<realm>, no trailing slash). Or clear the issuer and enter the endpoints by hand."
            ))
            .took(t);
        st.exchange = tried.into_iter().last().and_then(|x| x.2);
        self.push(st)
    }

    fn endpoint(&self, own: &str, from_meta: impl Fn(&Metadata) -> &String) -> String {
        if !own.is_empty() {
            return own.to_string();
        }
        self.meta.as_ref().map(|m| from_meta(m).clone()).unwrap_or_default()
    }

    /// Adds client authentication to a form. Returns Basic credentials when
    /// they go in the header. With private_key_jwt the assertion's audience is
    /// the token endpoint, as OpenID Connect asks, for every endpoint.
    fn client_params(&mut self, params: &mut Vec<(String, String)>, title: &str) -> Result<Option<(String, String)>, ()> {
        let c = self.cfg;
        match c.client_auth {
            ClientAuth::Basic if !c.client_secret.is_empty() => Ok(Some((c.client_id.clone(), c.client_secret.clone()))),
            ClientAuth::Post => {
                params.push(("client_id".into(), c.client_id.clone()));
                params.push(("client_secret".into(), c.client_secret.clone()));
                Ok(None)
            }
            ClientAuth::PrivateKeyJwt => {
                let aud = self.endpoint(&c.token_url, |m| &m.token_endpoint);
                match assertion::build(c, &aud) {
                    Ok(jwt) => {
                        params.push(("client_id".into(), c.client_id.clone()));
                        params.push(("client_assertion_type".into(), assertion::ASSERTION_TYPE.into()));
                        params.push(("client_assertion".into(), jwt));
                        Ok(None)
                    }
                    Err(e) => {
                        self.push(
                            Step::new("client-auth", title, StepStatus::Error, "cannot sign the client assertion")
                                .hint(format!("{e}.\nprivate_key_jwt signs a short JWT with the client's private key; the provider checks it against the public key registered for the client.")),
                        );
                        Err(())
                    }
                }
            }
            _ => {
                params.push(("client_id".into(), c.client_id.clone()));
                Ok(None)
            }
        }
    }

    /// Token endpoint call shared by every grant.
    async fn token_request(&mut self, grant: &str, mut params: Vec<(String, String)>, title: &str) -> Option<TokenSet> {
        let c = self.cfg;
        let url = self.endpoint(&c.token_url, |m| &m.token_endpoint);
        if url.is_empty() {
            self.push(Step::new("token", title, StepStatus::Error, "no token endpoint").hint("Set the token URL, or an issuer whose discovery document lists one."));
            return None;
        }
        params.insert(0, ("grant_type".into(), grant.into()));
        if !c.audience.is_empty() {
            params.push(("audience".into(), c.audience.clone()));
        }
        if !c.resource.is_empty() {
            params.push(("resource".into(), c.resource.clone()));
        }
        for (k, v) in &c.token_params {
            params.push((k.clone(), v.clone()));
        }
        let Ok(basic) = self.client_params(&mut params, title) else { return None };
        let t = Instant::now();
        let reply = self.http.post_form(&url, &params, basic.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))).await;
        let reply = match reply {
            Ok(r) => r,
            Err((ex, e)) => {
                let mut st = Step::new("token", title, StepStatus::Error, e.clone()).hint(diagnose::connect_error("token endpoint", &e)).took(t);
                st.exchange = Some(ex);
                self.push(st);
                return None;
            }
        };
        self.handle_token_reply(reply, grant, title, t)
    }

    fn handle_token_reply(&mut self, reply: Reply, grant: &str, title: &str, t: Instant) -> Option<TokenSet> {
        let c = self.cfg;
        let ok = (200..300).contains(&reply.status);
        let body = reply.json.clone().unwrap_or(Value::Null);
        if !ok || body.get("error").is_some() || body.get("access_token").is_none() {
            let error = body.get("error").and_then(|v| v.as_str()).unwrap_or("");
            let desc = body.get("error_description").and_then(|v| v.as_str()).unwrap_or("");
            let summary = if error.is_empty() {
                format!("HTTP {} without an access_token", reply.status)
            } else if desc.is_empty() {
                error.to_string()
            } else {
                format!("{error}: {desc}")
            };
            let hint = if error.is_empty() {
                if reply.json.is_none() {
                    "The token endpoint did not answer with JSON. Is the URL right? The response body is shown below.".to_string()
                } else {
                    "The response has no access_token. See the body below.".to_string()
                }
            } else {
                diagnose::token_error(error, desc, c, self.meta.as_ref(), grant)
            };
            let mut st = Step::new("token", title, StepStatus::Error, summary).hint(hint).took(t);
            st.data = json!({ "error": error, "error_description": desc, "status": reply.status });
            st.exchange = Some(reply.exchange);
            self.push(st);
            return None;
        }
        let mut st = Step::new("token", title, StepStatus::Ok, format!("HTTP {}", reply.status)).took(t);
        st.exchange = Some(reply.exchange);
        self.push(st);

        let t = Instant::now();
        let now = chrono::Utc::now().timestamp();
        let get = |k: &str| body.get(k).and_then(|v| v.as_str()).map(str::to_string);
        let expires_in = body.get("expires_in").and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
        let mut ts = TokenSet {
            access_token: get("access_token").unwrap_or_default(),
            refresh_token: get("refresh_token"),
            id_token: get("id_token"),
            token_type: get("token_type"),
            scope: get("scope"),
            expires_at: expires_in.map(|e| now + e),
            obtained_at: now,
            skew: reply.skew,
        };
        if ts.expires_at.is_none() {
            // Fall back to the JWT's own exp.
            ts.expires_at = idtoken::claims(&ts.access_token).and_then(|c| c.get("exp").and_then(|v| v.as_i64()));
        }
        let mut notes = Vec::new();
        if let Some(l) = ts.seconds_left() {
            notes.push(format!("expires in {}", human(l)));
        }
        if ts.refresh_token.is_some() {
            notes.push("refresh token received".into());
        } else if grant != "client_credentials" {
            notes.push("no refresh token (ask for offline_access if you need one)".into());
        }
        if let Some(granted) = &ts.scope {
            let granted: Vec<&str> = granted.split(' ').collect();
            let missing: Vec<&String> = c.scopes.iter().filter(|s| !granted.contains(&s.as_str())).collect();
            if !missing.is_empty() {
                self.warnings.push(format!(
                    "The provider granted fewer scopes than requested; missing: {}",
                    missing.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
                ));
            }
        }
        if let Some(s) = ts.skew {
            if s.abs() > 30 {
                self.warnings.push(format!("Your clock differs from the server by {} s. Token expiry checks may be off.", s));
            }
        }
        self.push(Step::new("parse", "Parse token response", StepStatus::Ok, notes.join(", ")).data(ts.tokens_map()).took(t));
        Some(ts)
    }

    async fn validate_id_token(&mut self, ts: &TokenSet, nonce: Option<&str>) -> bool {
        let Some(id) = &ts.id_token else {
            if self.cfg.oidc {
                self.push(Step::new("idtoken", "Validate ID token", StepStatus::Warning, "no id_token in the response")
                    .hint("OpenID Connect needs the openid scope. The provider returned only OAuth tokens."));
            }
            return true;
        };
        let t = Instant::now();
        let issuer = self.meta.as_ref().map(|m| m.issuer.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| self.cfg.issuer.clone());
        let jwks = self.endpoint(&self.cfg.jwks_url, |m| &m.jwks_uri);
        let jwks_doc = if jwks.is_empty() {
            None
        } else {
            match self.http.get(&jwks, None).await {
                Ok(r) if r.status == 200 => r.json,
                _ => None,
            }
        };
        let report = idtoken::validate(id, &issuer, &self.cfg.client_id, nonce, Some(&ts.access_token), ts.skew.unwrap_or(0), jwks_doc.as_ref());
        let status = if report.errors.is_empty() { StepStatus::Ok } else { StepStatus::Error };
        let summary = if report.errors.is_empty() {
            report.checks.join(", ")
        } else {
            report.errors.join("; ")
        };
        let mut st = Step::new("idtoken", "Validate ID token", status, summary).data(json!({ "checks": report.checks, "errors": report.errors, "signature": report.signature })).took(t);
        if !report.errors.is_empty() {
            st = st.hint("The token itself was issued, but it does not match what knock expected. A nonce mismatch means the callback belongs to another login; iss and aud mismatches point at a wrong issuer URL or client id.");
        }
        self.push(st)
    }

    async fn refresh(&mut self, key: &str, rt: &str) -> Option<TokenSet> {
        let params = vec![("refresh_token".to_string(), rt.to_string()), ("scope".into(), self.cfg.scope_string())];
        let mut params = params;
        if self.cfg.scopes.is_empty() {
            params.pop();
        }
        let mut ts = self.token_request("refresh_token", params, "Refresh token").await?;
        if ts.refresh_token.is_none() {
            // Providers that do not rotate keep the old refresh token valid.
            ts.refresh_token = Some(rt.to_string());
        }
        if ts.id_token.is_none() {
            ts.id_token = self.hooks.load_token(key).and_then(|o| o.id_token);
        }
        Some(ts)
    }

    async fn authorization_code(&mut self) -> Option<TokenSet> {
        let c = self.cfg;
        let auth_url = self.endpoint(&c.authorize_url, |m| &m.authorization_endpoint);
        if auth_url.is_empty() {
            self.push(Step::new("authorize", "Build authorize URL", StepStatus::Error, "no authorize endpoint"));
            return None;
        }
        let t = Instant::now();
        let state = random_token(24);
        let nonce = c.oidc.then(|| random_token(24));
        let verifier = c.pkce.then(|| random_token(48));
        let redirect = c.redirect_uri();
        let mut params: Vec<(String, String)> = vec![
            ("response_type".into(), "code".into()),
            ("client_id".into(), c.client_id.clone()),
            ("redirect_uri".into(), redirect.clone()),
        ];
        if !c.scopes.is_empty() {
            params.push(("scope".into(), c.scope_string()));
        }
        params.push(("state".into(), state.clone()));
        if let Some(n) = &nonce {
            params.push(("nonce".into(), n.clone()));
        }
        if let Some(v) = &verifier {
            use sha2::{Digest, Sha256};
            let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(v.as_bytes()));
            params.push(("code_challenge".into(), challenge));
            params.push(("code_challenge_method".into(), "S256".into()));
        } else if let Some(m) = &self.meta {
            if !m.code_challenge_methods.is_empty() {
                self.warnings.push(format!(
                    "PKCE is off, but the provider supports it ({}). Many providers require it for public clients.",
                    m.code_challenge_methods.join(", ")
                ));
            }
        }
        if !c.audience.is_empty() {
            params.push(("audience".into(), c.audience.clone()));
        }
        if !c.resource.is_empty() {
            params.push(("resource".into(), c.resource.clone()));
        }
        for (k, v) in &c.authorize_params {
            params.push((k.clone(), v.clone()));
        }
        let mut u = match url::Url::parse(&auth_url) {
            Ok(u) => u,
            Err(e) => {
                self.push(Step::new("authorize", "Build authorize URL", StepStatus::Error, format!("invalid authorize URL: {e}")));
                return None;
            }
        };
        u.query_pairs_mut().extend_pairs(params.iter().map(|(a, b)| (a.as_str(), b.as_str())));
        let full = u.to_string();
        self.push(Step::new("authorize", "Build authorize URL", StepStatus::Ok, format!("redirect_uri {redirect}")).data(json!({ "url": full, "params": params })).took(t));

        // Start listening before the browser opens, so a fast provider cannot race us.
        let listener = if c.redirect_mode == RedirectMode::Loopback {
            match loopback::Listener::bind(&c.redirect_host, c.redirect_port, &c.redirect_path).await {
                Ok(l) => Some(l),
                Err(e) => {
                    self.push(Step::new("listen", "Start callback listener", StepStatus::Error, e.to_string())
                        .hint(format!("Free port {} or change the redirect port (and register the new redirect URI at the provider).", c.redirect_port)));
                    return None;
                }
            }
        } else {
            None
        };

        let t = Instant::now();
        if let Err(e) = self.hooks.open_browser(&full) {
            self.push(Step::new("browser", "Open browser", StepStatus::Error, e).hint("Copy the authorize URL from the step above and open it yourself; knock keeps listening."));
        } else {
            self.push(Step::new("browser", "Open browser", StepStatus::Ok, "system browser opened").took(t));
        }

        let t = Instant::now();
        let waiting = match c.redirect_mode {
            RedirectMode::Loopback => format!("listening on 127.0.0.1:{} {} (5 min)", c.redirect_port, c.redirect_path),
            RedirectMode::CustomScheme => "waiting for knock://callback (5 min)".into(),
            RedirectMode::Manual => "paste the URL or code from the provider's page into knock".into(),
        };
        self.hooks.progress(&Step::new("callback", "Wait for callback", StepStatus::Pending, waiting.clone()));
        let received = match listener {
            Some(l) => l.wait().await.map_err(|e| e.to_string()),
            None => match tokio::time::timeout(loopback::TIMEOUT, self.hooks.wait_external()).await {
                Ok(Some(v)) => Ok(v),
                Ok(None) => Err("cancelled".to_string()),
                Err(_) => Err("no callback within 5 minutes".to_string()),
            },
        };
        let callback = match received {
            Ok(v) => v,
            Err(e) => {
                self.push(Step::new("callback", "Wait for callback", StepStatus::Error, e).hint(
                    "Common causes: the browser did not open (open the authorize URL by hand), the login is still open in a tab, a firewall blocks the port, or the provider redirects somewhere else (redirect URI or redirect mode mismatch).",
                ).took(t));
                return None;
            }
        };
        self.push(Step::new("callback", "Wait for callback", StepStatus::Ok, waiting).took(t));

        // Manual mode accepts either the whole URL or only the code.
        let pairs: Vec<(String, String)> = match url::Url::parse(&callback) {
            Ok(u) => {
                let mut p: Vec<(String, String)> = u.query_pairs().map(|(a, b)| (a.into_owned(), b.into_owned())).collect();
                if let Some(f) = u.fragment() {
                    p.extend(url::form_urlencoded::parse(f.as_bytes()).map(|(a, b)| (a.into_owned(), b.into_owned())));
                }
                p
            }
            Err(_) => vec![("code".into(), callback.trim().to_string()), ("state".into(), state.clone())],
        };
        let get = |k: &str| pairs.iter().find(|(a, _)| a == k).map(|(_, b)| b.clone());
        let rec = Step::new("received", "Callback received", StepStatus::Ok, "").data(json!({ "url": callback, "params": pairs }));
        if let Some(err) = get("error") {
            let desc = get("error_description").unwrap_or_default();
            let hint = diagnose::token_error(&err, &desc, c, self.meta.as_ref(), "authorization_code");
            let mut s = rec;
            s.status = StepStatus::Error;
            s.summary = if desc.is_empty() { err } else { format!("{err}: {desc}") };
            s.hint = Some(hint);
            self.push(s);
            return None;
        }
        let Some(code) = get("code") else {
            let mut s = rec;
            s.status = StepStatus::Error;
            s.summary = "the callback has no code parameter".into();
            s.hint = Some("Look at the raw callback URL. If it carries tokens in the fragment, the client is configured for the implicit flow at the provider.".into());
            self.push(s);
            return None;
        };
        let mut s = rec;
        s.summary = "authorization code received".into();
        self.push(s);

        match get("state") {
            Some(got) if got == state => {
                self.push(Step::new("state", "Check state", StepStatus::Ok, "matches the login request"));
            }
            got => {
                self.push(
                    Step::new("state", "Check state", StepStatus::Error, "state does not match")
                        .hint("Expected the state from this login. Usually two logins ran at the same time, or an old browser tab was reused. Close the old tabs and try again.")
                        .data(json!({ "expected": state, "received": got })),
                );
                return None;
            }
        }

        let mut params = vec![("code".to_string(), code), ("redirect_uri".to_string(), redirect)];
        if let Some(v) = verifier {
            params.push(("code_verifier".into(), v));
        }
        let ts = self.token_request("authorization_code", params, "Exchange code for tokens").await?;
        if !self.validate_id_token(&ts, nonce.as_deref()).await {
            return None;
        }
        Some(ts)
    }

    async fn device_code(&mut self) -> Option<TokenSet> {
        let c = self.cfg;
        let url = self.endpoint(&c.device_url, |m| &m.device_authorization_endpoint);
        if url.is_empty() {
            self.push(Step::new("device", "Request device code", StepStatus::Error, "no device authorization endpoint"));
            return None;
        }
        let mut params = vec![];
        if !c.scopes.is_empty() {
            params.push(("scope".to_string(), c.scope_string()));
        }
        let Ok(basic) = self.client_params(&mut params, "Request device code") else { return None };
        let t = Instant::now();
        let r = match self.http.post_form(&url, &params, basic.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))).await {
            Ok(r) => r,
            Err((ex, e)) => {
                let mut st = Step::new("device", "Request device code", StepStatus::Error, e.clone()).hint(diagnose::connect_error("device endpoint", &e));
                st.exchange = Some(ex);
                self.push(st);
                return None;
            }
        };
        let body = r.json.clone().unwrap_or(Value::Null);
        let s = |k: &str| body.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
        let device_code = s("device_code");
        if device_code.is_empty() {
            let mut st = Step::new("device", "Request device code", StepStatus::Error, format!("{} {}", s("error"), s("error_description")))
                .hint(diagnose::token_error(&s("error"), &s("error_description"), c, self.meta.as_ref(), "device_code"));
            st.exchange = Some(r.exchange);
            self.push(st);
            return None;
        }
        let user_code = s("user_code");
        let uri = if s("verification_uri").is_empty() { s("verification_url") } else { s("verification_uri") };
        let complete = s("verification_uri_complete");
        let mut interval = body.get("interval").and_then(|v| v.as_u64()).unwrap_or(5);
        let expires = body.get("expires_in").and_then(|v| v.as_u64()).unwrap_or(600);
        let mut st = Step::new("device", "Request device code", StepStatus::Ok, format!("code {user_code} at {uri}")).took(t);
        st.exchange = Some(r.exchange);
        self.push(st);
        self.hooks.device_prompt(&uri, &user_code, (!complete.is_empty()).then_some(complete.as_str()));
        let _ = self.hooks.open_browser(if complete.is_empty() { &uri } else { &complete });

        let token_url = self.endpoint(&c.token_url, |m| &m.token_endpoint);
        let started = Instant::now();
        let t = Instant::now();
        loop {
            if started.elapsed().as_secs() > expires {
                self.push(Step::new("poll", "Wait for user", StepStatus::Error, "the device code expired").hint("Start the login again and enter the code sooner."));
                return None;
            }
            tokio::time::sleep(std::time::Duration::from_secs(interval)).await;
            let mut params = vec![
                ("grant_type".to_string(), "urn:ietf:params:oauth:grant-type:device_code".to_string()),
                ("device_code".to_string(), device_code.clone()),
            ];
            let Ok(basic) = self.client_params(&mut params, "Wait for user") else { return None };
            let r = self.http.post_form(&token_url, &params, basic.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))).await;
            let Ok(r) = r else { continue };
            let err = r.json.as_ref().and_then(|j| j.get("error")).and_then(|v| v.as_str()).unwrap_or("").to_string();
            match err.as_str() {
                "authorization_pending" => continue,
                "slow_down" => {
                    interval += 5;
                    continue;
                }
                "" => {
                    self.push(Step::new("poll", "Wait for user", StepStatus::Ok, "user finished the login").took(t));
                    // Device codes are single use: parse this reply, do not ask again.
                    return self.handle_token_reply(r, "urn:ietf:params:oauth:grant-type:device_code", "Fetch tokens", Instant::now());
                }
                _ => {
                    let mut st = Step::new("poll", "Wait for user", StepStatus::Error, err.clone())
                        .hint(diagnose::token_error(&err, "", c, self.meta.as_ref(), "device_code"));
                    st.exchange = Some(r.exchange);
                    self.push(st);
                    return None;
                }
            }
        }
    }
}

/// Returns a usable token for the config, using the store, refresh or a new
/// login as needed. `force_refresh` skips the stored token (after a 401).
pub async fn obtain(cfg: &OauthConfig, key: &str, hooks: &dyn FlowHooks, force_refresh: bool) -> FlowResult {
    let mut f = Flow { cfg, hooks, http: Http::new(cfg.verify_tls), steps: Vec::new(), warnings: Vec::new(), meta: None };
    if !f.check_config() {
        return f.fail(Step::new("done", "Get token", StepStatus::Skipped, "stopped because the config is incomplete"));
    }

    let stored = hooks.load_token(key);
    if let Some(t) = &stored {
        if !force_refresh && t.fresh() {
            let left = t.seconds_left().map(|s| format!("token still valid for {}, no refresh needed", human(s))).unwrap_or_else(|| "token has no expiry, using it".into());
            f.push(Step::new("stored", "Use stored token", StepStatus::Ok, left).data(t.tokens_map()));
            return f.done(t.clone());
        }
        let why = if force_refresh { "the API answered 401, refreshing" } else { "token expires in less than 30 s" };
        f.push(Step::new("stored", "Use stored token", StepStatus::Skipped, why));
    } else {
        f.push(Step::new("stored", "Use stored token", StepStatus::Skipped, "no token stored for this issuer, client, scopes and environment"));
    }

    if !f.discover().await {
        return f.fail(Step::new("done", "Get token", StepStatus::Skipped, "stopped after discovery failed"));
    }

    if let Some(rt) = stored.as_ref().and_then(|t| t.refresh_token.clone()).filter(|_| cfg.auto_refresh) {
        if let Some(ts) = f.refresh(key, &rt).await {
            hooks.save_token(key, &ts);
            f.push(Step::new("save", "Store token", StepStatus::Ok, "saved in the system keyring"));
            return f.done(ts);
        }
        // Mark the failed refresh as recovered, not fatal, if a new login follows.
        // A dead refresh token is not fatal: fall back to a fresh login
        // (for client credentials simply a new token request).
        if let Some(last) = f.steps.last_mut().filter(|s| s.status == StepStatus::Error) {
            last.status = StepStatus::Warning;
            last.hint = Some(format!("{} Falling back to a new login.", last.hint.clone().unwrap_or_default()));
        }
        hooks.delete_token(key);
    }

    let needs_user = matches!(cfg.grant, Grant::AuthorizationCode | Grant::DeviceCode);
    if needs_user && !hooks.interactive() {
        f.push(Step::new("login", "Log in", StepStatus::Skipped, "a browser login is needed; it starts when you send the request"));
        return FlowResult { steps: f.steps, warnings: f.warnings, ..Default::default() };
    }

    let ts = match cfg.grant {
        Grant::ClientCredentials => {
            let mut p = Vec::new();
            if !cfg.scopes.is_empty() {
                p.push(("scope".to_string(), cfg.scope_string()));
            }
            f.token_request("client_credentials", p, "Request token").await
        }
        Grant::Password => {
            f.warnings.push("The password grant is deprecated (OAuth 2.1 removes it). Use it only for legacy systems and tests.".into());
            let mut p = vec![("username".to_string(), cfg.username.clone()), ("password".to_string(), cfg.password.clone())];
            if !cfg.scopes.is_empty() {
                p.push(("scope".to_string(), cfg.scope_string()));
            }
            let ts = f.token_request("password", p, "Request token").await;
            if let Some(t) = &ts {
                f.validate_id_token(t, None).await;
            }
            ts
        }
        Grant::AuthorizationCode => f.authorization_code().await,
        Grant::DeviceCode => f.device_code().await,
    };
    let Some(ts) = ts else {
        return FlowResult { steps: f.steps, warnings: f.warnings, ..Default::default() };
    };
    hooks.save_token(key, &ts);
    f.push(Step::new("save", "Store token", StepStatus::Ok, "saved in the system keyring"));
    if cfg.use_id_token && ts.id_token.is_none() {
        return f.fail(Step::new("attach", "Pick token", StepStatus::Error, "the config attaches the ID token, but none was issued").hint("Add the openid scope, or attach the access token instead."));
    }
    f.done(ts)
}

/// Fetches discovery and checks that token endpoint and JWKS answer; with
/// client credentials it also requests a token. Nothing is stored.
pub async fn test_connection(cfg: &OauthConfig, hooks: &dyn FlowHooks) -> FlowResult {
    let mut f = Flow { cfg, hooks, http: Http::new(cfg.verify_tls), steps: Vec::new(), warnings: Vec::new(), meta: None };
    if !f.check_config() || !f.discover().await {
        return FlowResult { steps: f.steps, warnings: f.warnings, ..Default::default() };
    }
    for (title, url) in [
        ("Reach token endpoint", f.endpoint(&cfg.token_url, |m| &m.token_endpoint)),
        ("Reach JWKS", f.endpoint(&cfg.jwks_url, |m| &m.jwks_uri)),
    ] {
        if url.is_empty() {
            f.push(Step::new("reach", title, StepStatus::Skipped, "no URL"));
            continue;
        }
        let t = Instant::now();
        match f.http.get(&url, None).await {
            Ok(r) => {
                let mut st = Step::new("reach", title, StepStatus::Ok, format!("HTTP {} (any answer means it is reachable)", r.status)).took(t);
                st.exchange = Some(r.exchange);
                f.push(st);
            }
            Err((ex, e)) => {
                let mut st = Step::new("reach", title, StepStatus::Error, e.clone()).hint(diagnose::connect_error(title, &e)).took(t);
                st.exchange = Some(ex);
                f.push(st);
            }
        }
    }
    if cfg.grant == Grant::ClientCredentials {
        let mut p = Vec::new();
        if !cfg.scopes.is_empty() {
            p.push(("scope".to_string(), cfg.scope_string()));
        }
        f.token_request("client_credentials", p, "Request token").await;
    }
    FlowResult { steps: f.steps, warnings: f.warnings, ..Default::default() }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Userinfo,
    Introspect,
    Revoke,
    Refresh,
    Discovery,
}

/// Runs one step on its own, against the stored token, without a browser login.
pub async fn action(cfg: &OauthConfig, key: &str, hooks: &dyn FlowHooks, what: Action) -> FlowResult {
    let mut f = Flow { cfg, hooks, http: Http::new(cfg.verify_tls), steps: Vec::new(), warnings: Vec::new(), meta: None };
    if matches!(what, Action::Discovery) {
        DISCOVERY.lock().unwrap().get_or_insert_with(HashMap::new).remove(&cfg.issuer);
        if cfg.issuer.contains("{{") {
            f.check_config();
            return FlowResult { steps: f.steps, warnings: f.warnings, ..Default::default() };
        }
        f.discover().await;
        return FlowResult { steps: f.steps, warnings: f.warnings, ..Default::default() };
    }
    let _ = f.discover().await;
    let Some(t) = hooks.load_token(key) else {
        f.push(Step::new("stored", "Load token", StepStatus::Error, "no token stored").hint("Send a request with this auth first, or use Log in."));
        return FlowResult { steps: f.steps, warnings: f.warnings, ..Default::default() };
    };
    match what {
        Action::Refresh => {
            let Some(rt) = t.refresh_token.clone() else {
                f.push(Step::new("token", "Refresh token", StepStatus::Error, "no refresh token stored").hint("The provider did not issue one. Ask for the offline_access scope or log in again."));
                return FlowResult { steps: f.steps, warnings: f.warnings, ..Default::default() };
            };
            if let Some(ts) = f.refresh(key, &rt).await {
                hooks.save_token(key, &ts);
                f.push(Step::new("save", "Store token", StepStatus::Ok, "saved"));
                return f.done(ts);
            }
        }
        Action::Userinfo => {
            let url = f.endpoint(&cfg.userinfo_url, |m| &m.userinfo_endpoint);
            if url.is_empty() {
                f.push(Step::new("userinfo", "UserInfo", StepStatus::Error, "no userinfo endpoint"));
            } else {
                let t0 = Instant::now();
                match f.http.get(&url, Some(&t.access_token)).await {
                    Ok(r) => {
                        let ok = r.status == 200;
                        let mut st = Step::new("userinfo", "UserInfo", if ok { StepStatus::Ok } else { StepStatus::Error }, format!("HTTP {}", r.status)).took(t0);
                        st.data = r.json.clone().unwrap_or(Value::Null);
                        st.exchange = Some(r.exchange);
                        if !ok {
                            st = st.hint("The access token was not accepted by the userinfo endpoint. It needs the openid scope and must not be expired.");
                        }
                        f.push(st);
                    }
                    Err((ex, e)) => {
                        let mut st = Step::new("userinfo", "UserInfo", StepStatus::Error, e);
                        st.exchange = Some(ex);
                        f.push(st);
                    }
                }
            }
        }
        Action::Introspect | Action::Revoke => {
            let (title, url) = if matches!(what, Action::Introspect) {
                ("Introspect token", f.endpoint(&cfg.introspection_url, |m| &m.introspection_endpoint))
            } else {
                ("Revoke token", f.endpoint(&cfg.revocation_url, |m| &m.revocation_endpoint))
            };
            if url.is_empty() {
                f.push(Step::new("x", title, StepStatus::Error, "the provider has no such endpoint"));
            } else {
                let token = if matches!(what, Action::Revoke) { t.refresh_token.clone().unwrap_or(t.access_token.clone()) } else { t.access_token.clone() };
                let hint = if matches!(what, Action::Revoke) && t.refresh_token.is_some() { "refresh_token" } else { "access_token" };
                let mut params = vec![("token".to_string(), token), ("token_type_hint".to_string(), hint.to_string())];
                let Ok(basic) = f.client_params(&mut params, title) else {
                    return FlowResult { steps: f.steps, warnings: f.warnings, ..Default::default() };
                };
                let t0 = Instant::now();
                match f.http.post_form(&url, &params, basic.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))).await {
                    Ok(r) => {
                        let ok = (200..300).contains(&r.status);
                        let mut st = Step::new("x", title, if ok { StepStatus::Ok } else { StepStatus::Error }, format!("HTTP {}", r.status)).took(t0);
                        st.data = r.json.clone().unwrap_or(Value::Null);
                        st.exchange = Some(r.exchange);
                        f.push(st);
                        if ok && matches!(what, Action::Revoke) {
                            hooks.delete_token(key);
                            f.push(Step::new("forget", "Forget token", StepStatus::Ok, "removed from the keyring"));
                        }
                    }
                    Err((ex, e)) => {
                        let mut st = Step::new("x", title, StepStatus::Error, e);
                        st.exchange = Some(ex);
                        f.push(st);
                    }
                }
            }
        }
        Action::Discovery => {}
    }
    FlowResult { steps: f.steps, warnings: f.warnings, ..Default::default() }
}

/// RP-initiated logout URL, if the provider supports it.
pub fn logout_url(cfg: &OauthConfig, id_token: Option<&str>) -> Option<String> {
    let base = if cfg.end_session_url.is_empty() {
        DISCOVERY.lock().unwrap().as_ref()?.get(&cfg.issuer)?.1.end_session_endpoint.clone()
    } else {
        cfg.end_session_url.clone()
    };
    if base.is_empty() {
        return None;
    }
    let mut u = url::Url::parse(&base).ok()?;
    if let Some(t) = id_token {
        u.query_pairs_mut().append_pair("id_token_hint", t);
    }
    u.query_pairs_mut().append_pair("client_id", &cfg.client_id);
    Some(u.to_string())
}

fn random_token(len: usize) -> String {
    use rand::Rng;
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
    let mut r = rand::thread_rng();
    (0..len).map(|_| CHARS[r.gen_range(0..CHARS.len())] as char).collect()
}

pub fn human(secs: i64) -> String {
    let s = secs.abs();
    let out = if s < 120 {
        format!("{s} s")
    } else if s < 7200 {
        format!("{} min", s / 60)
    } else if s < 172_800 {
        format!("{} h", s / 3600)
    } else {
        format!("{} days", s / 86400)
    };
    if secs < 0 {
        format!("{out} ago")
    } else {
        out
    }
}
