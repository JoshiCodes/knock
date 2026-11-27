//! Runs a folder or a whole collection in sidebar order. Values extracted by
//! one request are visible to the next, as in the GUI.

use crate::auth::AuthHost;
use crate::checks::AssertResult;
use crate::collection::Collection;
use crate::http::Engine;
use crate::model::RequestKind;
use crate::prepare::{ContextInput, RequestContext};
use crate::run::execute;
use crate::vars::{OauthLookup, SecretLookup};
use indexmap::IndexMap;
use serde::Serialize;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    pub env: Option<String>,
    pub bail: bool,
    pub delay_ms: u64,
    pub globals: IndexMap<String, String>,
    pub runtime: IndexMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunItem {
    pub id: String,
    pub name: String,
    pub method: String,
    pub url: String,
    pub status: Option<u16>,
    pub ms: f64,
    pub passed: bool,
    pub skipped: bool,
    pub asserts: Vec<AssertResult>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunReport {
    pub collection: String,
    pub folder: String,
    pub env: Option<String>,
    pub started_at: String,
    pub total_ms: f64,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub items: Vec<RunItem>,
    /// Runtime variables at the end of the run.
    pub runtime: IndexMap<String, String>,
}

impl RunReport {
    pub fn ok(&self) -> bool {
        self.failed == 0
    }
}

pub struct RunDeps<'a> {
    pub engine: &'a Engine,
    pub secrets: Arc<dyn SecretLookup>,
    pub oauth: Option<Arc<dyn OauthLookup>>,
    pub host: Option<&'a dyn AuthHost>,
}

pub async fn run(
    c: &Collection,
    folder: &str,
    opts: &RunOptions,
    deps: &RunDeps<'_>,
    mut progress: impl FnMut(usize, usize, &RunItem),
) -> RunReport {
    let ids = c.requests_in(folder);
    let started = Instant::now();
    let mut runtime = opts.runtime.clone();
    let mut items = Vec::with_capacity(ids.len());
    let mut stop = false;
    for (i, id) in ids.iter().enumerate() {
        let item = if stop {
            skipped(id, "skipped after an earlier failure")
        } else {
            run_one(c, id, opts, deps, &mut runtime).await
        };
        if !item.passed && !item.skipped && opts.bail {
            stop = true;
        }
        progress(i + 1, ids.len(), &item);
        items.push(item);
        if opts.delay_ms > 0 && i + 1 < ids.len() && !stop {
            tokio::time::sleep(Duration::from_millis(opts.delay_ms)).await;
        }
    }
    let passed = items.iter().filter(|x| x.passed).count();
    let skipped_n = items.iter().filter(|x| x.skipped).count();
    RunReport {
        collection: c.manifest.name.clone(),
        folder: folder.to_string(),
        env: opts.env.clone(),
        started_at: chrono::Utc::now().to_rfc3339(),
        total_ms: started.elapsed().as_secs_f64() * 1000.0,
        passed,
        failed: items.len() - passed - skipped_n,
        skipped: skipped_n,
        items,
        runtime,
    }
}

fn skipped(id: &str, why: &str) -> RunItem {
    RunItem {
        id: id.into(),
        name: id.into(),
        method: String::new(),
        url: String::new(),
        status: None,
        ms: 0.0,
        passed: false,
        skipped: true,
        asserts: vec![],
        error: Some(why.into()),
    }
}

pub async fn run_one(
    c: &Collection,
    id: &str,
    opts: &RunOptions,
    deps: &RunDeps<'_>,
    runtime: &mut IndexMap<String, String>,
) -> RunItem {
    let req = match c.request(id) {
        Ok(r) => r,
        Err(e) => {
            let mut it = skipped(id, &format!("{e:#}"));
            it.skipped = false;
            return it;
        }
    };
    if req.kind == RequestKind::Ws {
        let mut it = skipped(id, "WebSocket requests are not part of runs");
        it.name = req.name;
        return it;
    }
    let ctx = match RequestContext::build(ContextInput {
        collection: c,
        request_id: id,
        request: &req,
        env: opts.env.as_deref(),
        runtime: runtime.clone(),
        globals: opts.globals.clone(),
        secrets: deps.secrets.clone(),
        oauth: deps.oauth.clone(),
    }) {
        Ok(ctx) => ctx,
        Err(e) => {
            let mut it = skipped(id, &format!("{e:#}"));
            it.skipped = false;
            it.name = req.name;
            return it;
        }
    };
    let out = execute(deps.engine, &req, &ctx, deps.host).await;
    for x in &out.extracted {
        if let Some(v) = &x.value {
            runtime.insert(x.var.clone(), v.clone());
        }
    }
    let mask = |s: &str| ctx.resolver.mask(s);
    RunItem {
        id: id.into(),
        name: req.name.clone(),
        method: out.request.as_ref().map(|r| r.method.clone()).unwrap_or_else(|| req.method().to_string()),
        url: out.request.as_ref().map(|r| mask(&r.url)).unwrap_or_else(|| req.url.clone()),
        status: out.response.as_ref().map(|r| r.status),
        ms: out.response.as_ref().map(|r| r.timings.total_ms).unwrap_or(0.0),
        passed: out.passed(),
        skipped: false,
        asserts: out.asserts.clone(),
        error: out.error.as_deref().map(mask),
    }
}

// ---------------------------------------------------------------- reporters

pub fn to_json(r: &RunReport) -> String {
    let mut v = serde_json::to_value(r).unwrap_or_default();
    // Runtime values may hold tokens; reports only list the names.
    if let Some(m) = v.get_mut("runtime").and_then(|x| x.as_object_mut()) {
        for val in m.values_mut() {
            *val = serde_json::Value::String("••••••".into());
        }
    }
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn to_junit(r: &RunReport) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str(&format!(
        "<testsuites name=\"{}\" tests=\"{}\" failures=\"{}\" skipped=\"{}\" time=\"{:.3}\">\n",
        xml(&r.collection),
        r.items.len(),
        r.failed,
        r.skipped,
        r.total_ms / 1000.0
    ));
    out.push_str(&format!(
        "  <testsuite name=\"{}\" tests=\"{}\" failures=\"{}\" skipped=\"{}\" time=\"{:.3}\" timestamp=\"{}\">\n",
        xml(if r.folder.is_empty() { &r.collection } else { &r.folder }),
        r.items.len(),
        r.failed,
        r.skipped,
        r.total_ms / 1000.0,
        r.started_at
    ));
    for it in &r.items {
        out.push_str(&format!(
            "    <testcase classname=\"{}\" name=\"{} {}\" time=\"{:.3}\">\n",
            xml(&it.id),
            xml(&it.method),
            xml(&it.name),
            it.ms / 1000.0
        ));
        if it.skipped {
            out.push_str(&format!("      <skipped message=\"{}\"/>\n", xml(it.error.as_deref().unwrap_or(""))));
        } else if let Some(e) = &it.error {
            out.push_str(&format!("      <error message=\"{}\"/>\n", xml(e)));
        }
        for a in it.asserts.iter().filter(|a| !a.passed) {
            out.push_str(&format!(
                "      <failure message=\"{}\">expected {}, got {}</failure>\n",
                xml(&a.label),
                xml(&a.expected),
                xml(&a.actual)
            ));
        }
        out.push_str("    </testcase>\n");
    }
    out.push_str("  </testsuite>\n</testsuites>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn runs_folder_and_chains_extracts() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut b = vec![0; 8192];
                    let n = s.read(&mut b).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&b[..n]).to_string();
                    let body = if req.starts_with("POST /login") {
                        r#"{"token":"abc"}"#.to_string()
                    } else if req.contains("authorization: Bearer abc") || req.contains("Authorization: Bearer abc") {
                        r#"{"ok":true}"#.to_string()
                    } else {
                        r#"{"ok":false}"#.to_string()
                    };
                    let _ = s
                        .write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes())
                        .await;
                });
            }
        });
        let dir = std::env::temp_dir().join(format!("knock-run-{}", uuid::Uuid::new_v4()));
        let c = Collection::create(&dir, "Run").unwrap();
        let mut env = c.environment("local").unwrap();
        env.vars.insert("baseUrl".into(), EnvVar { value: format!("http://{addr}"), secret: false, description: None });
        c.save_environment("local", &env).unwrap();
        let login = Request {
            name: "Login".into(),
            method: Some("POST".into()),
            url: "{{baseUrl}}/login".into(),
            extract: vec![ExtractRule { var: "token".into(), from: ExtractSource::Json, path: "$.token".into(), enabled: true, persist: false }],
            ..Default::default()
        };
        let me = Request {
            name: "Me".into(),
            url: "{{baseUrl}}/me".into(),
            headers: vec![KeyValue::new("Authorization", "Bearer {{token}}")],
            assert: vec![AssertRule { on: AssertTarget::Json, path: Some("$.ok".into()), equals: Some(serde_json::json!(true)), enabled: true, ..Default::default() }],
            ..Default::default()
        };
        c.create_request("", &login).unwrap();
        c.create_request("", &me).unwrap();
        let c = Collection::open(&dir).unwrap();
        let engine = Engine::new(dir.join(".spill"));
        let deps = RunDeps { engine: &engine, secrets: Arc::new(crate::vars::NoSecrets), oauth: None, host: None };
        let opts = RunOptions { env: Some("local".into()), ..Default::default() };
        let report = run(&c, "", &opts, &deps, |_, _, _| {}).await;
        assert_eq!(report.passed, 2, "{report:#?}");
        let junit = to_junit(&report);
        assert!(junit.contains("tests=\"2\" failures=\"0\""));
        assert!(to_json(&report).contains("\"token\": \"••••••\""));
        std::fs::remove_dir_all(dir).ok();
    }
}
