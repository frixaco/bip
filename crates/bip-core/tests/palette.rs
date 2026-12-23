use bip_core::Catalog;
use bip_platform::{Bundle, Desktop};
use std::{fs, path::Path};

struct Fixture;

impl Desktop for Fixture {
    fn bundles(&self) -> Vec<Bundle> {
        [
            "Day Calendar",
            "Calendar",
            "Calendar Pro",
            "Calendar Demo",
            "MyCalendar",
            "Safari",
        ]
        .into_iter()
        .map(|name| Bundle {
            id: format!("app.{name}"),
            name: name.into(),
            path: format!("/{name}.app").into(),
            settings: false,
        })
        .collect()
    }
    fn icon(&self, _: &Path) -> Option<String> {
        unreachable!()
    }
    fn open(&self, _: &str, _: bool) -> Result<(), String> {
        unreachable!()
    }
}

fn load(dir: &Path) -> Catalog {
    Catalog::load(&Fixture, dir.join("data"), dir.join("config.toml")).unwrap()
}

#[test]
fn ranks_exact_prefix_word_and_interior_before_fuzzy_hits() {
    let dir = tempfile::tempdir().unwrap();
    let c = load(dir.path());
    let rows = c.search("CALENDAR");
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0].label, "Calendar");
    assert_eq!(rows[3].label, "Day Calendar");
    assert_eq!(rows[4].label, "MyCalendar");
    assert_eq!(c.search("safri")[0].label, "Safari");
    assert!(c.search("qzxqp").is_empty());
}

#[test]
fn remembers_picks_and_favorites_without_duplicate_suggestions() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, "# keep me\n[launcher]\nreopen_within = '30s'\n").unwrap();
    let mut c = load(dir.path());
    assert_eq!(c.search("").len(), 5);
    let second = c.search("cal")[1].id.clone();
    c.picked(&second, "cal").unwrap();
    c.toggle("app.Safari").unwrap();
    let mut restored = load(dir.path());
    let home = restored.search("");
    assert_eq!(home[0].id, "app.Safari");
    assert_eq!(home[0].group, "Favorites");
    assert_eq!(home[1].id, second);
    assert_eq!(home.iter().filter(|r| r.id == "app.Safari").count(), 1);
    assert_eq!(restored.search("cal")[0].id, second);
    assert_eq!(restored.search("calendar")[0].label, "Calendar");
    restored.toggle("app.Safari").unwrap();
    assert_eq!(load(dir.path()).search("")[0].group, "Suggestions");
    assert!(
        fs::read_to_string(config)
            .unwrap()
            .starts_with("# keep me\n[launcher]\nreopen_within = '30s'")
    );
}

#[test]
fn site_queries_are_explicit_and_encode_untrusted_terms() {
    let dir = tempfile::tempdir().unwrap();
    let c = load(dir.path());
    assert!(c.search("gh ").is_empty());
    let row = c.search("GH C++ & Rust #1").remove(0);
    assert_eq!(
        row.target,
        "https://github.com/search?q=C%2B%2B+%26+Rust+%231"
    );
    assert_eq!(row.actions, ["open", "link"]);
    assert!(c.search("1kg + 2m")[0].actions.is_empty());
}
