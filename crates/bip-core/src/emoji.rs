//! Per-profile overrides for the built-in Unicode picker. Run on a kernel worker.
use crate::{Row, store::StateDb};
use bip_platform::launcher::Launcher;
use emojis::Group;
use std::{collections::HashMap, sync::OnceLock};

struct EmojiEntry {
    symbol: &'static str,
    id: String,
    name: &'static str,
    name_lower: String,
    shortcodes: Vec<&'static str>,
    category: &'static str,
}

fn catalog() -> &'static [EmojiEntry] {
    static CATALOG: OnceLock<Vec<EmojiEntry>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        emojis::iter()
            .map(|emoji| {
                let symbol = emoji.as_str();
                EmojiEntry {
                    symbol,
                    id: format!("emoji:{symbol}"),
                    name: emoji.name(),
                    name_lower: emoji.name().to_lowercase(),
                    shortcodes: emoji.shortcodes().collect(),
                    category: category(emoji.group()),
                }
            })
            .collect()
    })
}

pub fn customize(db: &StateDb, symbol: &str, action: &str, text: &str) -> Result<(), String> {
    if !emojis::get(symbol).is_some_and(|e| e.as_str() == symbol && e.skin_tone().is_none()) {
        return Err("Unknown emoji".into());
    }
    db.with(|conn| match action {
        "pin" => conn.execute(
            "INSERT INTO emoji(symbol,pin) VALUES(?,(SELECT COALESCE(MAX(pin),0)+1 FROM emoji))
            ON CONFLICT(symbol) DO UPDATE SET pin=COALESCE(pin,excluded.pin)",
            [symbol],
        ),
        "unpin" => conn.execute("UPDATE emoji SET pin=NULL WHERE symbol=?", [symbol]),
        "keywords" => conn.execute(
            "INSERT INTO emoji(symbol,keywords) VALUES(?,?)
            ON CONFLICT(symbol) DO UPDATE SET keywords=excluded.keywords",
            (symbol, text.trim()),
        ),
        _ => Err(rusqlite::Error::InvalidParameterName(
            "Unknown emoji action".into(),
        )),
    })
    .map_err(|e| match e {
        rusqlite::Error::InvalidParameterName(msg) => msg,
        other => other.to_string(),
    })?;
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
pub fn search(
    platform: &impl Launcher,
    db: &StateDb,
    query: &str,
) -> Result<Vec<(Row, Option<String>)>, String> {
    let mut custom: HashMap<String, (Option<i64>, Option<String>)> = db
        .with(|conn| {
            let mut prefs = conn.prepare_cached("SELECT symbol, pin, NULLIF(keywords,'') FROM emoji")?;
            let rows = prefs.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (r.get::<_, Option<i64>>(1)?, r.get::<_, Option<String>>(2)?),
                ))
            })?;
            rows.collect::<rusqlite::Result<HashMap<_, _>>>()
        })
        .map_err(|e| e.to_string())?;
    let query = query.trim().to_lowercase();
    let query_symbol = emojis::get(&query).map(|e| {
        e.skin_tones()
            .and_then(|mut s| s.next())
            .unwrap_or(e)
            .as_str()
    });
    let covered = platform.emoji_coverage();
    let mut rows = Vec::new();
    let mut pins = Vec::new();
    for emoji in catalog() {
        let symbol = emoji.symbol;
        let (pin, keywords) = custom.remove(symbol).unwrap_or_default();
        if !query.is_empty()
            && symbol != query
            && query_symbol != Some(symbol)
            && !emoji.name_lower.contains(&query)
            && !emoji.shortcodes.iter().any(|s| s.contains(&query))
            && !emoji.category.contains(&query)
            && !keywords
                .as_ref()
                .is_some_and(|s| s.to_lowercase().contains(&query))
        {
            continue;
        }
        let row = Row {
            id: emoji.id.clone(),
            label: emoji.name.into(),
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
            icon: None,
        };
        if let Some(order) = pin {
            pins.push((order, (row, keywords)));
        } else {
            rows.push((row, keywords));
        }
    }
    if pins.is_empty() {
        return Ok(rows);
    }
    pins.sort_unstable_by_key(|(order, _)| *order);
    let mut out = Vec::with_capacity(pins.len() + rows.len());
    out.extend(pins.into_iter().map(|(_, row)| row));
    out.extend(rows);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bip_platform::Native;

    #[test]
    fn keywords_and_pins_survive_reopening_and_do_not_replace_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let db = StateDb::open(dir.path()).unwrap();
        let fox = "🦊";
        let cat = "🐈";
        customize(&db, fox, "keywords", "  Wälder, woodlands  ").unwrap();
        for symbol in [fox, cat, fox] {
            customize(&db, symbol, "pin", "").unwrap();
        }
        // Reopen to verify persistence across process restarts.
        let db = StateDb::open(dir.path()).unwrap();
        let results = search(&Native, &db, "animals").unwrap();
        assert_eq!((&*results[0].0.target, &*results[1].0.target), (fox, cat));
        assert_eq!(results[0].0.group, "Pinned");
        assert_eq!(results[0].1.as_deref(), Some("Wälder, woodlands"));
        assert_eq!(results.iter().filter(|r| r.0.target == fox).count(), 1);
        customize(&db, fox, "unpin", "").unwrap();
        let results = search(&Native, &db, "WÄLD").unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].0.group, "Emoji");
        assert_eq!(results[0].0.target, fox);
        customize(&db, fox, "keywords", "").unwrap();
        assert!(search(&Native, &db, "wäld").unwrap().is_empty());
        assert_eq!(search(&Native, &db, "").unwrap()[0].0.target, cat);
        assert!(customize(&db, fox, "unknown", "").is_err());
        assert!(customize(&db, "unknown", "pin", "").is_err());
    }

    #[test]
    fn names_shortcodes_symbols_and_categories_are_searchable_without_customization() {
        let dir = tempfile::tempdir().unwrap();
        let db = StateDb::open(dir.path()).unwrap();
        for (query, symbol) in [
            ("FOX", "🦊"),
            ("+1", "👍"),
            ("👍🏽", "👍"),
            ("❤", "❤️"),
            ("🫖", "🫖"),
            ("flAgS", "🇿🇦"),
        ] {
            let rows = search(&Native, &db, query).unwrap();
            assert!(rows.iter().any(|r| r.0.target == symbol), "{query}");
        }
        assert!(!search(&Native, &db, "   ").unwrap().is_empty());
    }
}
