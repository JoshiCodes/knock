//! WebSocket sessions, one per tab. Frames are pushed to the UI as events.

use crate::commands::{build_context, ScopeArgs};
use crate::state::AppState;
use futures_util::{SinkExt, StreamExt};
use knock_core::model::WsFormat;
use knock_core::prepare::prepare;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::{Bytes, Message};

#[derive(Default)]
pub struct WsState {
    sessions: Mutex<HashMap<String, mpsc::UnboundedSender<Cmd>>>,
}

enum Cmd {
    Send(Message),
    Close,
}

#[derive(Clone, Serialize)]
struct WsEvent {
    tab: String,
    at: i64,
    /// open, text, binary, ping, pong, close, error, status
    kind: &'static str,
    /// in, out, sys
    dir: &'static str,
    data: String,
    size: usize,
}

fn emit(app: &AppHandle, tab: &str, kind: &'static str, dir: &'static str, data: String, size: usize) {
    let _ = app.emit(
        "ws-event",
        WsEvent { tab: tab.into(), at: chrono::Utc::now().timestamp_millis(), kind, dir, data, size },
    );
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")
}

#[derive(Deserialize)]
pub struct WsArgs {
    #[serde(flatten)]
    pub scope: ScopeArgs,
    pub tab: String,
}

#[tauri::command]
pub async fn ws_connect(app: AppHandle, args: WsArgs) -> Result<(), String> {
    ws_close(app.clone(), args.tab.clone());
    let (tx, rx) = mpsc::unbounded_channel();
    app.state::<WsState>().sessions.lock().unwrap().insert(args.tab.clone(), tx);
    let reconnect = args.scope.request.ws.as_ref().is_some_and(|w| w.auto_reconnect);
    tauri::async_runtime::spawn(run(app, args, rx, reconnect));
    Ok(())
}

async fn run(app: AppHandle, args: WsArgs, mut rx: mpsc::UnboundedReceiver<Cmd>, reconnect: bool) {
    let tab = args.tab.clone();
    let mut attempt = 0u32;
    loop {
        match session(&app, &args, &mut rx).await {
            Ok(true) => return, // closed by the user
            Ok(false) => emit(&app, &tab, "close", "sys", "connection closed by the server".into(), 0),
            Err(e) => emit(&app, &tab, "error", "sys", e, 0),
        }
        let still_open = app.state::<WsState>().sessions.lock().unwrap().contains_key(&tab);
        if !reconnect || !still_open {
            app.state::<WsState>().sessions.lock().unwrap().remove(&tab);
            emit(&app, &tab, "status", "sys", "disconnected".into(), 0);
            return;
        }
        attempt += 1;
        let wait = Duration::from_secs((1u64 << attempt.min(5)).min(30));
        emit(&app, &tab, "status", "sys", format!("reconnecting in {} s (attempt {attempt})", wait.as_secs()), 0);
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            cmd = rx.recv() => {
                if matches!(cmd, None | Some(Cmd::Close)) {
                    emit(&app, &tab, "status", "sys", "disconnected".into(), 0);
                    return;
                }
            }
        }
    }
}

/// Ok(true) when the user closed it, Ok(false) when the server did.
async fn session(app: &AppHandle, args: &WsArgs, rx: &mut mpsc::UnboundedReceiver<Cmd>) -> Result<bool, String> {
    let tab = &args.tab;
    let state = app.state::<AppState>();
    let ctx = build_context(app, &state, &args.scope).map_err(|e| format!("{e:#}"))?;
    let mut p = prepare(&args.scope.request, &ctx).map_err(|e| format!("{e:#}"))?;
    let host = crate::oauth::Host::new(app.clone(), args.scope.col.clone(), args.scope.env.clone());
    let auth = knock_core::auth::apply(&ctx.auth, &mut p, &ctx.resolver, Some(&host), false, &ctx.root).await;
    if auth.failed() {
        let _ = app.emit("ws-auth", (tab.clone(), &auth));
        return Err("authentication failed, see the Auth tab".into());
    }
    let protocols = args.scope.request.ws.as_ref().map(|w| w.subprotocols.clone()).unwrap_or_default();
    emit(app, tab, "status", "sys", format!("connecting to {}", p.url), 0);
    let (sock, hs) = knock_core::ws::connect(&p, &protocols).await.map_err(|e| format!("{e:#}"))?;
    let _ = app.emit("ws-handshake", (tab.clone(), &hs, &auth));
    emit(app, tab, "open", "sys", format!("connected in {:.0} ms{}", hs.ms, hs.protocol.as_ref().map(|p| format!(", protocol {p}")).unwrap_or_default()), 0);

    let (mut write, mut read) = sock.split();
    loop {
        tokio::select! {
            cmd = rx.recv() => match cmd {
                Some(Cmd::Send(m)) => {
                    let (kind, data, size) = describe(&m);
                    if let Err(e) = write.send(m).await {
                        return Err(format!("send failed: {e}"));
                    }
                    emit(app, tab, kind, "out", data, size);
                }
                Some(Cmd::Close) | None => {
                    let _ = write.send(Message::Close(None)).await;
                    emit(app, tab, "close", "sys", "closed".into(), 0);
                    return Ok(true);
                }
            },
            msg = read.next() => match msg {
                Some(Ok(Message::Close(frame))) => {
                    let why = frame.map(|f| format!("code {} {}", u16::from(f.code), f.reason)).unwrap_or_default();
                    emit(app, tab, "close", "in", why, 0);
                    return Ok(false);
                }
                Some(Ok(m)) => {
                    let (kind, data, size) = describe(&m);
                    emit(app, tab, kind, "in", data, size);
                }
                Some(Err(e)) => return Err(e.to_string()),
                None => return Ok(false),
            }
        }
    }
}

fn describe(m: &Message) -> (&'static str, String, usize) {
    match m {
        Message::Text(t) => ("text", t.to_string(), t.len()),
        Message::Binary(b) => ("binary", hex(b), b.len()),
        Message::Ping(b) => ("ping", hex(b), b.len()),
        Message::Pong(b) => ("pong", hex(b), b.len()),
        Message::Close(_) => ("close", String::new(), 0),
        Message::Frame(_) => ("binary", String::new(), 0),
    }
}

#[tauri::command]
pub fn ws_send(
    app: AppHandle,
    tab: String,
    format: WsFormat,
    content: String,
    file: Option<String>,
    scope: Option<ScopeArgs>,
) -> Result<(), String> {
    // Messages may use {{variables}} like any other field.
    let content = match &scope {
        Some(s) => {
            let state = app.state::<AppState>();
            let ctx = build_context(&app, &state, s).map_err(|e| format!("{e:#}"))?;
            let text = ctx.resolver.apply(&content);
            if format == WsFormat::Json {
                knock_core::prepare::strip_json_comments(&text)
            } else {
                text
            }
        }
        None => content,
    };
    let msg = if let Some(f) = file {
        Message::Binary(Bytes::from(std::fs::read(&f).map_err(|e| format!("{f}: {e}"))?))
    } else {
        match format {
            WsFormat::Hex => Message::Binary(Bytes::from(knock_core::ws::parse_hex(&content).map_err(|e| e.to_string())?)),
            _ => Message::Text(content.into()),
        }
    };
    let state = app.state::<WsState>();
    let sessions = state.sessions.lock().unwrap();
    let tx = sessions.get(&tab).ok_or("not connected")?;
    tx.send(Cmd::Send(msg)).map_err(|_| "not connected".to_string())
}

#[tauri::command]
pub fn ws_ping(app: AppHandle, tab: String) -> Result<(), String> {
    let state = app.state::<WsState>();
    let sessions = state.sessions.lock().unwrap();
    let tx = sessions.get(&tab).ok_or("not connected")?;
    tx.send(Cmd::Send(Message::Ping(Bytes::from_static(b"knock")))).map_err(|_| "not connected".to_string())
}

#[tauri::command]
pub fn ws_close(app: AppHandle, tab: String) {
    if let Some(tx) = app.state::<WsState>().sessions.lock().unwrap().remove(&tab) {
        let _ = tx.send(Cmd::Close);
    }
}
