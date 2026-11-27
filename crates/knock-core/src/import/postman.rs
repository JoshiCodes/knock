//! Postman Collection v2.0 / v2.1 and Postman environments.

use super::{append_docs, looks_like_json, parse_query, pretty_json, scripts_doc, set_url, text, ImportReport, Writer};
use crate::collection::{slugify, Collection, ENV_DIR};
use crate::model::*;
use anyhow::{anyhow, bail, Context, Result};
use indexmap::IndexMap;
use serde_json::{Map, Value};
use std::path::Path;

pub fn import_postman(json: &str, dest: &Path) -> Result<ImportReport> {
    let root: Value = serde_json::from_str(json).context("the file is not valid JSON")?;
    let info = root
        .get("info")
        .and_then(Value::as_object)
        .ok_or_else(|| anyhow!("not a Postman collection: the `info` object is missing"))?;
    let items = root
        .get("item")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("not a Postman collection: the `item` list is missing"))?;
    let name = text(info.get("name"));
    let mut w = Writer::start(dest, &name)?;

    let vars = variables(root.get("variable"));
    let docs = description(info.get("description"));
    let scripts = events(root.get("event"));
    w.report.scripts_skipped += scripts.len();
    let mut warnings = Vec::new();
    let auth = map_auth(root.get("auth"), &mut warnings);
    let mut extra_docs = docs.unwrap_or_default();
    if !scripts.is_empty() {
        append(&mut extra_docs, &scripts_doc("Postman", &scripts));
    }
    let vars = w.protect_vars(vars);
    w.manifest(|m| {
        m.vars = vars;
        if !extra_docs.is_empty() {
            m.extra.insert("docs".into(), extra_docs.into());
        }
    })?;
    w.collection_auth(auth)?;
    // Postman collections usually carry their own variables; drop the default baseUrl.
    w.reset_local_env(IndexMap::new())?;
    for wmsg in warnings {
        w.warn(wmsg);
    }

    let mut examples = 0;
    walk(&mut w, "", items, &mut examples)?;
    if examples > 0 {
        w.warn(format!("{examples} saved example response(s) were not imported"));
    }
    w.finish()
}

fn walk(w: &mut Writer, folder: &str, items: &[Value], examples: &mut usize) -> Result<()> {
    for item in items {
        let name = text(item.get("name"));
        if let Some(children) = item.get("item").and_then(Value::as_array) {
            let id = w.folder(folder, &name)?;
            let mut warnings = Vec::new();
            let auth = map_auth(item.get("auth"), &mut warnings);
            let vars = variables(item.get("variable"));
            let mut docs = description(item.get("description")).unwrap_or_default();
            let scripts = events(item.get("event"));
            w.report.scripts_skipped += scripts.len();
            if !scripts.is_empty() {
                append(&mut docs, &scripts_doc("Postman", &scripts));
            }
            w.folder_meta(&id, |m| {
                m.auth = auth;
                m.vars = vars;
                if !docs.is_empty() {
                    m.extra.insert("docs".into(), docs.into());
                }
            })?;
            for msg in warnings {
                w.warn(format!("{name}: {msg}"));
            }
            walk(w, &id, children, examples)?;
        } else if let Some(r) = item.get("request") {
            let mut warnings = Vec::new();
            let mut req = map_request(&name, r, &mut warnings);
            if let Some(d) = description(item.get("description")) {
                append_docs(&mut req, &d);
            }
            let scripts = events(item.get("event"));
            if !scripts.is_empty() {
                w.report.scripts_skipped += scripts.len();
                append_docs(&mut req, &scripts_doc("Postman", &scripts));
            }
            if let Some(ppb) = item.get("protocolProfileBehavior").and_then(Value::as_object) {
                if ppb.get("followRedirects").and_then(Value::as_bool) == Some(false) {
                    req.settings.follow_redirects = false;
                }
                if ppb.get("strictSSL").and_then(Value::as_bool) == Some(false) {
                    req.settings.verify_tls = false;
                }
                if let Some(n) = ppb.get("maxRedirects").and_then(Value::as_u64) {
                    req.settings.max_redirects = n.min(u32::MAX as u64) as u32;
                }
            }
            *examples += item.get("response").and_then(Value::as_array).map_or(0, Vec::len);
            for msg in warnings {
                w.warn(format!("{}: {msg}", req.name));
            }
            w.request(folder, req)?;
        }
    }
    Ok(())
}

fn append(s: &mut String, more: &str) {
    if !s.is_empty() {
        s.push_str("\n\n");
    }
    s.push_str(more);
}

fn description(v: Option<&Value>) -> Option<String> {
    let s = match v? {
        Value::String(s) => s.clone(),
        Value::Object(o) => text(o.get("content")),
        _ => return None,
    };
    (!s.trim().is_empty()).then_some(s)
}

fn variables(v: Option<&Value>) -> IndexMap<String, String> {
    let mut out = IndexMap::new();
    for var in v.and_then(Value::as_array).into_iter().flatten() {
        if var.get("disabled").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let key = text(var.get("key").or_else(|| var.get("id")));
        if !key.is_empty() {
            out.insert(key, text(var.get("value")));
        }
    }
    out
}

/// Script sources as (label, language, code).
fn events(v: Option<&Value>) -> Vec<(&'static str, &'static str, String)> {
    let mut out = Vec::new();
    for ev in v.and_then(Value::as_array).into_iter().flatten() {
        let label = match ev.get("listen").and_then(Value::as_str) {
            Some("prerequest") => "Pre-request",
            Some("test") => "Tests",
            _ => "Script",
        };
        let Some(script) = ev.get("script") else { continue };
        let code = match script.get("exec") {
            Some(Value::Array(lines)) => lines.iter().map(|l| text(Some(l))).collect::<Vec<_>>().join("\n"),
            Some(Value::String(s)) => s.clone(),
            _ => String::new(),
        };
        if !code.trim().is_empty() {
            out.push((label, "js", code));
        }
    }
    out
}

/// Postman auth params as a map, for both the v2.1 list form and the v2.0 object form.
fn auth_params(a: &Value, kind: &str) -> Map<String, Value> {
    match a.get(kind) {
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(|p| Some((p.get("key")?.as_str()?.to_string(), p.get("value").cloned().unwrap_or(Value::Null))))
            .collect(),
        Some(Value::Object(o)) => o.clone(),
        _ => Map::new(),
    }
}

pub(crate) fn map_auth(v: Option<&Value>, warnings: &mut Vec<String>) -> Auth {
    let Some(a) = v.filter(|a| a.is_object()) else { return Auth::Inherit };
    let kind = a.get("type").and_then(Value::as_str).unwrap_or("inherit");
    let p = auth_params(a, kind);
    let g = |k: &str| text(p.get(k));
    match kind {
        "noauth" => Auth::None,
        "inherit" => Auth::Inherit,
        "basic" => super::auth("basic", [("username", g("username")), ("password", g("password"))]),
        "digest" => super::auth("digest", [("username", g("username")), ("password", g("password"))]),
        "bearer" => super::auth("bearer", [("token", g("token"))]),
        "apikey" => {
            let place = match g("in").as_str() {
                "query" => "query",
                _ => "header",
            };
            super::auth("apikey", [("key", g("key")), ("value", g("value")), ("in", place.to_string())])
        }
        "awsv4" => super::auth(
            "awsv4",
            [
                ("access_key", g("accessKey")),
                ("secret_key", g("secretKey")),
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
                ("token", g("token")),
                ("token_secret", g("tokenSecret")),
                ("signature_method", g("signatureMethod")),
            ],
        ),
        "oauth2" => {
            let grant = match g("grant_type").as_str() {
                "client_credentials" => "client_credentials",
                "password_credentials" => "password",
                "implicit" => {
                    warnings.push("OAuth 2 implicit grant is not supported; imported as authorization code".into());
                    "authorization_code"
                }
                _ => "authorization_code",
            };
            let client_auth = match g("client_authentication").as_str() {
                "body" => "post",
                _ => "basic",
            };
            let prefix = g("headerPrefix");
            let mut auth = super::auth(
                "oauth2",
                [
                    ("grant", grant.to_string()),
                    ("authorize_url", g("authUrl")),
                    ("token_url", g("accessTokenUrl")),
                    ("client_id", g("clientId")),
                    ("client_secret", g("clientSecret")),
                    ("client_auth", client_auth.to_string()),
                    ("scopes", g("scope")),
                    ("audience", g("audience")),
                    ("username", g("username")),
                    ("password", g("password")),
                    ("token_prefix", prefix),
                ],
            );
            if let Auth::Config(c) = &mut auth {
                if g("grant_type") == "authorization_code_with_pkce" {
                    c.fields.insert("pkce".into(), Value::Bool(true));
                }
            }
            if !g("accessToken").is_empty() {
                warnings.push("a stored OAuth 2 access token was not imported; fetch a new one in knock".into());
            }
            auth
        }
        "jwt" => super::auth(
            "jwt",
            [
                ("algorithm", g("algorithm")),
                ("secret", g("secret")),
                ("private_key", g("privateKey")),
                ("payload", g("payload")),
            ],
        ),
        other => {
            warnings.push(format!("auth type `{other}` is not supported and was left as inherit"));
            Auth::Inherit
        }
    }
}

fn map_request(name: &str, r: &Value, warnings: &mut Vec<String>) -> Request {
    let mut req = Request {
        name: name.to_string(),
        ..Default::default()
    };
    // v2.0 allows the request to be a plain URL string.
    if let Value::String(url) = r {
        set_url(&mut req, url, parse_query(url));
        return req;
    }
    req.method = Some(r.get("method").and_then(Value::as_str).unwrap_or("GET").to_uppercase());
    map_url(&mut req, r.get("url"));
    req.headers = headers(r.get("header"));
    req.auth = map_auth(r.get("auth"), warnings);
    if let Some(d) = description(r.get("description")) {
        append_docs(&mut req, &d);
    }
    if let Some(b) = r.get("body").filter(|b| b.get("disabled").and_then(Value::as_bool) != Some(true)) {
        map_body(&mut req, b, warnings);
    }
    req
}

fn map_url(req: &mut Request, v: Option<&Value>) {
    let Some(v) = v else { return };
    let (base, rows, path_vars) = match v {
        Value::String(s) => (s.clone(), parse_query(s), Vec::new()),
        Value::Object(o) => {
            let raw = text(o.get("raw"));
            let base = if !raw.is_empty() {
                raw.clone()
            } else {
                let mut s = String::new();
                if let Some(p) = o.get("protocol").and_then(Value::as_str) {
                    s.push_str(p);
                    s.push_str("://");
                }
                s.push_str(&join_parts(o.get("host"), "."));
                if let Some(port) = o.get("port") {
                    s.push(':');
                    s.push_str(&text(Some(port)));
                }
                let path = join_parts(o.get("path"), "/");
                if !path.is_empty() {
                    if !path.starts_with('/') {
                        s.push('/');
                    }
                    s.push_str(&path);
                }
                s
            };
            let rows = match o.get("query").and_then(Value::as_array) {
                Some(q) => q
                    .iter()
                    .map(|p| KeyValue {
                        name: text(p.get("key")),
                        value: text(p.get("value")),
                        enabled: p.get("disabled").and_then(Value::as_bool) != Some(true),
                        description: description(p.get("description")),
                        ..Default::default()
                    })
                    .collect(),
                None => parse_query(&raw),
            };
            let vars = o
                .get("variable")
                .and_then(Value::as_array)
                .map(|vs| vs.iter().map(|v| (text(v.get("key").or_else(|| v.get("id"))), text(v.get("value")))).collect())
                .unwrap_or_default();
            (base, rows, vars)
        }
        _ => return,
    };
    set_url(req, &base, rows);
    for (k, v) in path_vars {
        if !k.is_empty() {
            req.params.path.insert(k, v);
        }
    }
}

fn join_parts(v: Option<&Value>, sep: &str) -> String {
    match v {
        Some(Value::Array(a)) => a
            .iter()
            .map(|p| match p {
                Value::Object(o) => text(o.get("value")),
                other => text(Some(other)),
            })
            .collect::<Vec<_>>()
            .join(sep),
        Some(other) => text(Some(other)),
        None => String::new(),
    }
}

fn headers(v: Option<&Value>) -> Vec<KeyValue> {
    match v {
        Some(Value::Array(list)) => list
            .iter()
            .map(|h| KeyValue {
                name: text(h.get("key")),
                value: text(h.get("value")),
                enabled: h.get("disabled").and_then(Value::as_bool) != Some(true),
                description: description(h.get("description")),
                ..Default::default()
            })
            .filter(|h| !h.name.is_empty())
            .collect(),
        Some(Value::String(s)) => s
            .lines()
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| KeyValue::new(k.trim(), v.trim()))
            .collect(),
        _ => Vec::new(),
    }
}

fn kv_rows(v: Option<&Value>) -> Vec<KeyValue> {
    v.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|p| KeyValue {
            name: text(p.get("key")),
            value: text(p.get("value")),
            enabled: p.get("disabled").and_then(Value::as_bool) != Some(true),
            description: description(p.get("description")),
            ..Default::default()
        })
        .collect()
}

fn map_body(req: &mut Request, b: &Value, warnings: &mut Vec<String>) {
    let mode = b.get("mode").and_then(Value::as_str).unwrap_or("");
    match mode {
        "raw" => {
            let content = text(b.get("raw"));
            if content.is_empty() {
                return;
            }
            let lang = b
                .pointer("/options/raw/language")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let ct = req
                .headers
                .iter()
                .find(|h| h.enabled && h.name.eq_ignore_ascii_case("content-type"))
                .map(|h| h.value.to_ascii_lowercase());
            let json = lang == "json"
                || ct.as_deref().is_some_and(|c| c.contains("json"))
                || (lang.is_empty() && ct.is_none() && looks_like_json(&content));
            if json {
                let parses = serde_json::from_str::<Value>(&content).is_ok();
                let jsonc = !parses
                    && serde_json::from_str::<Value>(&crate::prepare::strip_json_comments(&content)).is_ok();
                req.body = Body {
                    kind: BodyType::Json,
                    content: if parses { pretty_json(&content) } else { content },
                    jsonc,
                    ..Default::default()
                };
                req.headers
                    .retain(|h| !(h.name.eq_ignore_ascii_case("content-type") && h.value.eq_ignore_ascii_case("application/json")));
            } else {
                let content_type = match lang.as_str() {
                    "xml" => Some("application/xml"),
                    "html" => Some("text/html"),
                    "javascript" => Some("application/javascript"),
                    "graphql" => Some("application/graphql"),
                    "text" => Some("text/plain"),
                    _ => None,
                };
                req.body = Body {
                    kind: BodyType::Raw,
                    content,
                    content_type: content_type.map(str::to_string),
                    ..Default::default()
                };
            }
        }
        "urlencoded" => {
            req.body = Body {
                kind: BodyType::FormUrlencoded,
                form: kv_rows(b.get("urlencoded")),
                ..Default::default()
            };
        }
        "formdata" => {
            let parts = b
                .get("formdata")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|p| {
                    let is_file = p.get("type").and_then(Value::as_str) == Some("file");
                    let file = if is_file {
                        match p.get("src") {
                            Some(Value::String(s)) => Some(s.clone()),
                            Some(Value::Array(a)) => {
                                if a.len() > 1 {
                                    warnings.push(format!("form field `{}` had several files; only the first was kept", text(p.get("key"))));
                                }
                                a.first().map(|s| text(Some(s)))
                            }
                            _ => Some(String::new()),
                        }
                    } else {
                        None
                    };
                    MultipartPart {
                        name: text(p.get("key")),
                        value: if is_file { String::new() } else { text(p.get("value")) },
                        file,
                        content_type: p.get("contentType").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string),
                        enabled: p.get("disabled").and_then(Value::as_bool) != Some(true),
                    }
                })
                .collect();
            req.body = Body {
                kind: BodyType::Multipart,
                multipart: parts,
                ..Default::default()
            };
        }
        "file" => {
            let src = b.pointer("/file/src").map(|v| text(Some(v))).unwrap_or_default();
            req.body = Body {
                kind: BodyType::Binary,
                file: (!src.is_empty()).then_some(src),
                ..Default::default()
            };
        }
        "graphql" => {
            let g = b.get("graphql");
            let vars = g.and_then(|g| g.get("variables"));
            let variables = match vars {
                Some(Value::String(s)) => s.clone(),
                Some(v @ Value::Object(_)) => serde_json::to_string_pretty(v).unwrap_or_default(),
                _ => String::new(),
            };
            req.kind = RequestKind::Graphql;
            req.graphql = Some(GraphqlSpec {
                query: text(g.and_then(|g| g.get("query"))),
                variables,
                operation_name: None,
            });
        }
        "" => {}
        other => warnings.push(format!("body mode `{other}` is not supported")),
    }
}

/// Imports a Postman environment into an existing collection. Secret values
/// go to `<env>.secrets.yaml`, never into the environment file.
pub fn import_postman_environment(json: &str, dest_collection_root: &Path) -> Result<String> {
    let v: Value = serde_json::from_str(json).context("the file is not valid JSON")?;
    let values = v
        .get("values")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("not a Postman environment: the `values` list is missing"))?;
    let name = text(v.get("name"));
    let name = if name.trim().is_empty() { "Imported".to_string() } else { name };
    let c = Collection::open(dest_collection_root)?;

    let base = slugify(&name);
    let dir = c.root.join(ENV_DIR);
    let id = std::iter::once(base.clone())
        .chain((2..).map(|n| format!("{base}-{n}")))
        .find(|id| !dir.join(format!("{id}.yaml")).exists())
        .unwrap_or(base);

    let mut env = Environment {
        name: Some(name),
        ..Default::default()
    };
    let mut secrets = IndexMap::new();
    for item in values {
        if item.get("enabled").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let key = text(item.get("key"));
        if key.is_empty() {
            continue;
        }
        let value = text(item.get("value"));
        let secret = item.get("type").and_then(Value::as_str) == Some("secret");
        if secret {
            secrets.insert(key.clone(), value);
            env.vars.insert(key, EnvVar { value: String::new(), secret: true, description: None });
        } else {
            env.vars.insert(key, EnvVar { value, secret: false, description: None });
        }
    }
    if env.vars.is_empty() && !values.is_empty() {
        bail!("the environment has no enabled variables");
    }
    c.save_environment(&id, &env)?;
    if !secrets.is_empty() {
        c.save_secrets_file(&id, &SecretsFile { vars: secrets })?;
    }
    Ok(id)
}

#[cfg(test)]
pub(crate) fn tests_sample() -> &'static str {
    tests::SAMPLE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collection::Collection;

    pub(crate) const SAMPLE: &str = r#"{
  "info": {
    "_postman_id": "1f0c",
    "name": "Pet Store",
    "description": "Demo API",
    "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"
  },
  "auth": { "type": "bearer", "bearer": [ { "key": "token", "value": "{{token}}", "type": "string" } ] },
  "variable": [ { "key": "baseUrl", "value": "https://petstore.example.com/v2" } ],
  "event": [ { "listen": "prerequest", "script": { "type": "text/javascript", "exec": ["console.log('collection')"] } } ],
  "item": [
    {
      "name": "Pets",
      "auth": { "type": "basic", "basic": [ { "key": "username", "value": "admin" }, { "key": "password", "value": "hunter2" } ] },
      "item": [
        {
          "name": "Get pet",
          "event": [
            { "listen": "test", "script": { "exec": ["pm.test('ok', () => pm.response.to.have.status(200));"] } }
          ],
          "request": {
            "method": "GET",
            "header": [ { "key": "Accept", "value": "application/json" }, { "key": "X-Debug", "value": "1", "disabled": true } ],
            "url": {
              "raw": "{{baseUrl}}/pets/:petId?expand=owner",
              "host": ["{{baseUrl}}"],
              "path": ["pets", ":petId"],
              "query": [ { "key": "expand", "value": "owner" }, { "key": "verbose", "value": "true", "disabled": true } ],
              "variable": [ { "key": "petId", "value": "42" } ]
            }
          },
          "response": [ { "name": "200" } ]
        },
        {
          "name": "Nested",
          "item": [
            {
              "name": "Create pet",
              "request": {
                "method": "POST",
                "header": [ { "key": "Content-Type", "value": "application/json" } ],
                "body": { "mode": "raw", "raw": "{\"name\":\"Rex\",\"tags\":[\"dog\"]}", "options": { "raw": { "language": "json" } } },
                "url": "{{baseUrl}}/pets"
              }
            }
          ]
        }
      ]
    },
    {
      "name": "Upload",
      "request": {
        "method": "POST",
        "auth": { "type": "noauth" },
        "body": { "mode": "formdata", "formdata": [
          { "key": "file", "type": "file", "src": "/tmp/cat.png" },
          { "key": "caption", "value": "cute", "type": "text" },
          { "key": "old", "value": "x", "type": "text", "disabled": true }
        ] },
        "url": { "raw": "https://upload.example.com/u", "protocol": "https", "host": ["upload","example","com"], "path": ["u"] }
      }
    },
    {
      "name": "Login",
      "request": {
        "method": "POST",
        "body": { "mode": "urlencoded", "urlencoded": [ { "key": "user", "value": "me" }, { "key": "pw", "value": "{{pw}}" } ] },
        "url": "{{baseUrl}}/login"
      }
    },
    {
      "name": "Search",
      "request": {
        "method": "POST",
        "body": { "mode": "graphql", "graphql": { "query": "query { pets { id } }", "variables": "{\"n\": 1}" } },
        "url": "{{baseUrl}}/graphql"
      }
    },
    {
      "name": "Signed",
      "request": {
        "method": "GET",
        "auth": { "type": "awsv4", "awsv4": { "accessKey": "AKIA", "secretKey": "abc", "region": "eu-central-1", "service": "s3" } },
        "url": "https://s3.example.com/bucket"
      }
    }
  ]
}"#;

    #[test]
    fn imports_collection() {
        let dir = super::super::tmp_dir();
        let rep = import_postman(SAMPLE, &dir).unwrap();
        assert_eq!(rep.requests, 6);
        assert_eq!(rep.folders, 2);
        assert_eq!(rep.scripts_skipped, 2);
        assert!(rep.warnings.iter().any(|w| w.contains("example")));
        let c = Collection::open(&dir).unwrap();
        assert_eq!(c.manifest.vars["baseUrl"], "https://petstore.example.com/v2");
        assert!(matches!(&c.manifest.auth, Auth::Config(a) if a.kind == "bearer"));

        let ids = c.requests_in("");
        assert_eq!(
            ids,
            vec![
                "pets/get-pet.yaml",
                "pets/nested/create-pet.yaml",
                "upload.yaml",
                "login.yaml",
                "search.gql.yaml",
                "signed.yaml"
            ]
        );
        let folder = c.folder_meta("pets").unwrap();
        let Auth::Config(fa) = &folder.auth else { panic!() };
        assert_eq!(fa.str("password"), Some("{{secret.pets_password}}"));
        let secrets = c.secrets_file("local").unwrap();
        assert_eq!(secrets.vars["pets_password"], "hunter2");

        let get = c.request("pets/get-pet.yaml").unwrap();
        assert_eq!(get.url, "{{baseUrl}}/pets/:petId?expand=owner");
        assert_eq!(get.params.path["petId"], "42");
        assert_eq!(get.params.query.len(), 2);
        assert!(!get.params.query[1].enabled);
        assert!(!get.headers[1].enabled);
        assert!(get.docs.unwrap().contains("Imported Postman scripts (not run)"));

        let create = c.request("pets/nested/create-pet.yaml").unwrap();
        assert_eq!(create.body.kind, BodyType::Json);
        assert!(create.body.content.contains("\"name\": \"Rex\""));

        let up = c.request("upload.yaml").unwrap();
        assert_eq!(up.auth, Auth::None);
        assert_eq!(up.body.multipart[0].file.as_deref(), Some("/tmp/cat.png"));
        assert!(!up.body.multipart[2].enabled);

        let login = c.request("login.yaml").unwrap();
        assert_eq!(login.body.kind, BodyType::FormUrlencoded);
        assert_eq!(login.body.form[1].value, "{{pw}}");

        let gql = c.request("search.gql.yaml").unwrap();
        assert_eq!(gql.kind, RequestKind::Graphql);
        assert_eq!(gql.graphql.unwrap().variables, "{\"n\": 1}");

        let signed = c.request("signed.yaml").unwrap();
        let Auth::Config(sa) = &signed.auth else { panic!() };
        assert_eq!(sa.str("region"), Some("eu-central-1"));
        assert!(sa.str("secret_key").unwrap().starts_with("{{secret."));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn imports_environment_with_secrets() {
        let dir = super::super::tmp_dir();
        Collection::create(&dir, "x").unwrap();
        let env = r#"{"name":"Staging","values":[
            {"key":"baseUrl","value":"https://staging.example.com","type":"default","enabled":true},
            {"key":"apiKey","value":"sk_live_123","type":"secret","enabled":true},
            {"key":"off","value":"1","enabled":false}
        ],"_postman_variable_scope":"environment"}"#;
        let id = import_postman_environment(env, &dir).unwrap();
        assert_eq!(id, "staging");
        let file = std::fs::read_to_string(dir.join("environments/staging.yaml")).unwrap();
        assert!(!file.contains("sk_live_123"));
        let c = Collection::open(&dir).unwrap();
        let e = c.environment("staging").unwrap();
        assert!(e.vars["apiKey"].secret);
        assert!(!e.vars.contains_key("off"));
        assert_eq!(c.secrets_file("staging").unwrap().vars["apiKey"], "sk_live_123");
        assert_eq!(import_postman_environment(env, &dir).unwrap(), "staging-2");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_non_empty_destination() {
        let dir = super::super::tmp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("x.txt"), "x").unwrap();
        let err = import_postman(SAMPLE, &dir).unwrap_err().to_string();
        assert!(err.contains("not empty"), "{err}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
