use rusqlite::{Connection, params};
use std::{collections::HashMap, path::Path};

#[derive(Default)]
pub struct History {
    usage: HashMap<String, (i64, i64)>,
    last_pick: HashMap<String, String>,
}

impl History {
    pub fn load(path: &Path) -> rusqlite::Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS usage(id TEXT PRIMARY KEY, count INTEGER NOT NULL, last INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS picks(query TEXT PRIMARY KEY, id TEXT NOT NULL);
            PRAGMA user_version=1;")?;
        let usage = db
            .prepare("SELECT id, count, last FROM usage")?
            .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
            .collect::<rusqlite::Result<_>>()?;
        let last_pick = db
            .prepare("SELECT query, id FROM picks")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Self { usage, last_pick })
    }

    pub fn record(&mut self, path: &Path, id: &str, query: &str, now: i64) -> rusqlite::Result<()> {
        let mut db = Connection::open(path)?;
        let tx = db.transaction()?;
        let count = self.usage.get(id).map_or(1, |v| v.0 + 1);
        tx.execute(
            "INSERT OR REPLACE INTO usage VALUES (?1, ?2, ?3)",
            params![id, count, now],
        )?;
        if !query.is_empty() {
            tx.execute(
                "INSERT OR REPLACE INTO picks VALUES (?1, ?2)",
                params![query, id],
            )?;
        }
        tx.commit()?;
        self.usage.insert(id.to_owned(), (count, now));
        if !query.is_empty() {
            self.last_pick.insert(query.to_owned(), id.to_owned());
        }
        Ok(())
    }

    pub fn forget(&mut self, path: &Path, id: &str) -> rusqlite::Result<()> {
        let mut db = Connection::open(path)?;
        let tx = db.transaction()?;
        tx.execute("DELETE FROM usage WHERE id = ?1", [id])?;
        tx.execute("DELETE FROM picks WHERE id = ?1", [id])?;
        tx.commit()?;
        self.usage.remove(id);
        self.last_pick.retain(|_, value| value != id);
        Ok(())
    }

    pub fn score(&self, id: &str, query: &str, now: i64) -> i64 {
        let Some(&(count, last)) = self.usage.get(id) else {
            return 0;
        };
        let boost = if self.last_pick.get(query).is_some_and(|v| v == id) {
            200
        } else {
            0
        };
        let days = (now - last).max(0) / 86400;
        boost + 35 / (1 + days) + count.min(30)
    }
}
