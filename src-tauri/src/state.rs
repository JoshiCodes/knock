use crate::db;
use anyhow::{anyhow, Result};
use indexmap::IndexMap;
use knock_core::http::Engine;
use knock_core::Collection;
use rusqlite::Connection;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

pub struct StoredBody {
    pub body: Vec<u8>,
    pub file: Option<PathBuf>,
}

pub struct AppState {
    pub data_dir: PathBuf,
    pub collections: RwLock<HashMap<String, Collection>>,
    pub engine: Arc<Engine>,
    pub db: Mutex<Connection>,
    /// Runtime variables per collection id ("" for loose requests).
    pub runtime: Mutex<HashMap<String, IndexMap<String, String>>>,
    pub responses: Mutex<(HashMap<String, StoredBody>, VecDeque<String>)>,
    pub inflight: Mutex<HashMap<String, tokio::task::AbortHandle>>,
    pub watchers: Mutex<HashMap<String, notify::RecommendedWatcher>>,
}

const KEEP_RESPONSES: usize = 40;

impl AppState {
    pub fn new(data_dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&data_dir)?;
        let db = db::open(&data_dir.join("knock.db"))?;
        Ok(Self {
            engine: Arc::new(Engine::new(data_dir.join("responses"))),
            data_dir,
            collections: RwLock::default(),
            db: Mutex::new(db),
            runtime: Mutex::default(),
            responses: Mutex::default(),
            inflight: Mutex::default(),
            watchers: Mutex::default(),
        })
    }

    pub fn collection(&self, id: &str) -> Result<Collection> {
        self.collections
            .read()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(|| anyhow!("collection is not open"))
    }

    pub fn with_collection<T>(&self, id: &str, f: impl FnOnce(&Collection) -> Result<T>) -> Result<T> {
        let guard = self.collections.read().unwrap();
        let c = guard.get(id).ok_or_else(|| anyhow!("collection is not open"))?;
        f(c)
    }

    pub fn reload(&self, id: &str) -> Result<()> {
        let mut guard = self.collections.write().unwrap();
        if let Some(c) = guard.get_mut(id) {
            c.reload()?;
        }
        Ok(())
    }

    pub fn runtime_vars(&self, collection: &str) -> IndexMap<String, String> {
        let mut rt = self.runtime.lock().unwrap();
        if !rt.contains_key(collection) {
            let persisted = db::runtime_load(&self.db.lock().unwrap(), collection).unwrap_or_default();
            rt.insert(collection.to_string(), persisted);
        }
        rt[collection].clone()
    }

    pub fn set_runtime(&self, collection: &str, name: &str, value: Option<String>, persist: bool) {
        self.runtime_vars(collection);
        let mut rt = self.runtime.lock().unwrap();
        let map = rt.get_mut(collection).unwrap();
        match &value {
            Some(v) => {
                map.insert(name.to_string(), v.clone());
            }
            None => {
                map.shift_remove(name);
            }
        }
        if persist || value.is_none() {
            let _ = db::runtime_set(&self.db.lock().unwrap(), collection, name, value.as_deref());
        }
    }

    pub fn store_body(&self, body: Vec<u8>, file: Option<PathBuf>) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let mut guard = self.responses.lock().unwrap();
        let (map, order) = &mut *guard;
        map.insert(id.clone(), StoredBody { body, file });
        order.push_back(id.clone());
        while order.len() > KEEP_RESPONSES {
            if let Some(old) = order.pop_front() {
                if let Some(b) = map.remove(&old) {
                    if let Some(f) = b.file {
                        let _ = std::fs::remove_file(f);
                    }
                }
            }
        }
        id
    }
}
