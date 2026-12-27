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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_load_forget_decay_and_backward_clock_skew() {
        let dir = tempfile::tempdir().unwrap();
        let db = StateDb::open(dir.path()).unwrap();
        let mut h = History::load(db.clone()).unwrap();

        assert_eq!(h.score("app:safari", "saf", 1_000_000), 0);

        h.record("app:safari", "saf", 1_000_000).unwrap();
        // Exact pick match: 200 + 35/(1+0) + 1 = 236
        assert_eq!(h.score("app:safari", "saf", 1_000_000), 236);
        // Non-matching query: 0 + 35 + 1 = 36
        assert_eq!(h.score("app:safari", "other", 1_000_000), 36);

        // Decay after 6 days: 35 / (1 + 6) = 5 -> 5 + 1 = 6
        assert_eq!(h.score("app:safari", "other", 1_000_000 + 6 * 86400), 6);

        // Backward clock skew (now < last) clamps days to 0 instead of panicking or boosting.
        assert_eq!(h.score("app:safari", "other", 500_000), 36);

        // Count saturates at 30.
        for _ in 0..40 {
            h.record("app:safari", "", 1_000_000).unwrap();
        }
        assert_eq!(h.score("app:safari", "saf", 1_000_000), 200 + 35 + 30);

        // Persists across reload.
        let mut reloaded = History::load(db).unwrap();
        assert_eq!(reloaded.score("app:safari", "saf", 1_000_000), 265);

        // Forget removes both usage and picks.
        reloaded.forget("app:safari").unwrap();
        assert_eq!(reloaded.score("app:safari", "saf", 1_000_000), 0);
    }
}
