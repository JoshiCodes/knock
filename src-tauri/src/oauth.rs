//! OAuth glue between the core flow code and the app: browser, callbacks,
//! keyring token store, live progress and the flow history.

use crate::commands::{build_context, ScopeArgs};
use crate::db;
use crate::state::AppState;
use futures_util::future::BoxFuture;
use knock_core::auth::{AuthHost, OauthResult, Step, StepStatus};
use knock_core::model::AuthConfig;
use knock_core::oauth::{self, config::OauthConfig, Action, FlowHooks, TokenSet};
use knock_core::secrets;
use knock_core::vars::{OauthLookup, Resolver};
use knock_core::Collection;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};

/// Process-wide OAuth state, managed by Tauri.
#[derive(Default)]
pub struct OauthState {
    tokens: Mutex<HashMap<String, Option<TokenSet>>>,
    /// One login per config at a time; parallel sends wait for it.
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Waiting custom-scheme or manual callback.
    pending: Mutex<Option<tokio::sync::oneshot::Sender<String>>>,
    /// Running flows per config, so they can be cancelled.
    running: Mutex<HashMap<String, Vec<tokio::task::AbortHandle>>>,
}

impl OauthState {
    fn lock_for(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.locks.lock().unwrap().entry(key.to_string()).or_default().clone()
    }

    /// Cancels every running flow of a config (all configs for None). Aborting
    /// drops the loopback listener and the login lock with it.
    pub fn cancel(&self, key: Option<&str>) -> usize {
        self.pending.lock().unwrap().take();
        let mut running = self.running.lock().unwrap();
        let handles: Vec<tokio::task::AbortHandle> = match key {
            Some(k) => running.remove(k).unwrap_or_default(),
            None => running.drain().flat_map(|(_, v)| v).collect(),
        };
        for h in &handles {
            h.abort();
        }
        handles.len()
    }

    pub fn load(&self, key: &str) -> Option<TokenSet> {
        if let Some(t) = self.tokens.lock().unwrap().get(key) {
            return t.clone();
        }
        let t = secrets::slot_get(key).and_then(|s| serde_json::from_str(&s).ok());
        self.tokens.lock().unwrap().insert(key.to_string(), t.clone());
        t
    }

    fn save(&self, key: &str, t: &TokenSet) {
        self.tokens.lock().unwrap().insert(key.to_string(), Some(t.clone()));
        if let Ok(s) = serde_json::to_string(t) {
            if let Err(e) = secrets::slot_set(key, &s) {
                tracing::warn!("keyring: {e:#}");
            }
        }
    }

    fn delete(&self, key: &str) {
        self.tokens.lock().unwrap().insert(key.to_string(), None);
        let _ = secrets::slot_delete(key);
    }
}

/// Runs a flow in its own task so it can be cancelled. None when cancelled.
async fn cancellable<T: Send + 'static>(
    app: &AppHandle,
    key: &str,
    fut: impl std::future::Future<Output = T> + Send + 'static,
) -> Option<T> {
    // If the caller is dropped (the request's Cancel button aborts the send),
    // the flow stops too instead of keeping the port and the login lock.
    struct AbortOnDrop(tokio::task::AbortHandle);
    impl Drop for AbortOnDrop {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let task = tokio::spawn(fut);
    let handle = task.abort_handle();
    let _guard = AbortOnDrop(handle.clone());
    let state = app.state::<OauthState>();
    state.running.lock().unwrap().entry(key.to_string()).or_default().push(handle.clone());
    let out = task.await.ok();
    if let Some(list) = state.running.lock().unwrap().get_mut(key) {
        list.retain(|h| h.id() != handle.id());
    }
    out
}

fn cancelled_step() -> Step {
    Step::new("cancel", "Cancelled", StepStatus::Error, "the flow was cancelled").hint("Start it again when you are ready.")
}

#[derive(Clone, Serialize)]
struct Progress {
    key: String,
    step: Step,
}

#[derive(Clone, Serialize)]
struct DevicePrompt {
    key: String,
    uri: String,
    code: String,
    complete: Option<String>,
}

struct Hooks {
    app: AppHandle,
    key: String,
    interactive: bool,
}

impl FlowHooks for Hooks {
    fn interactive(&self) -> bool {
        self.interactive
    }
    fn open_browser(&self, url: &str) -> Result<(), String> {
        use tauri_plugin_opener::OpenerExt;
        self.app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
    }
    fn wait_external(&self) -> BoxFuture<'static, Option<String>> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        *self.app.state::<OauthState>().pending.lock().unwrap() = Some(tx);
        let _ = self.app.emit("oauth-awaiting", &self.key);
        Box::pin(async move { rx.await.ok() })
    }
    fn progress(&self, step: &Step) {
        let _ = self.app.emit("oauth-progress", Progress { key: self.key.clone(), step: step.clone() });
    }
    fn device_prompt(&self, uri: &str, code: &str, complete: Option<&str>) {
        let _ = self.app.emit(
            "oauth-device",
            DevicePrompt { key: self.key.clone(), uri: uri.into(), code: code.into(), complete: complete.map(str::to_string) },
        );
    }
    fn load_token(&self, key: &str) -> Option<TokenSet> {
        self.app.state::<OauthState>().load(key)
    }
    fn save_token(&self, key: &str, t: &TokenSet) {
        self.app.state::<OauthState>().save(key, t);
    }
    fn delete_token(&self, key: &str) {
        self.app.state::<OauthState>().delete(key);
    }
}

// ---------------------------------------------------------------- flow history

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowRecord {
    pub id: String,
    pub at: String,
    pub kind: String,
    pub ok: bool,
    pub steps: Vec<Step>,
    pub warnings: Vec<String>,
}

const KEEP_FLOWS: usize = 20;

/// Flows are stored masked: the debugger shows live flows in clear text, but
/// nothing that lands on disk carries a token.
fn mask_steps(steps: &[Step]) -> Vec<Step> {
    let re_jwt = regex_lite(r"eyJ[\w-]+\.[\w-]+\.[\w-]*");
    steps
        .iter()
        .map(|s| {
            let text = serde_json::to_string(s).unwrap_or_default();
            let mut masked = re_jwt.replace_all(&text, "••••••").into_owned();
            for k in ["access_token", "refresh_token", "id_token", "client_secret", "code", "code_verifier", "password", "device_code"] {
                let re = regex_lite(&format!(r#"({k}\\?"?\s*[:=]\s*\\?"?)([^"&\s,}}\\]+)"#));
                masked = re.replace_all(&masked, "$1••••••").into_owned();
            }
            serde_json::from_str(&masked).unwrap_or_else(|_| s.clone())
        })
        .collect()
}

fn regex_lite(p: &str) -> regex::Regex {
    regex::Regex::new(p).expect("static regex")
}

fn record_flow(app: &AppHandle, key: &str, kind: &str, steps: &[Step], warnings: &[String]) -> String {
    let id = uuid::Uuid::new_v4().to_string();
    let rec = FlowRecord {
        id: id.clone(),
        at: chrono::Utc::now().to_rfc3339(),
        kind: kind.into(),
        ok: !steps.iter().any(|s| s.status == StepStatus::Error),
        steps: mask_steps(steps),
        warnings: warnings.to_vec(),
    };
    let state = app.state::<AppState>();
    let db = state.db.lock().unwrap();
    let k = format!("flows:{key}");
    let mut list: Vec<FlowRecord> = db::kv_get(&db, &k).ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    list.insert(0, rec);
    list.truncate(KEEP_FLOWS);
    let _ = db::kv_set(&db, &k, &serde_json::to_string(&list).unwrap_or_default());
    id
}

fn remember_name(app: &AppHandle, col: &str, env: Option<&str>, name: &str, key: &str) {
    let state = app.state::<AppState>();
    let db = state.db.lock().unwrap();
    let _ = db::kv_set(&db, &format!("oauth-name:{col}:{}:{name}", env.unwrap_or("")), key);
}

// ---------------------------------------------------------------- AuthHost

pub struct Host {
    app: AppHandle,
    col: Option<String>,
    env: Option<String>,
    interactive: bool,
}

impl Host {
    pub fn new(app: AppHandle, col: Option<String>, env: Option<String>) -> Self {
        Self { app, col, env, interactive: true }
    }
    pub fn preview(app: AppHandle, col: Option<String>, env: Option<String>) -> Self {
        Self { app, col, env, interactive: false }
    }
}

impl AuthHost for Host {
    fn oauth2_token(&self, cfg: &AuthConfig, resolver: &Resolver, force_refresh: bool) -> BoxFuture<'_, OauthResult> {
        let oc = OauthConfig::from_auth(cfg, resolver);
        let col = self.col.clone().unwrap_or_default();
        let key = oc.store_key(&col, self.env.as_deref());
        let app = self.app.clone();
        let interactive = self.interactive;
        let env = self.env.clone();
        let (grant, name) = (oc.grant, oc.name.clone());
        Box::pin(async move {
            let flow = {
                let (app, key) = (app.clone(), key.clone());
                async move {
                    let lock = app.state::<OauthState>().lock_for(&key);
                    let _guard = lock.lock().await;
                    let hooks = Hooks { app: app.clone(), key: key.clone(), interactive };
                    oauth::obtain(&oc, &key, &hooks, force_refresh).await
                }
            };
            let Some(res) = cancellable(&app, &key, flow).await else {
                return OauthResult { steps: vec![cancelled_step()], ..Default::default() };
            };
            let ran_something = res.steps.iter().any(|s| s.exchange.is_some());
            let flow_id = (interactive && ran_something).then(|| record_flow(&app, &key, &format!("{:?}", grant), &res.steps, &res.warnings));
            if res.tokens.is_some() {
                remember_name(&app, &col, env.as_deref(), &name, &key);
            }
            OauthResult { token: res.token, steps: res.steps, flow_id, warnings: res.warnings }
        })
    }
}

/// `{{oauth.<name>.access_token}}` and friends.
pub struct TokenLookup {
    app: AppHandle,
    col: String,
    env: Option<String>,
}

impl TokenLookup {
    pub fn new(app: &AppHandle, c: &Collection, env: Option<&str>) -> Self {
        Self { app: app.clone(), col: c.manifest.id.clone(), env: env.map(str::to_string) }
    }
}

impl OauthLookup for TokenLookup {
    fn oauth_value(&self, config: &str, field: &str) -> Option<String> {
        let state = self.app.state::<AppState>();
        let key = {
            let db = state.db.lock().unwrap();
            db::kv_get(&db, &format!("oauth-name:{}:{}:{config}", self.col, self.env.as_deref().unwrap_or(""))).ok().flatten()?
        };
        let t = self.app.state::<OauthState>().load(&key)?;
        match field {
            "access_token" => Some(t.access_token),
            "id_token" => t.id_token,
            "refresh_token" => t.refresh_token,
            "token_type" => t.token_type,
            "scope" => t.scope,
            _ => None,
        }
    }
}

// ---------------------------------------------------------------- commands

#[derive(Deserialize)]
pub struct OauthArgs {
    #[serde(flatten)]
    pub scope: ScopeArgs,
    pub cfg: AuthConfig,
}

#[derive(Serialize)]
pub struct OauthStatus {
    pub key: String,
    pub redirect_uri: String,
    pub token: Option<TokenSet>,
    pub flows: Vec<FlowRecord>,
    pub logout_url: Option<String>,
}

fn resolve(app: &AppHandle, a: &OauthArgs) -> Result<(OauthConfig, String), String> {
    let state = app.state::<AppState>();
    let ctx = build_context(app, &state, &a.scope).map_err(|e| format!("{e:#}"))?;
    let oc = OauthConfig::from_auth(&a.cfg, &ctx.resolver);
    let key = oc.store_key(a.scope.col.as_deref().unwrap_or(""), a.scope.env.as_deref());
    Ok((oc, key))
}

// Async so the keyring read (which can wait for a KWallet prompt) never blocks the UI thread.
#[tauri::command]
pub async fn oauth_status(app: AppHandle, args: OauthArgs) -> Result<OauthStatus, String> {
    let (oc, key) = resolve(&app, &args)?;
    let token = app.state::<OauthState>().load(&key);
    let flows = {
        let state = app.state::<AppState>();
        let db = state.db.lock().unwrap();
        db::kv_get(&db, &format!("flows:{key}")).ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    };
    let logout_url = oauth::logout_url(&oc, token.as_ref().and_then(|t| t.id_token.as_deref()));
    Ok(OauthStatus { key, redirect_uri: oc.redirect_uri(), token, flows, logout_url })
}

#[derive(Serialize)]
pub struct FlowOutcome {
    pub steps: Vec<Step>,
    pub warnings: Vec<String>,
    pub ok: bool,
}

#[tauri::command]
pub async fn oauth_run(app: AppHandle, args: OauthArgs, what: String) -> Result<FlowOutcome, String> {
    let (oc, key) = resolve(&app, &args)?;
    let action = match what.as_str() {
        "login" | "test" | "logout" => None,
        other => Some(
            serde_json::from_value::<Action>(serde_json::Value::String(other.into())).map_err(|_| format!("unknown action {other}"))?,
        ),
    };
    let flow = {
        let (app, key, oc, what) = (app.clone(), key.clone(), oc.clone(), what.clone());
        async move {
            // Only flows that write tokens wait for each other; discovery and
            // read-only actions never queue behind a pending login.
            let writes = matches!(what.as_str(), "login" | "logout") || matches!(action, Some(Action::Refresh) | Some(Action::Revoke));
            let lock = app.state::<OauthState>().lock_for(&key);
            let _guard = if writes { Some(lock.lock().await) } else { None };
            let hooks = Hooks { app: app.clone(), key: key.clone(), interactive: true };
            match (what.as_str(), action) {
                ("login", _) => {
                    hooks.delete_token(&key);
                    oauth::obtain(&oc, &key, &hooks, true).await
                }
                ("test", _) => oauth::test_connection(&oc, &hooks).await,
                ("logout", _) => {
                    hooks.delete_token(&key);
                    oauth::FlowResult { steps: vec![Step::new("forget", "Forget token", StepStatus::Ok, "removed from the keyring")], ..Default::default() }
                }
                (_, Some(a)) => oauth::action(&oc, &key, &hooks, a).await,
                _ => oauth::FlowResult::default(),
            }
        }
    };
    let res = match cancellable(&app, &key, flow).await {
        Some(r) => r,
        None => oauth::FlowResult { steps: vec![cancelled_step()], ..Default::default() },
    };
    if res.tokens.is_some() {
        remember_name(&app, args.scope.col.as_deref().unwrap_or(""), args.scope.env.as_deref(), &oc.name, &key);
    }
    if what != "discovery" {
        record_flow(&app, &key, &what, &res.steps, &res.warnings);
    }
    let ok = !res.steps.iter().any(|s| s.status == StepStatus::Error);
    Ok(FlowOutcome { steps: res.steps, warnings: res.warnings, ok })
}

/// Custom-scheme callback (knock://callback?...) or a URL/code pasted by hand.
#[tauri::command]
pub fn oauth_callback(app: AppHandle, url: String) -> Result<bool, String> {
    let tx = app.state::<OauthState>().pending.lock().unwrap().take();
    match tx {
        Some(tx) => Ok(tx.send(url).is_ok()),
        None => Ok(false),
    }
}

#[tauri::command]
pub fn oauth_deep_link(app: AppHandle, url: String) -> Result<bool, String> {
    oauth_callback(app, url)
}

#[tauri::command]
pub fn oauth_cancel(app: AppHandle, key: Option<String>) -> usize {
    app.state::<OauthState>().cancel(key.as_deref())
}
