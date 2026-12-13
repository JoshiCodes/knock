//! Turns a stored request plus its context into a concrete, fully resolved
//! request. Nothing here touches the network.

use crate::collection::Collection;
use crate::model::*;
use crate::vars::{Layer, OauthLookup, Resolver, Scope, SecretLookup};
use anyhow::{bail, Context, Result};
use indexmap::IndexMap;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthOrigin {
    Request,
    Folder,
    Collection,
}

#[derive(Debug, Clone, Serialize)]
pub struct EffectiveAuth {
    pub auth: Auth,
    pub origin: AuthOrigin,
    /// Folder id or request id the auth was defined on.
    pub source: String,
}

/// Everything needed to resolve and send one request of a collection.
#[derive(Clone)]
pub struct RequestContext {
    pub resolver: Resolver,
    pub auth: EffectiveAuth,
    /// Inherited headers, collection first, then folders, root to leaf.
    pub inherited_headers: Vec<KeyValue>,
    pub root: PathBuf,
    pub collection_settings: CollectionSettings,
    pub collection_id: String,
    pub env: Option<String>,
    /// Cookie jar for this request, from the collection setting and the
    /// closest folder that sets one; None means no cookies.
    pub jar: Option<String>,
}

pub struct ContextInput<'a> {
    pub collection: &'a Collection,
    pub request_id: &'a str,
    pub request: &'a Request,
    pub env: Option<&'a str>,
    pub runtime: IndexMap<String, String>,
    pub globals: IndexMap<String, String>,
    pub secrets: Arc<dyn SecretLookup>,
    pub oauth: Option<Arc<dyn OauthLookup>>,
}

impl RequestContext {
    pub fn build(input: ContextInput<'_>) -> Result<Self> {
        let c = input.collection;
        let ancestors = c.ancestors(input.request_id)?;
        let mut layers = vec![
            Layer::new(Scope::Runtime, "runtime", input.runtime),
            Layer::new(Scope::Request, input.request_id, input.request.vars.clone()),
        ];
        for (id, meta) in ancestors.iter().rev() {
            layers.push(Layer::new(Scope::Folder, format!("{id}/folder.yaml"), meta.vars.clone()));
        }
        if let Some(env_id) = input.env {
            let env = c.environment(env_id).with_context(|| format!("environment '{env_id}'"))?;
            let file = c.secrets_file(env_id).unwrap_or_default();
            let mut layer = Layer::new(Scope::Environment, env_id, IndexMap::new());
            for (k, v) in env.vars {
                if v.secret {
                    layer.secret.insert(k.clone());
                    layer.vars.insert(k.clone(), file.vars.get(&k).cloned().unwrap_or_default());
                } else {
                    layer.vars.insert(k, v.value);
                }
            }
            layers.push(layer);
        }
        layers.push(Layer::new(Scope::Collection, "knock.yaml", c.manifest.vars.clone()));
        layers.push(Layer::new(Scope::Global, "global", input.globals));

        let mut resolver = Resolver::new(layers, input.secrets);
        if let Some(o) = input.oauth {
            resolver = resolver.with_oauth(o);
        }

        let auth = effective_auth(c, input.request_id, &input.request.auth, &ancestors);
        let jar = cookie_jar(&c.manifest.id, c.manifest.settings.cookies, &ancestors);
        let mut inherited_headers = c.manifest.headers.clone();
        for (_, meta) in &ancestors {
            inherited_headers.extend(meta.headers.iter().cloned());
        }
        Ok(Self {
            resolver,
            auth,
            inherited_headers,
            root: c.root.clone(),
            collection_settings: c.manifest.settings.clone(),
            collection_id: c.manifest.id.clone(),
            env: input.env.map(str::to_string),
            jar,
        })
    }

    /// A context for a request that is not part of a collection (CLI one-offs,
    /// pasted cURL, history replays).
    pub fn standalone(request: &Request, root: PathBuf) -> Self {
        Self {
            resolver: Resolver::new(
                vec![Layer::new(Scope::Request, "request", request.vars.clone())],
                Arc::new(crate::vars::NoSecrets),
            ),
            auth: EffectiveAuth {
                auth: match &request.auth {
                    Auth::Inherit => Auth::None,
                    a => a.clone(),
                },
                origin: AuthOrigin::Request,
                source: "request".into(),
            },
            inherited_headers: Vec::new(),
            root,
            collection_settings: CollectionSettings::default(),
            collection_id: String::new(),
            env: None,
            jar: None,
        }
    }
}

/// The jar id a request uses: the collection id, or `<collection>/<folder>`
/// for a folder with a jar of its own.
pub fn cookie_jar(collection_id: &str, collection_cookies: bool, ancestors: &[(String, FolderMeta)]) -> Option<String> {
    if collection_id.is_empty() {
        return None;
    }
    let mut jar = collection_cookies.then(|| collection_id.to_string());
    for (id, meta) in ancestors {
        match meta.cookies {
            Some(CookieJarMode::Own) => jar = Some(format!("{collection_id}/{id}")),
            Some(CookieJarMode::Off) => jar = None,
            None => {}
        }
    }
    jar
}

pub fn effective_auth(
    c: &Collection,
    request_id: &str,
    own: &Auth,
    ancestors: &[(String, FolderMeta)],
) -> EffectiveAuth {
    if !own.is_inherit() {
        return EffectiveAuth {
            auth: own.clone(),
            origin: AuthOrigin::Request,
            source: request_id.to_string(),
        };
    }
    for (id, meta) in ancestors.iter().rev() {
        if !meta.auth.is_inherit() {
            return EffectiveAuth {
                auth: meta.auth.clone(),
                origin: AuthOrigin::Folder,
                source: id.clone(),
            };
        }
    }
    EffectiveAuth {
        auth: match &c.manifest.auth {
            Auth::Inherit => Auth::None,
            a => a.clone(),
        },
        origin: AuthOrigin::Collection,
        source: "knock.yaml".into(),
    }
}

// ---------------------------------------------------------------- prepared

#[derive(Debug, Clone, Serialize)]
pub struct Prepared {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: PreparedBody,
    pub settings: RequestSettings,
    /// Variables referenced but not defined anywhere.
    pub missing: Vec<String>,
    pub cycles: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PreparedBody {
    None,
    Bytes {
        #[serde(skip)]
        data: Vec<u8>,
        preview: String,
    },
    Multipart { parts: Vec<PreparedPart> },
}

#[derive(Debug, Clone, Serialize)]
pub struct PreparedPart {
    pub name: String,
    pub value: Option<String>,
    pub file: Option<PathBuf>,
    pub content_type: Option<String>,
}

impl Prepared {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .rev()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn set_header(&mut self, name: &str, value: impl Into<String>) {
        self.headers.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
        self.headers.push((name.to_string(), value.into()));
    }

    pub fn body_bytes(&self) -> &[u8] {
        match &self.body {
            PreparedBody::Bytes { data, .. } => data,
            _ => &[],
        }
    }

    pub fn add_query(&mut self, name: &str, value: &str) -> Result<()> {
        let mut u = url::Url::parse(&self.url)?;
        u.query_pairs_mut().append_pair(name, value);
        self.url = u.to_string();
        Ok(())
    }
}

pub fn prepare(req: &Request, ctx: &RequestContext) -> Result<Prepared> {
    let r = &ctx.resolver;
    let mut missing = Vec::new();
    let mut cycles = Vec::new();
    let mut res = |s: &str| {
        let x = r.resolve(s);
        missing.extend(x.missing);
        cycles.extend(x.cycles);
        x.value
    };

    let method = res(req.method()).trim().to_uppercase();
    if method.is_empty() {
        bail!("method is empty");
    }

    let mut url = res(req.url.trim());
    if let Some(start) = url.find("{{") {
        let name = url[start + 2..].split("}}").next().unwrap_or("").trim().to_string();
        bail!("the URL uses {{{{{name}}}}}, which is not defined in any scope. Pick an environment or define the variable");
    }
    let path_params: IndexMap<String, String> =
        req.params.path.iter().map(|(k, v)| (k.clone(), res(v))).collect();
    url = substitute_path_params(&url, &path_params);
    if !url.contains("://") {
        url = format!("http://{url}");
    }
    let parsed = url::Url::parse(&url).with_context(|| format!("invalid URL '{url}'"))?;
    url = parsed.to_string();

    // Inherited headers: a deeper level replaces a shallower one by name.
    // Request headers then replace inherited ones by name, but several request
    // headers with the same name are all sent.
    let mut headers: Vec<(String, String)> = Vec::new();
    for h in ctx.inherited_headers.iter().filter(|h| h.enabled && !h.name.trim().is_empty()) {
        let name = res(h.name.trim());
        let value = res(&h.value);
        headers.retain(|(k, _)| !k.eq_ignore_ascii_case(&name));
        headers.push((name, value));
    }
    let own: Vec<(String, String)> = req
        .headers
        .iter()
        .filter(|h| h.enabled && !h.name.trim().is_empty())
        .map(|h| (res(h.name.trim()), res(&h.value)))
        .collect();
    headers.retain(|(k, _)| !own.iter().any(|(n, _)| n.eq_ignore_ascii_case(k)));
    headers.extend(own);

    let has = |hs: &Vec<(String, String)>, n: &str| hs.iter().any(|(k, _)| k.eq_ignore_ascii_case(n));
    let body = match req.kind {
        RequestKind::Graphql => {
            let g = req.graphql.clone().unwrap_or_default();
            let vars_text = res(&g.variables);
            let variables: serde_json::Value = if vars_text.trim().is_empty() {
                serde_json::Value::Null
            } else {
                serde_json::from_str(&strip_json_comments(&vars_text))
                    .context("GraphQL variables are not valid JSON")?
            };
            let mut payload = serde_json::json!({ "query": res(&g.query) });
            if !variables.is_null() {
                payload["variables"] = variables;
            }
            if let Some(op) = g.operation_name.filter(|s| !s.is_empty()) {
                payload["operationName"] = serde_json::Value::String(op);
            }
            if !has(&headers, "content-type") {
                headers.push(("Content-Type".into(), "application/json".into()));
            }
            bytes_body(serde_json::to_vec(&payload)?)
        }
        _ => match req.body.kind {
            BodyType::None => PreparedBody::None,
            BodyType::Json => {
                let mut text = res(&req.body.content);
                if req.body.jsonc {
                    text = strip_json_comments(&text);
                }
                if !has(&headers, "content-type") {
                    headers.push(("Content-Type".into(), "application/json".into()));
                }
                bytes_body(text.into_bytes())
            }
            BodyType::Raw => {
                if !has(&headers, "content-type") {
                    let ct = req.body.content_type.clone().unwrap_or_else(|| "text/plain".into());
                    headers.push(("Content-Type".into(), ct));
                }
                bytes_body(res(&req.body.content).into_bytes())
            }
            BodyType::FormUrlencoded => {
                let mut ser = url::form_urlencoded::Serializer::new(String::new());
                for f in req.body.form.iter().filter(|f| f.enabled && !f.name.is_empty()) {
                    ser.append_pair(&res(&f.name), &res(&f.value));
                }
                if !has(&headers, "content-type") {
                    headers.push((
                        "Content-Type".into(),
                        "application/x-www-form-urlencoded".into(),
                    ));
                }
                bytes_body(ser.finish().into_bytes())
            }
            BodyType::Multipart => {
                // Content-Type with boundary is set by the HTTP client.
                headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
                PreparedBody::Multipart {
                    parts: req
                        .body
                        .multipart
                        .iter()
                        .filter(|p| p.enabled && !p.name.is_empty())
                        .map(|p| PreparedPart {
                            name: res(&p.name),
                            value: p.file.is_none().then(|| res(&p.value)),
                            file: p.file.as_ref().map(|f| ctx.root.join(res(f))),
                            content_type: p.content_type.clone(),
                        })
                        .collect(),
                }
            }
            BodyType::Binary => {
                let Some(f) = &req.body.file else { bail!("binary body has no file selected") };
                let path = ctx.root.join(res(f));
                let data = std::fs::read(&path)
                    .with_context(|| format!("reading body file {}", path.display()))?;
                if !has(&headers, "content-type") {
                    headers.push(("Content-Type".into(), "application/octet-stream".into()));
                }
                PreparedBody::Bytes {
                    preview: format!("<{} bytes from {}>", data.len(), path.display()),
                    data,
                }
            }
        },
    };

    missing.sort();
    missing.dedup();
    Ok(Prepared {
        method,
        url,
        headers,
        body,
        settings: req.settings.clone(),
        missing,
        cycles,
    })
}

fn bytes_body(data: Vec<u8>) -> PreparedBody {
    let preview = match std::str::from_utf8(&data) {
        Ok(s) if s.len() <= 64 * 1024 => s.to_string(),
        Ok(s) => format!("{}…", &s[..s.floor_char_boundary_compat(64 * 1024)]),
        Err(_) => format!("<{} bytes binary>", data.len()),
    };
    PreparedBody::Bytes { data, preview }
}

trait FloorBoundary {
    fn floor_char_boundary_compat(&self, i: usize) -> usize;
}
impl FloorBoundary for str {
    fn floor_char_boundary_compat(&self, mut i: usize) -> usize {
        while i > 0 && !self.is_char_boundary(i) {
            i -= 1;
        }
        i
    }
}

/// Replaces `:name` path segments. Ports (`host:8080`) are left alone because
/// only segments after the authority are considered.
pub fn substitute_path_params(url: &str, params: &IndexMap<String, String>) -> String {
    if params.is_empty() {
        return url.to_string();
    }
    let path_start = url
        .find("://")
        .map(|i| i + 3)
        .and_then(|i| url[i..].find('/').map(|j| i + j))
        .unwrap_or(url.len());
    let (head, tail) = url.split_at(path_start);
    let (path, rest) = match tail.find(['?', '#']) {
        Some(i) => tail.split_at(i),
        None => (tail, ""),
    };
    let path = path
        .split('/')
        .map(|seg| match seg.strip_prefix(':') {
            Some(name) if params.contains_key(name) => {
                percent_encoding::utf8_percent_encode(&params[name], SEGMENT).to_string()
            }
            _ => seg.to_string(),
        })
        .collect::<Vec<_>>()
        .join("/");
    format!("{head}{path}{rest}")
}

const SEGMENT: &percent_encoding::AsciiSet = &percent_encoding::CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'/')
    .add(b'%');

/// Path parameter names (`:id`) found in a URL, in order.
pub fn path_param_names(url: &str) -> Vec<String> {
    let start = url
        .find("://")
        .map(|i| i + 3)
        .and_then(|i| url[i..].find('/').map(|j| i + j))
        .unwrap_or(0);
    let path = &url[start..];
    let path = &path[..path.find(['?', '#']).unwrap_or(path.len())];
    path.split('/')
        .filter_map(|s| s.strip_prefix(':'))
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-'))
        .map(str::to_string)
        .collect()
}

/// Removes `//` and `/* */` comments outside strings, plus trailing commas.
pub fn strip_json_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let b: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut in_str = false;
    while i < b.len() {
        let c = b[i];
        if in_str {
            out.push(c);
            if c == '\\' && i + 1 < b.len() {
                out.push(b[i + 1]);
                i += 2;
                continue;
            }
            if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match c {
            '"' => {
                in_str = true;
                out.push(c);
                i += 1;
            }
            '/' if b.get(i + 1) == Some(&'/') => {
                while i < b.len() && b[i] != '\n' {
                    i += 1;
                }
            }
            '/' if b.get(i + 1) == Some(&'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                    i += 1;
                }
                i += 2;
            }
            ',' => {
                let mut j = i + 1;
                while j < b.len() && b[j].is_whitespace() {
                    j += 1;
                }
                // Keep the comma unless the next real token closes a container.
                let mut k = j;
                loop {
                    if b.get(k) == Some(&'/') && b.get(k + 1) == Some(&'/') {
                        while k < b.len() && b[k] != '\n' {
                            k += 1;
                        }
                    } else if b.get(k) == Some(&'/') && b.get(k + 1) == Some(&'*') {
                        k += 2;
                        while k + 1 < b.len() && !(b[k] == '*' && b[k + 1] == '/') {
                            k += 1;
                        }
                        k += 2;
                    } else if b.get(k).is_some_and(|c| c.is_whitespace()) {
                        k += 1;
                    } else {
                        break;
                    }
                }
                if !matches!(b.get(k), Some('}') | Some(']')) {
                    out.push(',');
                }
                i += 1;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_params() {
        let mut p = IndexMap::new();
        p.insert("id".to_string(), "a b".to_string());
        assert_eq!(
            substitute_path_params("http://h:8080/users/:id/x?q=:id", &p),
            "http://h:8080/users/a%20b/x?q=:id"
        );
        assert_eq!(path_param_names("http://h:8080/u/:id/:other?x=:no"), vec!["id", "other"]);
    }

    #[test]
    fn cookie_jar_follows_the_closest_folder() {
        let f = |id: &str, mode: Option<CookieJarMode>| (id.to_string(), FolderMeta { cookies: mode, ..Default::default() });
        assert_eq!(cookie_jar("c", true, &[]), Some("c".into()));
        assert_eq!(cookie_jar("c", false, &[]), None);
        assert_eq!(cookie_jar("c", true, &[f("oidc", Some(CookieJarMode::Off))]), None);
        assert_eq!(cookie_jar("c", true, &[f("web", Some(CookieJarMode::Own)), f("web/admin", None)]), Some("c/web".into()));
        assert_eq!(cookie_jar("c", false, &[f("web", Some(CookieJarMode::Own))]), Some("c/web".into()));
        assert_eq!(cookie_jar("c", true, &[f("web", Some(CookieJarMode::Own)), f("web/x", Some(CookieJarMode::Off))]), None);
    }

    #[test]
    fn jsonc() {
        let s = "{\n // c\n \"a\": \"http://x\", /* b */\n \"b\": [1,2,],\n}";
        let v: serde_json::Value = serde_json::from_str(&strip_json_comments(s)).unwrap();
        assert_eq!(v["a"], "http://x");
        assert_eq!(v["b"][1], 2);
    }

    #[test]
    fn header_override() {
        let req = Request {
            url: "http://x/".into(),
            headers: vec![KeyValue::new("Accept", "text/plain"), KeyValue::new("X-A", "1"), KeyValue::new("X-A", "2")],
            ..Default::default()
        };
        let mut ctx = RequestContext::standalone(&req, PathBuf::from("/tmp"));
        ctx.inherited_headers = vec![KeyValue::new("accept", "application/json"), KeyValue::new("X-Team", "core")];
        let p = prepare(&req, &ctx).unwrap();
        assert_eq!(
            p.headers,
            vec![
                ("X-Team".to_string(), "core".to_string()),
                ("Accept".to_string(), "text/plain".to_string()),
                ("X-A".to_string(), "1".to_string()),
                ("X-A".to_string(), "2".to_string()),
            ]
        );
    }
}
