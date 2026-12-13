use crate::model::AuthConfig;
use crate::vars::Resolver;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

pub const DEFAULT_PORT: u16 = 53127;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grant {
    AuthorizationCode,
    ClientCredentials,
    DeviceCode,
    Password,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientAuth {
    Basic,
    Post,
    None,
    /// RFC 7523 client assertion signed with the client's private key.
    PrivateKeyJwt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedirectMode {
    Loopback,
    CustomScheme,
    Manual,
}

/// An OAuth config with every variable resolved.
#[derive(Debug, Clone, Serialize)]
pub struct OauthConfig {
    pub name: String,
    pub oidc: bool,
    pub grant: Grant,
    pub issuer: String,
    pub authorize_url: String,
    pub token_url: String,
    pub userinfo_url: String,
    pub jwks_url: String,
    pub revocation_url: String,
    pub introspection_url: String,
    pub end_session_url: String,
    pub device_url: String,
    pub client_id: String,
    pub client_secret: String,
    pub client_auth: ClientAuth,
    /// private_key_jwt: inline PEM (usually a secret) or an absolute path.
    pub private_key: String,
    pub assertion_alg: String,
    pub key_id: String,
    /// Audience of the client assertion; the token endpoint when empty.
    pub assertion_audience: String,
    pub scopes: Vec<String>,
    pub audience: String,
    pub resource: String,
    pub redirect_mode: RedirectMode,
    pub redirect_host: String,
    pub redirect_port: u16,
    pub redirect_path: String,
    /// Used as-is for manual mode (a fixed HTTPS page registered at the provider).
    pub manual_redirect_uri: String,
    pub pkce: bool,
    pub username: String,
    pub password: String,
    pub authorize_params: IndexMap<String, String>,
    pub token_params: IndexMap<String, String>,
    /// Attach the id token instead of the access token.
    pub use_id_token: bool,
    pub auto_refresh: bool,
    pub verify_tls: bool,
    /// Variables that were undefined while resolving the config.
    pub missing: Vec<String>,
}

impl OauthConfig {
    pub fn from_auth(cfg: &AuthConfig, r: &Resolver) -> Self {
        let mut missing = Vec::new();
        let mut s = |k: &str| {
            let x = r.resolve(cfg.str(k).unwrap_or_default());
            missing.extend(x.missing);
            x.value.trim().to_string()
        };
        let grant = match cfg.str("grant").unwrap_or("authorization_code") {
            "client_credentials" => Grant::ClientCredentials,
            "device_code" => Grant::DeviceCode,
            "password" => Grant::Password,
            _ => Grant::AuthorizationCode,
        };
        let client_auth = match cfg.str("client_auth").unwrap_or("basic") {
            "post" | "client_secret_post" => ClientAuth::Post,
            "none" => ClientAuth::None,
            "private_key_jwt" => ClientAuth::PrivateKeyJwt,
            _ => ClientAuth::Basic,
        };
        let redirect_mode = match cfg.str("redirect_mode").unwrap_or("loopback") {
            "custom_scheme" => RedirectMode::CustomScheme,
            "manual" => RedirectMode::Manual,
            _ => RedirectMode::Loopback,
        };
        let map = |k: &str, missing: &mut Vec<String>| -> IndexMap<String, String> {
            let mut out = IndexMap::new();
            if let Some(serde_json::Value::Object(m)) = cfg.fields.get(k) {
                for (key, v) in m {
                    let x = r.resolve(&crate::model::scalar_to_string(v));
                    missing.extend(x.missing);
                    out.insert(key.clone(), x.value);
                }
            }
            out
        };
        let scopes_raw = s("scopes");
        let port = cfg
            .fields
            .get("redirect_port")
            .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
            .unwrap_or(DEFAULT_PORT as u64) as u16;
        let mut out = OauthConfig {
            name: cfg.str("name").filter(|s| !s.is_empty()).unwrap_or("default").to_string(),
            oidc: cfg.kind == "oidc",
            grant,
            issuer: s("issuer").trim_end_matches('/').to_string(),
            authorize_url: s("authorize_url"),
            token_url: s("token_url"),
            userinfo_url: s("userinfo_url"),
            jwks_url: s("jwks_url"),
            revocation_url: s("revocation_url"),
            introspection_url: s("introspection_url"),
            end_session_url: s("end_session_url"),
            device_url: s("device_url"),
            client_id: s("client_id"),
            client_secret: s("client_secret"),
            client_auth,
            private_key: s("private_key"),
            assertion_alg: s("assertion_alg"),
            key_id: s("key_id"),
            assertion_audience: s("assertion_audience"),
            scopes: scopes_raw.split([' ', ',']).filter(|x| !x.is_empty()).map(str::to_string).collect(),
            audience: s("audience"),
            resource: s("resource"),
            redirect_mode,
            redirect_host: cfg.str("redirect_host").unwrap_or("127.0.0.1").to_string(),
            redirect_port: port,
            redirect_path: cfg.str("redirect_path").unwrap_or("/callback").to_string(),
            manual_redirect_uri: s("redirect_uri"),
            pkce: cfg.bool("pkce", true),
            username: s("username"),
            password: s("password"),
            authorize_params: IndexMap::new(),
            token_params: IndexMap::new(),
            use_id_token: cfg.str("token_use") == Some("id_token"),
            auto_refresh: cfg.bool("auto_refresh", true),
            verify_tls: cfg.bool("verify_tls", true),
            missing: Vec::new(),
        };
        out.authorize_params = map("authorize_params", &mut missing);
        out.token_params = map("token_params", &mut missing);
        if out.oidc && !out.scopes.iter().any(|x| x == "openid") {
            out.scopes.insert(0, "openid".into());
        }
        missing.sort();
        missing.dedup();
        out.missing = missing;
        out
    }

    pub fn redirect_uri(&self) -> String {
        match self.redirect_mode {
            RedirectMode::Loopback => {
                let path = if self.redirect_path.starts_with('/') {
                    self.redirect_path.clone()
                } else {
                    format!("/{}", self.redirect_path)
                };
                format!("http://{}:{}{}", self.redirect_host, self.redirect_port, path)
            }
            RedirectMode::CustomScheme => "knock://callback".into(),
            RedirectMode::Manual => self.manual_redirect_uri.clone(),
        }
    }

    pub fn scope_string(&self) -> String {
        self.scopes.join(" ")
    }

    /// Tokens are stored per issuer, client, scopes and environment, so two
    /// environments can be logged in at the same time.
    pub fn store_key(&self, collection: &str, env: Option<&str>) -> String {
        use sha2::{Digest, Sha256};
        let mut scopes = self.scopes.clone();
        scopes.sort();
        let who = if self.issuer.is_empty() { &self.token_url } else { &self.issuer };
        let raw = format!("{who}|{}|{}|{}|{}", self.client_id, scopes.join(" "), collection, env.unwrap_or(""));
        let h = Sha256::digest(raw.as_bytes());
        format!("oauth:{}", h.iter().take(12).map(|b| format!("{b:02x}")).collect::<String>())
    }
}
