//! Updating a collection from a newer version of its OpenAPI spec.
//!
//! The spec is imported into a scratch folder and compared with the
//! collection, operation by operation (`GET /pets/{petId}`). What the spec
//! owns is taken over: path, parameters, body schema, docs. What the user
//! owns stays: values already filled in, auth, extract rules, assertions,
//! scripts, settings, names and the place in the tree.

use super::openapi::{self, Origin};
use crate::collection::Collection;
use crate::model::*;
use anyhow::{bail, Context, Result};
use indexmap::IndexMap;
use serde::Serialize;
use serde_yaml_ng::Value as Yaml;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize)]
pub struct OpenapiOp {
    pub id: Option<String>,
    pub name: String,
    pub method: String,
    pub path: String,
    pub folder: String,
    pub changes: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct OpenapiPlan {
    pub source: String,
    pub from_version: Option<String>,
    pub to_version: Option<String>,
    pub added: Vec<OpenapiOp>,
    pub updated: Vec<OpenapiOp>,
    pub removed: Vec<OpenapiOp>,
    pub unchanged: usize,
    pub environments: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct OpenapiInfo {
    pub source: Option<String>,
    pub version: Option<String>,
    pub title: Option<String>,
}

const REMOVED_NOTE: &str = "**No longer in the OpenAPI spec.**";

/// Reads a spec from a file path or an http(s) URL. Relative paths are
/// taken relative to `root` (the collection) when given.
pub async fn load(source: &str, root: Option<&Path>) -> Result<(String, Origin)> {
    let s = source.trim();
    if s.starts_with("http://") || s.starts_with("https://") {
        let url = url::Url::parse(s).with_context(|| format!("{s} is not a valid URL"))?;
        let resp = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()?
            .get(url.clone())
            .header("Accept", "application/yaml, application/json;q=0.9, */*;q=0.5")
            .send()
            .await
            .with_context(|| format!("cannot reach {s}"))?;
        let status = resp.status();
        if !status.is_success() {
            bail!("{s} answered {status}");
        }
        let text = resp.text().await?;
        let base = format!("{}://{}", url.scheme(), url.host_str().unwrap_or("localhost"))
            + &url.port().map(|p| format!(":{p}")).unwrap_or_default();
        return Ok((text, Origin { source: Some(s.to_string()), base: Some(base), base_url: None }));
    }
    let path = expand(s, root);
    let text = std::fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
    Ok((text, Origin { source: Some(s.to_string()), ..Default::default() }))
}

fn expand(s: &str, root: Option<&Path>) -> PathBuf {
    if let Some(rest) = s.strip_prefix("~/") {
        if let Some(h) = std::env::var_os("HOME") {
            return Path::new(&h).join(rest);
        }
    }
    let p = PathBuf::from(s);
    match root {
        Some(r) if p.is_relative() => r.join(p),
        _ => p,
    }
}

/// How the source is written into knock.yaml: URLs as they are, files
/// relative to the collection so the entry works on other machines.
pub fn stored_source(source: &str, root: &Path) -> String {
    let s = source.trim();
    if s.starts_with("http://") || s.starts_with("https://") {
        return s.to_string();
    }
    let abs = expand(s, None);
    let (Ok(file), Ok(root)) = (abs.canonicalize(), root.canonicalize()) else { return s.to_string() };
    relative(&root, &file).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| file.to_string_lossy().into_owned())
}

fn relative(from: &Path, to: &Path) -> Option<PathBuf> {
    let a: Vec<Component> = from.components().collect();
    let b: Vec<Component> = to.components().collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if common == 0 {
        return None;
    }
    let mut out = PathBuf::new();
    for _ in common..a.len() {
        out.push("..");
    }
    for c in &b[common..] {
        out.push(c);
    }
    Some(out)
}

pub fn info(c: &Collection) -> OpenapiInfo {
    let meta = c.manifest.extra.get("openapi");
    let get = |k: &str| meta.and_then(|m| m.get(k)).and_then(Yaml::as_str).map(str::to_string);
    OpenapiInfo { source: get("source"), version: get("version"), title: Some(c.manifest.name.clone()) }
}

/// Key of the operation a request belongs to: the stored one, or for
/// collections imported before knock remembered it, method and URL path.
fn key_of(req: &Request) -> Option<String> {
    if let Some(k) = req.extra.get("openapi").and_then(|m| m.get("operation")).and_then(Yaml::as_str) {
        return Some(k.to_string());
    }
    let method = req.method.clone().unwrap_or_else(|| "GET".into());
    let rest = req.url.strip_prefix("{{baseUrl}}")?;
    Some(openapi::operation_key(&method, &template_path(rest)))
}

/// `/pets/:petId?x=1` → `/pets/{petId}`
fn template_path(url_path: &str) -> String {
    let path = url_path.split(['?', '#']).next().unwrap_or("");
    path.split('/')
        .map(|seg| match seg.strip_prefix(':') {
            Some(n) => format!("{{{n}}}"),
            None => seg.to_string(),
        })
        .collect::<Vec<_>>()
        .join("/")
}

struct Fresh {
    c: Collection,
    dir: PathBuf,
}

impl Drop for Fresh {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn import_fresh(text: &str, origin: &Origin) -> Result<(Fresh, Vec<String>)> {
    let dir = std::env::temp_dir().join(format!("knock-openapi-{}", uuid::Uuid::new_v4()));
    let rep = openapi::import_openapi_from(text, &dir, origin)?;
    let c = Collection::open(&dir)?;
    Ok((Fresh { c, dir }, rep.warnings))
}

/// Requests of a collection by operation key, with their ids.
fn index(c: &Collection) -> IndexMap<String, (String, Request)> {
    let mut out = IndexMap::new();
    for id in c.requests_in("") {
        if let Ok(r) = c.request(&id) {
            if let Some(k) = key_of(&r) {
                out.entry(k).or_insert((id, r));
            }
        }
    }
    out
}

fn folder_of(id: &str) -> String {
    id.rsplit_once('/').map(|(f, _)| f.to_string()).unwrap_or_default()
}

fn folder_name(c: &Collection, id: &str) -> String {
    if id.is_empty() {
        return String::new();
    }
    c.folder_meta(id).ok().and_then(|m| m.name).unwrap_or_else(|| id.rsplit('/').next().unwrap_or(id).to_string())
}

fn split_key(k: &str) -> (String, String) {
    k.split_once(' ').map(|(m, p)| (m.to_string(), p.to_string())).unwrap_or_default()
}

/// Merges the spec's version of a request into the user's. Returns the
/// merged request and what changed, in words.
fn merge(mine: &Request, spec: &Request) -> (Request, Vec<String>) {
    let mut out = mine.clone();
    let mut changes = Vec::new();

    // URL path from the spec, query string rebuilt from the merged rows.
    let new_path = spec.url.split('?').next().unwrap_or("").to_string();
    let old_path = mine.url.split('?').next().unwrap_or("").to_string();
    if new_path != old_path {
        changes.push(format!("path is now {}", new_path.trim_start_matches("{{baseUrl}}")));
    }

    let (query, mut q_changes) = merge_rows(&mine.params.query, &spec.params.query, "query parameter");
    changes.append(&mut q_changes);
    out.params.query = query;
    let qs: Vec<String> = out
        .params
        .query
        .iter()
        .filter(|r| r.enabled)
        .map(|r| if r.value.is_empty() { r.name.clone() } else { format!("{}={}", r.name, r.value) })
        .collect();
    out.url = if qs.is_empty() { new_path } else { format!("{new_path}?{}", qs.join("&")) };

    let mut path = IndexMap::new();
    for (k, v) in &spec.params.path {
        path.insert(k.clone(), mine.params.path.get(k).cloned().unwrap_or_else(|| v.clone()));
        if !mine.params.path.contains_key(k) {
            changes.push(format!("path parameter `{k}` added"));
        }
    }
    for k in mine.params.path.keys() {
        if !spec.params.path.contains_key(k) {
            changes.push(format!("path parameter `{k}` removed"));
        }
    }
    out.params.path = path;

    // Headers: add the spec's new ones, keep everything the user has.
    for h in &spec.headers {
        if !mine.headers.iter().any(|x| x.name.eq_ignore_ascii_case(&h.name)) {
            out.headers.push(h.clone());
            changes.push(format!("header `{}` added", h.name));
        }
    }

    // Body: a filled-in body stays; its schema follows the spec. A new
    // body type (json → multipart) replaces it.
    if spec.body.kind != mine.body.kind && spec.body.kind != BodyType::None {
        if mine.body.kind == BodyType::None {
            changes.push("body added".into());
        } else {
            changes.push(format!("body type changed to {:?}", spec.body.kind).to_lowercase());
        }
        out.body = spec.body.clone();
    } else if spec.body.kind == BodyType::None && mine.body.kind != BodyType::None && spec.schema.is_none() && mine.schema.is_some() {
        changes.push("the spec has no body any more; kept yours".into());
    }
    if spec.schema != mine.schema {
        if spec.schema.is_some() {
            changes.push("body schema changed".into());
        } else {
            changes.push("body schema removed".into());
        }
        out.schema = spec.schema.clone();
    }

    // A documented success code the user has no status assertion for.
    let has_status = mine.assert.iter().any(|a| a.on == AssertTarget::Status);
    if !has_status {
        if let Some(a) = spec.assert.iter().find(|a| a.on == AssertTarget::Status) {
            out.assert.insert(0, a.clone());
            changes.push("status assertion added".into());
        }
    }

    let spec_docs = spec.docs.clone().unwrap_or_default();
    let my_docs = mine.docs.clone().unwrap_or_default();
    let my_docs = my_docs.trim_start_matches(REMOVED_NOTE).trim_start().to_string();
    if spec_docs != my_docs {
        changes.push("docs updated".into());
    }
    out.docs = (!spec_docs.is_empty()).then_some(spec_docs);
    if mine.docs.as_deref().is_some_and(|d| d.starts_with(REMOVED_NOTE)) {
        changes.push("back in the spec".into());
    }

    if let Some(m) = spec.extra.get("openapi") {
        out.extra.insert("openapi".into(), m.clone());
    }
    (out, changes)
}

fn merge_rows(mine: &[KeyValue], spec: &[KeyValue], what: &str) -> (Vec<KeyValue>, Vec<String>) {
    let mut out = Vec::new();
    let mut changes = Vec::new();
    for s in spec {
        match mine.iter().find(|m| m.name == s.name) {
            Some(m) => out.push(KeyValue { description: s.description.clone().or(m.description.clone()), ..m.clone() }),
            None => {
                out.push(s.clone());
                changes.push(format!("{what} `{}` added", s.name));
            }
        }
    }
    for m in mine {
        if !spec.iter().any(|s| s.name == m.name) {
            changes.push(format!("{what} `{}` removed", m.name));
        }
    }
    (out, changes)
}

/// What an update would do, without writing anything.
pub fn plan(c: &Collection, text: &str, origin: &Origin) -> Result<OpenapiPlan> {
    run(c, text, origin, false, false)
}

/// Applies the update. Without `delete_removed`, requests whose operation is
/// gone stay and get a note at the top of their docs.
pub fn apply(c: &Collection, text: &str, origin: &Origin, delete_removed: bool) -> Result<OpenapiPlan> {
    run(c, text, origin, true, delete_removed)
}

fn run(c: &Collection, text: &str, origin: &Origin, write: bool, delete_removed: bool) -> Result<OpenapiPlan> {
    let (fresh, warnings) = import_fresh(text, origin)?;
    let f = &fresh.c;
    let before = info(c);
    let after = info(f);
    let mut plan = OpenapiPlan {
        source: origin.source.clone().unwrap_or_default(),
        from_version: before.version,
        to_version: after.version.clone(),
        warnings,
        ..Default::default()
    };

    let mine = index(c);
    let theirs = index(f);

    for (key, (fid, freq)) in &theirs {
        let (method, path) = split_key(key);
        match mine.get(key) {
            Some((id, req)) => {
                let (merged, changes) = merge(req, freq);
                let op = OpenapiOp { id: Some(id.clone()), name: req.name.clone(), method, path, folder: folder_name(c, &folder_of(id)), changes };
                if serde_json::to_value(&merged).ok() == serde_json::to_value(req).ok() {
                    plan.unchanged += 1;
                    continue;
                }
                if write {
                    c.save_request(id, &merged)?;
                }
                if op.changes.is_empty() {
                    plan.unchanged += 1;
                } else {
                    plan.updated.push(op);
                }
            }
            None => {
                let folder = folder_name(f, &folder_of(fid));
                if write {
                    let target = ensure_folder(c, &folder)?;
                    c.create_request(&target, freq)?;
                }
                plan.added.push(OpenapiOp { id: None, name: freq.name.clone(), method, path, folder, changes: vec![] });
            }
        }
    }

    for (key, (id, req)) in &mine {
        // Requests the user added by hand never belonged to the spec.
        if theirs.contains_key(key) || req.extra.get("openapi").is_none() {
            continue;
        }
        let (method, path) = split_key(key);
        plan.removed.push(OpenapiOp { id: Some(id.clone()), name: req.name.clone(), method, path, folder: folder_name(c, &folder_of(id)), changes: vec![] });
        if write {
            if delete_removed {
                c.delete(id)?;
            } else if !req.docs.as_deref().unwrap_or("").starts_with(REMOVED_NOTE) {
                let mut r = req.clone();
                r.docs = Some(match &r.docs {
                    Some(d) if !d.is_empty() => format!("{REMOVED_NOTE}\n\n{d}"),
                    _ => REMOVED_NOTE.to_string(),
                });
                c.save_request(id, &r)?;
            }
        }
    }

    // Environments: new ones are added, existing ones only get missing
    // variables. Values the user set are never touched.
    for fenv in &f.environments {
        let theirs = f.environment(&fenv.id)?;
        match c.environment(&fenv.id) {
            Ok(mut env) => {
                let mut added = Vec::new();
                for (k, v) in &theirs.vars {
                    if !env.vars.contains_key(k) {
                        env.vars.insert(k.clone(), v.clone());
                        added.push(format!("`{k}`"));
                    }
                }
                if !added.is_empty() {
                    plan.environments.push(format!("{}: {} added", fenv.id, added.join(", ")));
                    if write {
                        c.save_environment(&fenv.id, &env)?;
                    }
                }
            }
            Err(_) => {
                plan.environments.push(format!("new environment `{}`", fenv.id));
                if write {
                    c.save_environment(&fenv.id, &theirs)?;
                }
            }
        }
    }

    if write {
        let mut m = c.manifest.clone();
        if matches!(m.auth, Auth::None | Auth::Inherit) && !matches!(f.manifest.auth, Auth::None | Auth::Inherit) {
            m.auth = f.manifest.auth.clone();
        }
        let source = origin.source.as_deref().map(|s| stored_source(s, &c.root));
        m.extra.insert("openapi".into(), openapi::meta_yaml(source.as_deref(), after.version.as_deref().unwrap_or("")));
        c.save_manifest(&m)?;
    }
    Ok(plan)
}

/// Finds a folder by its display name, creating it at the root if needed.
fn ensure_folder(c: &Collection, name: &str) -> Result<String> {
    if name.is_empty() {
        return Ok(String::new());
    }
    let reloaded = Collection::open(&c.root)?;
    for id in folder_ids(&reloaded) {
        if folder_name(&reloaded, &id).eq_ignore_ascii_case(name) {
            return Ok(id);
        }
    }
    c.create_folder("", name)
}

fn folder_ids(c: &Collection) -> Vec<String> {
    let mut ids: Vec<String> = c.requests_in("").iter().map(|r| folder_of(r)).filter(|f| !f.is_empty()).collect();
    ids.sort();
    ids.dedup();
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    const V1: &str = r#"
openapi: 3.0.3
info: { title: Shop, version: "1.0" }
servers: [{ url: "https://api.example.com" }]
paths:
  /items:
    get:
      tags: [items]
      summary: List items
      parameters:
        - { name: limit, in: query, required: true, schema: { type: integer, default: 20 } }
      responses: { "200": { description: ok } }
    post:
      tags: [items]
      summary: Create item
      requestBody:
        content:
          application/json:
            schema: { type: object, properties: { name: { type: string } } }
      responses: { "201": { description: created } }
  /items/{id}:
    delete:
      tags: [items]
      summary: Delete item
      parameters: [{ name: id, in: path, required: true, schema: { type: string } }]
      responses: { "204": { description: gone } }
"#;

    const V2: &str = r#"
openapi: 3.0.3
info: { title: Shop, version: "2.0" }
servers: [{ url: "https://api.example.com" }, { url: "https://staging.example.com", description: Staging }]
paths:
  /items:
    get:
      tags: [items]
      summary: List items
      parameters:
        - { name: limit, in: query, required: true, schema: { type: integer, default: 20 } }
        - { name: sort, in: query, schema: { type: string, default: name } }
      responses: { "200": { description: ok } }
    post:
      tags: [items]
      summary: Create item
      requestBody:
        content:
          application/json:
            schema: { type: object, required: [name], properties: { name: { type: string }, price: { type: number } } }
      responses: { "201": { description: created } }
  /orders:
    get:
      tags: [orders]
      summary: List orders
      responses: { "200": { description: ok } }
"#;

    fn setup() -> (PathBuf, Collection) {
        let dir = super::super::tmp_dir();
        openapi::import_openapi_from(V1, &dir, &Origin { source: Some("https://example.com/openapi.yaml".into()), ..Default::default() }).unwrap();
        (dir.clone(), Collection::open(&dir).unwrap())
    }

    #[test]
    fn plans_and_applies_an_update() {
        let (dir, c) = setup();
        // The user fills in a value and adds a script; both must survive.
        let mut list = c.request("items/list-items.yaml").unwrap();
        list.params.query[0].value = "50".into();
        list.url = "{{baseUrl}}/items?limit=50".into();
        list.scripts.post = "knock.test('ok', () => {})".into();
        c.save_request("items/list-items.yaml", &list).unwrap();
        let mut own = Request { name: "Mine".into(), method: Some("GET".into()), url: "{{baseUrl}}/custom".into(), ..Default::default() };
        own.docs = Some("by hand".into());
        c.create_request("", &own).unwrap();
        let c = Collection::open(&dir).unwrap();

        let p = plan(&c, V2, &Origin::default()).unwrap();
        assert_eq!((p.from_version.as_deref(), p.to_version.as_deref()), (Some("1.0"), Some("2.0")));
        assert_eq!(p.added.iter().map(|o| o.path.as_str()).collect::<Vec<_>>(), ["/orders"]);
        assert_eq!(p.removed.iter().map(|o| o.path.as_str()).collect::<Vec<_>>(), ["/items/{id}"], "hand-made requests are not removed");
        let get = p.updated.iter().find(|o| o.method == "GET").unwrap();
        assert!(get.changes.iter().any(|c| c.contains("`sort` added")), "{:?}", get.changes);
        let post = p.updated.iter().find(|o| o.method == "POST").unwrap();
        assert!(post.changes.contains(&"body schema changed".to_string()), "{:?}", post.changes);
        assert!(p.environments.iter().any(|e| e.contains("new environment `staging`")), "{:?}", p.environments);
        // A plan writes nothing.
        assert!(Collection::open(&dir).unwrap().request("items/list-items.yaml").unwrap().params.query.len() == 1);

        apply(&c, V2, &Origin::default(), false).unwrap();
        let c = Collection::open(&dir).unwrap();
        let list = c.request("items/list-items.yaml").unwrap();
        assert_eq!(list.params.query[0].value, "50", "user value kept");
        assert_eq!(list.params.query[1].name, "sort");
        assert!(list.url.starts_with("{{baseUrl}}/items?limit=50"), "{}", list.url);
        assert!(!list.scripts.post.is_empty(), "script kept");
        let create = c.request("items/create-item.yaml").unwrap();
        assert!(create.schema.unwrap()["properties"].get("price").is_some());
        let gone = c.request("items/delete-item.yaml").unwrap();
        assert!(gone.docs.unwrap().starts_with(REMOVED_NOTE));
        assert!(c.request("orders/list-orders.yaml").is_ok());
        assert!(c.environment("staging").is_ok());
        assert_eq!(info(&c).version.as_deref(), Some("2.0"));

        // Applying the same version again changes nothing.
        let again = plan(&c, V2, &Origin::default()).unwrap();
        assert!(again.added.is_empty() && again.updated.is_empty(), "{again:?}");

        apply(&c, V2, &Origin::default(), true).unwrap();
        assert!(Collection::open(&dir).unwrap().request("items/delete-item.yaml").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn relative_source() {
        let root = super::super::tmp_dir();
        std::fs::create_dir_all(root.join("knock")).unwrap();
        std::fs::write(root.join("api.yaml"), "x").unwrap();
        let stored = stored_source(root.join("api.yaml").to_str().unwrap(), &root.join("knock"));
        assert_eq!(stored, "../api.yaml");
        assert_eq!(stored_source("https://x.example/openapi", &root), "https://x.example/openapi");
        std::fs::remove_dir_all(root).unwrap();
    }
}
