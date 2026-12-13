//! On-disk data model. Every struct keeps unknown keys in `extra` so a file
//! written by a newer knock survives a round trip through an older one.

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_yaml_ng::Value as Yaml;

pub type Extra = IndexMap<String, Yaml>;

pub const FORMAT_VERSION: u32 = 1;

fn is_true(b: &bool) -> bool {
    *b
}
fn is_false(b: &bool) -> bool {
    !*b
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyValue {
    pub name: String,
    #[serde(default)]
    pub value: String,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

// Same defaults as the file format: switches that are on unless written.
impl Default for KeyValue {
    fn default() -> Self {
        Self { name: String::new(), value: String::new(), enabled: true, description: None, extra: Extra::new() }
    }
}

impl KeyValue {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            enabled: true,
            ..Default::default()
        }
    }
}

// ---------------------------------------------------------------- manifest

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(default = "format_version")]
    pub version: u32,
    pub name: String,
    /// Stable id used to key secrets and tokens in the keyring.
    #[serde(default)]
    pub id: String,
    #[serde(default, skip_serializing_if = "Auth::is_none_or_inherit")]
    pub auth: Auth,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<KeyValue>,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub vars: IndexMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    #[serde(default, skip_serializing_if = "CollectionSettings::is_default")]
    pub settings: CollectionSettings,
    #[serde(flatten)]
    pub extra: Extra,
}

fn format_version() -> u32 {
    FORMAT_VERSION
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollectionSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ProxySettings>,
    /// Extra CA bundle (PEM) trusted for every request in this collection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_bundle: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub client_certs: Vec<ClientCert>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub cookies: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

// Same defaults as the file format: switches that are on unless written.
impl Default for CollectionSettings {
    fn default() -> Self {
        Self { proxy: None, ca_bundle: None, client_certs: Vec::new(), cookies: true, extra: Extra::new() }
    }
}

impl CollectionSettings {
    fn is_default(&self) -> bool {
        self.proxy.is_none()
            && self.ca_bundle.is_none()
            && self.client_certs.is_empty()
            && self.cookies
            && self.extra.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProxySettings {
    /// `system` honours HTTP(S)_PROXY / NO_PROXY, `none` disables, `custom` uses `url`.
    #[serde(default)]
    pub mode: ProxyMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_proxy: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    #[default]
    System,
    None,
    Custom,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ClientCert {
    /// Host (optionally with port) the certificate is presented to.
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pkcs12: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase: Option<String>,
}

// ---------------------------------------------------------------- folder

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FolderMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    #[serde(default, skip_serializing_if = "Auth::is_inherit")]
    pub auth: Auth,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<KeyValue>,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub vars: IndexMap<String, String>,
    /// Cookie jar for this folder and everything below it. Unset shares the
    /// jar of the parent (in the end the collection's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookies: Option<CookieJarMode>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CookieJarMode {
    /// A jar of its own, separate from the collection's.
    Own,
    /// No cookies are stored or sent.
    Off,
}

// ---------------------------------------------------------------- request

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RequestKind {
    #[default]
    Http,
    Graphql,
    Ws,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub name: String,
    #[serde(rename = "type", default)]
    pub kind: RequestKind,
    #[serde(default = "default_method", skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(default)]
    pub url: String,
    #[serde(default, skip_serializing_if = "Params::is_empty")]
    pub params: Params,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<KeyValue>,
    #[serde(default)]
    pub auth: Auth,
    #[serde(default, skip_serializing_if = "Body::is_none")]
    pub body: Body,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphql: Option<GraphqlSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws: Option<WsSpec>,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub vars: IndexMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extract: Vec<ExtractRule>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assert: Vec<AssertRule>,
    #[serde(default, skip_serializing_if = "Scripts::is_empty")]
    pub scripts: Scripts,
    #[serde(default, skip_serializing_if = "RequestSettings::is_default")]
    pub settings: RequestSettings,
    /// JSON Schema (inline or `$ref` to a file / OpenAPI pointer) describing the body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

fn default_method() -> Option<String> {
    Some("GET".into())
}

impl Default for Request {
    fn default() -> Self {
        Self {
            name: "New request".into(),
            kind: RequestKind::Http,
            method: default_method(),
            url: String::new(),
            params: Params::default(),
            headers: Vec::new(),
            auth: Auth::Inherit,
            body: Body::default(),
            graphql: None,
            ws: None,
            vars: IndexMap::new(),
            extract: Vec::new(),
            assert: Vec::new(),
            scripts: Scripts::default(),
            settings: RequestSettings::default(),
            schema: None,
            docs: None,
            extra: Extra::new(),
        }
    }
}

impl Request {
    pub fn method(&self) -> &str {
        self.method.as_deref().unwrap_or("GET")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Params {
    #[serde(default)]
    pub query: Vec<KeyValue>,
    #[serde(default)]
    pub path: IndexMap<String, String>,
}

impl Params {
    fn is_empty(&self) -> bool {
        self.query.is_empty() && self.path.is_empty()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BodyType {
    #[default]
    None,
    Json,
    Raw,
    #[serde(rename = "form")]
    FormUrlencoded,
    Multipart,
    Binary,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Body {
    #[serde(rename = "type", default)]
    pub kind: BodyType,
    /// Text content for json and raw bodies.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub content: String,
    /// Content type for raw bodies, e.g. `application/xml`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// Comments are allowed and stripped before sending.
    #[serde(default, skip_serializing_if = "is_false")]
    pub jsonc: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub form: Vec<KeyValue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub multipart: Vec<MultipartPart>,
    /// File path for binary bodies, relative to the collection root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

impl Body {
    fn is_none(&self) -> bool {
        self.kind == BodyType::None && self.content.is_empty()
    }
}

/// JavaScript run before sending and after the response, see `script.rs`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Scripts {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pre: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub post: String,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Scripts {
    pub fn is_empty(&self) -> bool {
        self.pre.trim().is_empty() && self.post.trim().is_empty() && self.extra.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MultipartPart {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
}

// Same defaults as the file format: switches that are on unless written.
impl Default for MultipartPart {
    fn default() -> Self {
        Self { name: String::new(), value: String::new(), file: None, content_type: None, enabled: true }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GraphqlSpec {
    #[serde(default)]
    pub query: String,
    /// JSON text, edited with the same JSON editor as bodies.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub variables: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WsSpec {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subprotocols: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<WsSavedMessage>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub auto_reconnect: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WsSavedMessage {
    pub name: String,
    #[serde(default)]
    pub format: WsFormat,
    #[serde(default)]
    pub content: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WsFormat {
    #[default]
    Text,
    Json,
    Hex,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HttpVersion {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "1.1")]
    Http1,
    #[serde(rename = "2")]
    Http2,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestSettings {
    #[serde(default = "default_timeout")]
    pub timeout_ms: u64,
    #[serde(default = "yes")]
    pub follow_redirects: bool,
    #[serde(default = "default_max_redirects")]
    pub max_redirects: u32,
    #[serde(default = "yes")]
    pub verify_tls: bool,
    #[serde(default)]
    pub http_version: HttpVersion,
    #[serde(default = "yes")]
    pub cookies: bool,
    /// Retry once after a 401 when an OAuth token could be refreshed.
    #[serde(default = "yes")]
    pub retry_on_401: bool,
}

fn default_timeout() -> u64 {
    30_000
}
fn default_max_redirects() -> u32 {
    10
}

impl Default for RequestSettings {
    fn default() -> Self {
        Self {
            timeout_ms: default_timeout(),
            follow_redirects: true,
            max_redirects: default_max_redirects(),
            verify_tls: true,
            http_version: HttpVersion::Auto,
            cookies: true,
            retry_on_401: true,
        }
    }
}

impl RequestSettings {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExtractSource {
    #[default]
    Json,
    Header,
    Cookie,
    Regex,
    Status,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtractRule {
    pub var: String,
    #[serde(default)]
    pub from: ExtractSource,
    /// JSONPath, header name, cookie name or regex, depending on `from`.
    #[serde(default)]
    pub path: String,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
    /// Keep the value after the session ends.
    #[serde(default, skip_serializing_if = "is_false")]
    pub persist: bool,
}

// Same defaults as the file format: switches that are on unless written.
impl Default for ExtractRule {
    fn default() -> Self {
        Self { var: String::new(), from: ExtractSource::default(), path: String::new(), enabled: true, persist: false }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssertTarget {
    #[default]
    Status,
    Header,
    Time,
    Json,
    Size,
    Body,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssertRule {
    pub on: AssertTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equals: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_equals: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contains: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exists: Option<bool>,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub type_is: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matches: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lt: Option<f64>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
}

// Same defaults as the file format: switches that are on unless written.
impl Default for AssertRule {
    fn default() -> Self {
        Self {
            on: AssertTarget::default(),
            path: None,
            equals: None,
            not_equals: None,
            contains: None,
            exists: None,
            type_is: None,
            matches: None,
            gt: None,
            lt: None,
            enabled: true,
        }
    }
}

// ---------------------------------------------------------------- auth

/// Auth is `inherit`, `none`, or a map with a `type` key. The map form keeps
/// its fields loosely typed so the UI can round-trip anything it does not know.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Auth {
    #[default]
    Inherit,
    None,
    Config(AuthConfig),
}

impl Auth {
    pub fn is_inherit(&self) -> bool {
        matches!(self, Auth::Inherit)
    }
    pub fn is_none_or_inherit(&self) -> bool {
        matches!(self, Auth::Inherit | Auth::None)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AuthConfig {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(flatten)]
    pub fields: IndexMap<String, serde_json::Value>,
}

impl AuthConfig {
    pub fn str(&self, key: &str) -> Option<&str> {
        self.fields.get(key).and_then(|v| v.as_str())
    }
    pub fn string(&self, key: &str) -> String {
        self.str(key).unwrap_or_default().to_string()
    }
    pub fn bool(&self, key: &str, default: bool) -> bool {
        self.fields.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
    }
}

impl Serialize for Auth {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Auth::Inherit => s.serialize_str("inherit"),
            Auth::None => s.serialize_str("none"),
            Auth::Config(c) => c.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for Auth {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        match v {
            serde_json::Value::Null => Ok(Auth::Inherit),
            serde_json::Value::String(s) => match s.as_str() {
                "inherit" => Ok(Auth::Inherit),
                "none" => Ok(Auth::None),
                other => Ok(Auth::Config(AuthConfig {
                    kind: other.to_string(),
                    fields: IndexMap::new(),
                })),
            },
            serde_json::Value::Object(_) => {
                let c: AuthConfig =
                    serde_json::from_value(v).map_err(serde::de::Error::custom)?;
                match c.kind.as_str() {
                    "inherit" => Ok(Auth::Inherit),
                    "none" => Ok(Auth::None),
                    _ => Ok(Auth::Config(c)),
                }
            }
            _ => Err(serde::de::Error::custom("auth must be a string or a map")),
        }
    }
}

// ---------------------------------------------------------------- environment

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Environment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Shows the "you are sending to prod" banner and confirms destructive methods.
    #[serde(default, skip_serializing_if = "is_false")]
    pub protected: bool,
    #[serde(default)]
    pub vars: IndexMap<String, EnvVar>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `key: value` or `key: { value, secret: true }`. Secret values never live
/// here; the file only marks the variable as secret.
#[derive(Debug, Clone, PartialEq)]
pub struct EnvVar {
    pub value: String,
    pub secret: bool,
    pub description: Option<String>,
}

impl Serialize for EnvVar {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        if !self.secret && self.description.is_none() {
            return s.serialize_str(&self.value);
        }
        let mut m = s.serialize_map(None)?;
        if !self.secret {
            m.serialize_entry("value", &self.value)?;
        }
        if self.secret {
            m.serialize_entry("secret", &true)?;
        }
        if let Some(d) = &self.description {
            m.serialize_entry("description", d)?;
        }
        m.end()
    }
}

impl<'de> Deserialize<'de> for EnvVar {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        Ok(match v {
            serde_json::Value::Object(m) => EnvVar {
                value: m.get("value").map(scalar_to_string).unwrap_or_default(),
                secret: m.get("secret").and_then(|v| v.as_bool()).unwrap_or(false),
                description: m
                    .get("description")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
            },
            other => EnvVar {
                value: scalar_to_string(&other),
                secret: false,
                description: None,
            },
        })
    }
}

pub fn scalar_to_string(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SecretsFile {
    #[serde(default)]
    pub vars: IndexMap<String, String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
name: Create user
type: http
method: POST
url: "{{baseUrl}}/users"
params:
  query: []
  path: {}
headers:
  - { name: Accept, value: application/json }
auth: inherit
body:
  type: json
  content: |
    {
      "name": "{{userName}}",
      "roles": ["admin"]
    }
extract:
  - { var: userId, from: json, path: $.id }
assert:
  - { on: status, equals: 201 }
scripts:
  post: |
    knock.test("has id", () => knock.assert(knock.response.json().id));
futureField:
  nested: true
"#;

    #[test]
    fn parses_spec_example_and_keeps_unknown_fields() {
        let r: Request = serde_yaml_ng::from_str(SAMPLE).unwrap();
        assert_eq!(r.method(), "POST");
        assert_eq!(r.body.kind, BodyType::Json);
        assert!(r.body.content.contains("\"roles\""));
        assert_eq!(r.extract[0].path, "$.id");
        assert_eq!(r.assert[0].equals, Some(serde_json::json!(201)));
        assert!(r.extra.contains_key("futureField"));

        let out = serde_yaml_ng::to_string(&r).unwrap();
        assert!(out.contains("futureField"));
        assert!(out.contains("content: |"), "body should stay a block scalar:\n{out}");
        assert!(out.contains("post: |"), "scripts should stay block scalars:\n{out}");
        assert!(!out.contains("pre:"), "{out}");
        let again: Request = serde_yaml_ng::from_str(&out).unwrap();
        assert_eq!(again.body, r.body);
        assert_eq!(again.scripts, r.scripts);
        let plain = serde_yaml_ng::to_string(&Request::default()).unwrap();
        assert!(!plain.contains("scripts"), "{plain}");
    }

    #[test]
    fn auth_forms() {
        let a: Auth = serde_yaml_ng::from_str("none").unwrap();
        assert_eq!(a, Auth::None);
        let a: Auth = serde_yaml_ng::from_str("{ type: bearer, token: '{{secret.t}}' }").unwrap();
        match a {
            Auth::Config(c) => {
                assert_eq!(c.kind, "bearer");
                assert_eq!(c.str("token"), Some("{{secret.t}}"));
            }
            _ => panic!(),
        }
    }

    #[test]
    fn rust_defaults_match_file_defaults() {
        let kv: KeyValue = serde_yaml_ng::from_str("name: a").unwrap();
        assert_eq!(KeyValue { name: "a".into(), ..Default::default() }, kv);
        let cs: CollectionSettings = serde_yaml_ng::from_str("{}").unwrap();
        assert_eq!(CollectionSettings::default(), cs);
        assert!(CollectionSettings::default().cookies);
        let mp: MultipartPart = serde_yaml_ng::from_str("name: f").unwrap();
        assert_eq!(MultipartPart { name: "f".into(), ..Default::default() }, mp);
        let ex: ExtractRule = serde_yaml_ng::from_str("var: x").unwrap();
        assert_eq!(ExtractRule { var: "x".into(), ..Default::default() }, ex);
        let ar: AssertRule = serde_yaml_ng::from_str("on: status").unwrap();
        assert_eq!(AssertRule::default(), ar);
        // A fresh manifest writes no settings block at all.
        let out = serde_yaml_ng::to_string(&Manifest { name: "x".into(), ..Default::default() }).unwrap();
        assert!(!out.contains("settings"), "{out}");
    }

    #[test]
    fn env_vars() {
        let e: Environment = serde_yaml_ng::from_str(
            "vars:\n  baseUrl: http://x\n  port: 8080\n  token: { secret: true }\n",
        )
        .unwrap();
        assert_eq!(e.vars["port"].value, "8080");
        assert!(e.vars["token"].secret);
        let out = serde_yaml_ng::to_string(&e).unwrap();
        assert!(out.contains("baseUrl: http://x"));
        assert!(out.contains("secret: true"));
    }
}
