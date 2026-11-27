//! Reloads a collection when its files change outside knock (git pull, an
//! editor) and tells the frontend which files changed.

use crate::state::AppState;
use notify::{RecursiveMode, Watcher};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone, Serialize)]
struct Changed {
    collection: String,
    paths: Vec<String>,
}

pub fn start(app: &AppHandle, state: &AppState, id: &str, root: &Path) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<PathBuf>();
    let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(ev) = res {
            if matches!(ev.kind, notify::EventKind::Access(_)) {
                return;
            }
            for p in ev.paths {
                let _ = tx.send(p);
            }
        }
    });
    let Ok(mut watcher) = watcher else { return };
    if watcher.watch(root, RecursiveMode::Recursive).is_err() {
        return;
    }
    state.watchers.lock().unwrap().insert(id.to_string(), watcher);

    let app = app.clone();
    let id = id.to_string();
    let root = root.to_path_buf();
    tauri::async_runtime::spawn(async move {
        loop {
            let Some(first) = rx.recv().await else { return };
            let mut paths = vec![first];
            // Debounce: a git checkout touches many files at once.
            tokio::time::sleep(Duration::from_millis(250)).await;
            while let Ok(p) = rx.try_recv() {
                paths.push(p);
            }
            let rel: Vec<String> = paths
                .iter()
                .filter_map(|p| p.strip_prefix(&root).ok())
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .filter(|p| {
                    (p.ends_with(".yaml") || p.ends_with(".yml") || !p.contains('.'))
                        && !p.ends_with(".tmp")
                        && !p.starts_with(".git")
                })
                .collect();
            if rel.is_empty() {
                continue;
            }
            let state = app.state::<AppState>();
            if !state.collections.read().unwrap().contains_key(&id) {
                return;
            }
            let _ = state.reload(&id);
            let mut rel = rel;
            rel.sort();
            rel.dedup();
            let _ = app.emit("collection-changed", Changed { collection: id.clone(), paths: rel });
        }
    });
}
