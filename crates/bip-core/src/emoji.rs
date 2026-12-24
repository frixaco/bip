//! Per-profile overrides for the built-in Unicode picker. Run on a kernel worker.
use crate::Row;
use bip_platform::{Mac, launcher::Launcher};
use emojis::Group;
use rusqlite::Connection;
use std::{collections::HashMap, fs::OpenOptions, os::unix::fs::OpenOptionsExt, path::Path};

fn database(data: &Path) -> Result<Connection, String> {
    let path = data.join("emoji.sqlite");
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&path)
        .map_err(|e| e.to_string())?;
    let db = Connection::open(path).map_err(|e| e.to_string())?;
    match db
        .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
        .map_err(|e| e.to_string())?
    {
        0 => db
            .execute_batch(
                "BEGIN;
            CREATE TABLE IF NOT EXISTS emoji(symbol TEXT PRIMARY KEY, pin INTEGER,
                keywords TEXT NOT NULL DEFAULT '');
            PRAGMA user_version=1;
            COMMIT;",
            )
            .map_err(|e| e.to_string())?,
        1 => (),
        _ => return Err("Unsupported emoji preferences schema".into()),
    }
    Ok(db)
}

pub fn customize(data: &Path, symbol: &str, action: &str, text: &str) -> Result<(), String> {
    if !emojis::iter().any(|emoji| emoji.as_str() == symbol) {
        return Err("Unknown emoji".into());
    }
    let db = database(data)?;
    match action {
        "pin" => db.execute(
            "INSERT INTO emoji(symbol,pin) VALUES(?,(SELECT COALESCE(MAX(pin),0)+1 FROM emoji))
            ON CONFLICT(symbol) DO UPDATE SET pin=COALESCE(pin,excluded.pin)",
            [symbol],
        ),
        "unpin" => db.execute("UPDATE emoji SET pin=NULL WHERE symbol=?", [symbol]),
        "keywords" => db.execute(
            "INSERT INTO emoji(symbol,keywords) VALUES(?,?)
            ON CONFLICT(symbol) DO UPDATE SET keywords=excluded.keywords",
            (symbol, text.trim()),
        ),
        _ => return Err("Unknown emoji action".into()),
    }
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn category(group: Group) -> &'static str {
    match group {
        Group::SmileysAndEmotion => "smileys & emotion",
        Group::PeopleAndBody => "people & body",
        Group::AnimalsAndNature => "animals & nature",
        Group::FoodAndDrink => "food & drink",
        Group::TravelAndPlaces => "travel & places",
        Group::Activities => "activities",
        Group::Objects => "objects",
        Group::Symbols => "symbols",
        Group::Flags => "flags",
    }
}

/// The optional keywords prefill the editor without changing a row's label or symbol.
pub fn search(data: &Path, query: &str) -> Result<Vec<(Row, Option<String>)>, String> {
    let db = database(data)?;
    let mut prefs = db
        .prepare("SELECT symbol, pin, NULLIF(keywords,'') FROM emoji")
        .map_err(|e| e.to_string())?;
    let mut custom = prefs
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (r.get::<_, Option<i64>>(1)?, r.get::<_, Option<String>>(2)?),
            ))
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<HashMap<_, _>>>()
        .map_err(|e| e.to_string())?;
    let query = query.trim().to_lowercase();
    let covered = Mac.emoji_coverage();
    let mut rows = Vec::new();
    let mut pins = Vec::new();
    for emoji in emojis::iter() {
        let symbol = emoji.as_str();
        let (pin, keywords) = custom.remove(symbol).unwrap_or_default();
        if !query.is_empty()
            && symbol != query
            && !emoji.name().to_lowercase().contains(&query)
            && !emoji.shortcodes().any(|s| s.contains(&query))
            && !category(emoji.group()).contains(&query)
            && !keywords
                .as_ref()
                .is_some_and(|s| s.to_lowercase().contains(&query))
        {
            continue;
        }
        let row = Row {
            id: format!("emoji:{symbol}"),
            label: emoji.name().into(),
            kind: if covered(symbol) {
                "Emoji"
            } else {
                "Emoji name"
            },
            group: if pin.is_some() { "Pinned" } else { "Emoji" },
            actions: vec![
                "paste",
                "copy-emoji",
                "code",
                if pin.is_some() { "unpin" } else { "pin" },
                "keywords",
            ],
            target: symbol.into(),
        };
        if let Some(order) = pin {
            pins.push((order, (row, keywords)));
        } else {
            rows.push((row, keywords));
        }
    }
    pins.sort_unstable_by_key(|(order, _)| *order);
    rows.splice(..0, pins.into_iter().map(|(_, row)| row));
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_and_pins_survive_reopening_and_do_not_replace_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let fox = "🦊";
        let cat = "🐈";
        customize(data, fox, "keywords", "  Wälder, woodlands  ").unwrap();
        for symbol in [fox, cat, fox] {
            customize(data, symbol, "pin", "").unwrap();
        }
        let results = search(data, "animals").unwrap();
        assert_eq!((&*results[0].0.target, &*results[1].0.target), (fox, cat));
        assert_eq!(results[0].0.group, "Pinned");
        assert_eq!(results[0].1.as_deref(), Some("Wälder, woodlands"));
        assert_eq!(results.iter().filter(|r| r.0.target == fox).count(), 1);
        customize(data, fox, "unpin", "").unwrap();
        let results = search(data, "WÄLD").unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].0.group, "Emoji");
        assert_eq!(results[0].0.target, fox);
        customize(data, fox, "keywords", "").unwrap();
        assert!(search(data, "wäld").unwrap().is_empty());
        assert_eq!(search(data, "").unwrap()[0].0.target, cat);
        assert!(customize(data, fox, "unknown", "").is_err());
        assert!(customize(data, "unknown", "pin", "").is_err());
    }

    #[test]
    fn names_shortcodes_symbols_and_categories_are_searchable_without_customization() {
        let dir = tempfile::tempdir().unwrap();
        for (query, symbol) in [("FOX", "🦊"), ("+1", "👍"), ("🫖", "🫖"), ("flAgS", "🇿🇦")]
        {
            let rows = search(dir.path(), query).unwrap();
            assert!(rows.iter().any(|r| r.0.target == symbol), "{query}");
        }
    }
}
