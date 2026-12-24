use crate::store::StateDb;
use rusqlite::params;
use std::collections::HashMap;

pub struct History {
    db: StateDb,
    usage: HashMap<String, (i64, i64)>,
    last_pick: HashMap<String, String>,
}

impl History {
    pub fn load(db: StateDb) -> rusqlite::Result<Self> {
        let (usage, last_pick) = db.with(|conn| {
            let usage = conn
                .prepare("SELECT id, count, last FROM usage")?
                .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
                .collect::<rusqlite::Result<_>>()?;
            let last_pick = conn
                .prepare("SELECT query, id FROM picks")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            Ok((usage, last_pick))
        })?;
        Ok(Self {
            db,
            usage,
            last_pick,
        })
    }

    pub fn record(&mut self, id: &str, query: &str, now: i64) -> rusqlite::Result<()> {
        let count = self.usage.get(id).map_or(1, |v| v.0 + 1);
        self.db.with(|conn| {
            let tx = conn.transaction()?;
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
            tx.commit()
        })?;
        self.usage.insert(id.to_owned(), (count, now));
        if !query.is_empty() {
            self.last_pick.insert(query.to_owned(), id.to_owned());
        }
        Ok(())
    }

    pub fn forget(&mut self, id: &str) -> rusqlite::Result<()> {
        self.db.with(|conn| {
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM usage WHERE id = ?1", [id])?;
            tx.execute("DELETE FROM picks WHERE id = ?1", [id])?;
            tx.commit()
        })?;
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
