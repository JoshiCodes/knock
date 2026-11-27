//! Insomnia v4 exports (`_type: export`, `__export_format: 4`).

use super::{looks_like_json, parse_query, pretty_json, set_url, text, ImportReport, Writer};
use crate::model::*;
use anyhow::{anyhow, Context, Result};
use indexmap::IndexMap;
use regex::Regex;
use serde_json::Value;
use std::path::Path;
use std::sync::OnceLock;

/// `{{ _.name }}` → `{{name}}`.
pub fn convert_vars(s: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\{\{\s*_\.([^\s}]+)\s*\}\}").expect("valid regex"));
    re.replace_all(s, "{{$1}}").into_owned()
}

pub fn import_insomnia(json: &str, dest: &Path) -> Result<ImportReport> {
    let root: Value = serde_json::from_str(json).context("the file is not valid JSON")?;
    let resources = root
        .get("resources")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("not an Insomnia export: the `resources` list is missing"))?;
    let kind = |r: &Value| r.get("_type").and_then(Value::as_str).unwrap_or("").to_string();
    let workspaces: Vec<&Value> = resources.iter().filter(|r| kind(r) == "workspace").collect();
    if workspaces.is_empty() {
        return Err(anyhow!("the Insomnia export contains no workspace"));
    }
    let name = if workspaces.len() == 1 { text(workspaces[0].get("name")) } else { "Insomnia".to_string() };
    let mut w = Writer::start(dest, &name)?;
    let mut templates = 0usize;

    // Children by parent id, sorted like the Insomnia sidebar.
    let mut children: IndexMap<String, Vec<&Value>> = IndexMap::new();
    for r in resources {
        children.entry(text(r.get("parentId"))).or_default().push(r);
    }
    for list in children.values_mut() {
        list.sort_by(|a, b| {
            let k = |r: &Value| r.get("metaSortKey").and_then(Value::as_f64).unwrap_or(0.0);
            k(a).total_cmp(&k(b))
        });
    }

    // Environments: the base environment becomes collection variables,
    // sub environments become knock environments.
    let mut coll_vars = IndexMap::new();
    let mut env_count = 0;
    let mut has_local = false;
    for ws in &workspaces {
        let ws_id = text(ws.get("_id"));
        for base in children.get(&ws_id).into_iter().flatten().filter(|r| kind(r) == "environment") {
            flatten("", base.get("data").unwrap_or(&Value::Null), &mut coll_vars);
            for sub in children.get(&text(base.get("_id"))).into_iter().flatten().filter(|r| kind(r) == "environment") {
                let mut vars = IndexMap::new();
                flatten("", sub.get("data").unwrap_or(&Value::Null), &mut vars);
                let env = Environment {
                    color: sub.get("color").and_then(Value::as_str).map(str::to_string),
                    vars: vars
                        .into_iter()
                        .map(|(k, v)| (k, EnvVar { value: v, secret: false, description: None }))
                        .collect(),
                    ..Default::default()
                };
                let id = w.environment(&text(sub.get("name")), env, IndexMap::new())?;
                has_local |= id == "local";
                env_count += 1;
            }
        }
    }
    if !has_local {
        if env_count > 0 {
            w.remove_local_env()?;
        } else {
            w.reset_local_env(IndexMap::new())?;
        }
    }
    let coll_vars: IndexMap<String, String> = coll_vars.into_iter().map(|(k, v)| (k, convert_vars(&v))).collect();
    let coll_vars = w.protect_vars(coll_vars);
    w.manifest(|m| m.vars = coll_vars)?;

    let mut skipped: IndexMap<String, usize> = IndexMap::new();
    for ws in &workspaces {
        let folder = if workspaces.len() == 1 { String::new() } else { w.folder("", &text(ws.get("name")))? };
        walk(&mut w, &children, &text(ws.get("_id")), &folder, &mut skipped, &mut templates)?;
    }
    for (k, n) in skipped {
        w.warn(format!("{n} Insomnia resource(s) of type `{k}` were not imported"));
    }
    if templates > 0 {
        w.warn(format!(
            "{templates} value(s) use Insomnia template tags ({{% … %}}); they were kept as text and need to be replaced"
        ));
    }
    w.finish()
}

fn flatten(prefix: &str, v: &Value, out: &mut IndexMap<String, String>) {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                flatten(&key, v, out);
            }
        }
        Value::Null if prefix.is_empty() => {}
        other => {
            out.insert(prefix.to_string(), scalar_to_string(other));
        }
    }
}

fn walk(
    w: &mut Writer,
    children: &IndexMap<String, Vec<&Value>>,
    parent: &str,
    folder: &str,
    skipped: &mut IndexMap<String, usize>,
    templates: &mut usize,
) -> Result<()> {
    for r in children.get(parent).into_iter().flatten() {
        let ty = r.get("_type").and_then(Value::as_str).unwrap_or("");
        match ty {
            "request_group" => {
                let id = w.folder(folder, &text(r.get("name")))?;
                let mut vars = IndexMap::new();
                flatten("", r.get("environment").unwrap_or(&Value::Null), &mut vars);
                let mut warnings = Vec::new();
                let auth = map_auth(r.get("authentication"), &mut warnings);
                let headers = rows(r.get("headers"), templates);
                let docs = text(r.get("description"));
                w.folder_meta(&id, |m| {
                    m.vars = vars.into_iter().map(|(k, v)| (k, convert_vars(&v))).collect();
                    m.auth = auth;
                    m.headers = headers;
                    if !docs.trim().is_empty() {
                        m.extra.insert("docs".into(), docs.into());
                    }
                })?;
                for msg in warnings {
                    w.warn(msg);
                }
                walk(w, children, &text(r.get("_id")), &id, skipped, templates)?;
            }
            "request" => {
                let mut warnings = Vec::new();
                let req = map_request(r, &mut warnings, templates);
                for msg in warnings {
                    w.warn(format!("{}: {msg}", req.name));
                }
                w.request(folder, req)?;
            }
            "environment" | "workspace" | "cookie_jar" => {}
            other => *skipped.entry(other.to_string()).or_default() += 1,
        }
    }
    Ok(())
}

fn conv(s: String, templates: &mut usize) -> String {
    if s.contains("{%") {
        *templates += 1;
    }
    convert_vars(&s)
}

fn rows(v: Option<&Value>, templates: &mut usize) -> Vec<KeyValue> {
    v.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|p| KeyValue {
            name: conv(text(p.get("name")), templates),
            value: conv(text(p.get("value")), templates),
            enabled: p.get("disabled").and_then(Value::as_bool) != Some(true),
            description: p.get("description").and_then(Value::as_str).filter(|d| !d.is_empty()).map(str::to_string),
            ..Default::default()
        })
        .filter(|kv| !kv.name.is_empty() || !kv.value.is_empty())
        .collect()
}

fn map_request(r: &Value, warnings: &mut Vec<String>, templates: &mut usize) -> Request {
    let mut req = Request {
        name: text(r.get("name")),
        method: Some(r.get("method").and_then(Value::as_str).unwrap_or("GET").to_uppercase()),
        headers: rows(r.get("headers"), templates),
        ..Default::default()
    };
    let url = conv(text(r.get("url")), templates);
    let mut query = parse_query(&url);
    query.extend(rows(r.get("parameters"), templates));
    set_url(&mut req, &url, query);
    for p in r.get("pathParameters").and_then(Value::as_array).into_iter().flatten() {
        req.params.path.insert(text(p.get("name")), conv(text(p.get("value")), templates));
    }
    req.auth = map_auth(r.get("authentication"), warnings);
    if let Some(b) = r.get("body").filter(|b| b.as_object().is_some_and(|o| !o.is_empty())) {
        map_body(&mut req, b, templates);
    }
    match r.get("settingFollowRedirects").and_then(Value::as_str) {
        Some("off") => req.settings.follow_redirects = false,
        Some("on") => req.settings.follow_redirects = true,
        _ => {}
    }
    let docs = text(r.get("description"));
    if !docs.trim().is_empty() {
        req.docs = Some(docs);
    }
    req
}

fn map_body(req: &mut Request, b: &Value, templates: &mut usize) {
    let mime = text(b.get("mimeType")).to_ascii_lowercase();
    let content = conv(text(b.get("text")), templates);
    if mime.contains("graphql") {
        let parsed: Value = serde_json::from_str(&content).unwrap_or(Value::Null);
        let variables = match parsed.get("variables") {
            Some(Value::String(s)) => s.clone(),
            Some(v @ Value::Object(_)) => serde_json::to_string_pretty(v).unwrap_or_default(),
            _ => String::new(),
        };
        req.kind = RequestKind::Graphql;
        req.graphql = Some(GraphqlSpec {
            query: text(parsed.get("query")),
            variables,
            operation_name: parsed.get("operationName").and_then(Value::as_str).map(str::to_string),
        });
        drop_content_type(req);
        return;
    }
    if mime.starts_with("application/x-www-form-urlencoded") {
        req.body = Body { kind: BodyType::FormUrlencoded, form: rows(b.get("params"), templates), ..Default::default() };
        drop_content_type(req);
        return;
    }
    if mime.starts_with("multipart/") {
        let parts = b
            .get("params")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|p| {
                let is_file = p.get("type").and_then(Value::as_str) == Some("file");
                MultipartPart {
                    name: conv(text(p.get("name")), templates),
                    value: if is_file { String::new() } else { conv(text(p.get("value")), templates) },
                    file: is_file.then(|| text(p.get("fileName"))),
                    content_type: None,
                    enabled: p.get("disabled").and_then(Value::as_bool) != Some(true),
                }
            })
            .collect();
        req.body = Body { kind: BodyType::Multipart, multipart: parts, ..Default::default() };
        drop_content_type(req);
        return;
    }
    if let Some(file) = b.get("fileName").and_then(Value::as_str).filter(|f| !f.is_empty()) {
        req.body = Body { kind: BodyType::Binary, file: Some(file.to_string()), ..Default::default() };
        return;
    }
    if content.is_empty() {
        return;
    }
    if mime.contains("json") || (mime.is_empty() && looks_like_json(&content)) {
        req.body = Body { kind: BodyType::Json, content: pretty_json(&content), ..Default::default() };
        req.headers
            .retain(|h| !(h.name.eq_ignore_ascii_case("content-type") && h.value.eq_ignore_ascii_case("application/json")));
    } else {
        req.body = Body {
            kind: BodyType::Raw,
            content,
            content_type: (!mime.is_empty()).then_some(mime),
            ..Default::default()
        };
    }
}

fn drop_content_type(req: &mut Request) {
    req.headers.retain(|h| !h.name.eq_ignore_ascii_case("content-type"));
}

fn map_auth(v: Option<&Value>, warnings: &mut Vec<String>) -> Auth {
    let Some(a) = v.and_then(Value::as_object).filter(|o| !o.is_empty()) else { return Auth::Inherit };
    if a.get("disabled").and_then(Value::as_bool) == Some(true) {
        return Auth::None;
    }
    let g = |k: &str| convert_vars(&text(a.get(k)));
    match a.get("type").and_then(Value::as_str).unwrap_or("") {
        "none" => Auth::None,
        "basic" => super::auth("basic", [("username", g("username")), ("password", g("password"))]),
        "digest" => super::auth("digest", [("username", g("username")), ("password", g("password"))]),
        "bearer" => super::auth("bearer", [("token", g("token")), ("prefix", g("prefix"))]),
        "apikey" => {
            let place = match g("addTo").as_str() {
                "queryParams" => "query",
                "cookie" => "cookie",
                _ => "header",
            };
            super::auth("apikey", [("key", g("key")), ("value", g("value")), ("in", place.into())])
        }
        "iam" => super::auth(
            "awsv4",
            [
                ("access_key", g("accessKeyId")),
                ("secret_key", g("secretAccessKey")),
                ("session_token", g("sessionToken")),
                ("region", g("region")),
                ("service", g("service")),
            ],
        ),
        "oauth1" => super::auth(
            "oauth1",
            [
                ("consumer_key", g("consumerKey")),
                ("consumer_secret", g("consumerSecret")),
                ("token", g("tokenKey")),
                ("token_secret", g("tokenSecret")),
                ("signature_method", g("signatureMethod")),
            ],
        ),
        "oauth2" => {
            let grant = match g("grantType").as_str() {
                "client_credentials" => "client_credentials",
                "password" => "password",
                "implicit" => {
                    warnings.push("OAuth 2 implicit grant is not supported; imported as authorization code".into());
                    "authorization_code"
                }
                _ => "authorization_code",
            };
            let in_body = a.get("credentialsInBody").and_then(Value::as_bool) == Some(true);
            let mut auth = super::auth(
                "oauth2",
                [
                    ("grant", grant.to_string()),
                    ("authorize_url", g("authorizationUrl")),
                    ("token_url", g("accessTokenUrl")),
                    ("client_id", g("clientId")),
                    ("client_secret", g("clientSecret")),
                    ("client_auth", if in_body { "post" } else { "basic" }.to_string()),
                    ("scopes", g("scope")),
                    ("audience", g("audience")),
                    ("username", g("username")),
                    ("password", g("password")),
                    ("token_prefix", g("tokenPrefix")),
                ],
            );
            if let Auth::Config(c) = &mut auth {
                if a.get("usePkce").and_then(Value::as_bool) == Some(true) {
                    c.fields.insert("pkce".into(), Value::Bool(true));
                }
            }
            auth
        }
        other => {
            warnings.push(format!("auth type `{other}` is not supported and was left as inherit"));
            Auth::Inherit
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collection::Collection;

    const EXPORT: &str = r##"{
  "_type": "export",
  "__export_format": 4,
  "__export_source": "insomnia.desktop.app:v2023.5.8",
  "resources": [
    { "_id": "wrk_1", "_type": "workspace", "parentId": null, "name": "Billing" },
    { "_id": "env_base", "_type": "environment", "parentId": "wrk_1", "name": "Base Environment",
      "data": { "base_url": "https://billing.example.com", "api": { "version": "v2" } } },
    { "_id": "env_dev", "_type": "environment", "parentId": "env_base", "name": "Dev", "color": "#7d69cb",
      "data": { "base_url": "http://localhost:9000" } },
    { "_id": "fld_1", "_type": "request_group", "parentId": "wrk_1", "name": "Invoices", "metaSortKey": -10,
      "environment": { "limit": 50 },
      "authentication": { "type": "bearer", "token": "{{ _.token }}" } },
    { "_id": "req_2", "_type": "request", "parentId": "fld_1", "name": "Create invoice", "metaSortKey": 2,
      "method": "POST", "url": "{{ _.base_url }}/{{ _.api.version }}/invoices",
      "headers": [ { "name": "Content-Type", "value": "application/json" }, { "name": "X-Old", "value": "1", "disabled": true } ],
      "body": { "mimeType": "application/json", "text": "{\"amount\": {{ _.amount }}, \"currency\": \"EUR\"}" },
      "authentication": {} },
    { "_id": "req_1", "_type": "request", "parentId": "fld_1", "name": "List invoices", "metaSortKey": 1,
      "method": "GET", "url": "{{ _.base_url }}/invoices",
      "parameters": [ { "name": "limit", "value": "{{ _.limit }}" }, { "name": "status", "value": "open", "disabled": true } ],
      "authentication": {} },
    { "_id": "req_3", "_type": "request", "parentId": "wrk_1", "name": "Token", "metaSortKey": 5,
      "method": "POST", "url": "{{ _.base_url }}/oauth/token",
      "body": { "mimeType": "application/x-www-form-urlencoded", "params": [ { "name": "grant_type", "value": "client_credentials" } ] },
      "authentication": { "type": "basic", "username": "client", "password": "s3cret" } },
    { "_id": "req_4", "_type": "request", "parentId": "wrk_1", "name": "Stamp", "metaSortKey": 6,
      "method": "GET", "url": "{{ _.base_url }}/time?ts={% now 'millis', '' %}", "authentication": { "type": "none" } },
    { "_id": "ws_1", "_type": "websocket_request", "parentId": "wrk_1", "name": "Live" }
  ]
}"##;

    #[test]
    fn converts_template_vars() {
        assert_eq!(convert_vars("{{ _.base_url }}/a/{{_.x}}"), "{{base_url}}/a/{{x}}");
        assert_eq!(convert_vars("{{ plain }}"), "{{ plain }}");
    }

    #[test]
    fn imports_export() {
        let dir = super::super::tmp_dir();
        let rep = import_insomnia(EXPORT, &dir).unwrap();
        assert_eq!(rep.requests, 4);
        assert_eq!(rep.folders, 1);
        assert_eq!(rep.environments, vec!["dev".to_string()]);
        assert!(rep.warnings.iter().any(|w| w.contains("websocket_request")));
        assert!(rep.warnings.iter().any(|w| w.contains("template tags")));

        let c = Collection::open(&dir).unwrap();
        assert_eq!(c.manifest.name, "Billing");
        assert_eq!(c.manifest.vars["api.version"], "v2");
        assert_eq!(c.environment("dev").unwrap().vars["base_url"].value, "http://localhost:9000");
        assert_eq!(
            c.requests_in(""),
            vec!["invoices/list-invoices.yaml", "invoices/create-invoice.yaml", "token.yaml", "stamp.yaml"]
        );
        let meta = c.folder_meta("invoices").unwrap();
        assert_eq!(meta.vars["limit"], "50");
        let Auth::Config(a) = &meta.auth else { panic!() };
        assert_eq!(a.str("token"), Some("{{token}}"));

        let list = c.request("invoices/list-invoices.yaml").unwrap();
        assert_eq!(list.url, "{{base_url}}/invoices?limit={{limit}}");
        assert!(!list.params.query[1].enabled);
        assert_eq!(list.auth, Auth::Inherit);

        let create = c.request("invoices/create-invoice.yaml").unwrap();
        assert_eq!(create.url, "{{base_url}}/{{api.version}}/invoices");
        assert_eq!(create.body.kind, BodyType::Json);
        assert_eq!(create.body.content, "{\"amount\": {{amount}}, \"currency\": \"EUR\"}");
        assert_eq!(create.headers.len(), 1);

        let token = c.request("token.yaml").unwrap();
        assert_eq!(token.body.form[0].value, "client_credentials");
        let Auth::Config(b) = &token.auth else { panic!() };
        assert_eq!(b.str("password"), Some("{{secret.token_password}}"));
        assert_eq!(c.secrets_file("dev").unwrap().vars["token_password"], "s3cret");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
