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
    c.set_favorite("app.Safari", true).unwrap();
    let mut restored = load(dir.path());
    let home = restored.search("");
    assert_eq!(home[0].id, "app.Safari");
    assert_eq!(home[0].group, "Favorites");
    assert_eq!(home[1].id, second);
    assert_eq!(home.iter().filter(|r| r.id == "app.Safari").count(), 1);
    assert_eq!(restored.search("cal")[0].id, second);
    assert_eq!(restored.search("calendar")[0].label, "Calendar");
    restored.set_favorite("app.Safari", false).unwrap();
    // An action from a stale palette must not undo a newer config edit.
    c.set_favorite("app.Safari", false).unwrap();
    assert_eq!(c.search("")[0].group, "Suggestions");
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

#[test]
fn files_need_a_root_and_three_characters_and_never_displace_app_results() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    assert!(load(path).files.is_none());
    let root = path.join("documents");
    fs::create_dir(&root).unwrap();
    for n in 0..7 {
        fs::write(root.join(format!("calendar-{n}.pdf")), "").unwrap();
    }
    let config = format!("[files]\nroots = ['{}']\n", root.display());
    fs::write(path.join("config.toml"), &config).unwrap();
    let catalog = load(path);
    let files = catalog.files.as_ref().unwrap();
    assert!(files.search(" ca ").unwrap().is_empty());
    let hits = files.search("cal").unwrap();
    assert_eq!(hits.len(), 5);
    assert_eq!(hits[0].actions, ["reveal", "open", "path", "name"]);
    assert_eq!(catalog.search("calendar")[0].label, "Calendar");
    fs::write(path.join("config.toml"), config + "enter = 'open'\n").unwrap();
    let swapped = load(path).files.unwrap().search("calendar").unwrap();
    assert_eq!(swapped[0].actions, ["open", "reveal", "path", "name"]);
}

#[test]
fn invalid_file_settings_disable_only_files() {
    let dir = tempfile::tempdir().unwrap();
    for entry in [
        "roots = ['~//Library']",
        "roots = ['~//']",
        "roots = ['~/Projects']\nenter = 'finder'",
    ] {
        fs::write(
            dir.path().join("config.toml"),
            format!("[files]\n{entry}\n"),
        )
        .unwrap();
        let c = load(dir.path());
        assert!(c.files.is_none(), "Unexpected scan for {entry}");
        assert!(c.warning.is_some());
        assert_eq!(c.search("safari")[0].label, "Safari");
        assert_eq!(c.search("quit bip")[0].actions, ["quit"]);
    }
}
