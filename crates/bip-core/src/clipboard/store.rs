use super::{
    Entry,
    format::{describe, image_ext, plain, text_item, text_kind},
};
use bip_platform::{crypto::Sha256, pasteboard::Item};
use rusqlite::{Connection, ErrorCode, OptionalExtension, TransactionBehavior, params};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(super) struct Store {
    db: Connection,
    images: PathBuf,
}

fn fingerprint(items: &[Item]) -> i64 {
    let mut hasher = Sha256::new();
    hasher.update(&(items.len() as u64).to_le_bytes());
    for item in items {
        hasher.update(&(item.len() as u64).to_le_bytes());
        for (ty, bytes) in item {
            hasher.update(&(ty.len() as u64).to_le_bytes());
            hasher.update(ty.as_bytes());
            hasher.update(&(bytes.len() as u64).to_le_bytes());
            hasher.update(bytes);
        }
    }
    let digest = hasher.finalize();
    i64::from_le_bytes(digest[..8].try_into().unwrap())
}

fn is_corrupt_sqlite(err: &rusqlite::Error) -> bool {
    matches!(
        err.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

pub(super) fn populate_missing(entries: &mut [Entry]) {
    for entry in entries {
        entry.missing = entry.files.iter().any(|path| !path.exists())
            || entry.image.as_ref().is_some_and(|p| !p.exists());
    }
}

impl Store {
    pub fn open(data: &Path) -> Result<Self> {
        let root = data.join("clipboard");
        let images = root.join("images");
        crate::store::create_private_dir(&images)?;
        let path = root.join("history.sqlite3");
        match Self::open_db(&path, &images) {
            Ok(store) => Ok(store),
            Err(err)
                if err
                    .downcast_ref::<rusqlite::Error>()
                    .is_some_and(is_corrupt_sqlite) =>
            {
                eprintln!("Clipboard: quarantining corrupt history.sqlite3 ({err})");
                let backup = root.join("history.sqlite3.corrupt");
                let _ = fs::rename(&path, &backup);
                let _ = fs::remove_file(root.join("history.sqlite3-wal"));
                let _ = fs::remove_file(root.join("history.sqlite3-shm"));
                Self::open_db(&path, &images)
            }
            Err(err) => Err(err),
        }
    }

    fn open_db(path: &Path, images: &Path) -> Result<Self> {
        crate::store::open_private_append(path)?;
        let mut db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA busy_timeout=5000; PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON;",
        )?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        match version {
            0 => tx.execute_batch(
                "
                CREATE TABLE IF NOT EXISTS settings(consented INTEGER NOT NULL);
                INSERT INTO settings VALUES(0);
                CREATE TABLE IF NOT EXISTS entries(
                    id INTEGER PRIMARY KEY AUTOINCREMENT, fingerprint INTEGER NOT NULL,
                    kind TEXT NOT NULL, preview TEXT NOT NULL, files TEXT NOT NULL, image TEXT,
                    copied INTEGER NOT NULL, position INTEGER NOT NULL, pin INTEGER);
                CREATE INDEX IF NOT EXISTS copies ON entries(fingerprint);
                CREATE INDEX IF NOT EXISTS recent ON entries(position);
                CREATE INDEX IF NOT EXISTS expiry ON entries(copied) WHERE pin IS NULL;
                CREATE TABLE IF NOT EXISTS formats(
                    entry INTEGER REFERENCES entries ON DELETE CASCADE, item INTEGER, slot INTEGER,
                    type TEXT NOT NULL, bytes BLOB, PRIMARY KEY(entry, item, slot));
                CREATE VIRTUAL TABLE IF NOT EXISTS search USING fts5(body, tokenize='trigram case_sensitive 1');
                INSERT INTO search(search, rank) VALUES('secure-delete', 1);
                CREATE TRIGGER IF NOT EXISTS cleanup AFTER DELETE ON entries BEGIN
                    DELETE FROM search WHERE rowid=old.id;
                END;
                PRAGMA user_version=1;",
            )?,
            1..=4 => (),
            _ => return Err("Unsupported clipboard history schema".into()),
        }
        // Names are sparse. Keep the original full-text index intact during migration.
        if version < 2 {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS names(entry INTEGER PRIMARY KEY REFERENCES entries ON DELETE CASCADE,
                    name TEXT NOT NULL, folded TEXT NOT NULL);
                PRAGMA user_version=2;",
            )?;
        }
        if version < 3 {
            let has_col: bool = tx
                .prepare("SELECT 1 FROM pragma_table_info('entries') WHERE name='has_png'")?
                .exists([])?;
            if !has_col {
                tx.execute(
                    "ALTER TABLE entries ADD COLUMN has_png INTEGER NOT NULL DEFAULT 0",
                    [],
                )?;
            }
            tx.execute(
                "UPDATE entries SET has_png = (
                    kind='image' AND NOT EXISTS(
                        SELECT item FROM formats WHERE entry=entries.id GROUP BY item
                        HAVING MAX(type IN ('public.png','image/png'))=0
                    )
                )",
                [],
            )?;
            tx.pragma_update(None, "user_version", 3)?;
        }
        if version < 4 {
            let has_col: bool = tx
                .prepare("SELECT 1 FROM pragma_table_info('entries') WHERE name='source'")?
                .exists([])?;
            if !has_col {
                tx.execute(
                    "ALTER TABLE entries ADD COLUMN source TEXT NOT NULL DEFAULT ''",
                    [],
                )?;
            }
            tx.pragma_update(None, "user_version", 4)?;
        }
        tx.commit()?;
        // A crash between SQLite commit/rollback and file cleanup can leave orphan images.
        for entry in fs::read_dir(images)? {
            let entry = entry?;
            let path = entry.path();
            if let Ok(id) = entry.file_name().to_string_lossy().parse::<i64>()
                && !db
                    .prepare_cached("SELECT 1 FROM entries WHERE id=?")?
                    .exists([id])?
            {
                if path.is_dir() {
                    fs::remove_dir_all(&path)?;
                } else {
                    fs::remove_file(&path)?;
                }
            }
        }
        Ok(Self {
            db,
            images: images.to_path_buf(),
        })
    }

    pub fn consented(&self) -> Result<bool> {
        Ok(self
            .db
            .query_row("SELECT consented FROM settings", [], |r| r.get(0))?)
    }

    pub fn set_consent(&self, consented: bool) -> Result<()> {
        self.db
            .execute("UPDATE settings SET consented=?", [consented])?;
        Ok(())
    }

    fn duplicate(&self, items: &[Item], fingerprint: i64) -> Result<Option<i64>> {
        // The hash only narrows the comparison. A collision must never replace a copy.
        let mut candidates = self
            .db
            .prepare_cached("SELECT id FROM entries WHERE fingerprint=?")?;
        for id in candidates.query_map([fingerprint], |r| r.get::<_, i64>(0))? {
            let id = id?;
            if self.items(id)? == items {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    #[cfg(test)]
    pub fn capture(&mut self, items: &[Item], now: i64) -> Result<()> {
        self.capture_from(items, now, None)
    }

    pub fn capture_from(&mut self, items: &[Item], now: i64, source: Option<&str>) -> Result<()> {
        let source = source.map(str::trim).unwrap_or("");
        let fingerprint = fingerprint(items);
        if let Some(id) = self.duplicate(items, fingerprint)? {
            self.db.execute(
                "UPDATE entries SET copied=?1, position=(SELECT MAX(position)+1 FROM entries),
                    source=CASE WHEN ?3 != '' THEN ?3 ELSE source END
                WHERE id=?2 AND pin IS NULL",
                (now, id, source),
            )?;
            return Ok(());
        }
        let (kind, text, files) = describe(items)?;
        let has_png = kind == "image"
            && items.iter().all(|item| {
                item.iter()
                    .any(|(ty, _)| ty == "public.png" || ty == "image/png")
            });
        let preview: String = text.chars().take(2048).collect();
        let tx = self.db.transaction()?;
        tx.execute(
            "INSERT INTO entries(fingerprint, kind, preview, files, copied, position, has_png, source)
            VALUES(?,?,?,?,?,(SELECT COALESCE(MAX(position),0)+1 FROM entries),?,?)",
            params![
                fingerprint,
                kind,
                preview,
                serde_json::to_string(&files)?,
                now,
                has_png,
                source
            ],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO search(rowid,body) VALUES(?,?)",
            (id, text.to_lowercase()),
        )?;
        let dir = self.images.join(id.to_string());
        let mut has_images = false;
        let result = (|| -> Result<()> {
            for (i, item) in items.iter().enumerate() {
                for (j, (ty, bytes)) in item.iter().enumerate() {
                    let blob = if let Some(ext) = image_ext(ty) {
                        let name = format!("{i}-{j}.{ext}");
                        if !has_images {
                            crate::store::create_private_dir(&dir)?;
                            has_images = true;
                            tx.execute("UPDATE entries SET image=? WHERE id=?", (&name, id))?;
                        }
                        crate::store::create_private_new(&dir.join(name))?.write_all(bytes)?;
                        None
                    } else {
                        Some(bytes)
                    };
                    tx.execute(
                        "INSERT INTO formats VALUES(?,?,?,?,?)",
                        params![id, i as i64, j as i64, ty, blob],
                    )?;
                }
            }
            tx.commit()?;
            Ok(())
        })();
        if result.is_err() && has_images {
            fs::remove_dir_all(dir)?;
        }
        result
    }

    fn items(&self, id: i64) -> Result<Vec<Item>> {
        let mut stmt = self.db.prepare(
            "SELECT item, slot, type, bytes FROM formats
            WHERE entry=? ORDER BY item, slot",
        )?;
        let mut rows = stmt.query([id])?;
        let mut items = Vec::<Item>::new();
        while let Some(row) = rows.next()? {
            let i = usize::try_from(row.get::<_, i64>(0)?)?;
            let j: i64 = row.get(1)?;
            let ty: String = row.get(2)?;
            let bytes = match row.get::<_, Option<Vec<u8>>>(3)? {
                Some(data) => data,
                None => {
                    let ext = image_ext(&ty).ok_or("Unknown stored image type")?;
                    fs::read(self.images.join(format!("{id}/{i}-{j}.{ext}")))?
                }
            };
            if i == items.len() {
                items.push(Vec::new());
            }
            items
                .get_mut(i)
                .ok_or("Missing clipboard item")?
                .push((ty, bytes));
        }
        if items.is_empty() {
            return Err("Clipboard entry no longer available".into());
        }
        Ok(items)
    }

    pub fn files(&self, id: i64) -> Result<Vec<PathBuf>> {
        let files: String = self
            .db
            .query_row("SELECT files FROM entries WHERE id=?", [id], |r| r.get(0))
            .optional()?
            .ok_or("Clipboard entry no longer available")?;
        Ok(serde_json::from_str(&files)?)
    }

    pub fn restore(&self, id: i64) -> Result<Vec<Item>> {
        if self.files(id)?.iter().any(|p| !p.exists()) {
            return Err("A copied file was moved, deleted or is inaccessible".into());
        }
        self.items(id)
    }

    /// Only the previewed representation, never a file reference or its thumbnail.
    pub fn image_path(&self, id: i64) -> Result<PathBuf> {
        let name: String = self
            .db
            .query_row(
                "SELECT image FROM entries WHERE id=? AND kind='image' AND image IS NOT NULL",
                [id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or("No saved image available")?;
        let dir = self.images.join(id.to_string());
        let path = dir.join(name);
        if path.parent() != Some(&dir) || !path.is_file() {
            return Err("Image moved, deleted or inaccessible".into());
        }
        Ok(path)
    }

    pub fn target(&self, id: i64) -> Result<String> {
        let (kind, files): (String, String) = self
            .db
            .query_row(
                "SELECT kind, files FROM entries WHERE id=?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or("Clipboard entry no longer available")?;
        let path = match kind.as_str() {
            "link" => {
                let url = self.text(id)?;
                if text_kind(&url) != "link" {
                    return Err("Invalid clipboard link".into());
                }
                return Ok(url.trim().into());
            }
            "image" => self.image_path(id)?,
            "files" => {
                let mut list: Vec<PathBuf> = serde_json::from_str(&files)?;
                if list.len() != 1 {
                    return Err("Expected a link, image or single file".into());
                }
                list.remove(0)
            }
            _ => return Err("Expected a link, image or single file".into()),
        };
        if !path.is_absolute() || !path.exists() {
            return Err("File moved, deleted or inaccessible".into());
        }
        Ok(path.to_str().ok_or("Invalid file name")?.into())
    }

    pub fn text(&self, id: i64) -> Result<String> {
        if !self
            .db
            .prepare_cached(
                "SELECT 1 FROM entries WHERE id=? AND kind IN ('text','link','email','color')",
            )?
            .exists([id])?
        {
            return Err("No text entry available".into());
        }
        // The preview may be truncated or a format name. Require every item to have real text.
        let items = self.items(id)?;
        let parts = items
            .iter()
            .map(plain)
            .collect::<Option<Vec<_>>>()
            .ok_or("This copy has no plain text representation")?;
        Ok(parts.join("\n"))
    }

    pub fn edit(&mut self, id: i64, text: &str) -> Result<()> {
        if self.text(id)? == text {
            return Ok(());
        }
        let items = [text_item(text.to_owned())];
        let hash = fingerprint(&items);
        if self.duplicate(&items, hash)?.is_some() {
            return Err("That text is already in history".into());
        }
        let preview: String = text.chars().take(2048).collect();
        let tx = self.db.transaction()?;
        tx.execute(
            "UPDATE entries SET fingerprint=?, kind=?, preview=? WHERE id=?",
            (hash, text_kind(text), preview, id),
        )?;
        tx.execute(
            "UPDATE search SET body=? WHERE rowid=?",
            (text.to_lowercase(), id),
        )?;
        tx.execute("DELETE FROM formats WHERE entry=?", [id])?;
        let (ty, bytes) = &items[0][0];
        tx.execute("INSERT INTO formats VALUES(?,0,0,?,?)", (id, ty, bytes))?;
        tx.commit()?;
        Ok(())
    }

    pub fn rename(&self, id: i64, name: &str) -> Result<()> {
        if !self
            .db
            .prepare_cached("SELECT 1 FROM entries WHERE id=?")?
            .exists([id])?
        {
            return Err("Clipboard entry no longer available".into());
        }
        let name = name.trim();
        if name.is_empty() {
            self.db.execute("DELETE FROM names WHERE entry=?", [id])?;
        } else {
            self.db.execute(
                "INSERT OR REPLACE INTO names VALUES(?,?,?)",
                (id, name, name.to_lowercase()),
            )?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn search(&self, query: &str, kind: Option<&str>, limit: usize) -> Result<Vec<Entry>> {
        let mut entries = self.search_raw(query, kind, limit)?;
        populate_missing(&mut entries);
        Ok(entries)
    }

    pub fn search_raw(&self, query: &str, kind: Option<&str>, limit: usize) -> Result<Vec<Entry>> {
        let query = query.trim().to_lowercase();
        // Use a quoted literal phrase, not an FTS expression supplied by the user.
        let (condition, needle) = if query.is_empty() {
            ("?1=''", query.clone())
        } else if query.chars().count() < 3 || query.contains('\0') {
            (
                "id IN (SELECT rowid FROM search WHERE instr(body,?1)>0)",
                query.clone(),
            )
        } else {
            (
                "id IN (SELECT rowid FROM search WHERE search MATCH ?1)",
                format!("\"{}\"", query.replace('"', "\"\"")),
            )
        };
        let mut stmt = self.db.prepare_cached(&format!(
            "SELECT id, kind, preview, files, image, copied, pin IS NOT NULL,
                COALESCE((SELECT name FROM names WHERE entry=id), ''), has_png, source
            FROM entries WHERE ({condition} OR id IN (SELECT entry FROM names WHERE instr(folded,?4)>0))
            AND (?2 IS NULL OR kind=?2)
            ORDER BY pin ASC NULLS LAST, position DESC LIMIT ?3"
        ))?;
        let mut rows = stmt.query(params![needle, kind, i64::try_from(limit)?, query])?;
        let mut results = Vec::new();
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let files: Vec<PathBuf> = serde_json::from_str(&row.get::<_, String>(3)?)?;
            let image = row
                .get::<_, Option<String>>(4)?
                .map(|name| self.images.join(id.to_string()).join(name));
            let source: String = row.get(9)?;
            results.push(Entry {
                id,
                kind: row.get(1)?,
                preview: row.get(2)?,
                missing: false,
                files,
                image,
                copied_at: row.get(5)?,
                pinned: row.get(6)?,
                name: row.get(7)?,
                has_png: row.get(8)?,
                source: (!source.is_empty()).then_some(source),
            });
        }
        Ok(results)
    }

    pub fn pin(&self, id: i64, pinned: bool, now: i64) -> Result<()> {
        let changed = if pinned {
            self.db.execute("UPDATE entries SET pin=COALESCE(pin,(SELECT COALESCE(MAX(pin),0)+1 FROM entries)) WHERE id=?", [id])?
        } else {
            self.db.execute("UPDATE entries SET pin=NULL, copied=?, position=(SELECT MAX(position)+1 FROM entries) WHERE id=?", (now, id))?
        };
        if changed == 0 {
            return Err("Clipboard entry no longer available".into());
        }
        Ok(())
    }

    pub fn delete(&self, id: i64) -> Result<()> {
        if self.db.execute("DELETE FROM entries WHERE id=?", [id])? == 0 {
            return Err("Clipboard entry no longer available".into());
        }
        self.remove_images(id)
    }

    fn remove_images(&self, id: i64) -> Result<()> {
        if let Err(error) = fs::remove_dir_all(self.images.join(id.to_string()))
            && error.kind() != ErrorKind::NotFound
        {
            return Err(error.into());
        }
        Ok(())
    }

    pub fn delete_range(&self, range: &str, now: i64) -> Result<usize> {
        let (start, end) = match range {
            "5m" => (now.saturating_sub(300), now),
            "15m" => (now.saturating_sub(900), now),
            "30m" => (now.saturating_sub(1800), now),
            "1h" => (now.saturating_sub(3600), now),
            "24h" => (now.saturating_sub(86_400), now),
            "all" => (i64::MIN, i64::MAX),
            _ => return Err("Invalid clipboard deletion range".into()),
        };
        // Delete the rows, formats, names and index entries atomically before deleting files.
        let deleted = self.db.prepare(
            "DELETE FROM entries WHERE pin IS NULL AND copied BETWEEN ? AND ? RETURNING id, image IS NOT NULL",
        )?.query_map((start, end), |row| Ok((row.get::<_, i64>(0)?, row.get::<_, bool>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut result = Ok(deleted.len());
        for (id, image) in deleted {
            if image && let Err(error) = self.remove_images(id) {
                result = Err(error);
            }
        }
        result
    }

    pub fn expire(&self, days: Option<u32>, now: i64) -> Result<()> {
        let Some(days) = days else { return Ok(()) };
        let cutoff = now.saturating_sub(i64::from(days).saturating_mul(86_400));
        let deleted = self
            .db
            .prepare_cached(
                "DELETE FROM entries WHERE pin IS NULL AND copied < ? RETURNING id, image IS NOT NULL",
            )?
            .query_map([cutoff], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut result = Ok(());
        for (id, image) in deleted {
            if image && let Err(error) = self.remove_images(id) {
                result = Err(error);
            }
        }
        result
    }

    pub fn disk_usage(&self) -> Result<u64> {
        let mut size = fs::metadata(self.images.with_file_name("history.sqlite3"))?.len();
        for dir in fs::read_dir(&self.images)? {
            let dir = dir?;
            if dir.file_type()?.is_dir() {
                for file in fs::read_dir(dir.path())? {
                    size += file?.metadata()?.len();
                }
            }
        }
        Ok(size)
    }
}

#[test]
fn short_and_trigram_search_cover_the_entire_history_and_treat_queries_literally() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(dir.path())?;
    // The fixture doesn't need a physical disk sync for each of its 10,000 transactions.
    store
        .db
        .execute_batch("PRAGMA synchronous=OFF; PRAGMA journal_mode=MEMORY;")?;
    for n in 0..10_000 {
        let sample = match n {
            0 => "Zqv Ёжя \"or\"".to_owned(),
            1 => "Zqx Ёжэ".to_owned(),
            2 => "Zbx Ёьх".to_owned(),
            _ => format!("Example {n}"),
        };
        store.capture(
            &[vec![("public.utf8-plain-text".into(), sample.into_bytes())]],
            n,
        )?;
    }
    for (query, count) in [
        ("z", 3),
        ("ZQ", 2),
        ("zQV", 1),
        ("ё", 3),
        ("Ёж", 2),
        ("ёЖЯ", 1),
        ("\"or\"", 1),
    ] {
        let rows = store.search(query, Some("text"), 10)?;
        assert_eq!(rows.len(), count, "{query}");
        assert!(
            rows.iter()
                .all(|r| r.preview.to_lowercase().contains(&query.to_lowercase()))
        );
    }
    assert!(store.search("z", Some("email"), 1)?.is_empty());
    Ok(())
}

#[test]
fn handles_stray_file_in_images_and_corrupt_history_db() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let images = dir.path().join("clipboard/images");
    fs::create_dir_all(&images)?;
    // A stray regular file with a numeric name must not break Store::open with ENOTDIR.
    fs::write(images.join("999"), b"stray")?;
    // Corrupt sqlite DB must be quarantined and recreated cleanly.
    fs::write(dir.path().join("clipboard/history.sqlite3"), b"not a sqlite db")?;

    let mut store = Store::open(dir.path())?;
    assert!(!images.join("999").exists());
    assert!(dir.path().join("clipboard/history.sqlite3.corrupt").exists());
    let item = vec![("public.utf8-plain-text".into(), b"hello".to_vec())];
    assert_eq!(
        fingerprint(std::slice::from_ref(&item)),
        fingerprint(std::slice::from_ref(&item))
    );
    store.capture(&[item], 100)?;
    assert_eq!(store.search("hello", None, 10)?.len(), 1);
    Ok(())
}
