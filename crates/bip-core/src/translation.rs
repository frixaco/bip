use crate::Row;
use bip_platform::translation::Translation;

// English target names for Apple's language pairs, independent of Mac locale.
const LANGUAGES: &[(&str, &str)] = &[
    ("Arabic", "ar"),
    ("Chinese", "zh"),
    ("Danish", "da"),
    ("Dutch", "nl"),
    ("English", "en"),
    ("Finnish", "fi"),
    ("French", "fr"),
    ("German", "de"),
    ("Hebrew", "he"),
    ("Hindi", "hi"),
    ("Indonesian", "id"),
    ("Italian", "it"),
    ("Japanese", "ja"),
    ("Korean", "ko"),
    ("Malay", "ms"),
    ("Norwegian", "nb"),
    ("Polish", "pl"),
    ("Portuguese", "pt"),
    ("Russian", "ru"),
    ("Spanish", "es"),
    ("Swedish", "sv"),
    ("Thai", "th"),
    ("Turkish", "tr"),
    ("Ukrainian", "uk"),
    ("Vietnamese", "vi"),
];

pub fn pending(query: &str) -> Option<Row> {
    if query.len() > 1024 {
        return None;
    }
    let (rest, name) = query.trim().rsplit_once(char::is_whitespace)?;
    let (text, separator) = rest.trim_end().rsplit_once(char::is_whitespace)?;
    if name.len() < 4
        || !(separator.eq_ignore_ascii_case("in") || separator.eq_ignore_ascii_case("into"))
    {
        return None;
    }
    let &(language, _) = LANGUAGES.iter().find(|(s, _)| {
        s.get(..name.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(name))
    })?;
    let text = text.trim_end();
    let text = text
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(text);
    if !text.contains(char::is_alphabetic) {
        return None;
    }
    Some(Row {
        id: "translating".into(),
        label: "Translating…".into(),
        kind: language,
        group: "Translate",
        actions: vec![],
        target: text.into(),
        icon: None,
    })
}

/// Called after the search releases the catalog lock, never on the UI thread.
pub fn finish(row: &mut Row, platform: &impl Translation) {
    let Some((_, code)) = LANGUAGES.iter().find(|(name, _)| *name == row.kind) else {
        return;
    };
    match platform.translate(&row.target, code) {
        Ok(text) => {
            row.id = "translate".into();
            row.label = text.clone();
            row.target = text;
            row.actions = vec!["copy", "paste", "use"];
        }
        Err(message) => {
            row.id = "error".into();
            row.label = message;
            row.target.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct StubTranslation;
    impl Translation for StubTranslation {
        fn translate(&self, text: &str, to: &str) -> Result<String, String> {
            Ok(format!("[{to}] {text}"))
        }
    }

    #[test]
    fn requires_unambiguous_language_prefix_and_avoids_short_word_false_positives() {
        assert!(pending("dinner in spa").is_none());
        assert!(pending("walk in dan").is_none());
        assert!(pending("hello in de").is_none());
        assert!(pending("hello in es").is_none());
        assert!(pending("hello in spa ce").is_none());

        let row = pending("hello in spanish").unwrap();
        assert_eq!(row.kind, "Spanish");
        assert_eq!(row.target, "hello");
        assert_eq!(row.id, "translating");

        let mut finished = pending("\"Good Night!\" INTO fren").unwrap();
        assert_eq!(finished.kind, "French");
        assert_eq!(finished.target, "Good Night!");
        finish(&mut finished, &StubTranslation);
        assert_eq!(finished.id, "translate");
        assert_eq!(finished.label, "[fr] Good Night!");
        assert_eq!(finished.actions, vec!["copy", "paste", "use"]);

        let thai = pending("hello in thai").unwrap();
        assert_eq!(thai.kind, "Thai");
    }
}
