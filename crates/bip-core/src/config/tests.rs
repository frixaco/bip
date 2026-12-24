use super::*;
use std::{os::unix::fs::symlink, sync::mpsc, time::Duration};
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
        "os/macos.toml",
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
        "island.limit_warning = 101",
        "launcher.widgets = [['one:6']]",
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
        "[hotkeys]\n'ctrl+alt+space' = 'other'\n[launcher]\nwidgets = [['a:6','b:3','c:3']]\n",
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
        .watch(bip_platform::Mac, move || {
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
