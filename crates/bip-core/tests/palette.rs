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
            alternates: vec![],
            controls: vec![],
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
fn calculator_only_offers_swap_for_reversible_amounts() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = load(dir.path());
    let input = "260k rmb to usd";
    assert_eq!(c.search(input)[0].label, "Exchange rate unavailable");
    c.calc.rates.insert("CNY".into(), 6.5);
    let row = &c.search(input)[0];
    assert_eq!(row.label, "40,000.00 USD");
    assert!(row.actions.contains(&"swap"));
    let reverse = c.calculation_text(input, &row.label, "swap").unwrap();
    assert_eq!(reverse, "260k USD to CNY");
    assert_eq!(c.search(&reverse)[0].label, "1,690,000.00 CNY");
    let input = "100 Mbps to MB/s";
    let row = &c.search(input)[0];
    assert_eq!(row.label, "12.5 MB/s");
    assert!(row.actions.contains(&"swap"));
    let reverse = c.calculation_text(input, &row.label, "swap").unwrap();
    assert_eq!(c.search(&reverse)[0].label, "800 Mbps");
    for query in ["1 hr 30 min to s", "1 kg to g +", "1e308 g to kg"] {
        let row = &c.search(query)[0];
        assert_eq!(row.id, "calc");
        assert!(!row.actions.contains(&"swap"), "{query}");
    }
}

#[test]
fn unavailable_extension_commands_release_their_keys() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = load(dir.path());
    let id = "ext:counter/add";
    c.edit("hotkeys", "alt+9", id.into()).unwrap();
    assert!(c.bindings().is_empty());
    c.set_extensions(vec![(id.into(), "Increment".into(), true)]);
    assert_eq!(c.bindings()["alt+9"], id);
    assert_eq!(c.search("increment")[0].actions[0], "extension");
    c.set_extensions(vec![]);
    assert!(c.bindings().is_empty());
    assert!(c.find(id).is_none());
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
fn keep_awake_arguments_never_fuzzily_select_a_different_action() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = load(dir.path());
    for (input, action, target) in [
        ("Keep Awake stop", "stop", ""),
        ("keep-awake toggle", "toggle", ""),
        ("Keep Awake 2h", "start", "2h"),
        ("keep awake until 18:30", "start", "until 18:30"),
        ("keep awake extend  15m", "extend", "15m"),
    ] {
        let rows = c.search(input);
        assert_eq!(rows.len(), 1, "{input}");
        assert_eq!(rows[0].actions[0], action, "{input}");
        assert_eq!(rows[0].target, target, "{input}");
    }
    for bad in ["0h", "-5m", "extend 0m", "extend 16:00", "until 24:30"] {
        assert!(c.search(&format!("keep awake {bad}")).is_empty(), "{bad}");
    }
    c.edit("hidden", "keep-awake.stop", true.into()).unwrap();
    assert!(c.search("keep awake stop").is_empty());
}

#[test]
fn settings_qualifier_disambiguates_a_pane_from_an_app_or_action() {
    let dir = tempfile::tempdir().unwrap();
    let mut catalog = load(dir.path());
    let mut installed = Fixture.bundles();
    for title in ["Calendar", "Lock Screen"] {
        installed.push(Bundle {
            id: format!("pane.{title}"),
            name: title.into(),
            path: format!("/{title}.appex").into(),
            alternates: vec![],
            controls: if title == "Lock Screen" {
                vec!["Start Screen Saver when inactive".into()]
            } else {
                vec![]
            },
            settings: true,
        });
    }
    catalog.replace_apps(installed, vec![]);
    catalog
        .edit("aliases", "system:lock", "lock screen".into())
        .unwrap();
    for term in [
        "Lock Screen settings",
        "settings lock screen",
        "system settings screen saver",
    ] {
        let hits = catalog.search(term);
        assert_eq!(
            hits.first().map(|r| r.id.as_str()),
            Some("pane.Lock Screen"),
            "{term}"
        );
        assert!(!hits.iter().any(|row| row.id == "system:lock"));
    }
    assert_eq!(catalog.search("calendar settings")[0].id, "pane.Calendar");
    assert_eq!(catalog.search("calendar")[0].id, "app.Calendar");
    for (query, id) in [
        ("Bip Settings", "bip.settings"),
        ("File Search Settings", "files.settings"),
        ("Clipboard Settings", "clipboard.settings"),
        ("Widget Settings", "widgets"),
        ("Quicklink Settings", "links"),
        ("Hotkey Settings", "hotkeys"),
        ("Keep Awake Settings", "keep-awake.settings"),
        ("Dynamic Island Settings", "island"),
        ("App Switcher Settings", "switcher"),
    ] {
        assert_eq!(catalog.search(query)[0].id, id, "{query}");
    }
}

#[test]
fn live_sources_share_aliases_ranking_and_hidden_state() {
    let dir = tempfile::tempdir().unwrap();
    let mut catalog = load(dir.path());
    let pane = Bundle {
        id: "settings.calendar".into(),
        name: "Calendar Settings".into(),
        alternates: vec!["Календарь".into(), "Календари".into()],
        controls: vec![
            "Calendar".into(),
            "Show alerts at sunrise".into(),
            "Show alerts".into(),
        ],
        path: "/Calendar.appex".into(),
        settings: true,
    };
    let running = Fixture.bundles().pop().unwrap();
    let installed = || {
        Fixture
            .bundles()
            .into_iter()
            .chain([pane.clone()])
            .collect()
    };
    catalog.replace_apps(installed(), vec![running]);
    let localized = catalog.search("календарь");
    assert_eq!(localized.len(), 1);
    assert_eq!(localized[0].label, pane.name);
    let alerts = catalog.search("show alerts");
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].label, "Calendar Settings › Show alerts");
    assert_eq!(
        alerts[0].target,
        "x-apple.systempreferences:settings.calendar"
    );
    assert_eq!(catalog.find(&pane.id).unwrap().label, pane.name);
    assert_eq!(catalog.search("calendar")[0].id, "app.Calendar");
    for q in ["sh", "shwalrts"] {
        assert!(!catalog.search(q).iter().any(|r| r.id == pane.id));
    }
    let safari = catalog.search_both("ыфафкш", Some("safari"));
    assert_eq!(safari[0].id, "app.Safari");
    assert!(safari[0].actions.contains(&"hide"));
    assert_eq!(safari.iter().filter(|r| r.id == "app.Safari").count(), 1);
    catalog.edit("aliases", &pane.id, "cal".into()).unwrap();
    let first = &catalog.search("cal")[0];
    assert_eq!(first.kind, "System Settings");
    assert_eq!(first.target, "x-apple.systempreferences:settings.calendar");
    assert!(!first.actions.contains(&"uninstall"));
    catalog.edit("hidden", &pane.id, true.into()).unwrap();
    catalog.replace_apps(installed(), vec![]);
    assert!(!catalog.search("safari")[0].actions.contains(&"hide"));
    assert!(!catalog.search("cal").iter().any(|r| r.id == pane.id));
    catalog.edit("hidden", &pane.id, false.into()).unwrap();
    assert_eq!(catalog.search("cal")[0].id, pane.id);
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
    restored.set_favorite(&second, true).unwrap();
    restored.move_favorite(&second, -1).unwrap();
    let moved = load(dir.path()).search("");
    assert_eq!(moved[0].id, second);
    assert_eq!(moved[1].id, "app.Safari");
    restored.set_favorite(&second, false).unwrap();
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
    assert_eq!(row.actions, ["open", "link", "open-with"]);
    assert!(c.search("1kg + 2m")[0].actions.is_empty());
}

#[test]
fn inline_translation_requires_a_language_name_and_preserves_the_phrase() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = load(dir.path());
    for (input, text, language) in [
        ("今は今 in english", "今は今", "English"),
        ("\"Good Night!\" INTO fren", "Good Night!", "French"),
        ("What’s in a Name? in germ", "What’s in a Name?", "German"),
    ] {
        let rows = c.search(input);
        assert_eq!(rows.len(), 1, "{input}");
        assert_eq!(rows[0].group, "Translate");
        assert!(rows[0].actions.is_empty());
        assert_eq!(rows[0].target, text);
        assert_eq!(rows[0].kind, language);
    }
    for q in [
        "in english",
        "42 in english",
        "time in tokyo",
        "1 m in ft",
        "gh cat in french",
        "1 usd in eur",
        "hello in de",
        "dinner in spa",
        "hello in spa ce",
        "我 in ja",
        "\"\" in german",
    ] {
        assert!(!c.search(q).iter().any(|r| r.group == "Translate"), "{q}");
    }
    // Disabling [calculator] must not disable inline translation.
    c.edit("calculator", "enabled", false.into()).unwrap();
    assert!(
        c.search("今は今 in english")
            .iter()
            .any(|r| r.group == "Translate")
    );
}

#[test]
fn custom_links_resolve_arguments_but_never_read_the_clipboard_while_typing() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = load(dir.path());
    let template = "https://example.com/{date}?q={argument}&also={clipboard}";
    c.edit("quicklinks", "lookup", template.into()).unwrap();
    let hit = c.search("lookup Ч & {clipboard}").remove(0);
    assert!(
        hit.target
            .ends_with("?q=%D0%A7+%26+%7Bclipboard%7D&also={clipboard}")
    );
    assert!(!hit.target.contains("{date}"));
    assert_eq!(c.find("link:lookup").unwrap().actions[0], "fill");
    for target in [
        "https://{clipboard}.example.com/",
        "http://example.com/?q={clipboard}",
        "javascript:alert(1)",
    ] {
        assert!(c.edit("quicklinks", "lookup", target.into()).is_err());
    }
    assert_eq!(
        load(dir.path()).search("lookup Ч & {clipboard}")[0].target,
        hit.target
    );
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
