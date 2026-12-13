//! OpenAPI 3.1 export, best effort. As in the Postman export, variables and
//! `{{secret.x}}` stay placeholders; only plain environment values are read,
//! to fill in `servers`.

use crate::collection::{split_id, Collection, Node};
use crate::model::*;
use crate::prepare::strip_json_comments;
use anyhow::{bail, Result};
use indexmap::IndexMap;
use serde_json::{json, Map, Value};

const METHODS: &[&str] = &["get", "put", "post", "delete", "options", "head", "patch", "trace"];
/// Expressed through security schemes, request bodies and responses instead.
const SKIP_HEADERS: &[&str] = &["authorization", "content-type", "accept"];

pub struct OpenApiExport {
    pub doc: Value,
    pub warnings: Vec<String>,
}

impl OpenApiExport {
    pub fn to_yaml(&self) -> Result<String> {
        Ok(serde_yaml_ng::to_string(&self.doc)?)
    }
    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(&self.doc)?)
    }
}

struct Entry {
    base: String,
    path: String,
    method: String,
    op: Map<String, Value>,
    id: String,
}

/// Exports the folder `folder`, or the whole collection for "".
pub fn export_openapi(c: &Collection, folder: &str) -> Result<OpenApiExport> {
    let m = &c.manifest;
    let mut warnings = Vec::new();
    let (title, root_chain) = if folder.is_empty() {
        (m.name.clone(), Vec::new())
    } else {
        match c.find(folder) {
            Some(Node::Folder(f)) => {
                let mut chain: Vec<FolderMeta> = c.ancestors(folder)?.into_iter().map(|(_, f)| f).collect();
                chain.push(c.folder_meta(folder)?);
                (format!("{} / {}", m.name, f.name), chain)
            }
            _ => bail!("folder {folder} not found"),
        }
    };

    let mut schemes = Schemes::default();
    let root_req = schemes.requirement(&effective_auth(&Auth::Inherit, &root_chain, m), &mut warnings);

    let mut entries = Vec::new();
    let mut op_ids: Vec<String> = Vec::new();
    let mut tags: IndexMap<String, Option<String>> = IndexMap::new();
    for id in c.requests_in(folder) {
        let req = c.request(&id)?;
        if req.kind == RequestKind::Ws {
            warnings.push(format!("`{}` is a WebSocket request; OpenAPI cannot describe it, skipped", req.name));
            continue;
        }
        let method = if req.kind == RequestKind::Graphql { "post".to_string() } else { req.method().to_ascii_lowercase() };
        if !METHODS.contains(&method.as_str()) {
            warnings.push(format!("`{}` uses method {}, which OpenAPI does not allow, skipped", req.name, req.method()));
            continue;
        }
        let chain: Vec<FolderMeta> = c.ancestors(&id)?.into_iter().map(|(_, f)| f).collect();
        let mut headers = m.headers.clone();
        for f in &chain {
            merge_headers(&mut headers, &f.headers);
        }
        merge_headers(&mut headers, &req.headers);

        let (base, raw_path) = split_url(&req.url);
        let (path, names) = convert_path(&raw_path);
        let mut op = Map::new();

        let parent = split_id(&id).0;
        if !parent.is_empty() {
            if let Some(Node::Folder(f)) = c.find(parent) {
                let docs = chain.last().and_then(|m| m.extra.get("docs")).and_then(|d| d.as_str()).map(str::to_string);
                tags.entry(f.name.clone()).or_insert(docs);
                op.insert("tags".into(), json!([f.name]));
            }
        }
        op.insert("summary".into(), Value::String(req.name.clone()));
        if let Some(d) = req.docs.as_deref().filter(|d| !d.trim().is_empty()) {
            op.insert("description".into(), Value::String(d.to_string()));
        }
        let mut op_id = camel(file_stem(split_id(&id).1));
        if op_ids.contains(&op_id) {
            let mut n = 2;
            while op_ids.contains(&format!("{op_id}{n}")) {
                n += 1;
            }
            op_id = format!("{op_id}{n}");
        }
        op_ids.push(op_id.clone());
        op.insert("operationId".into(), Value::String(op_id));

        let params = parameters(&req, &names, &headers);
        if !params.is_empty() {
            op.insert("parameters".into(), Value::Array(params));
        }
        let body = match req.kind {
            RequestKind::Graphql => Some(graphql_body(&req)),
            _ => request_body(&req, &mut warnings),
        };
        if let Some(b) = body {
            op.insert("requestBody".into(), b);
        }
        op.insert("responses".into(), responses(&req, &headers));

        let req_auth = schemes.requirement(&effective_auth(&req.auth, &chain, m), &mut warnings);
        if req_auth != root_req {
            op.insert("security".into(), Value::Array(req_auth.into_iter().collect()));
        }
        entries.push(Entry { base, path, method, op, id });
    }

    // The base most requests share is the document's server; requests with
    // another base get path-level servers.
    let mut counts: IndexMap<&str, usize> = IndexMap::new();
    for e in &entries {
        *counts.entry(e.base.as_str()).or_default() += 1;
    }
    let global = counts
        .iter()
        .fold(None::<(&str, usize)>, |best, (b, n)| match best {
            Some((_, bn)) if bn >= *n => best,
            _ => Some((b, *n)),
        })
        .map(|(b, _)| b.to_string())
        .unwrap_or_default();

    let mut paths: IndexMap<String, Map<String, Value>> = IndexMap::new();
    let mut owners: IndexMap<(String, String), String> = IndexMap::new();
    for e in entries {
        let key = (e.path.clone(), e.method.clone());
        if let Some(first) = owners.get(&key) {
            warnings.push(format!(
                "{} {} is defined by both `{first}` and `{}`; kept the first",
                e.method.to_ascii_uppercase(),
                e.path,
                e.id
            ));
            continue;
        }
        owners.insert(key, e.id.clone());
        let item = paths.entry(e.path).or_insert_with(|| {
            let mut item = Map::new();
            if e.base != global {
                let s = servers(c, &e.base);
                if !s.is_empty() {
                    item.insert("servers".into(), Value::Array(s));
                }
            }
            item
        });
        item.insert(e.method, Value::Object(e.op));
    }

    let mut info = Map::new();
    info.insert("title".into(), Value::String(title));
    let version = m.vars.get("version").filter(|v| !v.is_empty() && !v.contains("{{")).cloned();
    info.insert("version".into(), Value::String(version.unwrap_or_else(|| "1.0.0".into())));
    if let Some(d) = m.extra.get("docs").and_then(|d| d.as_str()) {
        info.insert("description".into(), Value::String(d.to_string()));
    }

    let mut doc = Map::new();
    doc.insert("openapi".into(), json!("3.1.0"));
    doc.insert("info".into(), Value::Object(info));
    let s = servers(c, &global);
    if !s.is_empty() {
        doc.insert("servers".into(), Value::Array(s));
    }
    if !tags.is_empty() {
        let list = tags
            .into_iter()
            .map(|(name, docs)| match docs {
                Some(d) => json!({ "name": name, "description": d }),
                None => json!({ "name": name }),
            })
            .collect();
        doc.insert("tags".into(), Value::Array(list));
    }
    doc.insert(
        "paths".into(),
        Value::Object(paths.into_iter().map(|(k, v)| (k, Value::Object(v))).collect()),
    );
    if !schemes.map.is_empty() {
        doc.insert("components".into(), json!({ "securitySchemes": schemes.map }));
    }
    if let Some(r) = root_req {
        doc.insert("security".into(), json!([r]));
    }

    let mut seen = Vec::new();
    warnings.retain(|w| {
        let new = !seen.contains(w);
        seen.push(w.clone());
        new
    });
    Ok(OpenApiExport { doc: Value::Object(doc), warnings })
}

fn merge_headers(into: &mut Vec<KeyValue>, own: &[KeyValue]) {
    for h in own {
        into.retain(|x| !x.name.eq_ignore_ascii_case(&h.name));
    }
    into.extend(own.iter().cloned());
}

/// Own auth, else the nearest folder's, else the collection's.
fn effective_auth(own: &Auth, chain: &[FolderMeta], m: &Manifest) -> Auth {
    if !own.is_inherit() {
        return own.clone();
    }
    chain.iter().rev().map(|f| &f.auth).find(|a| !a.is_inherit()).unwrap_or(&m.auth).clone()
}

fn literal(s: &str) -> bool {
    !s.is_empty() && !s.contains("{{")
}

// ---------------------------------------------------------------- urls

/// `{{baseUrl}}/users/:id?x=1` -> (`{{baseUrl}}`, `/users/:id`). Absolute URLs
/// split after the host; relative ones have no base.
fn split_url(url: &str) -> (String, String) {
    let url = url.trim();
    let url = url.split(['?', '#']).next().unwrap_or(url);
    let mut cut = if url.starts_with("{{") {
        url.find("}}").map(|i| i + 2).unwrap_or(url.len())
    } else if let Some(i) = url.find("://") {
        url[i + 3..].find('/').map(|j| i + 3 + j).unwrap_or(url.len())
    } else {
        0
    };
    // `{{host}}:8080/api` keeps the port with the base.
    if !url[cut..].is_empty() && !url[cut..].starts_with('/') {
        cut = url[cut..].find('/').map(|j| cut + j).unwrap_or(url.len());
    }
    let path = &url[cut..];
    let path = if path.is_empty() { "/".to_string() } else if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
    (url[..cut].to_string(), path)
}

/// `:id` and `{{id}}` become `{id}`. Returns the path and the parameter names.
fn convert_path(path: &str) -> (String, Vec<String>) {
    let mut names = Vec::new();
    let segments: Vec<String> = path
        .split('/')
        .map(|seg| {
            if let Some(name) = seg.strip_prefix(':').filter(|n| !n.is_empty()) {
                push_unique(&mut names, name);
                return format!("{{{name}}}");
            }
            let mut out = String::new();
            let mut rest = seg;
            while let Some(i) = rest.find("{{") {
                let Some(j) = rest[i..].find("}}") else { break };
                let name = rest[i + 2..i + j].trim();
                out.push_str(&rest[..i]);
                out.push_str(&format!("{{{name}}}"));
                push_unique(&mut names, name);
                rest = &rest[i + j + 2..];
            }
            out.push_str(rest);
            out
        })
        .collect();
    (segments.join("/"), names)
}

fn push_unique(v: &mut Vec<String>, s: &str) {
    if !v.iter().any(|x| x == s) {
        v.push(s.to_string());
    }
}

/// Servers for a base. A plain `{{var}}` becomes one server per environment
/// that sets it to a plain value, else the collection's value, else a templated
/// `{var}` server. Secret variables are never read. Placeholders inside a
/// literal base (`https://{{host}}`) become server variables.
fn servers(c: &Collection, base: &str) -> Vec<Value> {
    if base.is_empty() {
        return Vec::new();
    }
    let (converted, names) = convert_path(base);
    let single = names.len() == 1 && base.trim() == format!("{{{{{}}}}}", names[0]).as_str();
    if single && !names[0].starts_with("secret.") {
        let var = &names[0];
        let mut out: Vec<Value> = Vec::new();
        for e in &c.environments {
            let Ok(env) = c.environment(&e.id) else { continue };
            if let Some(v) = env.vars.get(var).filter(|v| !v.secret && literal(&v.value)) {
                let url = v.value.trim_end_matches('/');
                if !out.iter().any(|s| s["url"] == url) {
                    out.push(json!({ "url": url, "description": e.name }));
                }
            }
        }
        if out.is_empty() {
            if let Some(v) = c.manifest.vars.get(var).filter(|v| literal(v)) {
                out.push(json!({ "url": v.trim_end_matches('/') }));
            }
        }
        if !out.is_empty() {
            return out;
        }
        return vec![json!({ "url": format!("{{{var}}}"), "variables": { var.clone(): { "default": "http://localhost" } } })];
    }
    if names.is_empty() {
        return vec![json!({ "url": base.trim_end_matches('/') })];
    }
    let mut vars = Map::new();
    for n in &names {
        let default = if n.starts_with("secret.") { None } else { plain_value(c, n) };
        vars.insert(n.clone(), json!({ "default": default.unwrap_or_default() }));
    }
    vec![json!({ "url": converted.trim_end_matches('/'), "variables": vars })]
}

fn plain_value(c: &Collection, var: &str) -> Option<String> {
    for e in &c.environments {
        if let Some(v) = c.environment(&e.id).ok().and_then(|env| env.vars.get(var).cloned()) {
            if !v.secret && literal(&v.value) {
                return Some(v.value);
            }
        }
    }
    c.manifest.vars.get(var).filter(|v| literal(v)).cloned()
}

// ---------------------------------------------------------------- operation

fn file_stem(file: &str) -> &str {
    [".ws.yaml", ".gql.yaml", ".yaml", ".yml"].iter().find_map(|s| file.strip_suffix(s)).unwrap_or(file)
}

/// `get-user-by-id` -> `getUserById`.
fn camel(s: &str) -> String {
    let mut out = String::new();
    for (i, part) in s.split(|c: char| !c.is_ascii_alphanumeric()).filter(|p| !p.is_empty()).enumerate() {
        let mut chars = part.chars();
        let first = chars.next().unwrap();
        if i == 0 {
            out.extend(first.to_lowercase());
        } else {
            out.extend(first.to_uppercase());
        }
        out.push_str(chars.as_str());
    }
    out
}

fn string_schema() -> Value {
    json!({ "type": "string" })
}

fn param(name: &str, place: &str, required: bool, example: &str, description: Option<&String>) -> Value {
    let mut p = Map::new();
    p.insert("name".into(), Value::String(name.to_string()));
    p.insert("in".into(), Value::String(place.to_string()));
    if let Some(d) = description {
        p.insert("description".into(), Value::String(d.clone()));
    }
    p.insert("required".into(), Value::Bool(required));
    p.insert("schema".into(), string_schema());
    if !example.is_empty() {
        p.insert("example".into(), Value::String(example.to_string()));
    }
    Value::Object(p)
}

fn parameters(req: &Request, path_names: &[String], headers: &[KeyValue]) -> Vec<Value> {
    let mut out = Vec::new();
    for name in path_names {
        let example = req.params.path.get(name).map(String::as_str).unwrap_or("");
        out.push(param(name, "path", true, example, None));
    }
    let mut query = req.params.query.clone();
    if query.is_empty() {
        if let Some((_, q)) = req.url.split('#').next().unwrap_or("").split_once('?') {
            for pair in q.split('&').filter(|p| !p.is_empty()) {
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                query.push(KeyValue::new(k, v));
            }
        }
    }
    let mut seen: Vec<String> = Vec::new();
    for q in query.iter().filter(|q| !q.name.is_empty()) {
        if seen.contains(&q.name) {
            continue;
        }
        seen.push(q.name.clone());
        out.push(param(&q.name, "query", q.enabled, &q.value, q.description.as_ref()));
    }
    for h in headers {
        if h.name.is_empty() || SKIP_HEADERS.contains(&h.name.to_ascii_lowercase().as_str()) {
            continue;
        }
        out.push(param(&h.name, "header", h.enabled, &h.value, h.description.as_ref()));
    }
    out
}

fn responses(req: &Request, headers: &[KeyValue]) -> Value {
    let code = req
        .assert
        .iter()
        .filter(|a| a.enabled && a.on == AssertTarget::Status)
        .find_map(|a| match a.equals.as_ref()? {
            Value::Number(n) => n.as_u64(),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        })
        .filter(|c| (100..600).contains(c))
        .unwrap_or(200) as u16;
    let reason = http::StatusCode::from_u16(code).ok().and_then(|s| s.canonical_reason()).unwrap_or("Response");
    let mut r = Map::new();
    r.insert("description".into(), Value::String(reason.to_string()));
    let accept = headers.iter().find(|h| h.enabled && h.name.eq_ignore_ascii_case("accept")).map(|h| h.value.trim());
    if let Some(a) = accept.filter(|a| literal(a) && !a.contains(',') && !a.contains('*')) {
        r.insert("content".into(), json!({ a: {} }));
    }
    json!({ code.to_string(): r })
}

// ---------------------------------------------------------------- bodies

fn content(ct: &str, media: Value) -> Value {
    json!({ "content": { ct: media } })
}

fn request_body(req: &Request, warnings: &mut Vec<String>) -> Option<Value> {
    let b = &req.body;
    match b.kind {
        BodyType::None => None,
        BodyType::Json => {
            let example = parse_json(&b.content);
            let mut media = Map::new();
            if let Some(s) = &req.schema {
                if let Some(r) = s.get("$ref").and_then(Value::as_str).filter(|r| !r.starts_with('#')) {
                    warnings.push(format!("the schema of `{}` points to {r}, which is not bundled", req.name));
                }
                media.insert("schema".into(), s.clone());
            } else if let Some(e) = &example {
                media.insert("schema".into(), infer(e));
            } else if !b.content.trim().is_empty() {
                warnings.push(format!("the body of `{}` is not valid JSON; no schema inferred", req.name));
            }
            match example {
                Some(e) => media.insert("example".into(), e),
                None if !b.content.trim().is_empty() => media.insert("example".into(), Value::String(b.content.clone())),
                None => None,
            };
            Some(content("application/json", Value::Object(media)))
        }
        BodyType::Raw => {
            let ct = b.content_type.as_deref().filter(|c| !c.is_empty()).unwrap_or("text/plain");
            Some(content(ct, json!({ "schema": string_schema(), "example": b.content })))
        }
        BodyType::FormUrlencoded => {
            let mut props = Map::new();
            let mut example = Map::new();
            for f in b.form.iter().filter(|f| !f.name.is_empty()) {
                props.insert(f.name.clone(), string_schema());
                if f.enabled {
                    example.insert(f.name.clone(), Value::String(f.value.clone()));
                }
            }
            Some(content(
                "application/x-www-form-urlencoded",
                json!({ "schema": { "type": "object", "properties": props }, "example": example }),
            ))
        }
        BodyType::Multipart => {
            let mut props = Map::new();
            for p in b.multipart.iter().filter(|p| !p.name.is_empty()) {
                let s = if p.file.is_some() { json!({ "type": "string", "format": "binary" }) } else { string_schema() };
                props.insert(p.name.clone(), s);
            }
            Some(content("multipart/form-data", json!({ "schema": { "type": "object", "properties": props } })))
        }
        BodyType::Binary => Some(content(
            "application/octet-stream",
            json!({ "schema": { "type": "string", "format": "binary" } }),
        )),
    }
}

fn graphql_body(req: &Request) -> Value {
    let g = req.graphql.clone().unwrap_or_default();
    let mut example = Map::new();
    example.insert("query".into(), Value::String(g.query));
    if !g.variables.trim().is_empty() {
        let v = parse_json(&g.variables).unwrap_or(Value::String(g.variables.clone()));
        example.insert("variables".into(), v);
    }
    if let Some(n) = g.operation_name.filter(|n| !n.is_empty()) {
        example.insert("operationName".into(), Value::String(n));
    }
    content(
        "application/json",
        json!({
            "schema": {
                "type": "object",
                "required": ["query"],
                "properties": {
                    "query": { "type": "string" },
                    "variables": { "type": "object" },
                    "operationName": { "type": "string" }
                }
            },
            "example": example
        }),
    )
}

/// Parses a body with comments and bare `{{var}}` placeholders, which are
/// kept as strings.
fn parse_json(src: &str) -> Option<Value> {
    let text = strip_json_comments(src);
    serde_json::from_str(&text).ok().or_else(|| serde_json::from_str(&quote_placeholders(&text)).ok())
}

fn quote_placeholders(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut in_str = false;
    let mut chars = src.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if in_str {
            out.push(c);
            if c == '\\' {
                if let Some((_, n)) = chars.next() {
                    out.push(n);
                }
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        if c == '"' {
            in_str = true;
        } else if src[i..].starts_with("{{") {
            if let Some(j) = src[i..].find("}}") {
                out.push('"');
                out.push_str(&src[i..i + j + 2]);
                out.push('"');
                while chars.peek().is_some_and(|(k, _)| *k < i + j + 2) {
                    chars.next();
                }
                continue;
            }
        }
        out.push(c);
    }
    out
}

fn infer(v: &Value) -> Value {
    match v {
        Value::Null => json!({ "type": "null" }),
        Value::Bool(_) => json!({ "type": "boolean" }),
        Value::Number(n) if n.is_i64() || n.is_u64() => json!({ "type": "integer" }),
        Value::Number(_) => json!({ "type": "number" }),
        Value::String(_) => string_schema(),
        Value::Array(a) => match a.first() {
            Some(first) => json!({ "type": "array", "items": infer(first) }),
            None => json!({ "type": "array" }),
        },
        Value::Object(o) => {
            let props: Map<String, Value> = o.iter().map(|(k, v)| (k.clone(), infer(v))).collect();
            json!({ "type": "object", "properties": props })
        }
    }
}

// ---------------------------------------------------------------- security

#[derive(Default)]
struct Schemes {
    map: Map<String, Value>,
}

impl Schemes {
    /// Security requirement for an auth, registering its scheme. `None` for
    /// no auth and for types OpenAPI cannot express.
    fn requirement(&mut self, auth: &Auth, warnings: &mut Vec<String>) -> Option<Value> {
        let Auth::Config(cfg) = auth else { return None };
        match scheme(cfg) {
            Ok((base, scheme, scopes)) => {
                let name = self.add(base, scheme);
                Some(json!({ name: scopes }))
            }
            Err(w) => {
                warnings.push(w);
                None
            }
        }
    }

    fn add(&mut self, base: &str, scheme: Value) -> String {
        let mut name = base.to_string();
        let mut n = 2;
        loop {
            match self.map.get(&name) {
                None => {
                    self.map.insert(name.clone(), scheme);
                    return name;
                }
                Some(s) if *s == scheme => return name,
                Some(_) => {
                    name = format!("{base}{n}");
                    n += 1;
                }
            }
        }
    }
}

fn scheme(cfg: &AuthConfig) -> std::result::Result<(&'static str, Value, Vec<String>), String> {
    let s = |k: &str| cfg.string(k).trim().to_string();
    match cfg.kind.as_str() {
        "basic" => Ok(("basicAuth", json!({ "type": "http", "scheme": "basic" }), vec![])),
        "digest" => Ok(("digestAuth", json!({ "type": "http", "scheme": "digest" }), vec![])),
        "bearer" => Ok(("bearerAuth", json!({ "type": "http", "scheme": "bearer" }), vec![])),
        "apikey" => {
            let key = s("key");
            if key.is_empty() {
                return Err("API key auth without a key name is left out".into());
            }
            let place = match s("in").as_str() {
                "query" => "query",
                "cookie" => "cookie",
                _ => "header",
            };
            Ok(("apiKeyAuth", json!({ "type": "apiKey", "name": key, "in": place }), vec![]))
        }
        "oauth2" | "oidc" => {
            let scopes: Vec<String> = s("scopes").split([' ', ',']).filter(|x| !x.is_empty()).map(str::to_string).collect();
            let issuer = s("issuer");
            let discovery = literal(&issuer).then(|| {
                let url = format!("{}/.well-known/openid-configuration", issuer.trim_end_matches('/'));
                ("openId", json!({ "type": "openIdConnect", "openIdConnectUrl": url }), scopes.clone())
            });
            let flows = oauth_flows(cfg, &scopes).map(|f| ("oauth2", json!({ "type": "oauth2", "flows": f }), scopes.clone()));
            let picked = if cfg.kind == "oidc" { discovery.or(flows) } else { flows.or(discovery) };
            picked.ok_or_else(|| {
                format!("{} auth needs literal token URLs or an issuer to be exported; left out", cfg.kind.to_uppercase())
            })
        }
        other => Err(format!("auth type `{other}` has no OpenAPI security scheme; left out")),
    }
}

fn oauth_flows(cfg: &AuthConfig, scopes: &[String]) -> Option<Value> {
    let url = |k: &str| Some(cfg.string(k).trim().to_string()).filter(|u| literal(u));
    let scope_map: Map<String, Value> = scopes.iter().map(|s| (s.clone(), Value::String(String::new()))).collect();
    match cfg.str("grant").unwrap_or("authorization_code") {
        "client_credentials" => Some(json!({ "clientCredentials": { "tokenUrl": url("token_url")?, "scopes": scope_map } })),
        "password" => Some(json!({ "password": { "tokenUrl": url("token_url")?, "scopes": scope_map } })),
        "device_code" => None,
        _ => Some(json!({
            "authorizationCode": {
                "authorizationUrl": url("authorize_url")?,
                "tokenUrl": url("token_url")?,
                "scopes": scope_map
            }
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("knock-openapi-{}", uuid::Uuid::new_v4()))
    }

    fn http(name: &str, method: &str, url: &str) -> Request {
        Request { name: name.into(), method: Some(method.into()), url: url.into(), ..Default::default() }
    }

    fn export(c: &Collection) -> OpenApiExport {
        let c = Collection::open(&c.root).unwrap();
        export_openapi(&c, "").unwrap()
    }

    #[test]
    fn paths_and_parameters() {
        let dir = tmp();
        let c = Collection::create(&dir, "Pets").unwrap();
        let folder = c.create_folder("", "Pets").unwrap();
        let mut req = http("Get pet", "GET", "{{baseUrl}}/pets/:petId/toys/{{toyId}}?verbose=1");
        req.params.query = vec![KeyValue::new("verbose", "1"), KeyValue { enabled: false, ..KeyValue::new("page", "2") }];
        req.params.path.insert("petId".into(), "7".into());
        req.headers = vec![
            KeyValue::new("X-Trace", "abc"),
            KeyValue::new("Accept", "application/json"),
            KeyValue::new("Authorization", "Bearer x"),
        ];
        req.docs = Some("Fetches a pet.".into());
        req.assert = vec![AssertRule { on: AssertTarget::Status, equals: Some(json!(201)), ..Default::default() }];
        let id = c.create_request(&folder, &req).unwrap();

        let out = export(&c);
        let d = &out.doc;
        assert_eq!(d["openapi"], "3.1.0");
        assert_eq!(d["info"]["title"], "Pets");
        assert_eq!(d["servers"][0]["url"], "http://localhost:8080");
        assert_eq!(d["servers"][0]["description"], "local");
        let op = &d["paths"]["/pets/{petId}/toys/{toyId}"]["get"];
        assert_eq!(op["summary"], "Get pet");
        assert_eq!(op["description"], "Fetches a pet.");
        assert_eq!(op["tags"], json!(["Pets"]));
        assert_eq!(op["operationId"], camel(file_stem(split_id(&id).1)));
        let p = op["parameters"].as_array().unwrap();
        let names: Vec<_> = p.iter().map(|x| (x["name"].as_str().unwrap(), x["in"].as_str().unwrap())).collect();
        assert_eq!(names, [("petId", "path"), ("toyId", "path"), ("verbose", "query"), ("page", "query"), ("X-Trace", "header")]);
        assert_eq!(p[0]["example"], "7");
        assert_eq!(p[0]["required"], true);
        assert_eq!(p[2]["required"], true);
        assert_eq!(p[3]["required"], false);
        assert_eq!(op["responses"]["201"]["description"], "Created");
        assert!(op["responses"]["201"]["content"].get("application/json").is_some());
        assert!(out.to_yaml().unwrap().contains("/pets/{petId}/toys/{toyId}:"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn helpers() {
        assert_eq!(camel("get-user-by-id"), "getUserById");
        assert_eq!(file_stem("list.gql.yaml"), "list");
        assert_eq!(split_url("{{host}}:8080/api/x"), ("{{host}}:8080".into(), "/api/x".into()));
        assert_eq!(split_url("https://a.example.com"), ("https://a.example.com".into(), "/".into()));
        assert_eq!(convert_path("/v{{ver}}/users/:id"), ("/v{ver}/users/{id}".into(), vec!["ver".into(), "id".into()]));
    }

    #[test]
    fn json_body_schema() {
        let dir = tmp();
        let c = Collection::create(&dir, "Users").unwrap();
        let mut inferred = http("Create user", "POST", "{{baseUrl}}/users");
        inferred.body = Body {
            kind: BodyType::Json,
            content: r#"{ "name": "{{userName}}", "age": {{age}}, "score": 1.5, "tags": ["a"], "address": { "zip": 12345, "main": true } }"#.into(),
            ..Default::default()
        };
        c.create_request("", &inferred).unwrap();
        let mut explicit = http("Update user", "PUT", "{{baseUrl}}/users/:id");
        explicit.body = Body { kind: BodyType::Json, content: r#"{"name":"x"}"#.into(), ..Default::default() };
        explicit.schema = Some(json!({ "type": "object", "required": ["name"], "properties": { "name": { "type": "string", "minLength": 1 } } }));
        c.create_request("", &explicit).unwrap();

        let d = export(&c).doc;
        let media = &d["paths"]["/users"]["post"]["requestBody"]["content"]["application/json"];
        let s = &media["schema"];
        assert_eq!(s["type"], "object");
        assert_eq!(s["properties"]["name"]["type"], "string");
        assert_eq!(s["properties"]["age"]["type"], "string");
        assert_eq!(s["properties"]["score"]["type"], "number");
        assert_eq!(s["properties"]["tags"], json!({ "type": "array", "items": { "type": "string" } }));
        assert_eq!(s["properties"]["address"]["properties"]["zip"]["type"], "integer");
        assert_eq!(s["properties"]["address"]["properties"]["main"]["type"], "boolean");
        assert_eq!(media["example"]["name"], "{{userName}}");
        assert_eq!(media["example"]["age"], "{{age}}");

        let media = &d["paths"]["/users/{id}"]["put"]["requestBody"]["content"]["application/json"];
        assert_eq!(media["schema"]["required"], json!(["name"]));
        assert_eq!(media["schema"]["properties"]["name"]["minLength"], 1);
        assert_eq!(media["example"], json!({ "name": "x" }));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn other_bodies_and_graphql() {
        let dir = tmp();
        let c = Collection::create(&dir, "Bodies").unwrap();
        let mut form = http("Login", "POST", "{{baseUrl}}/login");
        form.body = Body { kind: BodyType::FormUrlencoded, form: vec![KeyValue::new("user", "a")], ..Default::default() };
        c.create_request("", &form).unwrap();
        let mut raw = http("Upload xml", "POST", "{{baseUrl}}/xml");
        raw.body = Body { kind: BodyType::Raw, content: "<a/>".into(), content_type: Some("application/xml".into()), ..Default::default() };
        c.create_request("", &raw).unwrap();
        let mut gql = Request { name: "Query".into(), kind: RequestKind::Graphql, url: "{{baseUrl}}/graphql".into(), ..Default::default() };
        gql.graphql = Some(GraphqlSpec { query: "{ me { id } }".into(), variables: r#"{"a":1}"#.into(), operation_name: None });
        c.create_request("", &gql).unwrap();
        let ws = Request { name: "Socket".into(), kind: RequestKind::Ws, url: "wss://x/ws".into(), ..Default::default() };
        c.create_request("", &ws).unwrap();

        let out = export(&c);
        let p = &out.doc["paths"];
        assert_eq!(p["/login"]["post"]["requestBody"]["content"]["application/x-www-form-urlencoded"]["example"]["user"], "a");
        assert_eq!(p["/xml"]["post"]["requestBody"]["content"]["application/xml"]["example"], "<a/>");
        let g = &p["/graphql"]["post"]["requestBody"]["content"]["application/json"]["example"];
        assert_eq!(g["query"], "{ me { id } }");
        assert_eq!(g["variables"]["a"], 1);
        assert!(p.get("/ws").is_none());
        assert!(out.warnings.iter().any(|w| w.contains("Socket")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn auth_to_security_schemes() {
        let dir = tmp();
        let c = Collection::create(&dir, "Auth").unwrap();
        let mut m = c.manifest.clone();
        m.auth = Auth::Config(AuthConfig { kind: "bearer".into(), fields: [("token".to_string(), json!("{{secret.token}}"))].into_iter().collect() });
        c.save_manifest(&m).unwrap();
        let folder = c.create_folder("", "Admin").unwrap();
        let mut meta = c.folder_meta(&folder).unwrap();
        meta.auth = Auth::Config(AuthConfig {
            kind: "apikey".into(),
            fields: [("key".to_string(), json!("X-Api-Key")), ("value".to_string(), json!("{{secret.key}}")), ("in".to_string(), json!("header"))]
                .into_iter()
                .collect(),
        });
        c.save_folder_meta(&folder, &meta).unwrap();
        c.create_request(&folder, &http("Stats", "GET", "{{baseUrl}}/admin/stats")).unwrap();
        c.create_request("", &http("Me", "GET", "{{baseUrl}}/me")).unwrap();
        let mut public = http("Health", "GET", "{{baseUrl}}/health");
        public.auth = Auth::None;
        c.create_request("", &public).unwrap();
        let mut oidc = http("Profile", "GET", "{{baseUrl}}/profile");
        oidc.auth = Auth::Config(AuthConfig {
            kind: "oidc".into(),
            fields: [("issuer".to_string(), json!("https://id.example.com/")), ("scopes".to_string(), json!("openid profile"))].into_iter().collect(),
        });
        c.create_request("", &oidc).unwrap();
        let mut cc = http("Report", "GET", "{{baseUrl}}/report");
        cc.auth = Auth::Config(AuthConfig {
            kind: "oauth2".into(),
            fields: [("grant".to_string(), json!("client_credentials")), ("token_url".to_string(), json!("https://id.example.com/token")), ("scopes".to_string(), json!("read"))]
                .into_iter()
                .collect(),
        });
        c.create_request("", &cc).unwrap();
        let mut aws = http("Bucket", "GET", "{{baseUrl}}/bucket");
        aws.auth = Auth::Config(AuthConfig { kind: "awsv4".into(), ..Default::default() });
        c.create_request("", &aws).unwrap();

        let out = export(&c);
        let d = &out.doc;
        let s = &d["components"]["securitySchemes"];
        assert_eq!(s["bearerAuth"], json!({ "type": "http", "scheme": "bearer" }));
        assert_eq!(s["apiKeyAuth"], json!({ "type": "apiKey", "name": "X-Api-Key", "in": "header" }));
        assert_eq!(s["openId"]["openIdConnectUrl"], "https://id.example.com/.well-known/openid-configuration");
        assert_eq!(s["oauth2"]["flows"]["clientCredentials"]["tokenUrl"], "https://id.example.com/token");
        assert_eq!(d["security"], json!([{ "bearerAuth": [] }]));
        let p = &d["paths"];
        assert!(p["/me"]["get"].get("security").is_none());
        assert_eq!(p["/admin/stats"]["get"]["security"], json!([{ "apiKeyAuth": [] }]));
        assert_eq!(p["/health"]["get"]["security"], json!([]));
        assert_eq!(p["/profile"]["get"]["security"], json!([{ "openId": ["openid", "profile"] }]));
        assert_eq!(p["/report"]["get"]["security"], json!([{ "oauth2": ["read"] }]));
        assert!(out.warnings.iter().any(|w| w.contains("awsv4")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn duplicate_path_and_method() {
        let dir = tmp();
        let c = Collection::create(&dir, "Dups").unwrap();
        c.create_request("", &http("List users", "GET", "{{baseUrl}}/users")).unwrap();
        c.create_request("", &http("List users again", "GET", "{{baseUrl}}/users?page=2")).unwrap();
        c.create_request("", &http("Create user", "POST", "{{baseUrl}}/users")).unwrap();

        let out = export(&c);
        let item = &out.doc["paths"]["/users"];
        assert_eq!(item["get"]["summary"], "List users");
        assert_eq!(item["post"]["summary"], "Create user");
        assert_eq!(out.warnings.len(), 1);
        assert!(out.warnings[0].starts_with("GET /users"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn secrets_stay_placeholders() {
        let dir = tmp();
        let c = Collection::create(&dir, "Secrets").unwrap();
        let mut env = c.environment("local").unwrap();
        env.vars.insert("apiHost".into(), EnvVar { value: String::new(), secret: true, description: None });
        c.save_environment("local", &env).unwrap();
        let mut sf = c.secrets_file("local").unwrap();
        sf.vars.insert("token".into(), "hunter2".into());
        sf.vars.insert("apiHost".into(), "https://hidden.example.com".into());
        c.save_secrets_file("local", &sf).unwrap();
        let mut req = http("Secret", "POST", "{{apiHost}}/things");
        req.headers = vec![KeyValue::new("X-Token", "{{secret.token}}")];
        req.body = Body { kind: BodyType::Json, content: r#"{"password":"{{secret.token}}"}"#.into(), ..Default::default() };
        c.create_request("", &req).unwrap();

        let out = export(&c);
        let text = out.to_yaml().unwrap() + &out.to_json().unwrap();
        assert!(text.contains("{{secret.token}}"));
        assert!(!text.contains("hunter2"));
        assert!(!text.contains("hidden.example.com"));
        assert_eq!(out.doc["servers"][0]["url"], "{apiHost}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn imports_again() {
        let a_dir = tmp();
        let b_dir = tmp();
        crate::import::postman::import_postman(crate::import::postman::tests_sample(), &a_dir).unwrap();
        let a = Collection::open(&a_dir).unwrap();
        let out = export_openapi(&a, "").unwrap();
        let yaml = out.to_yaml().unwrap();
        assert!(!yaml.contains("hunter2"));
        let rep = crate::import::openapi::import_openapi(&yaml, &b_dir).unwrap();
        let ops: usize = out.doc["paths"].as_object().unwrap().values().map(|p| p.as_object().unwrap().keys().filter(|k| METHODS.contains(&k.as_str())).count()).sum();
        assert_eq!(rep.requests, ops);
        std::fs::remove_dir_all(a_dir).unwrap();
        std::fs::remove_dir_all(b_dir).unwrap();
    }

    #[test]
    fn folder_export() {
        let dir = tmp();
        let c = Collection::create(&dir, "Shop").unwrap();
        let f = c.create_folder("", "Orders").unwrap();
        c.create_request(&f, &http("List orders", "GET", "https://shop.example.com/orders")).unwrap();
        c.create_request("", &http("Other", "GET", "https://shop.example.com/other")).unwrap();
        let c = Collection::open(&dir).unwrap();
        let d = export_openapi(&c, &f).unwrap().doc;
        assert_eq!(d["info"]["title"], "Shop / Orders");
        assert_eq!(d["servers"][0]["url"], "https://shop.example.com");
        assert!(d["paths"].get("/orders").is_some());
        assert!(d["paths"].get("/other").is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
