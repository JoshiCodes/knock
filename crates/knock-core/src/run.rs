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
    let mut force_refresh = false;
    loop {
        let mut p = base.clone();
        out.auth = auth::apply(&ctx.auth, &mut p, &ctx.resolver, host, force_refresh).await;
        out.request = Some(sent(&p));
        if out.auth.failed() {
            out.error = Some("authentication failed, see the Auth tab".into());
            return out;
        }
        let transport = transport_for(ctx, &p.url);
        let jar = (ctx.collection_settings.cookies && !ctx.collection_id.is_empty())
            .then_some(ctx.collection_id.as_str());
        match engine.send(&p, &transport, jar).await {
            Ok(resp) => {
                if resp.status == 401 && is_oauth && !force_refresh && req.settings.retry_on_401 {
                    force_refresh = true;
                    out.retried = true;
                    continue;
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
