//! The loopback listener for the authorization code redirect. Binds to
//! loopback only, takes exactly one matching callback and shuts down.

use anyhow::{anyhow, Context, Result};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub const TIMEOUT: Duration = Duration::from_secs(300);

pub struct Listener {
    listeners: Vec<TcpListener>,
    path: String,
    pub port: u16,
}

impl Listener {
    pub async fn bind(host: &str, port: u16, path: &str) -> Result<Self> {
        let mut listeners = Vec::new();
        let addrs: &[&str] = if host == "localhost" { &["127.0.0.1", "[::1]"] } else { &["127.0.0.1"] };
        let mut last_err = None;
        for a in addrs {
            match TcpListener::bind(format!("{a}:{port}")).await {
                Ok(l) => listeners.push(l),
                Err(e) => last_err = Some(e),
            }
        }
        if listeners.is_empty() {
            let e = last_err.map(|e| e.to_string()).unwrap_or_default();
            return Err(anyhow!("port {port} is not available ({e}). Another program (or another knock login) uses it; pick a different port and register that redirect URI too"));
        }
        let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
        Ok(Self { listeners, path, port })
    }

    /// Waits for the callback and returns the full URL the browser requested.
    pub async fn wait(self) -> Result<String> {
        let path = self.path.clone();
        let port = self.port;
        let accept = async move {
            loop {
                let (mut sock, _) = match self.listeners.len() {
                    1 => self.listeners[0].accept().await?,
                    _ => tokio::select! {
                        r = self.listeners[0].accept() => r?,
                        r = self.listeners[1].accept() => r?,
                    },
                };
                let mut buf = vec![0u8; 16 * 1024];
                let n = tokio::time::timeout(Duration::from_secs(10), sock.read(&mut buf)).await.unwrap_or(Ok(0))?;
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let target = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("").to_string();
                let req_path = target.split('?').next().unwrap_or("");
                if req_path != path {
                    let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                    continue;
                }
                let failed = target.contains("error=");
                let body = page(failed);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
                return Ok::<String, anyhow::Error>(format!("http://127.0.0.1:{port}{target}"));
            }
        };
        tokio::time::timeout(TIMEOUT, accept)
            .await
            .map_err(|_| anyhow!("no callback within 5 minutes"))?
            .context("callback listener failed")
    }
}

fn page(failed: bool) -> String {
    let (title, text) = if failed {
        ("Login failed", "The provider sent an error. knock shows the details; you can close this tab.")
    } else {
        ("Logged in", "knock received the response. You can close this tab.")
    };
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><title>knock · {title}</title>
<style>body{{margin:0;height:100vh;display:grid;place-items:center;background:#101318;color:#E3E7EC;font:15px system-ui,sans-serif}}
main{{text-align:center}}h1{{font-size:20px;color:#F4F6F8;margin:18px 0 6px}}p{{color:#A9B0BC;margin:0}}</style></head>
<body><main><svg width="56" height="56" viewBox="0 0 100 100" fill="none" stroke="{color}" stroke-linecap="round" stroke-linejoin="round"><circle cx="50" cy="50" r="36" stroke-width="12"/><path d="M45 40 L55 50 L45 60" stroke-width="10"/></svg>
<h1>{title}</h1><p>{text}</p></main></body></html>"#,
        color = if failed { "#FF5C5C" } else { "#2EC4F1" }
    )
}
