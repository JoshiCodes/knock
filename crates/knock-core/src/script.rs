//! Pre-request and post-response scripts in a QuickJS sandbox. Scripts see one
//! global `knock` object and `console`, nothing else: no modules, no files, no
//! network. Each run gets a fresh runtime with a memory and a time limit.
//!
//! ```js
//! knock.request            // pre: method, url, headers, body (writable); post: read-only
//! knock.request.headers.get(name) / .set(name, value) / .remove(name)
//! knock.response           // post: status, statusText, headers, body, time, json()
//! knock.vars.get(name)     // runtime value set here, else the resolved variable
//! knock.vars.set(name, value, { persist })  // like an extract rule
//! knock.env.get(name)      // resolved variable; undefined for secrets
//! knock.test(name, fn)     // a named test, fails if fn throws
//! knock.assert(cond, message)
//! console.log / info / warn / error
//! ```

use crate::vars::Resolver;
use rquickjs::{CaughtError, Context, Ctx, Function, Runtime};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const MEMORY_LIMIT: usize = 64 << 20;
pub const TIME_LIMIT: Duration = Duration::from_secs(1);
/// Larger response bodies are cut before they reach a script.
pub const BODY_LIMIT: usize = 8 << 20;
const STACK_LIMIT: usize = 512 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Pre,
    Post,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Phase::Pre => "pre-request script",
            Phase::Post => "post-response script",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ScriptLog {
    pub phase: Phase,
    pub level: String,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScriptTest {
    pub name: String,
    pub passed: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScriptVar {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub persist: bool,
}

/// The request as a script sees it. Headers are a plain object in JS, so a
/// name given twice keeps its last value.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScriptRequest {
    pub method: String,
    pub url: String,
    pub headers: indexmap::IndexMap<String, String>,
    pub body: String,
}

#[derive(Debug, Clone, Default)]
pub struct ScriptResponse {
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub time: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Outcome {
    /// The request after the script ran (pre only).
    pub request: Option<ScriptRequest>,
    pub vars: Vec<ScriptVar>,
    pub tests: Vec<ScriptTest>,
    pub logs: Vec<ScriptLog>,
    /// Syntax error, uncaught exception or timeout.
    pub error: Option<String>,
}

#[derive(Deserialize)]
struct Collected {
    tests: Vec<ScriptTest>,
    logs: Vec<RawLog>,
    vars: Vec<ScriptVar>,
    request: Option<ScriptRequest>,
}

#[derive(Deserialize)]
struct RawLog {
    level: String,
    message: String,
}

const PRELUDE: &str = include_str!("script_prelude.js");

/// Runs one script. `env` answers `knock.env.get`; secrets stay hidden.
pub fn run(phase: Phase, source: &str, request: &ScriptRequest, response: Option<&ScriptResponse>, env: Resolver) -> Outcome {
    match run_inner(phase, source, request, response, env) {
        Ok(o) => o,
        Err(e) => Outcome { error: Some(e), ..Default::default() },
    }
}

fn run_inner(phase: Phase, source: &str, request: &ScriptRequest, response: Option<&ScriptResponse>, env: Resolver) -> Result<Outcome, String> {
    let rt = Runtime::new().map_err(|e| e.to_string())?;
    rt.set_memory_limit(MEMORY_LIMIT);
    rt.set_max_stack_size(STACK_LIMIT);
    let armed = Arc::new(AtomicBool::new(false));
    let fired = Arc::new(AtomicBool::new(false));
    let started = Instant::now();
    {
        let (armed, fired) = (armed.clone(), fired.clone());
        rt.set_interrupt_handler(Some(Box::new(move || {
            let stop = armed.load(Ordering::Relaxed) && started.elapsed() > TIME_LIMIT;
            if stop {
                fired.store(true, Ordering::Relaxed);
            }
            stop
        })));
    }
    let ctx = Context::full(&rt).map_err(|e| e.to_string())?;

    let input = serde_json::json!({
        "phase": phase,
        "request": request,
        "response": response.map(|r| serde_json::json!({
            "status": r.status,
            "statusText": r.status_text,
            "headers": r.headers,
            "time": r.time,
        })),
    })
    .to_string();
    let body = response.map(|r| cut(&r.body, BODY_LIMIT).to_string());

    ctx.with(|ctx| -> Result<Outcome, String> {
        let setup: Function = ctx.eval(PRELUDE).map_err(|e| describe(&ctx, e, phase))?;
        let env_get = Function::new(ctx.clone(), move |name: String| env.public_value(&name)).map_err(|e| e.to_string())?;
        let finish: Function = setup.call((input, body, env_get)).map_err(|e| describe(&ctx, e, phase))?;

        let mut opts = rquickjs::context::EvalOptions::default();
        opts.strict = false;
        opts.filename = Some(phase.label().replace(' ', "-"));
        armed.store(true, Ordering::Relaxed);
        let result = ctx.eval_with_options::<(), _>(source, opts);
        armed.store(false, Ordering::Relaxed);
        let error = result.err().map(|e| {
            if fired.load(Ordering::Relaxed) {
                // Clear the pending exception before going on.
                let _ = ctx.catch();
                format!("timed out after {} s", TIME_LIMIT.as_secs())
            } else {
                describe(&ctx, e, phase)
            }
        });

        let json: String = finish.call(()).map_err(|e| match &error {
            Some(err) => err.clone(),
            None => describe(&ctx, e, phase),
        })?;
        let c: Collected = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        Ok(Outcome {
            request: if phase == Phase::Pre { c.request } else { None },
            vars: c.vars,
            tests: c.tests,
            logs: c.logs.into_iter().map(|l| ScriptLog { phase, level: l.level, message: l.message }).collect(),
            error,
        })
    })
}

fn cut(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// `TypeError: x is undefined (line 3)` from whatever QuickJS threw.
fn describe(ctx: &Ctx<'_>, e: rquickjs::Error, phase: Phase) -> String {
    match CaughtError::from_error(ctx, e) {
        CaughtError::Exception(ex) => {
            let name: String = ex.get("name").unwrap_or_else(|_| "Error".into());
            let msg = ex.message().unwrap_or_default();
            let mut out = if name == "Error" || msg.is_empty() { msg } else { format!("{name}: {msg}") };
            let file = format!("{}:", phase.label().replace(' ', "-"));
            if let Some(line) = ex
                .stack()
                .unwrap_or_default()
                .lines()
                .find_map(|l| l.split(&file).nth(1).and_then(|r| r.split(':').next()).map(str::to_string))
            {
                out.push_str(&format!(" (line {line})"));
            }
            out
        }
        CaughtError::Value(v) => match v.as_string().and_then(|s| s.to_string().ok()) {
            Some(s) => s,
            None => format!("{v:?}"),
        },
        CaughtError::Error(e) => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vars::{Layer, NoSecrets, Scope};

    fn env() -> Resolver {
        let mut l = Layer::new(Scope::Environment, "dev", [("host".to_string(), "api.test".to_string()), ("token".to_string(), "t0ps3cret".to_string())].into_iter().collect());
        l.secret.insert("token".into());
        Resolver::new(vec![l], Arc::new(NoSecrets))
    }

    fn req() -> ScriptRequest {
        ScriptRequest {
            method: "GET".into(),
            url: "https://{{host}}/users".into(),
            headers: [("Accept".to_string(), "application/json".to_string())].into_iter().collect(),
            body: String::new(),
        }
    }

    #[test]
    fn pre_edits_request() {
        let o = run(
            Phase::Pre,
            r#"
            knock.request.method = "post";
            knock.request.url += "?page=2";
            knock.request.headers.set("x-trace", 42);
            knock.request.headers.remove("ACCEPT");
            knock.request.body = JSON.stringify({ a: 1 });
            "#,
            &req(),
            None,
            env(),
        );
        assert_eq!(o.error, None);
        let r = o.request.unwrap();
        assert_eq!(r.method, "post");
        assert_eq!(r.url, "https://{{host}}/users?page=2");
        assert_eq!(r.headers.get("x-trace").map(String::as_str), Some("42"));
        assert!(!r.headers.contains_key("Accept"));
        assert_eq!(r.body, r#"{"a":1}"#);
    }

    #[test]
    fn vars_and_env() {
        let o = run(
            Phase::Pre,
            r#"
            knock.vars.set("id", 7);
            knock.vars.set("obj", { a: 1 }, { persist: true });
            console.log(knock.vars.get("id"), knock.env.get("host"), typeof knock.env.get("token"), typeof knock.env.get("secret.x"));
            "#,
            &req(),
            None,
            env(),
        );
        assert_eq!(o.error, None);
        assert_eq!(o.vars[0].name, "id");
        assert_eq!(o.vars[0].value, "7");
        assert!(!o.vars[0].persist);
        assert_eq!(o.vars[1].value, r#"{"a":1}"#);
        assert!(o.vars[1].persist);
        assert_eq!(o.logs[0].message, "7 api.test undefined undefined");
    }

    #[test]
    fn post_tests_and_console() {
        let resp = ScriptResponse {
            status: 201,
            status_text: "Created".into(),
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: r#"{"id": 5}"#.into(),
            time: 12.0,
        };
        let o = run(
            Phase::Post,
            r#"
            knock.test("created", () => knock.assert(knock.response.status === 201));
            knock.test("id is 6", () => knock.assert(knock.response.json().id === 6, "id should be 6"));
            knock.test("header", () => knock.assert(knock.response.headers.get("content-type").includes("json")));
            knock.request.url = "changed";
            console.warn("done", { n: 1 });
            "#,
            &req(),
            Some(&resp),
            env(),
        );
        assert_eq!(o.error, None);
        assert_eq!(o.tests.len(), 3);
        assert!(o.tests[0].passed);
        assert!(!o.tests[1].passed);
        assert_eq!(o.tests[1].error.as_deref(), Some("id should be 6"));
        assert!(o.tests[2].passed);
        assert_eq!(o.logs[0].level, "warn");
        assert_eq!(o.logs[0].message, r#"done {"n":1}"#);
        assert!(o.request.is_none());
    }

    #[test]
    fn errors() {
        let o = run(Phase::Pre, "let x = ;", &req(), None, env());
        assert!(o.error.as_deref().unwrap().starts_with("SyntaxError"), "{:?}", o.error);

        let o = run(Phase::Post, "console.log('a');\nnull.x", &req(), Some(&ScriptResponse::default()), env());
        let e = o.error.unwrap();
        assert!(e.starts_with("TypeError") && e.contains("line 2"), "{e}");
        assert_eq!(o.logs.len(), 1, "logs before the error are kept");

        let t = Instant::now();
        let o = run(Phase::Pre, "knock.test('loop', () => { while (true) {} })", &req(), None, env());
        assert_eq!(o.error.as_deref(), Some("timed out after 1 s"));
        assert!(t.elapsed() < Duration::from_secs(3));

        let o = run(Phase::Pre, "const a = []; while (true) a.push('x'.repeat(1 << 20));", &req(), None, env());
        assert!(o.error.is_some());
    }
}
