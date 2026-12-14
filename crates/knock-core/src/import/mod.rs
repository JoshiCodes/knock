//! Importers that turn other tools' formats into knock collections.
//!
//! Every importer writes through [`Collection`] so files, order and the
//! `.gitignore` look exactly like a collection created in the app. Literal
//! credentials found in auth configs are moved into the secrets files of the
//! imported environments and replaced by `{{secret.name}}` references.

pub mod bruno;
pub mod curl;
pub mod insomnia;
pub mod openapi;
pub mod opencollection;
pub mod postman;

use crate::collection::{read_yaml, slugify, Collection, ENV_DIR, MANIFEST};
use crate::model::*;
use anyhow::{bail, Context, Result};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub use bruno::import_bruno;
pub use curl::parse_curl;
pub use insomnia::import_insomnia;
pub use openapi::{import_openapi, import_openapi_from, Origin};
pub mod openapi_sync;
pub use opencollection::import_opencollection;
pub use postman::{import_postman, import_postman_environment};

#[derive(Debug, Clone, Default, Serialize)]
pub struct ImportReport {
    pub collection_root: PathBuf,
    pub requests: usize,
    pub folders: usize,
    pub environments: Vec<String>,
    pub scripts_skipped: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Curl,
    PostmanCollection,
    PostmanEnvironment,
    Insomnia,
    Openapi,
}

/// Guesses the format of pasted or opened text.
pub fn detect(text: &str) -> Option<Kind> {
    let t = text.trim_start();
    let lower = t.get(..10).unwrap_or(t).to_ascii_lowercase();
    if lower.starts_with("curl ") || lower.starts_with("curl.exe ") || lower.starts_with("curl\t") {
        return Some(Kind::Curl);
    }
    let v: serde_json::Value = if t.starts_with('{') {
        serde_json::from_str(t).ok()?
    } else {
        serde_yaml_ng::from_str(t).ok()?
    };
    let o = v.as_object()?;
    if o.contains_key("openapi") || o.contains_key("swagger") {
        return Some(Kind::Openapi);
    }
    if o.get("_type").and_then(|v| v.as_str()) == Some("export")
        && o.get("resources").is_some_and(|r| r.is_array())
    {
        return Some(Kind::Insomnia);
    }
    if let Some(info) = o.get("info").and_then(|i| i.as_object()) {
        let schema = info.get("schema").and_then(|s| s.as_str()).unwrap_or("");
        if schema.contains("getpostman.com") || info.contains_key("_postman_id") || o.get("item").is_some_and(|i| i.is_array()) {
            return Some(Kind::PostmanCollection);
        }
    }
    if o.get("values").is_some_and(|v| v.is_array())
        && (o.contains_key("_postman_variable_scope") || o.contains_key("name"))
    {
        return Some(Kind::PostmanEnvironment);
    }
    None
}

// ---------------------------------------------------------------- writer

/// Accumulates an import into a fresh collection.
pub(crate) struct Writer {
    pub c: Collection,
    pub report: ImportReport,
    /// Credentials pulled out of auth configs, name -> value.
    secrets: IndexMap<String, String>,
    auth_secrets_noted: bool,
}

impl Writer {
    pub fn start(dest: &Path, name: &str) -> Result<Self> {
        if dest.exists() {
            if !dest.is_dir() {
                bail!("{} exists and is not a folder", dest.display());
            }
            let mut entries = std::fs::read_dir(dest).with_context(|| format!("reading {}", dest.display()))?;
            if entries.next().is_some() {
                bail!("{} is not empty; choose an empty folder for the imported collection", dest.display());
            }
        }
        let name = if name.trim().is_empty() { "Imported collection" } else { name.trim() };
        let c = Collection::create(dest, name)?;
        let report = ImportReport {
            collection_root: c.root.clone(),
            ..Default::default()
        };
        Ok(Self {
            c,
            report,
            secrets: IndexMap::new(),
            auth_secrets_noted: false,
        })
    }

    pub fn warn(&mut self, msg: impl Into<String>) {
        self.report.warnings.push(msg.into());
    }

    pub fn manifest(&self, f: impl FnOnce(&mut Manifest)) -> Result<()> {
        let mut m: Manifest = read_yaml(&self.c.root.join(MANIFEST))?;
        f(&mut m);
        self.c.save_manifest(&m)
    }

    pub fn collection_auth(&mut self, mut auth: Auth) -> Result<()> {
        let prefix = self.c.manifest.name.clone();
        self.secure(&mut auth, &prefix);
        self.manifest(|m| m.auth = auth)
    }

    pub fn folder(&mut self, parent: &str, name: &str) -> Result<String> {
        let id = self.c.create_folder(parent, if name.trim().is_empty() { "Folder" } else { name })?;
        self.report.folders += 1;
        Ok(id)
    }

    pub fn folder_meta(&mut self, id: &str, f: impl FnOnce(&mut FolderMeta)) -> Result<()> {
        let mut meta = self.c.folder_meta(id)?;
        f(&mut meta);
        let prefix = meta.name.clone().unwrap_or_else(|| id.to_string());
        self.secure(&mut meta.auth, &prefix);
        self.c.save_folder_meta(id, &meta)
    }

    pub fn request(&mut self, folder: &str, mut req: Request) -> Result<String> {
        if req.name.trim().is_empty() {
            req.name = "Untitled request".into();
        }
        let prefix = req.name.clone();
        self.secure(&mut req.auth, &prefix);
        let id = self.c.create_request(folder, &req)?;
        self.report.requests += 1;
        Ok(id)
    }

    /// Writes an environment; `secrets` go to its gitignored secrets file.
    pub fn environment(&mut self, name: &str, mut env: Environment, secrets: IndexMap<String, String>) -> Result<String> {
        let id = slugify(name);
        if env.name.is_none() && id != name {
            env.name = Some(name.to_string());
        }
        for k in secrets.keys() {
            env.vars.entry(k.clone()).or_insert(EnvVar {
                value: String::new(),
                secret: true,
                description: None,
            });
        }
        for (k, v) in env.vars.iter_mut() {
            if secrets.contains_key(k) {
                v.secret = true;
                v.value.clear();
            }
        }
        self.c.save_environment(&id, &env)?;
        if !secrets.is_empty() {
            self.c.save_secrets_file(&id, &SecretsFile { vars: secrets })?;
        }
        Ok(id)
    }

    /// Collection variables whose names point to credentials (cookies,
    /// sessions, tokens, keys, passwords) keep their name, but their value
    /// moves to the gitignored secrets file and the variable points there.
    pub fn protect_vars(&mut self, vars: IndexMap<String, String>) -> IndexMap<String, String> {
        let mut moved = Vec::new();
        let out = vars
            .into_iter()
            .map(|(k, v)| {
                if sensitive_name(&k) && !v.is_empty() && !v.contains("{{") {
                    self.secrets.insert(k.clone(), v);
                    moved.push(k.clone());
                    let reference = format!("{{{{secret.{k}}}}}");
                    (k, reference)
                } else {
                    (k, v)
                }
            })
            .collect();
        if !moved.is_empty() {
            self.report.warnings.push(format!(
                "variables that look like credentials ({}) were moved to the secrets file; requests use them as before",
                moved.join(", ")
            ));
        }
        out
    }

    fn secure(&mut self, auth: &mut Auth, prefix: &str) {
        let before = self.secrets.len();
        externalize_secrets(auth, prefix, &mut self.secrets);
        if self.secrets.len() > before && !self.auth_secrets_noted {
            self.auth_secrets_noted = true;
            self.report.warnings.push(
                "credentials found in auth settings were moved to the environments' secrets files (gitignored)".into(),
            );
        }
    }

    pub fn finish(mut self) -> Result<ImportReport> {
        let c = Collection::open(&self.c.root)?;
        for env in &c.environments {
            if !self.secrets.is_empty() {
                let mut file = c.secrets_file(&env.id)?;
                for (k, v) in &self.secrets {
                    file.vars.entry(k.clone()).or_insert_with(|| v.clone());
                }
                c.save_secrets_file(&env.id, &file)?;
            }
            self.report.environments.push(env.id.clone());
        }
        if self.secrets.is_empty() {
            return Ok(self.report);
        }
        if c.environments.is_empty() {
            let id = "local";
            c.save_environment(id, &Environment::default())?;
            c.save_secrets_file(id, &SecretsFile { vars: self.secrets.clone() })?;
            self.report.environments.push(id.into());
        }
        Ok(self.report)
    }

    /// Replaces the default `local` environment written by `Collection::create`.
    pub fn reset_local_env(&self, vars: IndexMap<String, String>) -> Result<()> {
        let env = Environment {
            vars: vars
                .into_iter()
                .map(|(k, v)| (k, EnvVar { value: v, secret: false, description: None }))
                .collect(),
            ..Default::default()
        };
        self.c.save_environment("local", &env)
    }

    /// Replaces the default `local` environment with `env` as it is.
    pub fn local_env(&self, env: Environment) -> Result<()> {
        self.c.save_environment("local", &env)
    }

    pub fn remove_local_env(&self) -> Result<()> {
        let p = self.c.root.join(ENV_DIR).join("local.yaml");
        if p.exists() {
            std::fs::remove_file(p)?;
        }
        Ok(())
    }
}

/// Variable names that usually hold credentials.
pub(crate) fn sensitive_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase().replace(['-', '.'], "_");
    ["secret", "password", "passwd", "token", "cookie", "session", "apikey", "api_key", "private_key", "credential"]
        .iter()
        .any(|w| n.contains(w))
}

/// Auth fields that hold credentials, per auth type.
fn secret_fields(kind: &str) -> &'static [&'static str] {
    match kind {
        "basic" | "digest" => &["password"],
        "bearer" => &["token"],
        "apikey" => &["value"],
        "oauth2" | "oidc" => &["client_secret", "password"],
        "awsv4" => &["secret_key", "session_token"],
        "oauth1" => &["consumer_secret", "token_secret"],
        "jwt" => &["secret", "private_key"],
        _ => &["password", "secret", "client_secret", "token"],
    }
}

/// Moves literal credentials of `auth` into `store` and replaces them by
/// `{{secret.name}}`. Values that already use variables are left alone.
/// Equal values share one secret name.
pub fn externalize_secrets(auth: &mut Auth, prefix: &str, store: &mut IndexMap<String, String>) {
    let Auth::Config(cfg) = auth else { return };
    let base = secret_base(prefix);
    for field in secret_fields(&cfg.kind) {
        let Some(serde_json::Value::String(v)) = cfg.fields.get(*field) else { continue };
        if v.is_empty() || v.contains("{{") {
            continue;
        }
        let v = v.clone();
        let name = match store.iter().find(|(_, val)| **val == v) {
            Some((k, _)) => k.clone(),
            None => {
                let first = format!("{base}_{field}");
                let name = if store.contains_key(&first) {
                    (2..).map(|n| format!("{first}_{n}")).find(|n| !store.contains_key(n)).unwrap_or(first)
                } else {
                    first
                };
                store.insert(name.clone(), v);
                name
            }
        };
        cfg.fields
            .insert(field.to_string(), serde_json::Value::String(format!("{{{{secret.{name}}}}}")));
    }
}

fn secret_base(prefix: &str) -> String {
    let s = slugify(prefix).replace('-', "_");
    if s == "untitled" {
        "imported".into()
    } else {
        s
    }
}

// ---------------------------------------------------------------- shared helpers

pub(crate) fn auth(kind: &str, fields: impl IntoIterator<Item = (&'static str, String)>) -> Auth {
    Auth::Config(AuthConfig {
        kind: kind.to_string(),
        fields: fields
            .into_iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| (k.to_string(), serde_json::Value::String(v)))
            .collect(),
    })
}

pub(crate) fn append_docs(req: &mut Request, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    match &mut req.docs {
        Some(d) if !d.trim().is_empty() => {
            d.push_str("\n\n");
            d.push_str(text.trim_end());
        }
        _ => req.docs = Some(text.trim_end().to_string()),
    }
}

/// Markdown block with skipped scripts. `scripts` is (label, language, source).
pub(crate) fn scripts_doc(tool: &str, scripts: &[(&str, &str, String)]) -> String {
    let mut out = format!("## Imported {tool} scripts (not run)\n");
    for (label, lang, src) in scripts {
        out.push_str(&format!("\n### {label}\n\n```{lang}\n{}\n```\n", src.trim_end()));
    }
    out
}

pub(crate) fn looks_like_json(s: &str) -> bool {
    let t = s.trim();
    (t.starts_with('{') || t.starts_with('[')) && serde_json::from_str::<serde_json::Value>(t).is_ok()
}

/// Pretty-prints JSON text; leaves it unchanged if it does not parse (e.g. because of `{{vars}}`).
pub(crate) fn pretty_json(s: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(s.trim()) {
        Ok(v) => serde_json::to_string_pretty(&v).unwrap_or_else(|_| s.to_string()),
        Err(_) => s.to_string(),
    }
}

/// Splits `?a=1&b` off a URL, decoding names and values but keeping `{{vars}}`.
pub(crate) fn parse_query(url: &str) -> Vec<KeyValue> {
    let Some(q) = url.find('?') else { return Vec::new() };
    let mut qs = &url[q + 1..];
    if let Some(h) = qs.find('#') {
        qs = &qs[..h];
    }
    if qs.is_empty() {
        return Vec::new();
    }
    qs.split('&')
        .map(|pair| {
            let (n, v) = pair.split_once('=').unwrap_or((pair, ""));
            KeyValue::new(decode(n), decode(v))
        })
        .collect()
}

fn decode(s: &str) -> String {
    let s = s.replace('+', " ");
    percent_encoding::percent_decode_str(&s)
        .decode_utf8()
        .map(|c| c.into_owned())
        .unwrap_or(s)
}

const QUERY_PART: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')')
    .remove(b'/')
    .remove(b':')
    .remove(b',');

/// Encodes a query name or value, leaving `{{vars}}` readable.
pub(crate) fn encode_part(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find("{{") {
        let Some(end) = rest[start..].find("}}") else { break };
        out.push_str(&percent_encoding::utf8_percent_encode(&rest[..start], QUERY_PART).to_string());
        out.push_str(&rest[start..start + end + 2]);
        rest = &rest[start + end + 2..];
    }
    out.push_str(&percent_encoding::utf8_percent_encode(rest, QUERY_PART).to_string());
    out
}

/// Rewrites the query of `url` from the enabled rows, like the URL bar does.
pub(crate) fn with_query(url: &str, rows: &[KeyValue]) -> String {
    let (no_hash, hash) = match url.find('#') {
        Some(i) => url.split_at(i),
        None => (url, ""),
    };
    let base = no_hash.split('?').next().unwrap_or(no_hash);
    let enabled: Vec<&KeyValue> = rows.iter().filter(|r| r.enabled && (!r.name.is_empty() || !r.value.is_empty())).collect();
    if enabled.is_empty() {
        return format!("{base}{hash}");
    }
    let qs = enabled
        .iter()
        .map(|r| {
            if r.value.is_empty() && !r.name.contains('=') {
                encode_part(&r.name)
            } else {
                format!("{}={}", encode_part(&r.name), encode_part(&r.value))
            }
        })
        .collect::<Vec<_>>()
        .join("&");
    format!("{base}?{qs}{hash}")
}

/// Sets url and params.query consistently: enabled rows end up in the URL,
/// disabled ones only in the table.
pub(crate) fn set_url(req: &mut Request, url: &str, rows: Vec<KeyValue>) {
    req.url = with_query(url, &rows);
    req.params.query = rows;
    for name in crate::prepare::path_param_names(&req.url) {
        req.params.path.entry(name).or_default();
    }
}

/// Last path segments of a URL for request names, e.g. `/users/:id`.
pub(crate) fn url_path(url: &str) -> String {
    let no_q = url.split(['?', '#']).next().unwrap_or(url);
    let after_scheme = match no_q.find("://") {
        Some(i) => &no_q[i + 3..],
        None => no_q,
    };
    let path = if let Some(rest) = after_scheme.strip_prefix("{{") {
        rest.find("}}").map(|i| &rest[i + 2..]).unwrap_or("")
    } else {
        after_scheme.find('/').map(|i| &after_scheme[i..]).unwrap_or("")
    };
    if path.is_empty() {
        "/".into()
    } else {
        path.to_string()
    }
}

/// Reads a JSON number, bool or string as text.
pub(crate) fn text(v: Option<&serde_json::Value>) -> String {
    v.map(scalar_to_string).unwrap_or_default()
}

#[cfg(test)]
pub(crate) fn tmp_dir() -> PathBuf {
    std::env::temp_dir().join(format!("knock-import-{}", uuid::Uuid::new_v4()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_formats() {
        assert_eq!(detect("curl https://x"), Some(Kind::Curl));
        assert_eq!(detect("  CURL -X POST https://x"), Some(Kind::Curl));
        assert_eq!(
            detect(r#"{"info":{"name":"a","schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},"item":[]}"#),
            Some(Kind::PostmanCollection)
        );
        assert_eq!(
            detect(r#"{"name":"dev","values":[],"_postman_variable_scope":"environment"}"#),
            Some(Kind::PostmanEnvironment)
        );
        assert_eq!(detect(r#"{"_type":"export","__export_format":4,"resources":[]}"#), Some(Kind::Insomnia));
        assert_eq!(detect("openapi: 3.0.0\ninfo: {title: x}\npaths: {}\n"), Some(Kind::Openapi));
        assert_eq!(detect(r#"{"swagger":"2.0","paths":{}}"#), Some(Kind::Openapi));
        assert_eq!(detect("hello"), None);
    }

    #[test]
    fn query_helpers() {
        let mut rows = parse_query("http://x/a?q=hello%20world&tag={{t}}&flag");
        assert_eq!(rows[0].value, "hello world");
        assert_eq!(rows[1].value, "{{t}}");
        rows.push(KeyValue { enabled: false, ..KeyValue::new("off", "1") });
        assert_eq!(with_query("http://x/a?old=1", &rows), "http://x/a?q=hello%20world&tag={{t}}&flag");
        assert_eq!(url_path("{{baseUrl}}/users/:id?x=1"), "/users/:id");
        assert_eq!(url_path("https://api.example.com"), "/");
    }

    #[test]
    fn secrets_are_externalized_and_shared() {
        let mut store = IndexMap::new();
        let mut a = auth("basic", [("username", "bob".into()), ("password", "hunter2".into())]);
        externalize_secrets(&mut a, "My API", &mut store);
        let mut b = auth("bearer", [("token", "{{token}}".into())]);
        externalize_secrets(&mut b, "x", &mut store);
        let mut c = auth("digest", [("username", "bob".into()), ("password", "hunter2".into())]);
        externalize_secrets(&mut c, "other", &mut store);
        assert_eq!(store.len(), 1);
        assert_eq!(store["my_api_password"], "hunter2");
        let Auth::Config(cfg) = c else { panic!() };
        assert_eq!(cfg.str("password"), Some("{{secret.my_api_password}}"));
        let Auth::Config(cfg) = b else { panic!() };
        assert_eq!(cfg.str("token"), Some("{{token}}"));
    }
}

fn has_bru_files(dir: &Path, depth: u32) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else { return false };
    rd.filter_map(|e| e.ok()).any(|e| {
        let p = e.path();
        if p.is_dir() {
            depth > 0 && !e.file_name().to_string_lossy().starts_with('.') && has_bru_files(&p, depth - 1)
        } else {
            p.extension().is_some_and(|x| x == "bru")
        }
    })
}

fn is_bruno_dir(dir: &Path) -> bool {
    opencollection::is_opencollection(dir) || dir.join("bruno.json").is_file() || has_bru_files(dir, 3)
}

/// Imports a collection folder: Bruno's YAML format (opencollection.yml) or
/// the classic `.bru` format, with or without bruno.json.
pub fn import_folder(src: &Path, dest: &Path) -> Result<ImportReport> {
    if opencollection::is_opencollection(src) {
        return import_opencollection(src, dest);
    }
    if src.join("bruno.json").is_file() || has_bru_files(src, 3) {
        return import_bruno(src, dest);
    }
    // A folder that holds several collections (Bruno's workspace folder).
    let inner: Vec<String> = std::fs::read_dir(src)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().is_dir() && is_bruno_dir(&e.path()))
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    if !inner.is_empty() {
        bail!(
            "{} holds several collections ({}). Choose one of those folders",
            src.display(),
            inner.join(", ")
        );
    }
    bail!(
        "{} is not a Bruno collection: no opencollection.yml, bruno.json or .bru files found",
        src.display()
    )
}
