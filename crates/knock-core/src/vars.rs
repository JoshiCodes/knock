//! `{{name}}` resolution. Layers are searched narrowest first; the first hit
//! wins. Values may contain variables themselves; cycles are reported.

use base64::Engine;
use indexmap::IndexMap;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Runtime,
    Request,
    Folder,
    Environment,
    Collection,
    Global,
    Secret,
    Dynamic,
    Oauth,
}

#[derive(Debug, Clone, Serialize)]
pub struct Layer {
    pub scope: Scope,
    /// Where the value comes from, e.g. `users/folder.yaml` or `prod`.
    pub source: String,
    pub vars: IndexMap<String, String>,
    /// Names in this layer whose values must be masked.
    pub secret: HashSet<String>,
}

impl Layer {
    pub fn new(scope: Scope, source: impl Into<String>, vars: IndexMap<String, String>) -> Self {
        Self {
            scope,
            source: source.into(),
            vars,
            secret: HashSet::new(),
        }
    }
}

/// Looks up `{{secret.x}}` and variables flagged `secret` in an environment.
pub trait SecretLookup: Send + Sync {
    fn secret(&self, name: &str) -> Option<String>;
}

/// Answers `{{oauth.<name>.<field>}}` from the token store.
pub trait OauthLookup: Send + Sync {
    fn oauth_value(&self, config: &str, field: &str) -> Option<String>;
}

#[derive(Default)]
pub struct NoSecrets;
impl SecretLookup for NoSecrets {
    fn secret(&self, _: &str) -> Option<String> {
        None
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct VarInfo {
    pub name: String,
    pub value: Option<String>,
    pub scope: Option<Scope>,
    pub source: Option<String>,
    pub secret: bool,
    /// Set when the value could not be fully resolved (cycle or missing inner var).
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Resolution {
    pub value: String,
    pub missing: Vec<String>,
    pub cycles: Vec<String>,
}

#[derive(Clone)]
pub struct Resolver {
    pub layers: Vec<Layer>,
    secrets: Arc<dyn SecretLookup>,
    oauth: Option<Arc<dyn OauthLookup>>,
    /// Secret values seen while resolving, so output can be masked.
    seen_secrets: Arc<std::sync::Mutex<HashSet<String>>>,
    /// Dynamic values are fixed per resolver, so `{{$uuid}}` twice in one
    /// request gives the same value in URL and body.
    dynamic_cache: Arc<std::sync::Mutex<HashMap<String, String>>>,
}

impl std::fmt::Debug for Resolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resolver").field("layers", &self.layers).finish()
    }
}

impl Default for Resolver {
    fn default() -> Self {
        Self::new(Vec::new(), Arc::new(NoSecrets))
    }
}

const MAX_DEPTH: usize = 16;
pub const MASK: &str = "••••••";

impl Resolver {
    pub fn new(layers: Vec<Layer>, secrets: Arc<dyn SecretLookup>) -> Self {
        Self {
            layers,
            secrets,
            oauth: None,
            seen_secrets: Default::default(),
            dynamic_cache: Default::default(),
        }
    }

    pub fn with_oauth(mut self, o: Arc<dyn OauthLookup>) -> Self {
        self.oauth = Some(o);
        self
    }

    /// Adds a layer that wins over everything else (runtime values).
    pub fn push_front(&mut self, layer: Layer) {
        self.layers.insert(0, layer);
    }

    /// Sets a runtime value, adding the runtime layer if there is none.
    pub fn set_runtime(&mut self, name: &str, value: &str) {
        if !matches!(self.layers.first(), Some(l) if l.scope == Scope::Runtime) {
            self.push_front(Layer::new(Scope::Runtime, "runtime", IndexMap::new()));
        }
        self.layers[0].vars.insert(name.to_string(), value.to_string());
    }

    /// Resolved value for scripts. None for secrets and for anything that
    /// uses one, so scripts never see a secret in clear text.
    pub fn public_value(&self, name: &str) -> Option<String> {
        if self.uses_secret(name, 0) {
            return None;
        }
        if name.starts_with('$') {
            return Some(self.apply(&format!("{{{{{name}}}}}")));
        }
        let (v, ..) = self.lookup_raw(name)?;
        Some(self.apply(&v))
    }

    fn uses_secret(&self, name: &str, depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        if name.starts_with("secret.") || name.starts_with("oauth.") {
            return true;
        }
        if name.starts_with('$') {
            return references(name).iter().any(|r| self.uses_secret(r, depth + 1));
        }
        for l in &self.layers {
            if let Some(v) = l.vars.get(name) {
                return l.secret.contains(name) || references(v).iter().any(|r| self.uses_secret(r, depth + 1));
            }
        }
        false
    }

    pub fn resolve(&self, text: &str) -> Resolution {
        let mut res = Resolution::default();
        let mut stack = Vec::new();
        res.value = self.expand(text, &mut stack, &mut res.missing, &mut res.cycles);
        res.missing.dedup();
        res.cycles.dedup();
        res
    }

    /// Resolves and drops the diagnostics. Missing variables stay as `{{name}}`.
    pub fn apply(&self, text: &str) -> String {
        if !text.contains("{{") {
            return text.to_string();
        }
        self.resolve(text).value
    }

    pub fn info(&self, name: &str) -> VarInfo {
        let mut missing = Vec::new();
        let mut cycles = Vec::new();
        let mut stack = Vec::new();
        let found = self.lookup_raw(name);
        let (value, scope, source, secret) = match found {
            Some(l) => (Some(l.0), Some(l.1), Some(l.2), l.3),
            None => (None, None, None, false),
        };
        let value = value.map(|v| self.expand(&v, &mut stack, &mut missing, &mut cycles));
        let problem = if !cycles.is_empty() {
            Some(format!("cycle: {}", cycles.join(", ")))
        } else if !missing.is_empty() {
            Some(format!("undefined: {}", missing.join(", ")))
        } else {
            None
        };
        VarInfo {
            name: name.to_string(),
            value,
            scope,
            source,
            secret,
            problem,
        }
    }

    /// Every variable name visible to this resolver, for autocomplete.
    pub fn names(&self) -> Vec<VarInfo> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for l in &self.layers {
            for k in l.vars.keys() {
                if seen.insert(k.clone()) {
                    out.push(self.info(k));
                }
            }
        }
        out
    }

    /// Replaces every secret value seen so far with a mask.
    pub fn mask(&self, text: &str) -> String {
        let seen = self.seen_secrets.lock().unwrap();
        let mut out = text.to_string();
        let mut vals: Vec<&String> = seen.iter().filter(|s| s.len() >= 3).collect();
        vals.sort_by_key(|s| std::cmp::Reverse(s.len()));
        for v in vals {
            out = out.replace(v.as_str(), MASK);
        }
        out
    }

    pub fn secret_values(&self) -> Vec<String> {
        self.seen_secrets.lock().unwrap().iter().cloned().collect()
    }

    pub fn note_secret(&self, value: &str) {
        if !value.is_empty() {
            self.seen_secrets.lock().unwrap().insert(value.to_string());
        }
    }

    fn lookup_raw(&self, name: &str) -> Option<(String, Scope, String, bool)> {
        if let Some(rest) = name.strip_prefix("secret.") {
            return self
                .secrets
                .secret(rest)
                .map(|v| (v, Scope::Secret, "keyring".to_string(), true));
        }
        if let Some(rest) = name.strip_prefix("oauth.") {
            if let (Some(o), Some((cfg, field))) = (&self.oauth, rest.split_once('.')) {
                return o
                    .oauth_value(cfg, field)
                    .map(|v| (v, Scope::Oauth, format!("oauth {cfg}"), true));
            }
            return None;
        }
        for l in &self.layers {
            if let Some(v) = l.vars.get(name) {
                if l.secret.contains(name) {
                    let v = if v.is_empty() {
                        self.secrets.secret(name).unwrap_or_default()
                    } else {
                        v.clone()
                    };
                    return Some((v, l.scope, l.source.clone(), true));
                }
                return Some((v.clone(), l.scope, l.source.clone(), false));
            }
        }
        None
    }

    fn expand(
        &self,
        text: &str,
        stack: &mut Vec<String>,
        missing: &mut Vec<String>,
        cycles: &mut Vec<String>,
    ) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find("{{") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            let Some(end) = find_close(after) else {
                out.push_str(&rest[start..]);
                return out;
            };
            let inner = after[..end].trim();
            let raw = &rest[start..start + 2 + end + 2];
            rest = &after[end + 2..];

            if inner.is_empty() {
                out.push_str(raw);
                continue;
            }
            if let Some(v) = self.dynamic(inner, stack, missing, cycles) {
                out.push_str(&v);
                continue;
            }
            if stack.iter().any(|s| s == inner) || stack.len() >= MAX_DEPTH {
                cycles.push(inner.to_string());
                out.push_str(raw);
                continue;
            }
            match self.lookup_raw(inner) {
                Some((v, _, _, secret)) => {
                    stack.push(inner.to_string());
                    let expanded = if v.contains("{{") {
                        self.expand(&v, stack, missing, cycles)
                    } else {
                        v
                    };
                    stack.pop();
                    if secret {
                        self.note_secret(&expanded);
                    }
                    out.push_str(&expanded);
                }
                None => {
                    missing.push(inner.to_string());
                    out.push_str(raw);
                }
            }
        }
        out.push_str(rest);
        out
    }

    fn dynamic(
        &self,
        inner: &str,
        stack: &mut Vec<String>,
        missing: &mut Vec<String>,
        cycles: &mut Vec<String>,
    ) -> Option<String> {
        let name = inner.strip_prefix('$')?;
        if let Some(arg) = name.strip_prefix("base64(").and_then(|s| s.strip_suffix(')')) {
            let arg = self.expand(arg, stack, missing, cycles);
            return Some(base64::engine::general_purpose::STANDARD.encode(arg));
        }
        let mut cache = self.dynamic_cache.lock().unwrap();
        if let Some(v) = cache.get(name) {
            return Some(v.clone());
        }
        let v = dynamic_value(name)?;
        cache.insert(name.to_string(), v.clone());
        Some(v)
    }
}

pub const DYNAMIC_VARS: &[(&str, &str)] = &[
    ("$uuid", "Random UUID v4"),
    ("$timestamp", "Unix time in seconds"),
    ("$timestampMs", "Unix time in milliseconds"),
    ("$isoDate", "Current time, ISO 8601"),
    ("$randomInt", "Random integer 0..1000"),
    ("$randomEmail", "Random e-mail address"),
    ("$base64(...)", "Base64 of the argument"),
];

fn dynamic_value(name: &str) -> Option<String> {
    use rand::Rng;
    let now = chrono::Utc::now();
    Some(match name {
        "uuid" | "guid" => uuid::Uuid::new_v4().to_string(),
        "timestamp" => now.timestamp().to_string(),
        "timestampMs" => now.timestamp_millis().to_string(),
        "isoDate" | "isoTimestamp" => now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "randomInt" => rand::thread_rng().gen_range(0..1000).to_string(),
        "randomEmail" => format!("user{}@example.com", rand::thread_rng().gen_range(1000..99999)),
        _ => return None,
    })
}

/// Index of the matching `}}` for text that starts right after `{{`.
fn find_close(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0;
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'{' && b[i + 1] == b'{' {
            depth += 1;
            i += 2;
        } else if b[i] == b'}' && b[i + 1] == b'}' {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    None
}

/// Every `{{name}}` reference in a text, top level only.
pub fn references(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = find_close(after) else { break };
        out.push(after[..end].trim().to_string());
        rest = &after[end + 2..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct S;
    impl SecretLookup for S {
        fn secret(&self, name: &str) -> Option<String> {
            (name == "pw" || name == "token").then(|| format!("s3cret-{name}"))
        }
    }

    fn layer(scope: Scope, kv: &[(&str, &str)]) -> Layer {
        Layer::new(
            scope,
            format!("{scope:?}"),
            kv.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        )
    }

    #[test]
    fn narrow_scope_wins_and_nesting_works() {
        let r = Resolver::new(
            vec![
                layer(Scope::Request, &[("v", "v2")]),
                layer(Scope::Environment, &[("base", "https://api"), ("v", "v1"), ("url", "{{base}}/{{v}}")]),
            ],
            Arc::new(S),
        );
        let res = r.resolve("{{url}}/users?x={{missing}}");
        assert_eq!(res.value, "https://api/v2/users?x={{missing}}");
        assert_eq!(res.missing, vec!["missing"]);
        assert_eq!(r.info("v").scope, Some(Scope::Request));
    }

    #[test]
    fn cycles_are_reported() {
        let r = Resolver::new(vec![layer(Scope::Environment, &[("a", "{{b}}"), ("b", "{{a}}")])], Arc::new(NoSecrets));
        let res = r.resolve("{{a}}");
        assert!(!res.cycles.is_empty());
    }

    #[test]
    fn secrets_and_masking() {
        let mut env = layer(Scope::Environment, &[("token", "")]);
        env.secret.insert("token".into());
        let r = Resolver::new(vec![env], Arc::new(S));
        assert_eq!(r.apply("Bearer {{token}} {{secret.pw}}"), "Bearer s3cret-token s3cret-pw");
        assert_eq!(r.mask("x s3cret-token y s3cret-pw"), format!("x {MASK} y {MASK}"));
    }

    #[test]
    fn public_values_hide_secrets() {
        let mut env = layer(Scope::Environment, &[("token", ""), ("auth", "Bearer {{token}}"), ("pw", "{{secret.pw}}"), ("host", "api")]);
        env.secret.insert("token".into());
        let mut r = Resolver::new(vec![env], Arc::new(S));
        assert_eq!(r.public_value("host").as_deref(), Some("api"));
        assert_eq!(r.public_value("token"), None);
        assert_eq!(r.public_value("auth"), None);
        assert_eq!(r.public_value("pw"), None);
        assert_eq!(r.public_value("secret.pw"), None);
        assert_eq!(r.public_value("$base64({{pw}})"), None);
        assert_eq!(r.public_value("nope"), None);
        assert!(r.secret_values().is_empty());
        r.set_runtime("host", "other");
        assert_eq!(r.apply("{{host}}"), "other");
    }

    #[test]
    fn dynamic_and_base64() {
        let r = Resolver::new(vec![layer(Scope::Environment, &[("u", "me")])], Arc::new(S));
        let a = r.apply("{{$uuid}}");
        assert_eq!(a.len(), 36);
        assert_eq!(r.apply("{{$uuid}}"), a, "stable within one resolver");
        assert_eq!(r.apply("{{$base64({{u}}:pw)}}"), "bWU6cHc=");
        assert_eq!(references("a {{x}} b {{$base64({{y}})}}"), vec!["x", "$base64({{y}})"]);
    }
}
