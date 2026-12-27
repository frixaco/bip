use super::*;
#[cfg(unix)]
use std::os::unix::fs::symlink;
#[cfg(unix)]
use std::{sync::mpsc, time::Duration};
use tempfile::tempdir;

#[test]
fn layers_override_individual_keys_and_removal_reveals_the_next_supplier() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let path = root.join("config.toml");
    let files = [
        "config.toml",
        "config.d/a.toml",
        "config.d/z.toml",
        os_config_file(),
        "hosts/lab.toml",
    ];
    for (n, name) in files.iter().enumerate().rev() {
        let file = root.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(
            file,
            format!("[aliases]\n'app.test' = '{n}'\nonly{n} = 'x'\n"),
        )
        .unwrap();
    }
    for ignored in ["config.d/a.bak", "os/other.toml", "hosts/other.toml"] {
        fs::write(root.join(ignored), "not toml").unwrap();
    }
    let mut config = Config::load(&path, "lab").unwrap();
    for (n, name) in files.iter().enumerate().rev() {
        assert_eq!(config.source("aliases", "app.test"), root.join(name));
        assert_eq!(
            config.source("aliases", &format!("only{n}")),
            root.join(name)
        );
        assert_eq!(
            config.doc["aliases"]["app.test"].as_str().unwrap(),
            n.to_string()
        );
        config.set("aliases", "app.test", None).unwrap();
    }
    assert!(config.doc["aliases"].get("app.test").is_none());
    assert_eq!(config.source("aliases", "app.test"), path);
}

#[test]
fn empty_profile_writes_only_explicit_settings() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("profile/config.toml");
    let mut config = Config::load(&path, "").unwrap();
    assert!(config.doc.is_empty());
    config.set("favorites", "a.b", None).unwrap();
    assert!(!path.exists());
    config.set("favorites", "a.b", Some(true.into())).unwrap();
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "[favorites]\n\"a.b\" = true\n"
    );
}

#[cfg(unix)]
#[test]
fn stale_edit_preserves_link_comments_and_intervening_changes() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let path = root.join("config.toml");
    fs::write(&path, "[files]\nenter = 'open'\n").unwrap();
    let mut config = Config::load(&path, "lab").unwrap();
    let host = root.join("hosts/lab.toml");
    fs::create_dir(host.parent().unwrap()).unwrap();
    symlink("../dotfile", &host).unwrap();
    let text = "# title\r\n[files]\r\n# custom\r\n'enter'  = 'reveal'   # Enter\r\nhidden = true";
    let target = root.join("dotfile");
    fs::write(&target, text).unwrap();
    config.set("files", "enter", Some("open".into())).unwrap();
    assert!(host.is_symlink());
    assert_eq!(config.source("files", "enter"), host);
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        text.replace("'reveal'", "\"open\"")
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "[files]\nenter = 'open'\n"
    );
    assert_eq!(config.doc["files"]["hidden"].as_bool(), Some(true));
    fs::remove_file(&target).unwrap();
    assert!(config.set("files", "enter", Some("reveal".into())).is_err());
    assert!(host.is_symlink());
    assert!(!target.exists());
}

#[test]
fn dotted_and_inline_sections_keep_other_settings_when_edited() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(&path, "# first\nclipboard.enabled = false\n# keys\nfavorites = { 'a.b' = true, c = true }\n[calculator]\ncurrency = 'EUR'\n").unwrap();
    let mut config = Config::load(&path, "lab").unwrap();
    config.set("favorites", "a.b", None).unwrap();
    config.set("clipboard", "enabled", None).unwrap();
    config.set("clipboard", "keep", Some("3mo".into())).unwrap();
    let contents = fs::read_to_string(&path).unwrap();
    assert!(contents.contains("# first\n# keys\n"));
    let config = Config::load(&path, "lab").unwrap();
    assert!(config.doc["favorites"].get("a.b").is_none());
    assert_eq!(config.doc["favorites"]["c"].as_bool(), Some(true));
    assert_eq!(config.doc["clipboard"]["keep"].as_str(), Some("3mo"));
    assert_eq!(config.doc["calculator"]["currency"].as_str(), Some("EUR"));
}

#[test]
fn failed_validation_never_publishes_an_edit() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let text = "[hotkeys]\n'cmd+shift+c' = 'clipboard.history'\n";
    fs::write(&path, text).unwrap();
    let mut config = Config::load(&path, "lab").unwrap();
    let error = config
        .set("hotkeys", "SHIFT+Command+C", Some("other".into()))
        .unwrap_err();
    assert!(error.contains("config.toml:3: duplicate chord"), "{error}");
    assert!(
        config
            .set("clipboard", "enabled", Some("no".into()))
            .is_err()
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    assert_eq!(config.doc["hotkeys"].as_table().unwrap().len(), 1);
    assert!(config.doc.get("clipboard").is_none());
    fs::write(&path, "[bad").unwrap();
    assert!(
        config
            .set("clipboard", "enabled", Some(true.into()))
            .is_err()
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "[bad");
}

#[test]
fn check_reports_source_lines_even_in_shadowed_files() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::create_dir(dir.path().join("config.d")).unwrap();
    let fragment = dir.path().join("config.d/extra.toml");
    fs::write(
        &fragment,
        "[files]\nhidden = true\n[hotkeys]\n'ctrl+alt+space' = 'bip.toggle'\n",
    )
    .unwrap();
    for setting in [
        "files.hidden = 0",
        "files.roots = ['~//Library']",
        "files.roots = ['~/src/..']",
        "files.unknown = true",
        "clipboard.keep = '3m'",
        "clipboard.max_item = '10'",
        "launcher.reopen_within = 'soon'",
        "calculator.currency = 'ABC123'",
        "keep_awake.stop_at_battery = 101",
        "launcher.widgets = [['one:2']]",
        "launcher.widgets = [['a:8', 'b:6']]",
        "launcher.widgets = [['a:12'],['b:12'],['c:12']]",
        "[bad]",
        "files = ",
    ] {
        fs::write(&path, format!("# α\n\n{setting}")).unwrap();
        let error = check(&path, "lab").unwrap_err();
        assert!(error.contains("config.toml:3:"), "{error}");
    }
    fs::write(&path, "[hotkeys]\n'option+control+Space' = 'other'\n").unwrap();
    let error = check(&path, "lab").unwrap_err();
    assert!(error.contains("extra.toml:4: duplicate chord"), "{error}");
    fs::write(
        &path,
        "[hotkeys]\n'ctrl+alt+space' = 'other'\n[launcher]\nwidgets = [['a:7','b:5'],['c:6']]\n",
    )
    .unwrap();
    check(&path, "lab").unwrap();
    let schema = schema();
    assert_eq!(
        schema["properties"]["hidden"]["additionalProperties"]["type"],
        "boolean"
    );
    assert_eq!(schema["properties"]["files"]["additionalProperties"], false);
}

#[cfg(unix)]
#[test]
fn watches_in_place_saves_renames_broken_saves_and_new_fragments() {
    let profile = tempdir().unwrap();
    let dotfiles = tempdir().unwrap();
    let path = profile.path().join("config.toml");
    let target = dotfiles.path().join("settings");
    fs::write(&target, "").unwrap();
    symlink(&target, &path).unwrap();
    let config = Config::load(&path, "lab").unwrap();
    let (tx, rx) = mpsc::channel();
    let guard = config
        .watch(bip_platform::Native, move || {
            let _ = tx.send(Config::load(&path, "lab"));
        })
        .unwrap();
    let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
    fs::write(&target, "[files]\nhidden = true").unwrap();
    assert_eq!(next().unwrap().doc["files"]["hidden"].as_bool(), Some(true));
    fs::write(&target, "[files]\nhidden = 2").unwrap();
    assert!(next().unwrap_err().contains("config.toml:2:"));
    let temp = dotfiles.path().join("staged");
    fs::write(&temp, "[files]\nhidden = false").unwrap();
    fs::rename(temp, &target).unwrap();
    assert_eq!(
        next().unwrap().doc["files"]["hidden"].as_bool(),
        Some(false)
    );
    let fragment = profile.path().join("config.d/extra.toml");
    fs::create_dir(fragment.parent().unwrap()).unwrap();
    fs::write(&fragment, "[files]\nhidden = true").unwrap();
    assert_eq!(next().unwrap().source("files", "hidden"), fragment);
    fs::remove_file(&fragment).unwrap();
    assert_eq!(
        next().unwrap().doc["files"]["hidden"].as_bool(),
        Some(false)
    );
    let other = tempdir().unwrap();
    let replacement = other.path().join("settings");
    fs::write(&replacement, "[files]\nhidden = true").unwrap();
    let link = profile.path().join("new-link");
    symlink(&replacement, &link).unwrap();
    fs::rename(link, profile.path().join("config.toml")).unwrap();
    assert_eq!(next().unwrap().doc["files"]["hidden"].as_bool(), Some(true));
    fs::write(&replacement, "[files]\nhidden = false").unwrap();
    assert_eq!(
        next().unwrap().doc["files"]["hidden"].as_bool(),
        Some(false)
    );
    let scripts = profile.path().join("commands");
    fs::create_dir(&scripts).unwrap();
    let command = scripts.join("sample");
    fs::write(&command, "#!/bin/sh\n# bip.title = Start\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&command, fs::Permissions::from_mode(0o700)).unwrap();
    next().unwrap();
    fs::write(&command, "#!/bin/sh\n# bip.title = Renamed\n").unwrap();
    next().unwrap();
    fs::remove_file(&command).unwrap();
    next().unwrap();
    let guest = profile.path().join("extensions/example");
    fs::create_dir_all(&guest).unwrap();
    next().unwrap();
    fs::write(guest.join("extension.toml"), "name='example'").unwrap();
    next().unwrap();
    fs::remove_dir_all(&guest).unwrap();
    next().unwrap();
    drop(guard);
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(5)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
}

#[test]
fn calculator_rate_sources_island_modules_and_mixer_allow_excluded_validate_and_serialize() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");

    // Defaults when unset
    let empty = Config::load(&path, "lab").unwrap();
    let defaults = empty.settings().unwrap();
    assert_eq!(
        defaults.calculator_fiat_url(),
        bip_platform::rates::DEFAULT_FIAT_URL
    );
    assert_eq!(
        defaults.calculator_crypto_url(),
        bip_platform::rates::DEFAULT_CRYPTO_URL
    );
    assert_eq!(
        defaults.island_modules(),
        vec!["ai-usage/limits", "servers", "shelf"]
    );
    assert!(defaults.island_show_awake());
    assert!(defaults.island_show_servers());
    assert!(defaults.island_show_shelf());
    assert!(defaults.island_show_media_hud());
    assert!(defaults.mixer_allow_excluded().is_empty());

    // Valid overrides across [calculator], [island], and [mixer]
    fs::write(
        &path,
        r#"
[calculator]
fiat_url = "https://rates.example.com/v2/rates?base=USD"
crypto_url = "https://crypto.example.com/{date}/usd.json"

[island]
modules = ["shelf", "ai-usage/limits", "servers", "custom_ext/card-1"]
show_awake = false
show_servers = false
show_shelf = true
show_media_hud = false

[mixer]
allow_excluded = ["com.hnc.Discord", "com.microsoft.teams2"]
"#,
    )
    .unwrap();
    let loaded = Config::load(&path, "lab").unwrap();
    let settings = loaded.settings().unwrap();
    assert_eq!(
        settings.calculator_fiat_url(),
        "https://rates.example.com/v2/rates?base=USD"
    );
    assert_eq!(
        settings.calculator_crypto_url(),
        "https://crypto.example.com/{date}/usd.json"
    );
    assert_eq!(
        settings.island_modules(),
        vec!["shelf", "ai-usage/limits", "servers", "custom_ext/card-1"]
    );
    assert!(!settings.island_show_awake());
    assert!(!settings.island_show_servers());
    assert!(settings.island_show_shelf());
    assert!(!settings.island_show_media_hud());
    assert_eq!(
        settings.mixer_allow_excluded(),
        &["com.hnc.Discord".to_string(), "com.microsoft.teams2".to_string()]
    );

    // Settings JSON serialization includes the explicit keys
    let json = serde_json::to_value(&settings).unwrap();
    assert_eq!(
        json["calculator"]["fiat_url"],
        "https://rates.example.com/v2/rates?base=USD"
    );
    assert_eq!(
        json["calculator"]["crypto_url"],
        "https://crypto.example.com/{date}/usd.json"
    );
    assert_eq!(
        json["island"]["modules"],
        serde_json::json!(["shelf", "ai-usage/limits", "servers", "custom_ext/card-1"])
    );
    assert_eq!(json["island"]["show_awake"], false);
    assert_eq!(json["island"]["show_servers"], false);
    assert_eq!(json["island"]["show_media_hud"], false);
    assert_eq!(
        json["mixer"]["allow_excluded"],
        serde_json::json!(["com.hnc.Discord", "com.microsoft.teams2"])
    );

    // Schema exposes the active properties and omits removed legacy ones
    let s = schema();
    assert!(s["properties"]["calculator"]["properties"]["fiat_url"].is_object());
    assert!(s["properties"]["calculator"]["properties"]["crypto_url"].is_object());
    assert!(s["properties"]["island"]["properties"]["modules"]["items"]["pattern"].is_string());
    assert!(s["properties"]["island"]["properties"]["show_awake"].is_object());
    assert!(s["properties"]["island"]["properties"]["show_servers"].is_object());
    assert!(s["properties"]["island"]["properties"]["show_shelf"].is_object());
    assert!(s["properties"]["island"]["properties"]["show_media_hud"].is_object());
    assert!(s["properties"]["mixer"]["properties"]["allow_excluded"].is_object());
    assert!(s["properties"]["launcher"]["properties"].get("usage").is_none());
    assert!(s["properties"]["island"]["properties"].get("agents").is_none());
    assert!(s["properties"]["island"]["properties"].get("widgets").is_none());
    assert!(s["properties"]["island"]["properties"].get("show_ai_limits").is_none());
    assert!(s["properties"].get("sounds").is_none());

    // Invalid values and removed legacy keys must be rejected
    for bad in [
        "calculator.fiat_url = 'http://rates.example.com/usd'",
        "calculator.fiat_url = 'not-a-url'",
        "calculator.fiat_url = 'https://user:pass@rates.example.com/usd'",
        "calculator.crypto_url = 'http://crypto.example.com/{date}/usd.json'",
        "calculator.crypto_url = 'https://crypto.example.com/{unknown}/usd.json'",
        "calculator.crypto_url = 'https://'",
        "island.modules = ['unknown_tile']",
        "island.modules = ['ai_limits']",
        "island.modules = ['servers', 'servers']",
        "island.modules = ['ai-usage/limits', 'ai-usage/limits']",
        "island.modules = ['a/b/c']",
        "island.modules = ['Ext/widget']",
        "island.modules = ['ext/']",
        "island.modules = ['/widget']",
        "island.modules = ['ext/bad key']",
        "island.show_awake = 'yes'",
        "launcher.usage = true",
        "island.agents = true",
        "island.widgets = ['ai-usage/limits']",
        "island.show_ai_limits = true",
        "island.limit_warning = 80",
        "[sounds]\nagents = false",
        "mixer.allow_excluded = ['']",
        "mixer.allow_excluded = 'com.hnc.Discord'",
    ] {
        fs::write(&path, format!("{bad}\n")).unwrap();
        assert!(check(&path, "lab").is_err(), "expected error for: {bad}");
    }
}

#[test]
fn updates_settings_validate_serialize_and_expose_schema() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");

    // Defaults when unset
    let empty = Config::load(&path, "lab").unwrap();
    let defaults = empty.settings().unwrap();
    assert_eq!(defaults.updates_mode(), "ask");
    assert_eq!(defaults.updates_feed_url(), DEFAULT_UPDATE_FEED_URL);
    assert_eq!(
        defaults.updates_check_interval_hours(),
        DEFAULT_UPDATE_CHECK_INTERVAL_HOURS
    );

    // Explicit clamping guard on direct struct construction
    let mut clamped = defaults.clone();
    clamped.updates.check_interval_hours = Some(0);
    assert_eq!(
        clamped.updates_check_interval_hours(),
        MIN_UPDATE_CHECK_INTERVAL_HOURS
    );
    clamped.updates.check_interval_hours = Some(999);
    assert_eq!(
        clamped.updates_check_interval_hours(),
        MAX_UPDATE_CHECK_INTERVAL_HOURS
    );

    // Valid overrides
    fs::write(
        &path,
        r#"
[updates]
mode = "install"
feed_url = "https://updates.example.com/bip/manifest.json"
check_interval_hours = 12
"#,
    )
    .unwrap();
    let loaded = Config::load(&path, "lab").unwrap();
    let settings = loaded.settings().unwrap();
    assert_eq!(settings.updates_mode(), "install");
    assert_eq!(
        settings.updates_feed_url(),
        "https://updates.example.com/bip/manifest.json"
    );
    assert_eq!(settings.updates_check_interval_hours(), 12);

    // JSON serialization
    let json = serde_json::to_value(&settings).unwrap();
    assert_eq!(json["updates"]["mode"], "install");
    assert_eq!(
        json["updates"]["feed_url"],
        "https://updates.example.com/bip/manifest.json"
    );
    assert_eq!(json["updates"]["check_interval_hours"], 12);

    // All valid modes, loopback local feeds & boundary intervals
    for valid in [
        "updates.mode = 'install'",
        "updates.mode = 'ask'",
        "updates.mode = 'off'",
        "updates.feed_url = 'http://127.0.0.1:4199/latest.json'",
        "updates.feed_url = 'http://localhost:4199/latest.json'",
        "updates.check_interval_hours = 1",
        "updates.check_interval_hours = 168",
    ] {
        fs::write(&path, format!("{valid}\n")).unwrap();
        check(&path, "lab").unwrap_or_else(|e| panic!("expected valid for {valid}: {e}"));
    }

    // Schema exposes [updates] properties
    let s = schema();
    assert_eq!(s["properties"]["updates"]["additionalProperties"], false);
    assert_eq!(
        s["properties"]["updates"]["properties"]["mode"]["enum"],
        serde_json::json!(["install", "ask", "off"])
    );
    assert_eq!(
        s["properties"]["updates"]["properties"]["check_interval_hours"]["minimum"],
        1
    );
    assert_eq!(
        s["properties"]["updates"]["properties"]["check_interval_hours"]["maximum"],
        168
    );
    assert!(s["properties"]["updates"]["properties"]["feed_url"].is_object());

    // Invalid values rejected
    for bad in [
        "updates.mode = 'auto'",
        "updates.mode = true",
        "updates.feed_url = 'http://updates.example.com/manifest.json'",
        "updates.feed_url = 'https://user:pass@updates.example.com/manifest.json'",
        "updates.feed_url = 'not-a-url'",
        "updates.check_interval_hours = 0",
        "updates.check_interval_hours = 169",
        "updates.check_interval_hours = -1",
        "updates.check_interval_hours = '24'",
        "updates.unknown = true",
    ] {
        fs::write(&path, format!("{bad}\n")).unwrap();
        assert!(check(&path, "lab").is_err(), "expected error for: {bad}");
    }
}

#[test]
fn files_roots_accept_windows_and_unix_paths_and_reject_traversal() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(
        &path,
        "[files]\nroots = ['~', '~/Projects', '~\\Documents', '/Users/demo', 'C:\\Users\\demo', 'D:/Code']\n",
    )
    .unwrap();
    let loaded = Config::load(&path, "").unwrap();
    let settings = loaded.settings().unwrap();
    assert_eq!(settings.files.roots.as_ref().unwrap().len(), 6);

    fs::write(&path, "[files]\nroots = ['C:\\Users\\..\\secret']\n").unwrap();
    assert!(Config::load(&path, "").is_err());
}

#[test]
fn hotkey_chords_accept_win_and_function_keys_and_reject_invalid_chords() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");

    for valid in [
        "[hotkeys]\n'win+space' = 'bip.toggle'\n",
        "[hotkeys]\n'win+shift+c' = 'clipboard.history'\n",
        "[hotkeys]\n'alt+spacebar' = 'bip.toggle'\n",
        "[hotkeys]\n'ctrl+plus' = 'bip.toggle'\n",
        "[hotkeys]\n'f12' = 'bip.toggle'\n",
    ] {
        fs::write(&path, valid).unwrap();
        check(&path, "").unwrap_or_else(|e| panic!("expected valid for {valid}: {e}"));
    }

    // win+space and cmd+space normalize to the same chord and must collide.
    fs::write(
        &path,
        "[hotkeys]\n'win+space' = 'bip.toggle'\n'cmd+space' = 'other'\n",
    )
    .unwrap();
    assert!(check(&path, "").unwrap_err().contains("duplicate chord"));

    for bad in [
        "[hotkeys]\n'win' = 'bip.toggle'\n",
        "[hotkeys]\n'space' = 'bip.toggle'\n",
        "[hotkeys]\n'a' = 'bip.toggle'\n",
        "[hotkeys]\n'win+cmd+space' = 'bip.toggle'\n",
    ] {
        fs::write(&path, bad).unwrap();
        assert!(check(&path, "").is_err(), "expected error for: {bad}");
    }
}
