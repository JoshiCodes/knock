//! WebSocket connect: same URL, headers and auth handling as HTTP, so an
//! OAuth token travels in the handshake like it would on a request.

use crate::prepare::Prepared;
use anyhow::{anyhow, Context, Result};
use serde::Serialize;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

pub type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

#[derive(Debug, Clone, Serialize)]
pub struct Handshake {
    pub url: String,
    pub status: u16,
    pub request_headers: Vec<(String, String)>,
    pub response_headers: Vec<(String, String)>,
    pub protocol: Option<String>,
    pub ms: f64,
}

pub async fn connect(p: &Prepared, subprotocols: &[String]) -> Result<(Socket, Handshake)> {
    // Several crates bring rustls; pick the provider once so wss:// does not panic.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let url = p.url.replacen("http://", "ws://", 1).replacen("https://", "wss://", 1);
    if !url.starts_with("ws://") && !url.starts_with("wss://") {
        return Err(anyhow!("WebSocket URLs start with ws:// or wss://"));
    }
    let mut req = url.as_str().into_client_request().context("invalid WebSocket URL")?;
    for (k, v) in &p.headers {
        let name: tokio_tungstenite::tungstenite::http::HeaderName = k.parse().with_context(|| format!("invalid header name {k}"))?;
        req.headers_mut().append(name, HeaderValue::from_str(v).with_context(|| format!("invalid value for header {k}"))?);
    }
    if !subprotocols.is_empty() {
        req.headers_mut().insert("Sec-WebSocket-Protocol", HeaderValue::from_str(&subprotocols.join(", "))?);
    }
    let request_headers = req
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
        .collect();
    let started = std::time::Instant::now();
    let (sock, resp) = tokio::time::timeout(
        std::time::Duration::from_millis(p.settings.timeout_ms.max(1)),
        tokio_tungstenite::connect_async(req),
    )
    .await
    .map_err(|_| anyhow!("handshake timed out"))?
    .map_err(|e| match e {
        tokio_tungstenite::tungstenite::Error::Http(r) => anyhow!(
            "the server answered the handshake with HTTP {}{}",
            r.status(),
            r.body().as_ref().map(|b| format!(": {}", String::from_utf8_lossy(b))).unwrap_or_default()
        ),
        other => anyhow!("{other}"),
    })?;
    let response_headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
        .collect();
    let protocol = resp
        .headers()
        .get("sec-websocket-protocol")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    Ok((
        sock,
        Handshake {
            url,
            status: resp.status().as_u16(),
            request_headers,
            response_headers,
            protocol,
            ms: started.elapsed().as_secs_f64() * 1000.0,
        },
    ))
}

/// Parses "0a ff 10" or "0aff10" into bytes.
pub fn parse_hex(s: &str) -> Result<Vec<u8>> {
    let clean: String = s.chars().filter(|c| !c.is_whitespace() && *c != ':').collect();
    if clean.len() % 2 != 0 {
        return Err(anyhow!("hex needs an even number of digits"));
    }
    (0..clean.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&clean[i..i + 2], 16).map_err(|_| anyhow!("'{}' is not hex", &clean[i..i + 2])))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    #[tokio::test]
    async fn echo_with_header_and_subprotocol() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            let (s, _) = l.accept().await.unwrap();
            let cb = |req: &tokio_tungstenite::tungstenite::handshake::server::Request,
                      mut resp: tokio_tungstenite::tungstenite::handshake::server::Response| {
                assert_eq!(req.headers().get("authorization").unwrap(), "Bearer t");
                resp.headers_mut().insert("sec-websocket-protocol", HeaderValue::from_static("chat"));
                Ok(resp)
            };
            let mut ws = tokio_tungstenite::accept_hdr_async(s, cb).await.unwrap();
            while let Some(Ok(m)) = ws.next().await {
                if m.is_text() || m.is_binary() {
                    ws.send(m).await.unwrap();
                }
            }
        });
        let p = Prepared {
            method: "GET".into(),
            url: format!("http://{addr}/"),
            headers: vec![("Authorization".into(), "Bearer t".into())],
            body: crate::prepare::PreparedBody::None,
            settings: Default::default(),
            missing: vec![],
            cycles: vec![],
        };
        let (mut sock, hs) = connect(&p, &["chat".into()]).await.unwrap();
        assert_eq!(hs.status, 101);
        assert_eq!(hs.protocol.as_deref(), Some("chat"));
        sock.send(Message::Text("hi".into())).await.unwrap();
        let m = sock.next().await.unwrap().unwrap();
        assert_eq!(m.into_text().unwrap().as_str(), "hi");
        assert_eq!(parse_hex("0a ff").unwrap(), vec![10, 255]);
    }
}
