//! `.dai` ファイル(SQLite)の保存と読み込み。形式は `docs/design/file-format.md`。

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use daidalos_core::{Document, ElementId, OpRecord};
use rusqlite::{Connection, OptionalExtension, params};

/// `MIGRATIONS[i]` は版 i から i + 1 への移行。版は `PRAGMA user_version` に持つ
const MIGRATIONS: &[&str] = &[
    // 1: 初版
    "CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
     CREATE TABLE elements(id INTEGER PRIMARY KEY);
     CREATE TABLE components(name TEXT PRIMARY KEY, plugin TEXT NOT NULL);
     CREATE TABLE mesh_cache(element_id INTEGER NOT NULL, lod INTEGER NOT NULL, hash INTEGER NOT NULL,
                             mesh BLOB NOT NULL, PRIMARY KEY(element_id, lod));
     CREATE TABLE oplog(seq INTEGER PRIMARY KEY, record TEXT NOT NULL);",
];

pub const SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("SQLite: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error(transparent)]
    Core(#[from] daidalos_core::Error),
    #[error("ファイル: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("ファイルの版 {file} はこのアプリ(版 {supported} まで)より新しい")]
    TooNew { file: u32, supported: u32 },
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

/// 開いている `.dai` ファイル
pub struct Store {
    conn: Connection,
    /// ファイルの中身がドキュメントの最後の保存・読み込みと一致しているか(一致していれば差分保存できる)
    synced: bool,
    oplog_saved: usize,
    tables: HashSet<String>,
}

/// 保存で書いた行数
#[derive(Debug, Default, PartialEq)]
pub struct SaveStats {
    pub full: bool,
    pub rows: usize,
}

/// SQLite の整数は i64。ID は 2⁶³ を超えない
fn key(id: ElementId) -> i64 {
    id.0 as i64
}

fn table(component: &str) -> String {
    format!("\"c_{}\"", component.replace('"', "\"\""))
}

impl Store {
    /// 新しいファイルを作る。同名のファイルは上書きする
    pub fn create(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        Self::open(path)
    }

    /// ファイルを開き、古い版なら移行する
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let mut conn = Connection::open(path)?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        migrate(&mut conn)?;
        let tables = conn
            .prepare("SELECT name FROM components")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<_, _>>()?;
        Ok(Self {
            conn,
            synced: false,
            oplog_saved: 0,
            tables,
        })
    }

    /// 保存する。直前に保存・読み込みした相手なら変わった行だけを書く
    pub fn save(&mut self, doc: &mut Document) -> Result<SaveStats> {
        let dirty = doc.take_dirty();
        let tx = self.conn.transaction()?;
        let mut stats = SaveStats {
            full: !self.synced,
            rows: 0,
        };
        let mut put =
            |tx: &rusqlite::Transaction, tables: &mut HashSet<String>, id: ElementId, c: &str| -> Result<()> {
                let t = table(c);
                if tables.insert(c.to_string()) {
                    tx.execute(
                        &format!("CREATE TABLE IF NOT EXISTS {t}(id INTEGER PRIMARY KEY, data BLOB NOT NULL)"),
                        [],
                    )?;
                    let plugin = doc.component_info(c).map_or("", |i| i.plugin.as_str());
                    tx.execute("INSERT OR IGNORE INTO components VALUES(?1, ?2)", params![c, plugin])?;
                }
                match doc.encode(id, c) {
                    Some(b) => tx
                        .prepare_cached(&format!("INSERT OR REPLACE INTO {t} VALUES(?1, ?2)"))?
                        .execute(params![key(id), b])?,
                    None => tx
                        .prepare_cached(&format!("DELETE FROM {t} WHERE id = ?1"))?
                        .execute([key(id)])?,
                };
                stats.rows += 1;
                Ok(())
            };

        if !self.synced {
            tx.execute("DELETE FROM elements", [])?;
            tx.execute("DELETE FROM oplog", [])?;
            for c in &self.tables {
                tx.execute(&format!("DELETE FROM {}", table(c)), [])?;
            }
            self.oplog_saved = 0;
            let mut ins = tx.prepare_cached("INSERT INTO elements VALUES(?1)")?;
            for id in doc.elements() {
                ins.execute([key(id)])?;
                for c in doc.component_names(id) {
                    put(&tx, &mut self.tables, id, &c)?;
                }
            }
            drop(ins);
            tx.execute(
                "DELETE FROM mesh_cache WHERE element_id NOT IN (SELECT id FROM elements)",
                [],
            )?;
        } else {
            for &id in &dirty.elements {
                for c in &self.tables {
                    tx.prepare_cached(&format!("DELETE FROM {} WHERE id = ?1", table(c)))?
                        .execute([key(id)])?;
                }
                if doc.contains(id) {
                    tx.prepare_cached("INSERT OR IGNORE INTO elements VALUES(?1)")?
                        .execute([key(id)])?;
                    for c in doc.component_names(id) {
                        put(&tx, &mut self.tables, id, &c)?;
                    }
                } else {
                    tx.prepare_cached("DELETE FROM elements WHERE id = ?1")?
                        .execute([key(id)])?;
                    tx.prepare_cached("DELETE FROM mesh_cache WHERE element_id = ?1")?
                        .execute([key(id)])?;
                }
            }
            for (id, c) in &dirty.components {
                if doc.contains(*id) && !dirty.elements.contains(id) {
                    put(&tx, &mut self.tables, *id, c)?;
                }
            }
        }

        let mut log = tx.prepare_cached("INSERT INTO oplog(record) VALUES(?1)")?;
        for r in &doc.oplog()[self.oplog_saved..] {
            log.execute([serde_json::to_string(r)?])?;
        }
        drop(log);
        let mut meta = tx.prepare_cached("INSERT OR REPLACE INTO meta VALUES(?1, ?2)")?;
        meta.execute(["app_version", env!("CARGO_PKG_VERSION")])?;
        meta.execute(["next_id", &doc.next_id().to_string()])?;
        meta.execute(["plugins", &serde_json::to_string(doc.plugins())?])?;
        drop(meta);
        tx.commit()?;
        self.oplog_saved = doc.oplog().len();
        self.synced = true;
        Ok(stats)
    }

    /// 空のドキュメントに読み込む。component は先に登録しておく(未登録のものはそのまま保持する)
    pub fn load(&mut self, doc: &mut Document) -> Result<()> {
        let ids: Vec<i64> = self
            .conn
            .prepare("SELECT id FROM elements")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for id in ids {
            doc.load_element(ElementId(id as u64));
        }
        for c in &self.tables {
            let mut q = self.conn.prepare(&format!("SELECT id, data FROM {}", table(c)))?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                doc.load_component(
                    ElementId(r.get::<_, i64>(0)? as u64),
                    c,
                    r.get_ref(1)?.as_blob().map_err(rusqlite::Error::from)?,
                )?;
            }
        }
        let meta = |k: &str| -> Result<Option<String>> {
            Ok(self
                .conn
                .query_row("SELECT value FROM meta WHERE key = ?1", [k], |r| r.get(0))
                .optional()?)
        };
        let next_id = meta("next_id")?.and_then(|s| s.parse().ok()).unwrap_or(1);
        let plugins: BTreeMap<String, String> =
            meta("plugins")?.map_or(Ok(BTreeMap::new()), |s| serde_json::from_str(&s))?;
        for (p, v) in plugins {
            if doc.plugins().get(&p).is_none_or(|x| x.is_empty()) {
                doc.set_plugin_version(&p, &v);
            }
        }
        let oplog: Vec<OpRecord> = self
            .conn
            .prepare("SELECT record FROM oplog ORDER BY seq")?
            .query_map([], |r| r.get::<_, String>(0))?
            .map(|s| Ok(serde_json::from_str(&s?)?))
            .collect::<Result<_>>()?;
        self.oplog_saved = oplog.len();
        doc.finish_load(next_id, oplog);
        self.synced = true;
        Ok(())
    }

    /// 表示メッシュのキャッシュ。`hash` は元の形状パラメータのハッシュで、変わったら作り直す
    pub fn put_mesh(&self, id: ElementId, lod: u32, hash: i64, mesh: &[u8]) -> Result<()> {
        self.conn
            .prepare_cached("INSERT OR REPLACE INTO mesh_cache VALUES(?1, ?2, ?3, ?4)")?
            .execute(params![key(id), lod, hash, mesh])?;
        Ok(())
    }

    pub fn mesh(&self, id: ElementId, lod: u32) -> Result<Option<(i64, Vec<u8>)>> {
        Ok(self
            .conn
            .prepare_cached("SELECT hash, mesh FROM mesh_cache WHERE element_id = ?1 AND lod = ?2")?
            .query_row(params![key(id), lod], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?)
    }
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let v: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if v > SCHEMA_VERSION {
        return Err(StoreError::TooNew {
            file: v,
            supported: SCHEMA_VERSION,
        });
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(v as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", i as u32 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

/// 一定間隔で差分保存する。UI のループなどから `tick` を呼ぶ
pub struct AutoSave {
    pub interval: Duration,
    last: Instant,
}

impl AutoSave {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            last: Instant::now(),
        }
    }

    /// 間隔が過ぎていて変更があれば保存し、保存したら true
    pub fn tick(&mut self, store: &mut Store, doc: &mut Document) -> Result<bool> {
        if self.last.elapsed() < self.interval || !doc.is_dirty() {
            return Ok(false);
        }
        store.save(doc)?;
        self.last = Instant::now();
        Ok(true)
    }
}
