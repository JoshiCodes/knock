//! Scripts end to end: pre-request edits reach the server, variables set by
//! scripts chain like extract rules, post-response tests land in the results.

use knock_core::collection::Collection;
use knock_core::http::Engine;
use knock_core::model::*;
use knock_core::prepare::{ContextInput, RequestContext};
use knock_core::run::execute;
use knock_core::runner::{run, to_junit, RunDeps, RunOptions};
use knock_core::vars::NoSecrets;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Answers every request with its own head as a JSON string.
async fn echo() -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = l.accept().await.unwrap();
            tokio::spawn(async move {
                let mut b = vec![0; 8192];
                let n = s.read(&mut b).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&b[..n]).split("\r\n\r\n").next().unwrap_or_default().to_string();
                let body = serde_json::json!({ "head": head }).to_string();
                let _ = s
                    .write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes())
                    .await;
            });
        }
    });
    format!("http://{addr}")
}

fn collection(base: &str) -> (Collection, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("knock-scripts-{}", uuid::Uuid::new_v4()));
    let c = Collection::create(&dir, "Scripts").unwrap();
    let mut env = c.environment("local").unwrap();
    env.vars.insert("baseUrl".into(), EnvVar { value: base.into(), secret: false, description: None });
    env.vars.insert("apiKey".into(), EnvVar { value: "k3y-value".into(), secret: true, description: None });
    c.save_environment("local", &env).unwrap();
    (c, dir)
}

fn scripts(pre: &str, post: &str) -> Scripts {
    Scripts { pre: pre.into(), post: post.into(), ..Default::default() }
}

#[tokio::test]
async fn pre_script_edits_reach_the_server_and_vars_chain() {
    let base = echo().await;
    let (c, dir) = collection(&base);
    let first = Request {
        name: "First".into(),
        url: "{{baseUrl}}/a".into(),
        headers: vec![KeyValue::new("X-Old", "1")],
        scripts: scripts(
            r#"
            knock.vars.set("tenant", "acme");
            knock.request.url = knock.request.url.replace("/a", "/{{tenant}}/b");
            knock.request.headers.set("X-Trace", "t-1");
            knock.request.headers.remove("x-old");
            console.log("key", knock.env.get("apiKey"), "base", knock.env.get("baseUrl"));
            "#,
            r#"
            const head = knock.response.json().head;
            knock.test("path rewritten", () => knock.assert(head.startsWith("GET /acme/b"), head));
            knock.test("trace sent", () => knock.assert(/x-trace: t-1/i.test(head)));
            knock.test("old header gone", () => knock.assert(!/x-old/i.test(head)));
            knock.vars.set("seen", knock.response.status);
            "#,
        ),
        ..Default::default()
    };
    let second = Request {
        name: "Second".into(),
        url: "{{baseUrl}}/{{tenant}}/{{seen}}".into(),
        scripts: scripts("", "knock.test('chained', () => knock.assert(knock.response.json().head.startsWith('GET /acme/200 ')));"),
        ..Default::default()
    };
    c.create_request("", &first).unwrap();
    c.create_request("", &second).unwrap();
    let c = Collection::open(&dir).unwrap();
    let engine = Engine::new(dir.join(".spill"));
    let deps = RunDeps { engine: &engine, secrets: Arc::new(NoSecrets), oauth: None, host: None };
    let opts = RunOptions { env: Some("local".into()), ..Default::default() };
    let report = run(&c, "", &opts, &deps, |_, _, _| {}).await;
    assert_eq!(report.failed, 0, "{report:#?}");
    assert_eq!(report.items[0].asserts.len(), 3);
    assert!(report.items.iter().flat_map(|i| &i.asserts).all(|a| a.script));
    assert_eq!(report.runtime.get("seen").map(String::as_str), Some("200"));

    // Direct execute for the console output.
    let req = c.request(&c.requests_in("")[0]).unwrap();
    let ctx = ctx(&c, &req, &c.requests_in("")[0]);
    let out = execute(&engine, &req, &ctx, None).await;
    assert_eq!(out.logs[0].message, format!("key undefined base {base}"));
    std::fs::remove_dir_all(dir).ok();
}

fn ctx(c: &Collection, req: &Request, id: &str) -> RequestContext {
    RequestContext::build(ContextInput {
        collection: c,
        request_id: id,
        request: req,
        env: Some("local"),
        runtime: Default::default(),
        globals: Default::default(),
        secrets: Arc::new(NoSecrets),
        oauth: None,
    })
    .unwrap()
}

#[tokio::test]
async fn script_failures() {
    let base = echo().await;
    let (c, dir) = collection(&base);
    let engine = Engine::new(dir.join(".spill"));

    // A broken pre-request script cancels the send.
    let req = Request { url: "{{baseUrl}}/x".into(), scripts: scripts("knock.request.url = ;", ""), ..Default::default() };
    let id = c.create_request("", &req).unwrap();
    let out = execute(&engine, &req, &ctx(&c, &req, &id), None).await;
    assert!(out.response.is_none());
    assert!(out.error.as_deref().unwrap().starts_with("pre-request script failed: SyntaxError"), "{:?}", out.error);
    assert!(!out.passed());

    // A broken post-response script is a failed test next to the others.
    let req = Request {
        url: "{{baseUrl}}/y".into(),
        assert: vec![AssertRule { on: AssertTarget::Status, equals: Some(serde_json::json!(200)), enabled: true, ..Default::default() }],
        scripts: scripts("", "knock.test('ok', () => {});\nknock.test('bad', () => knock.assert(false, 'nope'));\nwhile (true) {}"),
        ..Default::default()
    };
    let id = c.create_request("", &req).unwrap();
    let out = execute(&engine, &req, &ctx(&c, &req, &id), None).await;
    assert!(out.response.is_some());
    assert!(out.error.is_none());
    let labels: Vec<_> = out.asserts.iter().map(|a| (a.label.as_str(), a.passed, a.script)).collect();
    assert_eq!(
        labels,
        vec![("status equals", true, false), ("ok", true, true), ("bad", false, true), ("post-response script", false, true)]
    );
    assert_eq!(out.asserts[2].detail(), "nope");
    assert_eq!(out.asserts[3].detail(), "timed out after 1 s");
    assert!(!out.passed());

    let c = Collection::open(&dir).unwrap();
    let deps = RunDeps { engine: &engine, secrets: Arc::new(NoSecrets), oauth: None, host: None };
    let opts = RunOptions { env: Some("local".into()), ..Default::default() };
    let report = run(&c, "", &opts, &deps, |_, _, _| {}).await;
    assert_eq!(report.failed, 2);
    let junit = to_junit(&report);
    assert!(junit.contains("<failure message=\"bad\">nope</failure>"), "{junit}");
    std::fs::remove_dir_all(dir).ok();
}
