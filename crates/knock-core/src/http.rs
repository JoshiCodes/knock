//! The HTTP engine. Redirects are followed by hand so every hop is visible,
//! cookies are kept in a per-collection jar we can show and edit.

use crate::model::{HttpVersion, ProxyMode};
use crate::prepare::{Prepared, PreparedBody};
use anyhow::{anyhow, Context, Result};
use cookie_store::CookieStore;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Bodies above this size go to a file instead of memory.
pub const MEMORY_LIMIT: usize = 50 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Timings {
    /// Time until the response headers arrived, summed over all hops.
    pub ttfb_ms: f64,
    pub download_ms: f64,
    pub total_ms: f64,
    pub redirect_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hop {
    pub method: String,
    pub url: String,
    pub status: u16,
    pub location: String,
    pub headers: Vec<(String, String)>,
    pub ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CookieInfo {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub expires: Option<String>,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub status: u16,
    pub status_text: String,
    pub http_version: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// Cookies set by this response (all hops).
    pub cookies: Vec<CookieInfo>,
    pub size: u64,
    pub header_size: u64,
    pub content_type: Option<String>,
    pub timings: Timings,
    pub redirects: Vec<Hop>,
    pub remote_addr: Option<String>,
    /// Set when the body was larger than [`MEMORY_LIMIT`] and went to disk.
    pub body_file: Option<PathBuf>,
    #[serde(skip)]
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> Option<serde_json::Value> {
        serde_json::from_slice(&self.body).ok()
    }
}

#[derive(Debug, Clone, Default)]
pub struct TransportOptions {
    pub proxy_mode: ProxyMode,
    pub proxy_url: Option<String>,
    pub no_proxy: Option<String>,
    pub ca_bundle: Option<PathBuf>,
    /// PEM with certificate and key, presented to the request's host.
    pub identity_pem: Option<Vec<u8>>,
}

#[derive(Hash, PartialEq, Eq, Clone)]
struct ClientKey {
    verify: bool,
    version: u8,
    proxy: String,
    ca: Option<PathBuf>,
    identity: Option<u64>,
}

pub struct Engine {
    clients: Mutex<HashMap<ClientKey, reqwest::Client>>,
    jars: Mutex<HashMap<String, Arc<Mutex<CookieStore>>>>,
    spill_dir: PathBuf,
}

impl Engine {
    pub fn new(spill_dir: PathBuf) -> Self {
        Self {
            clients: Mutex::default(),
            jars: Mutex::default(),
            spill_dir,
        }
    }

    pub fn jar(&self, collection: &str) -> Arc<Mutex<CookieStore>> {
        self.jars
            .lock()
            .unwrap()
            .entry(collection.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(CookieStore::default())))
            .clone()
    }

    pub fn load_jar(&self, collection: &str, json: &str) {
        #[allow(deprecated)]
        if let Ok(store) = CookieStore::load_json(json.as_bytes()) {
            *self.jar(collection).lock().unwrap() = store;
        }
    }

    /// Ids of loaded jars that belong to a collection (its own and its folders').
    pub fn jar_ids(&self, collection: &str) -> Vec<String> {
        let prefix = format!("{collection}/");
        self.jars
            .lock()
            .unwrap()
            .keys()
            .filter(|k| *k == collection || k.starts_with(&prefix))
            .cloned()
            .collect()
    }

    pub fn save_jar(&self, collection: &str) -> String {
        let jar = self.jar(collection);
        let store = jar.lock().unwrap();
        let mut buf = Vec::new();
        #[allow(deprecated)]
        let _ = store.save_json(&mut buf);
        String::from_utf8(buf).unwrap_or_default()
    }

    pub fn cookies(&self, collection: &str) -> Vec<CookieInfo> {
        let jar = self.jar(collection);
        let store = jar.lock().unwrap();
        store.iter_unexpired().map(cookie_info).collect()
    }

    pub fn delete_cookie(&self, collection: &str, domain: &str, path: &str, name: &str) {
        let jar = self.jar(collection);
        jar.lock().unwrap().remove(domain, path, name);
    }

    pub fn clear_cookies(&self, collection: &str) {
        self.jar(collection).lock().unwrap().clear();
    }

    fn client(&self, p: &Prepared, t: &TransportOptions) -> Result<reqwest::Client> {
        let version = match p.settings.http_version {
            HttpVersion::Auto => 0,
            HttpVersion::Http1 => 1,
            HttpVersion::Http2 => 2,
        };
        let key = ClientKey {
            verify: p.settings.verify_tls,
            version,
            proxy: format!("{:?}|{:?}|{:?}", t.proxy_mode, t.proxy_url, t.no_proxy),
            ca: t.ca_bundle.clone(),
            identity: t.identity_pem.as_ref().map(|b| {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                b.hash(&mut h);
                h.finish()
            }),
        };
        if let Some(c) = self.clients.lock().unwrap().get(&key) {
            return Ok(c.clone());
        }
        let mut b = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("knock/", env!("CARGO_PKG_VERSION")))
            .tls_danger_accept_invalid_certs(!p.settings.verify_tls)
            .connect_timeout(Duration::from_secs(30));
        b = match version {
            1 => b.http1_only(),
            2 => b.http2_prior_knowledge(),
            _ => b,
        };
        b = match t.proxy_mode {
            ProxyMode::System => b,
            ProxyMode::None => b.no_proxy(),
            ProxyMode::Custom => {
                let url = t.proxy_url.as_deref().ok_or_else(|| anyhow!("custom proxy has no URL"))?;
                let mut proxy = reqwest::Proxy::all(url).context("invalid proxy URL")?;
                if let Some(np) = &t.no_proxy {
                    proxy = proxy.no_proxy(reqwest::NoProxy::from_string(np));
                }
                b.proxy(proxy)
            }
        };
        if let Some(ca) = &t.ca_bundle {
            let pem = std::fs::read(ca).with_context(|| format!("reading CA bundle {}", ca.display()))?;
            for cert in reqwest::Certificate::from_pem_bundle(&pem).context("CA bundle is not valid PEM")? {
                b = b.tls_certs_merge([cert]);
            }
        }
        if let Some(pem) = &t.identity_pem {
            b = b.identity(reqwest::Identity::from_pem(pem).context("client certificate is not valid PEM")?);
        }
        let client = b.build()?;
        self.clients.lock().unwrap().insert(key, client.clone());
        Ok(client)
    }

    /// Sends a prepared request, following redirects according to its settings.
    pub async fn send(
        &self,
        p: &Prepared,
        transport: &TransportOptions,
        jar_id: Option<&str>,
    ) -> Result<Response> {
        let client = self.client(p, transport)?;
        let jar = jar_id.filter(|_| p.settings.cookies).map(|id| self.jar(id));
        let started = Instant::now();
        let mut method = p.method.clone();
        let mut url = url::Url::parse(&p.url)?;
        let mut headers = p.headers.clone();
        let mut body = Some(p.body.clone());
        let mut hops = Vec::new();
        let mut cookies = Vec::new();
        let mut ttfb = 0.0;
        let original_origin = url.origin();

        loop {
            let hop_start = Instant::now();
            let m = reqwest::Method::from_bytes(method.as_bytes())
                .map_err(|_| anyhow!("invalid method '{method}'"))?;
            let mut rb = client
                .request(m, url.clone())
                .timeout(Duration::from_millis(p.settings.timeout_ms.max(1)));
            let mut cookie_header: Option<String> = None;
            for (k, v) in &headers {
                if k.eq_ignore_ascii_case("cookie") {
                    cookie_header = Some(match cookie_header {
                        Some(c) => format!("{c}; {v}"),
                        None => v.clone(),
                    });
                } else {
                    rb = rb.header(k, v);
                }
            }
            if let Some(jar) = &jar {
                let store = jar.lock().unwrap();
                let from_jar: Vec<String> = store
                    .get_request_values(&url)
                    .map(|(n, v)| format!("{n}={v}"))
                    .collect();
                if !from_jar.is_empty() {
                    let jar_str = from_jar.join("; ");
                    cookie_header = Some(match cookie_header {
                        Some(c) => format!("{c}; {jar_str}"),
                        None => jar_str,
                    });
                }
            }
            if let Some(c) = cookie_header {
                rb = rb.header("Cookie", c);
            }
            rb = match body.as_ref() {
                Some(PreparedBody::Bytes { data, .. }) => rb.body(data.clone()),
                Some(PreparedBody::Multipart { parts }) => rb.multipart(build_multipart(parts).await?),
                _ => rb,
            };
            let resp = rb.send().await.map_err(describe_error)?;
            ttfb += hop_start.elapsed().as_secs_f64() * 1000.0;

            let status = resp.status();
            let resp_headers: Vec<(String, String)> = resp
                .headers()
                .iter()
                .map(|(k, v)| (k.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
                .collect();
            let set_cookies: Vec<&str> = resp_headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
                .map(|(_, v)| v.as_str())
                .collect();
            for sc in &set_cookies {
                if let Ok(c) = cookie_store::RawCookie::parse(sc.to_string()) {
                    cookies.push(raw_cookie_info(&c, &url));
                }
            }
            if let Some(jar) = &jar {
                let parsed = set_cookies
                    .iter()
                    .filter_map(|s| cookie_store::RawCookie::parse(s.to_string()).ok());
                jar.lock().unwrap().store_response_cookies(parsed, &url);
            }

            let location = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            if status.is_redirection()
                && p.settings.follow_redirects
                && location.is_some()
                && (hops.len() as u32) < p.settings.max_redirects
            {
                let loc = location.unwrap();
                let next = url.join(&loc).with_context(|| format!("bad Location header '{loc}'"))?;
                hops.push(Hop {
                    method: method.clone(),
                    url: url.to_string(),
                    status: status.as_u16(),
                    location: next.to_string(),
                    headers: resp_headers,
                    ms: hop_start.elapsed().as_secs_f64() * 1000.0,
                });
                let code = status.as_u16();
                if code == 303 || ((code == 301 || code == 302) && method == "POST") {
                    if method != "HEAD" {
                        method = "GET".into();
                    }
                    body = None;
                    headers.retain(|(k, _)| {
                        !k.eq_ignore_ascii_case("content-type") && !k.eq_ignore_ascii_case("content-length")
                    });
                }
                if next.origin() != original_origin {
                    // Same rule as curl: credentials never follow to another host.
                    headers.retain(|(k, _)| {
                        !k.eq_ignore_ascii_case("authorization") && !k.eq_ignore_ascii_case("cookie")
                    });
                }
                url = next;
                // Drain so the connection can be reused.
                let _ = resp.bytes().await;
                continue;
            }

            let redirect_ms: f64 = hops.iter().map(|h| h.ms).sum();
            let http_version = format!("{:?}", resp.version()).replace("HTTP/", "");
            let remote_addr = resp.remote_addr().map(|a| a.to_string());
            let final_url = resp.url().to_string();
            let content_type = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let header_size: u64 = resp_headers.iter().map(|(k, v)| (k.len() + v.len() + 4) as u64).sum();
            let status_text = status.canonical_reason().unwrap_or("").to_string();

            let dl_start = Instant::now();
            let (body, body_file, size) = self.read_body(resp).await?;
            let download_ms = dl_start.elapsed().as_secs_f64() * 1000.0;

            return Ok(Response {
                status: status.as_u16(),
                status_text,
                http_version,
                url: final_url,
                headers: resp_headers,
                cookies,
                size,
                header_size,
                content_type,
                timings: Timings {
                    ttfb_ms: ttfb,
                    download_ms,
                    total_ms: started.elapsed().as_secs_f64() * 1000.0,
                    redirect_ms,
                },
                redirects: hops,
                remote_addr,
                body_file,
                body,
            });
        }
    }

    async fn read_body(&self, resp: reqwest::Response) -> Result<(Vec<u8>, Option<PathBuf>, u64)> {
        let mut stream = resp.bytes_stream();
        let mut buf: Vec<u8> = Vec::new();
        let mut file: Option<(std::fs::File, PathBuf)> = None;
        let mut size = 0u64;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(describe_error)?;
            size += chunk.len() as u64;
            if let Some((f, _)) = file.as_mut() {
                f.write_all(&chunk)?;
                continue;
            }
            if buf.len() + chunk.len() > MEMORY_LIMIT {
                std::fs::create_dir_all(&self.spill_dir)?;
                let path = self.spill_dir.join(format!("response-{}.bin", uuid::Uuid::new_v4()));
                let mut f = std::fs::File::create(&path)?;
                f.write_all(&buf)?;
                f.write_all(&chunk)?;
                // Keep the first MB in memory for the preview.
                buf.truncate(1024 * 1024);
                file = Some((f, path));
                continue;
            }
            buf.extend_from_slice(&chunk);
        }
        Ok((buf, file.map(|(_, p)| p), size))
    }
}

async fn build_multipart(parts: &[crate::prepare::PreparedPart]) -> Result<reqwest::multipart::Form> {
    let mut form = reqwest::multipart::Form::new();
    for p in parts {
        let part = if let Some(path) = &p.file {
            let data = tokio::fs::read(path)
                .await
                .with_context(|| format!("reading {}", path.display()))?;
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            reqwest::multipart::Part::bytes(data).file_name(name)
        } else {
            reqwest::multipart::Part::text(p.value.clone().unwrap_or_default())
        };
        let part = match &p.content_type {
            Some(ct) => part.mime_str(ct)?,
            None => part,
        };
        form = form.part(p.name.clone(), part);
    }
    Ok(form)
}

/// reqwest errors hide the interesting part in the source chain.
fn describe_error(e: reqwest::Error) -> anyhow::Error {
    let mut msg = if e.is_timeout() {
        "request timed out".to_string()
    } else if e.is_connect() {
        "could not connect".to_string()
    } else {
        "request failed".to_string()
    };
    let mut src: Option<&dyn std::error::Error> = std::error::Error::source(&e);
    let mut seen = Vec::new();
    while let Some(s) = src {
        let t = s.to_string();
        if !seen.contains(&t) {
            msg.push_str(": ");
            msg.push_str(&t);
            seen.push(t);
        }
        src = s.source();
    }
    anyhow!(msg)
}

fn cookie_info(c: &cookie_store::Cookie<'_>) -> CookieInfo {
    CookieInfo {
        name: c.name().to_string(),
        value: c.value().to_string(),
        domain: match &c.domain {
            cookie_store::CookieDomain::HostOnly(d) | cookie_store::CookieDomain::Suffix(d) => d.clone(),
            _ => String::new(),
        },
        path: String::from(c.path.as_ref()),
        expires: match c.expires {
            cookie_store::CookieExpiration::AtUtc(t) => Some(t.to_string()),
            _ => None,
        },
        secure: c.secure().unwrap_or(false),
        http_only: c.http_only().unwrap_or(false),
        same_site: c.same_site().map(|s| s.to_string()),
    }
}

fn raw_cookie_info(c: &cookie_store::RawCookie<'_>, url: &url::Url) -> CookieInfo {
    CookieInfo {
        name: c.name().to_string(),
        value: c.value().to_string(),
        domain: c.domain().map(str::to_string).unwrap_or_else(|| url.host_str().unwrap_or("").to_string()),
        path: c.path().unwrap_or("/").to_string(),
        expires: c
            .expires_datetime()
            .map(|t| t.to_string())
            .or_else(|| c.max_age().map(|a| format!("max-age {}s", a.whole_seconds()))),
        secure: c.secure().unwrap_or(false),
        http_only: c.http_only().unwrap_or(false),
        same_site: c.same_site().map(|s| s.to_string()),
    }
}
