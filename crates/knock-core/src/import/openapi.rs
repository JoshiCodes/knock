//! OpenAPI 3.x and Swagger 2.0 (JSON or YAML) to a collection.

use super::{set_url, ImportReport, Writer};
use crate::collection::slugify;
use crate::model::*;
use anyhow::{anyhow, bail, Context, Result};
use indexmap::IndexMap;
use serde_json::{json, Map, Value};
use serde_yaml_ng::Value as Yaml;
use std::path::Path;

const MAX_DEPTH: usize = 8;
/// Inlining counts every JSON nesting level, so it gets more room.
const INLINE_DEPTH: usize = 40;
const METHODS: &[&str] = &["get", "put", "post", "delete", "options", "head", "patch", "trace"];

/// Where a spec came from, remembered so the collection can be updated later.
#[derive(Debug, Clone, Default)]
pub struct Origin {
    /// File path or URL as the user gave it.
    pub source: Option<String>,
    /// For a spec fetched over HTTP: scheme and host, used when the spec has
    /// no servers or only relative ones.
    pub base: Option<String>,
    /// Chosen by the user at import: the local environment's `baseUrl`.
    pub base_url: Option<String>,
}

pub fn import_openapi(text: &str, dest: &Path) -> Result<ImportReport> {
    import_openapi_from(text, dest, &Origin::default())
}

pub fn import_openapi_from(text: &str, dest: &Path, origin: &Origin) -> Result<ImportReport> {
    let doc = parse(text)?;
    let spec = Spec::new(&doc)?;

    let title = doc.pointer("/info/title").and_then(Value::as_str).unwrap_or("Imported API");
    let mut w = Writer::start(dest, title)?;
    let mut warnings = Vec::new();

    // Collection auth and docs.
    let schemes = spec.security_schemes();
    let global_scheme = doc
        .get("security")
        .and_then(first_requirement)
        .or_else(|| schemes.keys().next().cloned());
    let coll_auth = global_scheme
        .as_deref()
        .and_then(|n| schemes.get(n).map(|s| spec.map_scheme(n, s, &mut warnings)))
        .unwrap_or(Auth::None);
    let mut placeholders: IndexMap<String, Placeholder> = IndexMap::new();
    collect_placeholders(&coll_auth, global_scheme.as_deref().unwrap_or(""), &mut placeholders);
    let docs = doc.pointer("/info/description").and_then(Value::as_str).unwrap_or("").to_string();
    let version = doc.pointer("/info/version").map(|v| super::text(Some(v))).unwrap_or_default();
    w.manifest(|m| {
        if !docs.trim().is_empty() {
            m.extra.insert("docs".into(), docs.into());
        }
        let source = origin.source.as_deref().map(|s| super::openapi_sync::stored_source(s, dest));
        m.extra.insert("openapi".into(), meta_yaml(source.as_deref(), &version));
    })?;
    w.collection_auth(coll_auth)?;

    // Operations grouped by first tag, in the order of the top-level `tags` list.
    let mut groups: IndexMap<String, Vec<Request>> = IndexMap::new();
    for t in doc.get("tags").and_then(Value::as_array).into_iter().flatten() {
        if let Some(n) = t.get("name").and_then(Value::as_str) {
            groups.insert(n.to_string(), Vec::new());
        }
    }
    let mut root_ops = Vec::new();
    let paths = doc.get("paths").and_then(Value::as_object).cloned().unwrap_or_default();
    for (path, item) in &paths {
        let item = spec.resolve(item);
        let shared = item.get("parameters").and_then(Value::as_array).cloned().unwrap_or_default();
        for method in METHODS {
            let Some(op) = item.get(*method) else { continue };
            let mut req = spec.operation(path, method, op, &shared, &mut warnings);
            req.extra.insert("openapi".into(), op_yaml(&operation_key(method, path)));
            match op.get("security").and_then(Value::as_array) {
                Some(list) if list.is_empty() => req.auth = Auth::None,
                Some(list) => {
                    let wanted = list.first().and_then(|r| r.as_object()).and_then(|o| o.keys().next().cloned());
                    if wanted.is_some() && wanted != global_scheme {
                        if let Some(s) = wanted.as_deref().and_then(|n| schemes.get(n).map(|s| (n, s))) {
                            req.auth = spec.map_scheme(s.0, s.1, &mut warnings);
                            collect_placeholders(&req.auth, s.0, &mut placeholders);
                        }
                    }
                }
                None => {}
            }
            match op.get("tags").and_then(Value::as_array).and_then(|t| t.first()).and_then(Value::as_str) {
                Some(tag) => groups.entry(tag.to_string()).or_default().push(req),
                None => root_ops.push(req),
            }
        }
    }
    for (tag, reqs) in groups {
        if reqs.is_empty() {
            continue;
        }
        let id = w.folder("", &tag)?;
        for r in reqs {
            w.request(&id, r)?;
        }
    }
    for r in root_ops {
        w.request("", r)?;
    }
    // Environments: one per server, with its variables, plus the
    // placeholders the auth settings refer to, so the environment editor
    // lists everything that still needs a value.
    let mut servers = spec.servers();
    if let Some(base) = &origin.base {
        if servers.is_empty() {
            servers.push(Server { label: String::new(), url: base.clone(), vars: IndexMap::new() });
        }
        for s in servers.iter_mut() {
            if let Some(rest) = s.url.strip_prefix("http://localhost").filter(|r| r.is_empty() || r.starts_with('/')) {
                if spec.relative_servers {
                    s.url = format!("{base}{rest}");
                }
            }
        }
    }
    let path_vars = spec.path_var_defaults();
    let mut written = Vec::new();
    for (i, server) in servers.iter().enumerate() {
        let name = if i == 0 {
            "local".to_string()
        } else if server.label.is_empty() {
            format!("server {}", i + 1)
        } else {
            server.label.clone()
        };
        if i > 0 && slugify(&name) == "local" {
            continue;
        }
        let mut vars: IndexMap<String, EnvVar> = IndexMap::new();
        let url = match (&origin.base_url, i) {
            (Some(u), 0) if !u.trim().is_empty() => u.trim().trim_end_matches('/').to_string(),
            _ => server.url.clone(),
        };
        vars.insert("baseUrl".into(), EnvVar { value: url, secret: false, description: None });
        vars.extend(server.vars.clone());
        for (k, v) in &path_vars {
            vars.entry(k.clone()).or_insert_with(|| v.clone());
        }
        add_placeholders(&mut vars, &placeholders);
        let mut env = Environment { vars, ..Default::default() };
        if i == 0 {
            if !server.label.is_empty() && slugify(&server.label) != "local" {
                env.name = Some(format!("{} (local)", server.label));
            }
            w.local_env(env)?;
        } else {
            w.environment(&name, env, IndexMap::new())?;
        }
        written.push(name);
    }
    if servers.is_empty() {
        let mut vars: IndexMap<String, EnvVar> = IndexMap::new();
        let url = origin.base_url.clone().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| "http://localhost".into());
        vars.insert("baseUrl".into(), EnvVar { value: url.trim_end_matches('/').to_string(), secret: false, description: None });
        vars.extend(path_vars.clone());
        add_placeholders(&mut vars, &placeholders);
        w.local_env(Environment { vars, ..Default::default() })?;
    }

    warnings.sort();
    warnings.dedup();
    for msg in warnings {
        w.warn(msg);
    }
    w.finish()
}

struct Server {
    label: String,
    url: String,
    vars: IndexMap<String, EnvVar>,
}

pub(crate) fn parse(text: &str) -> Result<Value> {
    let yaml: serde_yaml_ng::Value = serde_yaml_ng::from_str(text).context("the file is neither valid JSON nor YAML")?;
    Ok(yaml_to_json(yaml))
}

/// `GET /pets/{petId}`: how a request is matched to its operation on update.
pub(crate) fn operation_key(method: &str, path: &str) -> String {
    format!("{} {path}", method.to_uppercase())
}

/// Path parameters that appear in more than one operation, e.g. `{realm}`.
/// They become variables instead of a value in every request.
fn shared_path_params(doc: &Value) -> IndexMap<String, usize> {
    let mut count: IndexMap<String, usize> = IndexMap::new();
    for (path, item) in doc.get("paths").and_then(Value::as_object).into_iter().flatten() {
        let ops = METHODS.iter().filter(|m| item.get(**m).is_some()).count();
        for seg in path.split('/') {
            if let Some(name) = seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                *count.entry(name.to_string()).or_default() += ops;
            }
        }
    }
    count.retain(|_, n| *n > 1);
    count
}

/// A variable the imported auth settings use, with where it comes from.
struct Placeholder {
    secret: bool,
    description: String,
}

/// Collects `{{name}}` and `{{secret.name}}` used by an auth config.
fn collect_placeholders(auth: &Auth, scheme: &str, out: &mut IndexMap<String, Placeholder>) {
    let Auth::Config(cfg) = auth else { return };
    for v in cfg.fields.values() {
        let Some(text) = v.as_str() else { continue };
        let mut rest = text;
        while let Some(start) = rest.find("{{") {
            let Some(end) = rest[start..].find("}}") else { break };
            let inner = rest[start + 2..start + end].trim();
            rest = &rest[start + end + 2..];
            let (secret, name) = match inner.strip_prefix("secret.") {
                Some(n) => (true, n),
                None => (false, inner),
            };
            if name.is_empty() || name.starts_with('$') || name.contains('.') || name == "baseUrl" {
                continue;
            }
            out.entry(name.to_string()).or_insert_with(|| Placeholder {
                secret,
                description: format!("for the security scheme `{scheme}`"),
            });
        }
    }
}

pub(crate) fn meta_yaml(source: Option<&str>, version: &str) -> Yaml {
    let mut m = serde_yaml_ng::Mapping::new();
    if let Some(s) = source {
        m.insert("source".into(), s.into());
    }
    if !version.is_empty() {
        m.insert("version".into(), version.into());
    }
    Yaml::Mapping(m)
}

fn op_yaml(key: &str) -> Yaml {
    let mut m = serde_yaml_ng::Mapping::new();
    m.insert("operation".into(), key.into());
    Yaml::Mapping(m)
}

fn add_placeholders(vars: &mut IndexMap<String, EnvVar>, placeholders: &IndexMap<String, Placeholder>) {
    for (k, p) in placeholders {
        vars.entry(k.clone()).or_insert_with(|| EnvVar { value: String::new(), secret: p.secret, description: Some(p.description.clone()) });
    }
}

fn first_requirement(v: &Value) -> Option<String> {
    v.as_array()?.iter().find_map(|r| r.as_object()?.keys().next().cloned())
}

/// YAML allows non-string keys (`200:`); JSON does not.
fn yaml_to_json(v: serde_yaml_ng::Value) -> Value {
    use serde_yaml_ng::Value as Y;
    match v {
        Y::Null => Value::Null,
        Y::Bool(b) => Value::Bool(b),
        Y::Number(n) => {
            if let Some(i) = n.as_i64() {
                Value::from(i)
            } else if let Some(u) = n.as_u64() {
                Value::from(u)
            } else {
                n.as_f64().and_then(serde_json::Number::from_f64).map(Value::Number).unwrap_or(Value::Null)
            }
        }
        Y::String(s) => Value::String(s),
        Y::Sequence(s) => Value::Array(s.into_iter().map(yaml_to_json).collect()),
        Y::Mapping(m) => Value::Object(
            m.into_iter()
                .map(|(k, v)| {
                    let key = match k {
                        Y::String(s) => s,
                        Y::Number(n) => n.to_string(),
                        Y::Bool(b) => b.to_string(),
                        other => serde_yaml_ng::to_string(&other).unwrap_or_default().trim().to_string(),
                    };
                    (key, yaml_to_json(v))
                })
                .collect(),
        ),
        Y::Tagged(t) => yaml_to_json(t.value),
    }
}

struct Spec<'a> {
    doc: &'a Value,
    v3: bool,
    /// Path parameters used by several operations, with how often.
    shared: IndexMap<String, usize>,
    /// Example values seen for shared path parameters.
    shared_values: std::cell::RefCell<IndexMap<String, String>>,
    /// The spec lists no servers, or only relative ones.
    relative_servers: bool,
}

impl<'a> Spec<'a> {
    fn new(doc: &'a Value) -> Result<Self> {
        if let Some(v) = doc.get("openapi") {
            let v = super::text(Some(v));
            if !v.starts_with('3') {
                bail!("OpenAPI version {v} is not supported (3.x and Swagger 2.0 are)");
            }
            Ok(Self::with(doc, true))
        } else if let Some(v) = doc.get("swagger") {
            let v = super::text(Some(v));
            if !v.starts_with('2') {
                bail!("Swagger version {v} is not supported");
            }
            Ok(Self::with(doc, false))
        } else {
            Err(anyhow!("not an OpenAPI document: neither `openapi` nor `swagger` is set"))
        }
    }

    fn with(doc: &'a Value, v3: bool) -> Self {
        let relative_servers = if v3 {
            doc.get("servers").and_then(Value::as_array).is_none_or(|a| {
                a.iter().all(|s| s.get("url").and_then(Value::as_str).is_none_or(|u| u.starts_with('/') || u.is_empty()))
            })
        } else {
            doc.get("host").is_none()
        };
        Self { doc, v3, shared: shared_path_params(doc), shared_values: Default::default(), relative_servers }
    }

    /// Environment variables for shared path parameters, with the first
    /// example value seen.
    fn path_var_defaults(&self) -> IndexMap<String, EnvVar> {
        self.shared_values
            .borrow()
            .iter()
            .map(|(k, v)| (k.clone(), EnvVar { value: v.clone(), secret: false, description: Some("path parameter".into()) }))
            .collect()
    }

    /// Follows local `$ref`s. Unknown or external refs resolve to the input.
    fn resolve(&self, mut v: &'a Value) -> &'a Value {
        for _ in 0..32 {
            let Some(r) = v.get("$ref").and_then(Value::as_str) else { return v };
            match r.strip_prefix('#').and_then(|p| self.doc.pointer(p)) {
                Some(t) => v = t,
                None => return v,
            }
        }
        v
    }

    /// Servers with `{name}` variables turned into knock variables.
    fn servers(&self) -> Vec<Server> {
        if self.v3 {
            let mut out = Vec::new();
            for s in self.doc.get("servers").and_then(Value::as_array).into_iter().flatten() {
                let mut url = super::text(s.get("url"));
                let mut vars = IndexMap::new();
                if let Some(defs) = s.get("variables").and_then(Value::as_object) {
                    for (k, v) in defs {
                        url = url.replace(&format!("{{{k}}}"), &format!("{{{{{k}}}}}"));
                        let mut about = Vec::new();
                        if let Some(d) = v.get("description").and_then(Value::as_str).filter(|d| !d.trim().is_empty()) {
                            about.push(d.trim().to_string());
                        }
                        if let Some(e) = v.get("enum").and_then(Value::as_array).filter(|e| !e.is_empty()) {
                            about.push(format!("one of {}", e.iter().map(|x| super::text(Some(x))).collect::<Vec<_>>().join(", ")));
                        }
                        vars.insert(
                            k.clone(),
                            EnvVar { value: super::text(v.get("default")), secret: false, description: (!about.is_empty()).then(|| about.join("; ")) },
                        );
                    }
                }
                if url.starts_with('/') || url.is_empty() {
                    url = format!("http://localhost{url}");
                }
                out.push(Server { label: super::text(s.get("description")), url: url.trim_end_matches('/').to_string(), vars });
            }
            out
        } else {
            let host = self.doc.get("host").and_then(Value::as_str).unwrap_or("localhost");
            let base = self.doc.get("basePath").and_then(Value::as_str).unwrap_or("");
            let schemes: Vec<&str> = self
                .doc
                .get("schemes")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let scheme = if schemes.contains(&"https") { "https" } else { schemes.first().copied().unwrap_or("http") };
            vec![Server { label: String::new(), url: format!("{scheme}://{host}{base}").trim_end_matches('/').to_string(), vars: IndexMap::new() }]
        }
    }

    fn security_schemes(&self) -> Map<String, Value> {
        let p = if self.v3 { "/components/securitySchemes" } else { "/securityDefinitions" };
        self.doc
            .pointer(p)
            .and_then(Value::as_object)
            .map(|m| m.iter().map(|(k, v)| (k.clone(), self.resolve(v).clone())).collect())
            .unwrap_or_default()
    }

    fn map_scheme(&self, name: &str, s: &Value, warnings: &mut Vec<String>) -> Auth {
        let t = s.get("type").and_then(Value::as_str).unwrap_or("");
        let secret = |field: &str| format!("{{{{secret.{}}}}}", slugify(&format!("{name} {field}")).replace('-', "_"));
        match t {
            "http" => match s.get("scheme").and_then(Value::as_str).map(str::to_ascii_lowercase).as_deref() {
                Some("basic") => super::auth("basic", [("username", "{{username}}".into()), ("password", secret("password"))]),
                Some("bearer") => super::auth("bearer", [("token", secret("token"))]),
                Some("digest") => super::auth("digest", [("username", "{{username}}".into()), ("password", secret("password"))]),
                other => {
                    warnings.push(format!("security scheme `{name}` (http {}) is not supported", other.unwrap_or("?")));
                    Auth::None
                }
            },
            "basic" => super::auth("basic", [("username", "{{username}}".into()), ("password", secret("password"))]),
            "apiKey" => {
                let place = match s.get("in").and_then(Value::as_str) {
                    Some("query") => "query",
                    Some("cookie") => "cookie",
                    _ => "header",
                };
                super::auth("apikey", [("key", super::text(s.get("name"))), ("value", secret("key")), ("in", place.into())])
            }
            "oauth2" => {
                let (grant, flow) = if self.v3 {
                    let flows = s.get("flows").and_then(Value::as_object).cloned().unwrap_or_default();
                    let pick = ["authorizationCode", "clientCredentials", "password", "implicit"]
                        .into_iter()
                        .find_map(|f| flows.get(f).map(|v| (f, v.clone())));
                    match pick {
                        Some((f, v)) => (f.to_string(), v),
                        None => return Auth::None,
                    }
                } else {
                    (super::text(s.get("flow")), s.clone())
                };
                let grant = match grant.as_str() {
                    "clientCredentials" | "application" => "client_credentials",
                    "password" => "password",
                    "implicit" => {
                        warnings.push(format!("security scheme `{name}` uses the implicit flow; imported as authorization code"));
                        "authorization_code"
                    }
                    _ => "authorization_code",
                };
                let scopes = flow
                    .get("scopes")
                    .and_then(Value::as_object)
                    .map(|m| m.keys().cloned().collect::<Vec<_>>().join(" "))
                    .unwrap_or_default();
                super::auth(
                    "oauth2",
                    [
                        ("grant", grant.to_string()),
                        ("authorize_url", super::text(flow.get("authorizationUrl"))),
                        ("token_url", super::text(flow.get("tokenUrl"))),
                        ("client_id", "{{clientId}}".to_string()),
                        ("client_secret", secret("client_secret")),
                        ("client_auth", "basic".to_string()),
                        ("scopes", scopes),
                    ],
                )
            }
            "openIdConnect" => {
                let url = super::text(s.get("openIdConnectUrl"));
                let issuer = url.trim_end_matches("/.well-known/openid-configuration").to_string();
                super::auth(
                    "oauth2",
                    [
                        ("grant", "authorization_code".to_string()),
                        ("issuer", issuer),
                        ("client_id", "{{clientId}}".to_string()),
                        ("client_secret", secret("client_secret")),
                        ("client_auth", "basic".to_string()),
                        ("scopes", "openid".to_string()),
                    ],
                )
            }
            other => {
                warnings.push(format!("security scheme `{name}` of type `{other}` is not supported"));
                Auth::None
            }
        }
    }

    fn operation(&self, path: &str, method: &str, op: &Value, shared: &[Value], warnings: &mut Vec<String>) -> Request {
        let summary = op.get("summary").and_then(Value::as_str).filter(|s| !s.trim().is_empty());
        let op_id = op.get("operationId").and_then(Value::as_str).filter(|s| !s.trim().is_empty());
        let name = summary
            .or(op_id)
            .map(str::to_string)
            .unwrap_or_else(|| format!("{} {path}", method.to_uppercase()));

        let mut req = Request {
            name: name.trim().to_string(),
            method: Some(method.to_uppercase()),
            ..Default::default()
        };

        // Path-level parameters, overridden by operation ones with the same name and location.
        let mut params: Vec<Value> = Vec::new();
        for p in shared.iter().chain(op.get("parameters").and_then(Value::as_array).into_iter().flatten()) {
            let p = self.resolve(p).clone();
            let key = (super::text(p.get("name")), super::text(p.get("in")));
            params.retain(|q| (super::text(q.get("name")), super::text(q.get("in"))) != key);
            params.push(p);
        }

        let url = format!("{{{{baseUrl}}}}{}", convert_path(path));
        let mut query = Vec::new();
        let mut path_vals = IndexMap::new();
        let mut cookies = Vec::new();
        let mut form_params = Vec::new();
        let mut body_param = None;
        for p in &params {
            let pname = super::text(p.get("name"));
            let required = p.get("required").and_then(Value::as_bool).unwrap_or(false);
            let value = self.param_example(p);
            let description = p.get("description").and_then(Value::as_str).map(str::to_string);
            let row = KeyValue {
                name: pname.clone(),
                value: value.clone(),
                enabled: required,
                description,
                ..Default::default()
            };
            match p.get("in").and_then(Value::as_str).unwrap_or("") {
                "query" => query.push(row),
                "path" => {
                    if self.shared.contains_key(&pname) {
                        self.shared_values.borrow_mut().entry(pname.clone()).or_insert(value);
                        path_vals.insert(pname.clone(), format!("{{{{{pname}}}}}"));
                    } else {
                        path_vals.insert(pname, value);
                    }
                }
                "header" => {
                    if !["accept", "content-type", "authorization"].contains(&pname.to_ascii_lowercase().as_str()) {
                        req.headers.push(row);
                    }
                }
                "cookie" => cookies.push(format!("{pname}={value}")),
                "body" => body_param = Some(p.clone()),
                "formData" => form_params.push(p.clone()),
                _ => {}
            }
        }
        if !cookies.is_empty() {
            req.headers.push(KeyValue::new("Cookie", cookies.join("; ")));
        }
        set_url(&mut req, &url, query);
        for (k, v) in path_vals {
            req.params.path.insert(k, v);
        }

        if self.v3 {
            if let Some(rb) = op.get("requestBody") {
                self.request_body_v3(&mut req, self.resolve(rb), warnings);
            }
        } else {
            let consumes = op
                .get("consumes")
                .or_else(|| self.doc.get("consumes"))
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>())
                .unwrap_or_default();
            if let Some(bp) = body_param {
                if let Some(schema) = bp.get("schema") {
                    let ct = consumes.first().cloned().unwrap_or_else(|| "application/json".into());
                    self.schema_body(&mut req, &ct, schema, None);
                }
            } else if !form_params.is_empty() {
                let multipart = consumes.iter().any(|c| c.contains("multipart"))
                    || form_params.iter().any(|p| p.get("type").and_then(Value::as_str) == Some("file"));
                if multipart {
                    req.body = Body {
                        kind: BodyType::Multipart,
                        multipart: form_params
                            .iter()
                            .map(|p| {
                                let is_file = p.get("type").and_then(Value::as_str) == Some("file");
                                MultipartPart {
                                    name: super::text(p.get("name")),
                                    value: if is_file { String::new() } else { self.param_example(p) },
                                    file: is_file.then(String::new),
                                    content_type: None,
                                    enabled: true,
                                }
                            })
                            .collect(),
                        ..Default::default()
                    };
                } else {
                    req.body = Body {
                        kind: BodyType::FormUrlencoded,
                        form: form_params
                            .iter()
                            .map(|p| KeyValue {
                                name: super::text(p.get("name")),
                                value: self.param_example(p),
                                enabled: p.get("required").and_then(Value::as_bool).unwrap_or(false),
                                ..Default::default()
                            })
                            .collect(),
                        ..Default::default()
                    };
                }
            }
        }

        let mut docs = Vec::new();
        if op.get("deprecated").and_then(Value::as_bool) == Some(true) {
            docs.push("**Deprecated.**".to_string());
        }
        if let Some(d) = op.get("description").and_then(Value::as_str).filter(|d| !d.trim().is_empty()) {
            docs.push(d.trim().to_string());
        }
        if summary.is_some() {
            if let Some(id) = op_id {
                docs.push(format!("Operation id: `{id}`"));
            }
        }
        if let Some(responses) = op.get("responses").and_then(Value::as_object).filter(|r| !r.is_empty()) {
            let lines: Vec<String> = responses
                .iter()
                .map(|(code, r)| {
                    let d = super::text(self.resolve(r).get("description"));
                    if d.trim().is_empty() { format!("- `{code}`") } else { format!("- `{code}` {}", d.trim()) }
                })
                .collect();
            docs.push(format!("Responses:\n\n{}", lines.join("\n")));
            // The first documented success code becomes an assertion.
            if let Some(code) = responses.keys().filter_map(|c| c.parse::<u16>().ok()).find(|c| (200..300).contains(c)) {
                req.assert.push(AssertRule { on: AssertTarget::Status, equals: Some(code.into()), enabled: true, ..Default::default() });
            }
        }
        if !docs.is_empty() {
            req.docs = Some(docs.join("\n\n"));
        }
        req
    }

    fn request_body_v3(&self, req: &mut Request, rb: &Value, warnings: &mut Vec<String>) {
        let Some(content) = rb.get("content").and_then(Value::as_object) else { return };
        let pick = content
            .keys()
            .find(|k| is_json(k))
            .or_else(|| content.keys().find(|k| k.starts_with("application/x-www-form-urlencoded")))
            .or_else(|| content.keys().find(|k| k.starts_with("multipart/")))
            .or_else(|| content.keys().next())
            .cloned();
        let Some(ct) = pick else { return };
        let media = &content[&ct];
        let example = media
            .get("example")
            .cloned()
            .or_else(|| {
                media
                    .get("examples")
                    .and_then(Value::as_object)
                    .and_then(|m| m.values().next())
                    .map(|e| self.resolve(e))
                    .and_then(|e| e.get("value").cloned())
            });
        match media.get("schema") {
            Some(schema) => self.schema_body(req, &ct, schema, example),
            None => {
                if let Some(ex) = example {
                    self.schema_body(req, &ct, &json!({}), Some(ex));
                } else if !is_json(&ct) {
                    warnings.push(format!("{}: request body `{ct}` has no schema", req.name));
                }
            }
        }
    }

    /// Fills the body from a schema (or an explicit example) for a content type.
    fn schema_body(&self, req: &mut Request, ct: &str, schema: &Value, example: Option<Value>) {
        let ex = example.unwrap_or_else(|| self.example(schema, 0, &mut Vec::new()));
        if is_json(ct) {
            req.body = Body {
                kind: BodyType::Json,
                content: serde_json::to_string_pretty(&ex).unwrap_or_default(),
                ..Default::default()
            };
            req.schema = Some(self.inline(schema, 0, &mut Vec::new()));
            if ct != "application/json" {
                req.headers.push(KeyValue::new("Content-Type", ct));
            }
            return;
        }
        let props = self.properties(schema);
        if ct.starts_with("application/x-www-form-urlencoded") {
            req.body = Body {
                kind: BodyType::FormUrlencoded,
                form: props
                    .iter()
                    .map(|(k, s)| KeyValue::new(k, scalar(&ex.get(k).cloned().unwrap_or_else(|| self.example(s, 1, &mut Vec::new())))))
                    .collect(),
                ..Default::default()
            };
        } else if ct.starts_with("multipart/") {
            req.body = Body {
                kind: BodyType::Multipart,
                multipart: props
                    .iter()
                    .map(|(k, s)| {
                        let s = self.resolve(s);
                        let binary = matches!(s.get("format").and_then(Value::as_str), Some("binary" | "byte"))
                            || s.get("contentMediaType").is_some();
                        MultipartPart {
                            name: k.clone(),
                            value: if binary { String::new() } else { scalar(&ex.get(k).cloned().unwrap_or_else(|| self.example(s, 1, &mut Vec::new()))) },
                            file: binary.then(String::new),
                            content_type: None,
                            enabled: true,
                        }
                    })
                    .collect(),
                ..Default::default()
            };
        } else if ct == "application/octet-stream" || ct.starts_with("image/") || ct.starts_with("video/") || ct.starts_with("audio/") {
            req.body = Body {
                kind: BodyType::Binary,
                content_type: Some(ct.to_string()),
                ..Default::default()
            };
        } else {
            req.body = Body {
                kind: BodyType::Raw,
                content: match &ex {
                    Value::String(s) => s.clone(),
                    Value::Null => String::new(),
                    other => other.to_string(),
                },
                content_type: Some(ct.to_string()),
                ..Default::default()
            };
        }
    }

    /// Properties of an object schema, following `$ref` and `allOf`.
    fn properties(&self, schema: &Value) -> Vec<(String, Value)> {
        let s = self.resolve(schema);
        let mut out: Vec<(String, Value)> = Vec::new();
        if let Some(all) = s.get("allOf").and_then(Value::as_array) {
            for sub in all {
                for (k, v) in self.properties(sub) {
                    out.retain(|(n, _)| *n != k);
                    out.push((k, v));
                }
            }
        }
        if let Some(p) = s.get("properties").and_then(Value::as_object) {
            for (k, v) in p {
                out.retain(|(n, _)| n != k);
                out.push((k.clone(), v.clone()));
            }
        }
        out
    }

    fn param_example(&self, p: &Value) -> String {
        if let Some(e) = p.get("example") {
            return scalar(e);
        }
        if let Some(e) = p.get("examples").and_then(Value::as_object).and_then(|m| m.values().next()) {
            if let Some(v) = self.resolve(e).get("value") {
                return scalar(v);
            }
        }
        let schema = p.get("schema").unwrap_or(p);
        let s = self.resolve(schema);
        for key in ["example", "default"] {
            if let Some(v) = s.get(key) {
                return scalar(v);
            }
        }
        if let Some(v) = s.get("enum").and_then(Value::as_array).and_then(|a| a.first()) {
            return scalar(v);
        }
        String::new()
    }

    /// Example value for a schema: examples > example > default > enum[0] > type default.
    fn example(&self, schema: &Value, depth: usize, stack: &mut Vec<String>) -> Value {
        if depth > MAX_DEPTH {
            return Value::Null;
        }
        let ref_name = schema.get("$ref").and_then(Value::as_str).map(str::to_string);
        if let Some(r) = &ref_name {
            if stack.contains(r) {
                return Value::Null;
            }
            stack.push(r.clone());
        }
        let s = self.resolve(schema);
        let out = self.example_inner(s, depth, stack);
        if ref_name.is_some() {
            stack.pop();
        }
        out
    }

    fn example_inner(&self, s: &Value, depth: usize, stack: &mut Vec<String>) -> Value {
        if let Some(v) = s.get("examples").and_then(Value::as_array).and_then(|a| a.first()) {
            return v.clone();
        }
        for key in ["example", "default", "const"] {
            if let Some(v) = s.get(key) {
                return v.clone();
            }
        }
        if let Some(v) = s.get("enum").and_then(Value::as_array).and_then(|a| a.first()) {
            return v.clone();
        }
        if let Some(all) = s.get("allOf").and_then(Value::as_array) {
            let mut merged = Map::new();
            let mut other = None;
            for sub in all {
                match self.example(sub, depth + 1, stack) {
                    Value::Object(m) => merged.extend(m),
                    Value::Null => {}
                    v => other = Some(v),
                }
            }
            if let Some(p) = s.get("properties").and_then(Value::as_object) {
                for (k, v) in p {
                    merged.insert(k.clone(), self.example(v, depth + 1, stack));
                }
            }
            return if merged.is_empty() { other.unwrap_or(Value::Null) } else { Value::Object(merged) };
        }
        for key in ["oneOf", "anyOf"] {
            if let Some(first) = s.get(key).and_then(Value::as_array).and_then(|a| a.first()) {
                return self.example(first, depth + 1, stack);
            }
        }
        let ty = match s.get("type") {
            Some(Value::String(t)) => t.clone(),
            Some(Value::Array(ts)) => ts.iter().filter_map(Value::as_str).find(|t| *t != "null").unwrap_or("null").to_string(),
            _ if s.get("properties").is_some() => "object".into(),
            _ if s.get("items").is_some() => "array".into(),
            _ => String::new(),
        };
        match ty.as_str() {
            "object" => {
                let mut m = Map::new();
                if let Some(p) = s.get("properties").and_then(Value::as_object) {
                    for (k, v) in p {
                        let resolved = self.resolve(v);
                        if resolved.get("readOnly").and_then(Value::as_bool) == Some(true) {
                            continue;
                        }
                        m.insert(k.clone(), self.example(v, depth + 1, stack));
                    }
                }
                Value::Object(m)
            }
            "array" => match s.get("items") {
                Some(items) => match self.example(items, depth + 1, stack) {
                    Value::Null => json!([]),
                    v => json!([v]),
                },
                None => json!([]),
            },
            "string" => Value::String(
                match s.get("format").and_then(Value::as_str).unwrap_or("") {
                    "date-time" => "2024-01-01T00:00:00Z",
                    "date" => "2024-01-01",
                    "time" => "00:00:00",
                    "email" => "user@example.com",
                    "uuid" => "00000000-0000-0000-0000-000000000000",
                    "uri" | "url" => "https://example.com",
                    "hostname" => "example.com",
                    "ipv4" => "192.0.2.1",
                    "ipv6" => "2001:db8::1",
                    "binary" | "byte" | "password" => "",
                    _ => "string",
                }
                .to_string(),
            ),
            "integer" => json!(0),
            "number" => json!(0.0),
            "boolean" => json!(false),
            _ => Value::Null,
        }
    }

    /// Copy of a schema with local `$ref`s inlined, depth-limited and cycle-safe.
    fn inline(&self, schema: &Value, depth: usize, stack: &mut Vec<String>) -> Value {
        if depth > INLINE_DEPTH {
            return json!({});
        }
        match schema {
            Value::Object(m) => {
                if let Some(r) = m.get("$ref").and_then(Value::as_str) {
                    if stack.iter().any(|s| s == r) {
                        return json!({});
                    }
                    let target = self.resolve(schema);
                    if std::ptr::eq(target, schema) {
                        return schema.clone();
                    }
                    stack.push(r.to_string());
                    let out = self.inline(target, depth + 1, stack);
                    stack.pop();
                    return out;
                }
                Value::Object(m.iter().map(|(k, v)| (k.clone(), self.inline(v, depth + 1, stack))).collect())
            }
            Value::Array(a) => Value::Array(a.iter().map(|v| self.inline(v, depth, stack)).collect()),
            other => other.clone(),
        }
    }
}

fn is_json(ct: &str) -> bool {
    let ct = ct.to_ascii_lowercase();
    ct.starts_with("application/json") || ct.contains("+json")
}

fn scalar(v: &Value) -> String {
    match v {
        Value::Array(a) => a.iter().map(scalar).collect::<Vec<_>>().join(","),
        Value::Object(_) => v.to_string(),
        other => scalar_to_string(other),
    }
}

/// `/users/{id}` → `/users/:id`.
fn convert_path(path: &str) -> String {
    path.split('/')
        .map(|seg| match seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            Some(name) => format!(":{name}"),
            None => seg.to_string(),
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collection::Collection;

    const PETSTORE: &str = r##"
openapi: 3.0.3
info:
  title: Petstore
  description: Sample pet store.
  version: 1.0.0
servers:
  - url: https://{region}.petstore.example.com/v1
    description: Production
    variables:
      region: { default: eu }
  - url: http://localhost:3000/v1
    description: Dev box
tags:
  - name: pets
  - name: store
security:
  - bearerAuth: []
paths:
  /pets:
    get:
      tags: [pets]
      summary: List pets
      operationId: listPets
      parameters:
        - { name: limit, in: query, required: true, schema: { type: integer, example: 20 } }
        - { name: status, in: query, schema: { type: string, enum: [available, sold] } }
        - { name: X-Request-Id, in: header, schema: { type: string, format: uuid } }
      responses:
        200: { description: ok }
    post:
      tags: [pets]
      operationId: createPet
      requestBody:
        required: true
        content:
          application/json:
            schema: { $ref: '#/components/schemas/NewPet' }
      responses:
        201: { description: created }
  /pets/{petId}:
    parameters:
      - { name: petId, in: path, required: true, schema: { type: string }, example: "p-1" }
    get:
      tags: [pets]
      summary: Get pet
      responses:
        200: { description: ok }
    delete:
      tags: [pets]
      security: []
      responses:
        204: { description: gone }
  /store/upload:
    post:
      tags: [store]
      summary: Upload photo
      security:
        - apiKey: []
      requestBody:
        content:
          multipart/form-data:
            schema:
              type: object
              properties:
                caption: { type: string, default: hello }
                photo: { type: string, format: binary }
      responses:
        200: { description: ok }
  /health:
    get:
      responses:
        200: { description: ok }
components:
  securitySchemes:
    bearerAuth: { type: http, scheme: bearer }
    apiKey: { type: apiKey, in: header, name: X-API-Key }
  schemas:
    Pet:
      allOf:
        - $ref: '#/components/schemas/NewPet'
        - type: object
          properties:
            id: { type: integer, readOnly: true }
    NewPet:
      type: object
      required: [name]
      properties:
        name: { type: string, example: Rex }
        tag: { type: string }
        born: { type: string, format: date }
        owner: { $ref: '#/components/schemas/Owner' }
        friends:
          type: array
          items: { $ref: '#/components/schemas/Pet' }
    Owner:
      type: object
      properties:
        email: { type: string, format: email }
        pet: { $ref: '#/components/schemas/Pet' }
"##;

    #[test]
    fn imports_openapi3() {
        let dir = super::super::tmp_dir();
        let rep = import_openapi(PETSTORE, &dir).unwrap();
        assert_eq!(rep.requests, 6, "{rep:?}");
        assert_eq!(rep.folders, 2);
        let c = Collection::open(&dir).unwrap();
        assert_eq!(c.manifest.name, "Petstore");
        let local = c.environment("local").unwrap();
        assert_eq!(local.vars["baseUrl"].value, "https://{{region}}.petstore.example.com/v1");
        assert_eq!(local.vars["region"].value, "eu");
        assert!(local.vars["bearerauth_token"].secret, "secret placeholder listed");
        assert!(local.vars.contains_key("bearerauth_token"));
        assert_eq!(c.environment("dev-box").unwrap().vars["baseUrl"].value, "http://localhost:3000/v1");
        let Auth::Config(a) = &c.manifest.auth else { panic!() };
        assert_eq!((a.kind.as_str(), a.str("token")), ("bearer", Some("{{secret.bearerauth_token}}")));

        assert_eq!(
            c.requests_in(""),
            vec![
                "pets/list-pets.yaml",
                "pets/createpet.yaml",
                "pets/get-pet.yaml",
                "pets/delete-pets-petid.yaml",
                "store/upload-photo.yaml",
                "get-health.yaml"
            ]
        );
        let list = c.request("pets/list-pets.yaml").unwrap();
        assert_eq!(list.url, "{{baseUrl}}/pets?limit=20");
        assert_eq!(list.params.query[1].value, "available");
        assert!(!list.params.query[1].enabled);
        assert_eq!(list.headers[0].name, "X-Request-Id");

        let create = c.request("pets/createpet.yaml").unwrap();
        assert_eq!(create.body.kind, BodyType::Json);
        let body: Value = serde_json::from_str(&create.body.content).unwrap();
        assert_eq!(body["name"], "Rex");
        assert_eq!(body["born"], "2024-01-01");
        assert_eq!(body["owner"]["email"], "user@example.com");
        assert!(body["friends"][0].get("id").is_none(), "readOnly skipped");
        let schema = create.schema.unwrap();
        assert_eq!(schema["properties"]["owner"]["properties"]["email"]["format"], "email");
        assert!(!schema.to_string().contains("$ref"));

        assert_eq!(create.assert[0].equals, Some(json!(201)));
        assert!(create.docs.as_deref().unwrap_or("").contains("`201` created"));

        let get = c.request("pets/get-pet.yaml").unwrap();
        assert_eq!(get.url, "{{baseUrl}}/pets/:petId");
        assert_eq!(get.params.path["petId"], "{{petId}}", "shared by GET and DELETE, so a variable");
        assert_eq!(local.vars["petId"].value, "p-1");
        assert_eq!(c.manifest.extra["openapi"]["version"], Yaml::from("1.0.0"));
        assert_eq!(get.extra["openapi"]["operation"], Yaml::from("GET /pets/{petId}"));

        let del = c.request("pets/delete-pets-petid.yaml").unwrap();
        assert_eq!(del.auth, Auth::None);

        let up = c.request("store/upload-photo.yaml").unwrap();
        assert_eq!(up.body.kind, BodyType::Multipart);
        assert_eq!(up.body.multipart[0].value, "hello");
        assert_eq!(up.body.multipart[1].file.as_deref(), Some(""));
        let Auth::Config(k) = &up.auth else { panic!() };
        assert_eq!((k.kind.as_str(), k.str("key")), ("apikey", Some("X-API-Key")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn imports_swagger2_json() {
        let doc = r##"{
          "swagger": "2.0",
          "info": { "title": "Legacy", "version": "1" },
          "host": "legacy.example.com",
          "basePath": "/api",
          "schemes": ["http", "https"],
          "securityDefinitions": {
            "oauth": { "type": "oauth2", "flow": "accessCode", "authorizationUrl": "https://auth.example.com/authorize",
                       "tokenUrl": "https://auth.example.com/token", "scopes": { "read": "r", "write": "w" } }
          },
          "paths": {
            "/items/{id}": {
              "put": {
                "operationId": "updateItem",
                "parameters": [
                  { "name": "id", "in": "path", "required": true, "type": "integer" },
                  { "name": "body", "in": "body", "schema": { "$ref": "#/definitions/Item" } }
                ],
                "responses": { "200": { "description": "ok" } }
              }
            },
            "/login": {
              "post": {
                "consumes": ["application/x-www-form-urlencoded"],
                "parameters": [
                  { "name": "user", "in": "formData", "type": "string", "required": true },
                  { "name": "pass", "in": "formData", "type": "string", "required": true }
                ],
                "responses": { "200": { "description": "ok" } }
              }
            }
          },
          "definitions": {
            "Item": { "type": "object", "properties": { "title": { "type": "string" }, "qty": { "type": "integer", "default": 1 } } }
          }
        }"##;
        let dir = super::super::tmp_dir();
        let rep = import_openapi(doc, &dir).unwrap();
        assert_eq!(rep.requests, 2);
        let c = Collection::open(&dir).unwrap();
        assert_eq!(c.environment("local").unwrap().vars["baseUrl"].value, "https://legacy.example.com/api");
        let Auth::Config(a) = &c.manifest.auth else { panic!() };
        assert_eq!(a.str("grant"), Some("authorization_code"));
        assert_eq!(a.str("scopes"), Some("read write"));
        assert_eq!(a.str("token_url"), Some("https://auth.example.com/token"));
        let put = c.request("updateitem.yaml").unwrap();
        assert_eq!(put.url, "{{baseUrl}}/items/:id");
        let body: Value = serde_json::from_str(&put.body.content).unwrap();
        assert_eq!(body, json!({ "title": "string", "qty": 1 }));
        let login = c.request("post-login.yaml").unwrap();
        assert_eq!(login.body.kind, BodyType::FormUrlencoded);
        assert_eq!(login.body.form.len(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_other_documents() {
        let dir = super::super::tmp_dir();
        assert!(import_openapi("foo: bar", &dir).unwrap_err().to_string().contains("not an OpenAPI document"));
        assert!(import_openapi("{", &dir).is_err());
    }
}
