//! Small HTTP helper for the OAuth endpoints. Every call returns the full
//! exchange so the flow log can show it and offer it as cURL.

use crate::auth::Exchange;
use base64::Engine;
use std::time::Duration;

pub struct Http {
    client: reqwest::Client,
}

pub struct Reply {
    pub exchange: Exchange,
    pub status: u16,
    pub json: Option<serde_json::Value>,
    /// Seconds the server clock is ahead of ours, from the Date header.
    pub skew: Option<i64>,
}

impl Http {
    pub fn new(verify_tls: bool) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(concat!("knock/", env!("CARGO_PKG_VERSION")))
            .tls_danger_accept_invalid_certs(!verify_tls)
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .expect("http client");
        Self { client }
    }

    pub async fn get(&self, url: &str, bearer: Option<&str>) -> Result<Reply, (Exchange, String)> {
        let mut headers = vec![("Accept".to_string(), "application/json".to_string())];
        if let Some(t) = bearer {
            headers.push(("Authorization".into(), format!("Bearer {t}")));
        }
        self.send("GET", url, headers, String::new()).await
    }

    pub async fn post_form(
        &self,
        url: &str,
        params: &[(String, String)],
        basic: Option<(&str, &str)>,
    ) -> Result<Reply, (Exchange, String)> {
        let mut headers = vec![
            ("Content-Type".to_string(), "application/x-www-form-urlencoded".to_string()),
            ("Accept".to_string(), "application/json".to_string()),
        ];
        if let Some((id, secret)) = basic {
            // RFC 6749 2.3.1: form-encode both parts before base64.
            let enc = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
            let raw = format!("{}:{}", enc(id), enc(secret));
            headers.push((
                "Authorization".into(),
                format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(raw)),
            ));
        }
        // The serializer is not Send, so it must be gone before the await.
        let body = {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            for (k, v) in params {
                ser.append_pair(k, v);
            }
            ser.finish()
        };
        self.send("POST", url, headers, body).await
    }

    async fn send(
        &self,
        method: &str,
        url: &str,
        headers: Vec<(String, String)>,
        body: String,
    ) -> Result<Reply, (Exchange, String)> {
        let mut ex = Exchange {
            method: method.into(),
            url: url.into(),
            request_headers: headers.clone(),
            request_body: body.clone(),
            curl: to_curl(method, url, &headers, &body),
            ..Default::default()
        };
        let m = reqwest::Method::from_bytes(method.as_bytes()).unwrap_or(reqwest::Method::GET);
        let mut rb = self.client.request(m, url);
        for (k, v) in &headers {
            rb = rb.header(k, v);
        }
        if !body.is_empty() {
            rb = rb.body(body);
        }
        let resp = match rb.send().await {
            Ok(r) => r,
            Err(e) => {
                let msg = describe(&e);
                return Err((ex, msg));
            }
        };
        let status = resp.status().as_u16();
        ex.status = Some(status);
        ex.response_headers = resp
            .headers()
            .iter()
            .map(|(k, v)| (k.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
            .collect();
        let skew = resp
            .headers()
            .get("date")
            .and_then(|d| d.to_str().ok())
            .and_then(|d| chrono::DateTime::parse_from_rfc2822(d).ok())
            .map(|d| d.timestamp() - chrono::Utc::now().timestamp());
        let text = resp.text().await.unwrap_or_default();
        let json = serde_json::from_str(&text).ok().or_else(|| {
            // Some old providers answer the token endpoint with a form body.
            if text.contains('=') && !text.trim_start().starts_with('<') {
                let m: serde_json::Map<String, serde_json::Value> = url::form_urlencoded::parse(text.as_bytes())
                    .map(|(k, v)| (k.into_owned(), serde_json::Value::String(v.into_owned())))
                    .collect();
                (!m.is_empty()).then_some(serde_json::Value::Object(m))
            } else {
                None
            }
        });
        ex.response_body = text;
        Ok(Reply { exchange: ex, status, json, skew })
    }
}

fn describe(e: &reqwest::Error) -> String {
    let mut msg = if e.is_timeout() {
        "timed out".to_string()
    } else if e.is_connect() {
        "could not connect".to_string()
    } else {
        "request failed".to_string()
    };
    let mut src = std::error::Error::source(e);
    while let Some(s) = src {
        msg.push_str(": ");
        msg.push_str(&s.to_string());
        src = s.source();
    }
    msg
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

pub fn to_curl(method: &str, url: &str, headers: &[(String, String)], body: &str) -> String {
    let mut out = format!("curl -X {method} {}", shell_quote(url));
    for (k, v) in headers {
        out.push_str(&format!(" \\\n  -H {}", shell_quote(&format!("{k}: {v}"))));
    }
    if !body.is_empty() {
        out.push_str(&format!(" \\\n  --data-raw {}", shell_quote(body)));
    }
    out
}
