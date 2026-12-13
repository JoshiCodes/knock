//! Local SQLite store: history, cookie jars, persisted runtime variables and
//! globals. Nothing in here is ever written to a collection folder.

use anyhow::Result;
use indexmap::IndexMap;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            at TEXT NOT NULL,
            collection TEXT NOT NULL DEFAULT '',
            request_id TEXT,
            name TEXT NOT NULL DEFAULT '',
            method TEXT NOT NULL,
            url TEXT NOT NULL,
            status INTEGER,
            duration_ms REAL,
            size INTEGER,
            error TEXT,
            request TEXT NOT NULL,
            response_meta TEXT,
            response_body BLOB
        );
        CREATE INDEX IF NOT EXISTS history_at ON history(at DESC);
        CREATE TABLE IF NOT EXISTS cookie_jars (
            collection TEXT PRIMARY KEY,
            json TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS runtime_vars (
            collection TEXT NOT NULL,
            name TEXT NOT NULL,
            value TEXT NOT NULL,
            PRIMARY KEY (collection, name)
        );
        CREATE TABLE IF NOT EXISTS globals (
            name TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS kv (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        "#,
    )?;
    // Added after the first release; fails harmlessly once the column exists.
    let _ = conn.execute("ALTER TABLE history ADD COLUMN url_template TEXT", []);
    Ok(conn)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub at: String,
    pub collection: String,
    pub request_id: Option<String>,
    pub name: String,
    pub method: String,
    pub url: String,
    pub status: Option<u16>,
    pub duration_ms: Option<f64>,
    pub size: Option<u64>,
    pub error: Option<String>,
    pub has_body: bool,
}

pub struct NewHistory<'a> {
    pub collection: &'a str,
    pub request_id: Option<&'a str>,
    pub name: &'a str,
    pub method: &'a str,
    pub url: &'a str,
    /// The URL as written, with variables.
    pub url_template: &'a str,
    pub status: Option<u16>,
    pub duration_ms: Option<f64>,
    pub size: Option<u64>,
    pub error: Option<&'a str>,
    pub request_json: &'a str,
    pub response_meta: Option<&'a str>,
    pub response_body: Option<&'a [u8]>,
}

pub fn history_add(c: &Connection, h: NewHistory<'_>, total_limit: u64) -> Result<i64> {
    c.execute(
        "INSERT INTO history (at, collection, request_id, name, method, url, status, duration_ms, size, error, request, response_meta, response_body, url_template)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            chrono::Utc::now().to_rfc3339(),
            h.collection,
            h.request_id,
            h.name,
            h.method,
            h.url,
            h.status,
            h.duration_ms,
            h.size,
            h.error,
            h.request_json,
            h.response_meta,
            h.response_body,
            h.url_template,
        ],
    )?;
    let id = c.last_insert_rowid();
    // Keep stored bodies under the total budget by dropping the oldest ones.
    let total: i64 = c.query_row(
        "SELECT COALESCE(SUM(LENGTH(response_body)), 0) FROM history",
        [],
        |r| r.get(0),
    )?;
    if total as u64 > total_limit {
        c.execute(
            "UPDATE history SET response_body = NULL WHERE id IN (
                SELECT id FROM history WHERE response_body IS NOT NULL ORDER BY id ASC LIMIT 50)",
            [],
        )?;
    }
    c.execute(
        "DELETE FROM history WHERE id NOT IN (SELECT id FROM history ORDER BY id DESC LIMIT 5000)",
        [],
    )?;
    Ok(id)
}

pub fn history_list(c: &Connection, query: &str, limit: u32) -> Result<Vec<HistoryEntry>> {
    let like = format!("%{}%", query.replace('%', "\\%").replace('_', "\\_"));
    let mut stmt = c.prepare(
        "SELECT id, at, collection, request_id, name, method, url, status, duration_ms, size, error, response_body IS NOT NULL
         FROM history
         WHERE ?1 = '%%' OR url LIKE ?1 ESCAPE '\\' OR name LIKE ?1 ESCAPE '\\' OR method LIKE ?1 ESCAPE '\\' OR CAST(status AS TEXT) LIKE ?1 ESCAPE '\\'
         ORDER BY id DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![like, limit], |r| {
        Ok(HistoryEntry {
            id: r.get(0)?,
            at: r.get(1)?,
            collection: r.get(2)?,
            request_id: r.get(3)?,
            name: r.get(4)?,
            method: r.get(5)?,
            url: r.get(6)?,
            status: r.get(7)?,
            duration_ms: r.get(8)?,
            size: r.get(9)?,
            error: r.get(10)?,
            has_body: r.get(11)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub struct HistoryDetail {
    pub request_json: String,
    pub url_template: Option<String>,
    pub response_meta: Option<String>,
    pub response_body: Option<Vec<u8>>,
}

pub fn history_get(c: &Connection, id: i64) -> Result<Option<HistoryDetail>> {
    Ok(c
        .query_row(
            "SELECT request, response_meta, response_body, url_template FROM history WHERE id = ?1",
            [id],
            |r| {
                Ok(HistoryDetail {
                    request_json: r.get(0)?,
                    response_meta: r.get(1)?,
                    response_body: r.get(2)?,
                    url_template: r.get(3)?,
                })
            },
        )
        .optional()?)
}

pub fn history_delete(c: &Connection, id: Option<i64>) -> Result<()> {
    match id {
        Some(id) => c.execute("DELETE FROM history WHERE id = ?1", [id])?,
        None => c.execute("DELETE FROM history", [])?,
    };
    Ok(())
}

/// The collection's jar and the jars of its folders (`<collection>/<folder>`).
pub fn jars_for(c: &Connection, collection: &str) -> Result<Vec<(String, String)>> {
    let mut stmt = c.prepare("SELECT collection, json FROM cookie_jars WHERE collection = ?1 OR collection LIKE ?1 || '/%'")?;
    let rows = stmt.query_map([collection], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn jar_save(c: &Connection, collection: &str, json: &str) -> Result<()> {
    c.execute(
        "INSERT INTO cookie_jars (collection, json) VALUES (?1, ?2)
         ON CONFLICT(collection) DO UPDATE SET json = excluded.json",
        params![collection, json],
    )?;
    Ok(())
}

pub fn runtime_load(c: &Connection, collection: &str) -> Result<IndexMap<String, String>> {
    let mut stmt = c.prepare("SELECT name, value FROM runtime_vars WHERE collection = ?1 ORDER BY name")?;
    let rows = stmt.query_map([collection], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn runtime_set(c: &Connection, collection: &str, name: &str, value: Option<&str>) -> Result<()> {
    match value {
        Some(v) => c.execute(
            "INSERT INTO runtime_vars (collection, name, value) VALUES (?1, ?2, ?3)
             ON CONFLICT(collection, name) DO UPDATE SET value = excluded.value",
            params![collection, name, v],
        )?,
        None => c.execute(
            "DELETE FROM runtime_vars WHERE collection = ?1 AND name = ?2",
            params![collection, name],
        )?,
    };
    Ok(())
}

pub fn globals_load(c: &Connection) -> Result<IndexMap<String, String>> {
    let mut stmt = c.prepare("SELECT name, value FROM globals ORDER BY name")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn globals_save(c: &Connection, vars: &IndexMap<String, String>) -> Result<()> {
    c.execute("DELETE FROM globals", [])?;
    for (k, v) in vars {
        c.execute("INSERT INTO globals (name, value) VALUES (?1, ?2)", params![k, v])?;
    }
    Ok(())
}

pub fn kv_get(c: &Connection, key: &str) -> Result<Option<String>> {
    Ok(c
        .query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

pub fn kv_set(c: &Connection, key: &str, value: &str) -> Result<()> {
    c.execute(
        "INSERT INTO kv (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_keeps_url_template() {
        let path = std::env::temp_dir().join(format!("knock-db-{}.sqlite", uuid::Uuid::new_v4()));
        let c = open(&path).unwrap();
        let h = NewHistory {
            collection: "c",
            request_id: None,
            name: "Me",
            method: "POST",
            url: "https://api.example.com/graphql",
            url_template: "{{BASE}}/graphql",
            status: Some(200),
            duration_ms: None,
            size: None,
            error: None,
            request_json: r#"{"name":"Me","type":"graphql","url":"x"}"#,
            response_meta: None,
            response_body: None,
        };
        let id = history_add(&c, h, u64::MAX).unwrap();
        assert_eq!(history_get(&c, id).unwrap().unwrap().url_template.as_deref(), Some("{{BASE}}/graphql"));
        // Opening again keeps working once the column exists.
        drop(c);
        open(&path).unwrap();
        let _ = std::fs::remove_file(path);
    }
}
