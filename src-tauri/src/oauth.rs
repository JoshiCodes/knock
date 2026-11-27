//! OAuth glue between the core flow code and the app (browser, keyring,
//! flow log). Filled in with the OAuth milestone.

use crate::state::AppState;
use knock_core::auth::{AuthHost, OauthResult, Step, StepStatus};
use knock_core::model::AuthConfig;
use knock_core::vars::{OauthLookup, Resolver};
use knock_core::Collection;
use tauri::AppHandle;

pub struct Host {
    #[allow(dead_code)]
    app: AppHandle,
    #[allow(dead_code)]
    col: Option<String>,
    #[allow(dead_code)]
    env: Option<String>,
    #[allow(dead_code)]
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
    fn oauth2_token(
        &self,
        _cfg: &AuthConfig,
        _resolver: &Resolver,
        _force_refresh: bool,
    ) -> futures_util::future::BoxFuture<'_, OauthResult> {
        Box::pin(async move {
            OauthResult {
                steps: vec![Step::new("token", "Get token", StepStatus::Error, "OAuth 2.0 is not wired up yet")],
                ..Default::default()
            }
        })
    }
}

pub struct TokenLookup;

impl TokenLookup {
    pub fn new(_state: &AppState, _c: &Collection, _env: Option<&str>) -> Self {
        Self
    }
}

impl OauthLookup for TokenLookup {
    fn oauth_value(&self, _config: &str, _field: &str) -> Option<String> {
        None
    }
}
