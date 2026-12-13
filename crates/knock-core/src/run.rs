//! One request, start to finish: resolve, authenticate, send, check. The GUI,
//! the runner and the CLI all go through [`execute`].

use crate::auth::{self, AuthDebug, AuthHost};
use crate::checks::{run_asserts, run_extracts, AssertResult, Extracted};
use crate::http::{Engine, Response, TransportOptions};
use crate::model::*;
use crate::prepare::{prepare, Prepared, PreparedBody, RequestContext};
use crate::script::{self, Phase, ScriptLog, ScriptRequest, ScriptResponse};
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
    /// console output of the request's scripts.
    pub logs: Vec<ScriptLog>,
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
        logs: Vec::new(),
    };

    // The pre-request script runs on the request as written, before any
    // {{var}} is resolved, so what it sets with knock.vars.set is used by
    // the request it edits.
    let (pre_req, pre_ctx);
    let (req, ctx) = if req.scripts.pre.trim().is_empty() {
        (req, ctx)
    } else {
        let mut r = req.clone();
        let mut c = ctx.clone();
        let o = script::run(Phase::Pre, &req.scripts.pre, &script_request(req), None, ctx.resolver.clone());
        if let Some(sr) = &o.request {
            apply_script_request(&mut r, sr);
        }
        for v in &o.vars {
            c.resolver.set_runtime(&v.name, &v.value);
        }
        if let Some(e) = take_script_results(&mut out, o, &ctx.resolver) {
            out.error = Some(format!("pre-request script failed: {e}"));
            return out;
        }
        pre_req = r;
        pre_ctx = c;
        (&pre_req, &pre_ctx)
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
                    check(&mut out, req, ctx, resp);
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
                            check(&mut out, req, ctx, resp);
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
                check(&mut out, req, ctx, resp);
            }
            Err(e) => out.error = Some(format!("{e:#}")),
        }
        return out;
    }
}

/// After the response: extract rules first, then the post-response script
/// (which already sees the extracted values), then the assertions. Script
/// tests are listed after the assertions.
fn check(out: &mut RunOutput, req: &Request, ctx: &RequestContext, resp: Response) {
    out.extracted.extend(run_extracts(&req.extract, &resp));
    let mut tests = Vec::new();
    if !req.scripts.post.trim().is_empty() {
        let mut resolver = ctx.resolver.clone();
        for x in &out.extracted {
            if let Some(v) = &x.value {
                resolver.set_runtime(&x.var, v);
            }
        }
        let mask = |s: &str| ctx.resolver.mask(s);
        let sent = out.request.as_ref().map(|r| ScriptRequest {
            method: r.method.clone(),
            url: mask(&r.url),
            headers: r.headers.iter().map(|(k, v)| (k.clone(), mask(v))).collect(),
            body: mask(&r.body),
        });
        let sr = ScriptResponse {
            status: resp.status,
            status_text: resp.status_text.clone(),
            headers: resp.headers.clone(),
            body: resp.text(),
            time: resp.timings.total_ms.round(),
        };
        let o = script::run(Phase::Post, &req.scripts.post, &sent.unwrap_or_default(), Some(&sr), resolver);
        let before = out.asserts.len();
        if let Some(e) = take_script_results(out, o, &ctx.resolver) {
            out.asserts.push(script_result(Phase::Post.label(), false, Some(e)));
        }
        tests = out.asserts.split_off(before);
    }
    out.asserts.extend(run_asserts(&req.assert, &resp));
    out.asserts.extend(tests);
    out.response = Some(resp);
}

/// The request as written, as a pre-request script sees it.
fn script_request(req: &Request) -> ScriptRequest {
    ScriptRequest {
        method: req.method().to_string(),
        url: req.url.clone(),
        headers: req
            .headers
            .iter()
            .filter(|h| h.enabled && !h.name.trim().is_empty())
            .map(|h| (h.name.trim().to_string(), h.value.clone()))
            .collect(),
        body: match req.body.kind {
            BodyType::Json | BodyType::Raw => req.body.content.clone(),
            _ => String::new(),
        },
    }
}

/// Writes back what a pre-request script changed. Untouched parts stay as
/// they are, so repeated headers survive a script that only edits the URL.
fn apply_script_request(req: &mut Request, sr: &ScriptRequest) {
    let before = script_request(req);
    if sr.method != before.method {
        req.method = Some(sr.method.trim().to_uppercase());
    }
    if sr.url != before.url {
        req.url = sr.url.clone();
    }
    if sr.headers != before.headers {
        req.headers = sr.headers.iter().map(|(k, v)| KeyValue::new(k, v)).collect();
    }
    if sr.body != before.body {
        if !matches!(req.body.kind, BodyType::Json | BodyType::Raw) {
            req.body.kind = BodyType::Raw;
        }
        req.body.content = sr.body.clone();
    }
}

/// Moves logs, variables and tests of a script run into the output and
/// returns the script's own error, if any.
fn take_script_results(out: &mut RunOutput, o: script::Outcome, resolver: &crate::vars::Resolver) -> Option<String> {
    for mut l in o.logs {
        l.message = resolver.mask(&l.message);
        out.logs.push(l);
    }
    for v in o.vars {
        out.extracted.retain(|x| x.var != v.name);
        out.extracted.push(Extracted { var: v.name, value: Some(v.value), persist: v.persist, error: None });
    }
    for t in o.tests {
        out.asserts.push(script_result(&t.name, t.passed, t.error.map(|e| resolver.mask(&e))));
    }
    o.error.map(|e| resolver.mask(&e))
}

fn script_result(name: &str, passed: bool, error: Option<String>) -> AssertResult {
    AssertResult {
        index: 0,
        label: name.to_string(),
        passed,
        expected: String::new(),
        actual: error.unwrap_or_default(),
        script: true,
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
