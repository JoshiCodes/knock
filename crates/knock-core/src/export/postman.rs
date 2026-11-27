//! Postman Collection v2.1 export. Variables, including `{{secret.x}}`, are
//! written as placeholders and never resolved.

use crate::collection::{Collection, FolderNode, Node};
use crate::model::*;
use anyhow::Result;
use serde_json::{json, Map, Value};

const SCHEMA: &str = "https://schema.getpostman.com/json/collection/v2.1.0/collection.json";

pub fn export_postman(c: &Collection) -> Result<String> {
    let m = &c.manifest;
    let mut info = json!({
        "_postman_id": m.id,
        "name": m.name,
        "schema": SCHEMA,
    });
    if let Some(d) = m.extra.get("docs").and_then(|d| d.as_str()) {
        info["description"] = Value::String(d.to_string());
    }
    let mut root = Map::new();
    root.insert("info".into(), info);
    root.insert("item".into(), Value::Array(items(c, &c.tree, &m.headers)?));
    if let Some(a) = auth(&m.auth) {
        root.insert("auth".into(), a);
    }
    if !m.vars.is_empty() {
        root.insert("variable".into(), variables(&m.vars));
    }
    Ok(serde_json::to_string_pretty(&Value::Object(root))?)
}

fn variables(vars: &indexmap::IndexMap<String, String>) -> Value {
    Value::Array(vars.iter().map(|(k, v)| json!({ "key": k, "value": v })).collect())
}

/// Postman has no folder headers, so inherited headers are copied into each request.
fn items(c: &Collection, folder: &FolderNode, inherited: &[KeyValue]) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for child in &folder.children {
        match child {
            Node::Folder(f) => {
                let meta = c.folder_meta(&f.id)?;
                let mut headers = inherited.to_vec();
                merge_headers(&mut headers, &meta.headers);
                let mut item = Map::new();
                item.insert("name".into(), Value::String(f.name.clone()));
                item.insert("item".into(), Value::Array(items(c, f, &headers)?));
                if let Some(a) = auth(&meta.auth) {
                    item.insert("auth".into(), a);
                }
                if !meta.vars.is_empty() {
                    item.insert("variable".into(), variables(&meta.vars));
                }
                if let Some(d) = meta.extra.get("docs").and_then(|d| d.as_str()) {
                    item.insert("description".into(), Value::String(d.to_string()));
                }
                out.push(Value::Object(item));
            }
            Node::Request(head) => {
                let req = c.request(&head.id)?;
                if req.kind == RequestKind::Ws {
                    continue;
                }
                out.push(request_item(&req, inherited));
            }
        }
    }
    Ok(out)
}

fn merge_headers(into: &mut Vec<KeyValue>, own: &[KeyValue]) {
    for h in own {
        into.retain(|x| !x.name.eq_ignore_ascii_case(&h.name));
    }
    into.extend(own.iter().cloned());
}

fn request_item(req: &Request, inherited: &[KeyValue]) -> Value {
    let mut headers = inherited.to_vec();
    merge_headers(&mut headers, &req.headers);

    let mut r = Map::new();
    r.insert("method".into(), Value::String(req.method().to_string()));
    let mut header_list: Vec<Value> = headers.iter().map(kv).collect();

    let body = match req.kind {
        RequestKind::Graphql => {
            let g = req.graphql.clone().unwrap_or_default();
            Some(json!({ "mode": "graphql", "graphql": { "query": g.query, "variables": g.variables } }))
        }
        _ => body(&req.body, &headers, &mut header_list),
    };
    r.insert("header".into(), Value::Array(header_list));
    if let Some(b) = body {
        r.insert("body".into(), b);
    }
    r.insert("url".into(), url(req));
    if let Some(a) = auth(&req.auth) {
        r.insert("auth".into(), a);
    }
    if let Some(d) = &req.docs {
        r.insert("description".into(), Value::String(d.clone()));
    }

    let mut item = Map::new();
    item.insert("name".into(), Value::String(req.name.clone()));
    item.insert("request".into(), Value::Object(r));
    let mut ppb = Map::new();
    if !req.settings.follow_redirects {
        ppb.insert("followRedirects".into(), Value::Bool(false));
    }
    if !req.settings.verify_tls {
        ppb.insert("strictSSL".into(), Value::Bool(false));
    }
    if req.settings.max_redirects != RequestSettings::default().max_redirects {
        ppb.insert("maxRedirects".into(), json!(req.settings.max_redirects));
    }
    if !ppb.is_empty() {
        item.insert("protocolProfileBehavior".into(), Value::Object(ppb));
    }
    item.insert("response".into(), json!([]));
    Value::Object(item)
}

fn kv(h: &KeyValue) -> Value {
    let mut o = Map::new();
    o.insert("key".into(), Value::String(h.name.clone()));
    o.insert("value".into(), Value::String(h.value.clone()));
    if !h.enabled {
        o.insert("disabled".into(), Value::Bool(true));
    }
    if let Some(d) = &h.description {
        o.insert("description".into(), Value::String(d.clone()));
    }
    Value::Object(o)
}

fn body(b: &Body, headers: &[KeyValue], header_list: &mut Vec<Value>) -> Option<Value> {
    let has_ct = headers.iter().any(|h| h.enabled && h.name.eq_ignore_ascii_case("content-type"));
    match b.kind {
        BodyType::None => None,
        BodyType::Json => Some(json!({
            "mode": "raw",
            "raw": b.content,
            "options": { "raw": { "language": "json" } }
        })),
        BodyType::Raw => {
            let ct = b.content_type.clone().unwrap_or_else(|| "text/plain".into());
            let language = if ct.contains("xml") {
                "xml"
            } else if ct.contains("html") {
                "html"
            } else if ct.contains("javascript") {
                "javascript"
            } else {
                "text"
            };
            if !has_ct && b.content_type.is_some() {
                header_list.push(json!({ "key": "Content-Type", "value": ct }));
            }
            Some(json!({ "mode": "raw", "raw": b.content, "options": { "raw": { "language": language } } }))
        }
        BodyType::FormUrlencoded => Some(json!({
            "mode": "urlencoded",
            "urlencoded": b.form.iter().map(kv).collect::<Vec<_>>()
        })),
        BodyType::Multipart => Some(json!({
            "mode": "formdata",
            "formdata": b.multipart.iter().map(|p| {
                let mut o = Map::new();
                o.insert("key".into(), Value::String(p.name.clone()));
                match &p.file {
                    Some(f) => {
                        o.insert("type".into(), Value::String("file".into()));
                        o.insert("src".into(), Value::String(f.clone()));
                    }
                    None => {
                        o.insert("type".into(), Value::String("text".into()));
                        o.insert("value".into(), Value::String(p.value.clone()));
                    }
                }
                if let Some(ct) = &p.content_type {
                    o.insert("contentType".into(), Value::String(ct.clone()));
                }
                if !p.enabled {
                    o.insert("disabled".into(), Value::Bool(true));
                }
                Value::Object(o)
            }).collect::<Vec<_>>()
        })),
        BodyType::Binary => Some(json!({ "mode": "file", "file": { "src": b.file.clone().unwrap_or_default() } })),
    }
}

fn url(req: &Request) -> Value {
    let raw = req.url.clone();
    let no_query = raw.split(['?', '#']).next().unwrap_or(&raw).to_string();
    let (protocol, rest) = match no_query.split_once("://") {
        Some((p, r)) => (Some(p.to_string()), r.to_string()),
        None => (None, no_query.clone()),
    };
    let (host, path) = if let Some(after) = rest.strip_prefix("{{") {
        match after.find("}}") {
            Some(i) => (rest[..i + 4].to_string(), rest[i + 4..].to_string()),
            None => (rest.clone(), String::new()),
        }
    } else {
        match rest.find('/') {
            Some(i) => (rest[..i].to_string(), rest[i..].to_string()),
            None => (rest.clone(), String::new()),
        }
    };
    let (host, port) = match host.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => (h.to_string(), Some(p.to_string())),
        _ => (host, None),
    };
    let mut o = Map::new();
    o.insert("raw".into(), Value::String(raw));
    if let Some(p) = protocol {
        o.insert("protocol".into(), Value::String(p));
    }
    let host_parts: Vec<Value> = if host.starts_with("{{") {
        vec![Value::String(host)]
    } else {
        host.split('.').map(|s| Value::String(s.to_string())).collect()
    };
    o.insert("host".into(), Value::Array(host_parts));
    if let Some(p) = port {
        o.insert("port".into(), Value::String(p));
    }
    let segments: Vec<Value> = path
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| Value::String(s.to_string()))
        .collect();
    if !segments.is_empty() {
        o.insert("path".into(), Value::Array(segments));
    }
    if !req.params.query.is_empty() {
        o.insert("query".into(), Value::Array(req.params.query.iter().map(kv).collect()));
    }
    if !req.params.path.is_empty() {
        o.insert(
            "variable".into(),
            Value::Array(req.params.path.iter().map(|(k, v)| json!({ "key": k, "value": v })).collect()),
        );
    }
    Value::Object(o)
}

fn auth(a: &Auth) -> Option<Value> {
    let cfg = match a {
        Auth::Inherit => return None,
        Auth::None => return Some(json!({ "type": "noauth" })),
        Auth::Config(c) => c,
    };
    let s = |k: &str| cfg.string(k);
    let (kind, params): (&str, Vec<(&str, String)>) = match cfg.kind.as_str() {
        "basic" => ("basic", vec![("username", s("username")), ("password", s("password"))]),
        "digest" => ("digest", vec![("username", s("username")), ("password", s("password"))]),
        "bearer" => ("bearer", vec![("token", s("token"))]),
        "apikey" => {
            let place = if s("in") == "query" { "query" } else { "header" };
            ("apikey", vec![("key", s("key")), ("value", s("value")), ("in", place.into())])
        }
        "awsv4" => (
            "awsv4",
            vec![
                ("accessKey", s("access_key")),
                ("secretKey", s("secret_key")),
                ("sessionToken", s("session_token")),
                ("region", s("region")),
                ("service", s("service")),
            ],
        ),
        "oauth1" => (
            "oauth1",
            vec![
                ("consumerKey", s("consumer_key")),
                ("consumerSecret", s("consumer_secret")),
                ("token", s("token")),
                ("tokenSecret", s("token_secret")),
                ("signatureMethod", s("signature_method")),
            ],
        ),
        "oauth2" | "oidc" => {
            let grant = match s("grant").as_str() {
                "client_credentials" => "client_credentials",
                "password" => "password_credentials",
                _ if cfg.bool("pkce", false) => "authorization_code_with_pkce",
                _ => "authorization_code",
            };
            let client_auth = if s("client_auth") == "post" { "body" } else { "header" };
            (
                "oauth2",
                vec![
                    ("grant_type", grant.into()),
                    ("authUrl", s("authorize_url")),
                    ("accessTokenUrl", s("token_url")),
                    ("clientId", s("client_id")),
                    ("clientSecret", s("client_secret")),
                    ("scope", s("scopes")),
                    ("audience", s("audience")),
                    ("username", s("username")),
                    ("password", s("password")),
                    ("client_authentication", client_auth.into()),
                    ("headerPrefix", s("token_prefix")),
                ],
            )
        }
        "jwt" => (
            "jwt",
            vec![
                ("algorithm", s("algorithm")),
                ("secret", s("secret")),
                ("privateKey", s("private_key")),
                ("payload", s("payload")),
            ],
        ),
        _ => return None,
    };
    let list: Vec<Value> = params
        .into_iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| json!({ "key": k, "value": v, "type": "string" }))
        .collect();
    let mut o = Map::new();
    o.insert("type".into(), Value::String(kind.into()));
    o.insert(kind.into(), Value::Array(list));
    Some(Value::Object(o))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::postman::import_postman;

    fn tmp() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("knock-export-{}", uuid::Uuid::new_v4()))
    }

    fn comparable(c: &Collection) -> Vec<(String, Value)> {
        c.requests_in("")
            .into_iter()
            .map(|id| {
                let r = c.request(&id).unwrap();
                let v = json!({
                    "name": r.name, "kind": r.kind, "method": r.method, "url": r.url, "params": r.params,
                    "headers": r.headers, "auth": r.auth, "body": r.body, "graphql": r.graphql,
                    "settings": r.settings, "docs": r.docs,
                });
                (id, v)
            })
            .collect()
    }

    #[test]
    fn postman_round_trip() {
        let a_dir = tmp();
        let b_dir = tmp();
        let sample = crate::import::postman::tests_sample();
        import_postman(sample, &a_dir).unwrap();
        let a = Collection::open(&a_dir).unwrap();
        let exported = export_postman(&a).unwrap();
        assert!(exported.contains("{{secret.pets_password}}"));
        assert!(!exported.contains("hunter2"), "secrets must stay placeholders");

        let rep = import_postman(&exported, &b_dir).unwrap();
        assert_eq!(rep.requests, 6);
        let b = Collection::open(&b_dir).unwrap();
        assert_eq!(comparable(&a), comparable(&b));
        assert_eq!(a.manifest.vars, b.manifest.vars);
        assert_eq!(a.manifest.auth, b.manifest.auth);
        assert_eq!(a.folder_meta("pets").unwrap().auth, b.folder_meta("pets").unwrap().auth);
        std::fs::remove_dir_all(a_dir).unwrap();
        std::fs::remove_dir_all(b_dir).unwrap();
    }

    #[test]
    fn exports_urls_and_bodies() {
        let req = Request {
            name: "x".into(),
            url: "https://api.example.com:8443/v1/users/:id?q=1".into(),
            params: Params {
                query: vec![KeyValue::new("q", "1"), KeyValue { enabled: false, ..KeyValue::new("off", "2") }],
                path: [("id".to_string(), "7".to_string())].into_iter().collect(),
            },
            body: Body { kind: BodyType::Raw, content: "<a/>".into(), content_type: Some("application/xml".into()), ..Default::default() },
            ..Default::default()
        };
        let v = request_item(&req, &[]);
        let u = &v["request"]["url"];
        assert_eq!(u["host"], json!(["api", "example", "com"]));
        assert_eq!(u["port"], "8443");
        assert_eq!(u["path"], json!(["v1", "users", ":id"]));
        assert_eq!(u["query"][1]["disabled"], true);
        assert_eq!(u["variable"][0]["value"], "7");
        assert_eq!(v["request"]["body"]["options"]["raw"]["language"], "xml");
        assert_eq!(v["request"]["header"][0]["value"], "application/xml");
    }
}
