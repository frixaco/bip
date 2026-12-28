use super::*;

#[test]
fn header_and_extract_body_support_unix_and_windows_batch_comments() {
    let sh = b"#!/bin/sh\n# bip.title = Hello\n# bip.mode = output\n\necho hi\n";
    let parsed = header(sh, None).unwrap();
    assert_eq!(parsed.title, "Hello");
    assert_eq!(parsed.mode, "output");
    assert_eq!(extract_body(sh), "echo hi");

    let bat = b"@echo off\r\n:: bip.title = Win Build\r\nREM bip.mode = hud\r\n\r\necho built\r\n";
    let parsed = header(bat, None).unwrap();
    assert_eq!(parsed.title, "Win Build");
    assert_eq!(parsed.mode, "hud");
    assert_eq!(extract_body(bat), "echo built");
}

#[cfg(target_os = "macos")]
mod mac {
use super::*;
use bip_platform::{Bundle, Mac};
use serde_json::{Value, json};
use std::{cell::RefCell, io, os::unix::fs::PermissionsExt};

fn script(root: &Path, name: &str, body: &str) -> String {
    let dir = root.join("commands");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::write(
        &path,
        format!("#!/bin/sh\n# bip.title = Test command\n{body}\n"),
    )
    .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    path.to_str().unwrap().to_owned()
}

fn context<'a>(
    root: &'a Path,
    db: &'a StateDb,
    settings: &'a Settings,
    confirmations: &'a Confirmations,
) -> Context<'a> {
    Context {
        config_dir: root,
        state_db: db,
        settings,
        started: &|| {},
        confirmations,
    }
}

#[test]
fn discovers_only_executable_commands_with_valid_headers() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let valid = script(
        root,
        "valid",
        "# bip.mode = hud    # silent | hud | output\n:",
    );
    script(root, "bad", "# bip.inherit_permissions = true and false");
    script(root, "hidden-mode", "# bip.mode = broken");
    script(root, "many", &"# bip.argument = Label\n".repeat(4));
    script(root, ".hidden", ":");
    let plain = script(root, "plain", ":");
    fs::set_permissions(plain, fs::Permissions::from_mode(0o600)).unwrap();
    let no_header = script(root, "late", ":");
    fs::write(no_header, "#!/bin/sh\n:\n# bip.title = too late").unwrap();

    let all = rows(&Mac, root);
    assert!(all.iter().all(|r| r.actions[0] == "run"));
    let scripts: Vec<_> = all.iter().filter(|r| r.kind == "Script").collect();
    assert_eq!(scripts.len(), 1);
    assert_eq!(scripts[0].id, "cmd:valid");
    assert_eq!(scripts[0].label, "Test command");
    assert_eq!(scripts[0].target, valid);
    assert_eq!(scripts[0].actions, ["run", "reveal", "edit", "path"]);
}

#[test]
fn system_actions_include_mac_session_commands() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = rows(&Mac, dir.path());
    for (target, label) in [
        ("restart", "Restart"),
        ("shut-down", "Shut Down"),
        ("log-out", "Log Out"),
    ] {
        let id = format!("system:{target}");
        let row = catalog.iter().find(|r| r.id == id).expect(&id);
        assert_eq!(row.kind, "System Action");
        assert_eq!(row.label, label);
        assert_eq!(row.target, target);
        assert_eq!(row.actions, ["run"]);
    }
}

#[test]
fn passes_arguments_verbatim_and_streams_stdout_only_in_output_mode() {
    let dir = tempfile::tempdir().unwrap();
    let db = StateDb::open(dir.path()).unwrap();
    let settings = Settings::default();
    let confirmations = Confirmations::default();
    let ctx = context(dir.path(), &db, &settings, &confirmations);
    let path = script(
        dir.path(),
        "a b",
        "# bip.mode = output\n# bip.argument = One\n# bip.argument = Two\nprintf '%s\\n' \"$1\" \"$2\"",
    );
    let first = run(&Mac, ctx, &path, &[], None, &mut |_| {}).unwrap();
    assert!(matches!(first, Outcome::Arguments { labels } if labels == ["One", "Two"]));
    let args = ["$(printf injected) \"x y\"".into(), "-n ; '日本語'".into()];
    let mut live = vec![];
    let result = run(&Mac, ctx, &path, &args, None, &mut |b| {
        live.extend_from_slice(b)
    })
    .unwrap();
    let expected = format!("{}\n{}\n", args[0], args[1]);
    assert!(matches!(result, Outcome::Done { mode: "output", output } if output == expected));
    assert_eq!(live, expected.as_bytes());
    assert!(run(&Mac, ctx, &path, &args[..1], None, &mut |_| {}).is_err());
    assert!(
        run(
            &Mac,
            ctx,
            &path,
            &["a\0b".into(), "x".into()],
            None,
            &mut |_| {}
        )
        .is_err()
    );
    let hud = script(
        dir.path(),
        "hud",
        "# bip.mode = hud\nprintf 'first\\nlast\\n'",
    );
    let result = run(&Mac, ctx, &hud, &[], None, &mut |_| panic!()).unwrap();
    assert!(matches!(result, Outcome::Done { mode: "hud", output } if output == "last"));
    let silent = script(dir.path(), "silent", "printf secret");
    let result = run(&Mac, ctx, &silent, &[], None, &mut |_| panic!()).unwrap();
    assert!(matches!(result, Outcome::Done { mode: "silent", output } if output.is_empty()));
}

#[test]
fn passes_configuration_as_environment_data_and_rechecks_approved_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let db = StateDb::open(dir.path()).unwrap();
    let mut settings = Settings::default();
    settings
        .env
        .insert("BIP_TEST".into(), "$(printf injected)".into());
    let confirmations = Confirmations::default();
    let path = script(
        dir.path(),
        "env",
        "# bip.mode = output\nprintf '%s' \"$BIP_TEST\"",
    );
    let ctx = context(dir.path(), &db, &settings, &confirmations);
    let result = run(&Mac, ctx, &path, &[], None, &mut |_| {}).unwrap();
    assert!(matches!(result, Outcome::Done {output, ..} if output == "$(printf injected)"));
    let stale = Script {
        path: Path::new(&path),
        args: &[],
        env: &Value::Null,
        cwd: None,
        silent: false,
        approved: Some(b"different version"),
        timeout: Duration::from_secs(1),
    };
    assert!(
        Mac.script(stale, &mut |_| {})
            .unwrap_err()
            .contains("changed")
    );
}

#[test]
fn reports_failure_and_limits_runtime_and_buffering() {
    let dir = tempfile::tempdir().unwrap();
    let db = StateDb::open(dir.path()).unwrap();
    let settings = Settings::default();
    let confirmations = Confirmations::default();
    let ctx = context(dir.path(), &db, &settings, &confirmations);
    let failed = script(dir.path(), "fail", "echo problem >&2; exit 23");
    let error = run(&Mac, ctx, &failed, &[], None, &mut |_| {}).unwrap_err();
    assert!(error.contains("23") && error.contains("problem"), "{error}");
    let large = script(
        dir.path(),
        "large",
        "# bip.mode = output\nprintf '%0300000d' 0; echo end",
    );
    let result = run(&Mac, ctx, &large, &[], None, &mut |_| {}).unwrap();
    assert!(
        matches!(result, Outcome::Done { output, .. } if output.len() == 256*1024 && output.ends_with("end\n"))
    );
    let slow = script(dir.path(), "slow", "# bip.timeout = 1s\n/bin/sleep 5");
    let start = Instant::now();
    let error = run(&Mac, ctx, &slow, &[], None, &mut |_| {}).unwrap_err();
    assert!(error.contains("timed out"), "{error}");
    assert!(start.elapsed() < Duration::from_secs(4));
}

// System and file actions must never reach macOS from these tests.
#[derive(Default)]
struct Fake(RefCell<Vec<String>>);

impl Commands for Fake {
    fn executable(&self, path: &Path) -> io::Result<fs::File> {
        Mac.executable(path)
    }
    fn digest(&self, bytes: &[u8]) -> [u8; 32] {
        Mac.digest(bytes)
    }
    fn confirmation_token(&self) -> String {
        Mac.confirmation_token()
    }
    fn can_disclaim(&self) -> bool {
        false
    }
    fn script(&self, script: Script<'_>, _: &mut dyn FnMut(&[u8])) -> Result<String, String> {
        assert!(script.approved.is_some());
        self.0.borrow_mut().push("script".into());
        Ok(String::new())
    }
    fn system_action(&self, id: &str) -> Result<(), String> {
        self.0.borrow_mut().push(id.into());
        Ok(())
    }
    fn trash_identity(&self, path: &Path) -> Result<(u64, u64), String> {
        Mac.trash_identity(path)
    }
    fn uninstall_identity(&self, path: &Path) -> Result<(u64, u64), String> {
        Mac.uninstall_identity(path)
    }
    fn trash(&self, path: &Path, expected: (u64, u64)) -> Result<(), String> {
        assert_eq!(self.trash_identity(path).unwrap(), expected);
        self.0
            .borrow_mut()
            .push(format!("trash:{}", path.display()));
        Ok(())
    }
    fn file_action(&self, action: &str, path: &Path) -> Result<(), String> {
        assert_ne!(action, "trash");
        self.0
            .borrow_mut()
            .push(format!("{action}:{}", path.display()));
        Ok(())
    }
}

fn token(result: Result<Outcome, String>) -> String {
    let Outcome::Confirm { token, .. } = result.unwrap() else {
        panic!("expected a question")
    };
    token
}

// The kernel has one outstanding confirmation across all commands.
#[test]
fn system_actions_require_one_approval_bound_to_the_requested_target() {
    let dir = tempfile::tempdir().unwrap();
    let db = StateDb::open(dir.path()).unwrap();
    let settings = Settings::default();
    let confirmations = Confirmations::default();
    let ctx = context(dir.path(), &db, &settings, &confirmations);
    for (id, other) in [
        ("restart", "shut-down"),
        ("shut-down", "log-out"),
        ("log-out", "restart"),
        ("quit-all", "empty-trash"),
        ("empty-trash", "sleep"),
    ] {
        let fake = Fake::default();
        let system = |id: &str, t: Option<&str>| run(&fake, ctx, id, &[], t, &mut |_| {});
        let canceled = token(system(id, None));
        confirmations.cancel(&canceled);
        assert!(system(id, Some(&canceled)).is_err());
        let wrong = token(system(id, None));
        assert!(system(other, Some(&wrong)).is_err());
        assert!(system(id, Some(&wrong)).is_err());
        let right = token(system(id, None));
        assert!(fake.0.borrow().is_empty());
        assert!(matches!(system(id, Some(&right)), Ok(Outcome::Done { .. })));
        assert!(system(id, Some(&right)).is_err());
        assert_eq!(fake.0.borrow().as_slice(), [id]);
    }
}

#[test]
fn system_actions_configured_confirmations_replace_the_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let db = StateDb::open(dir.path()).unwrap();
    let defaults = Settings::default();
    let mut custom_settings = Settings::default();
    custom_settings.actions.confirm = Some(vec!["sleep".into(), "shut-down".into()]);
    let mut none_settings = Settings::default();
    none_settings.actions.confirm = Some(vec![]);
    let confirmations = Confirmations::default();
    let ctx = context(dir.path(), &db, &defaults, &confirmations);
    let custom = context(dir.path(), &db, &custom_settings, &confirmations);
    let none = context(dir.path(), &db, &none_settings, &confirmations);
    let fake = Fake::default();
    let system = |ctx, id: &str| run(&fake, ctx, id, &[], None, &mut |_| {});
    for id in ["sleep", "shut-down"] {
        confirmations.cancel(&token(system(custom, id)));
    }
    assert!(fake.0.borrow().is_empty());
    system(ctx, "sleep").unwrap();
    system(custom, "restart").unwrap();
    system(custom, "log-out").unwrap();
    system(none, "shut-down").unwrap();
    assert_eq!(
        fake.0.borrow().as_slice(),
        ["sleep", "restart", "log-out", "shut-down"]
    );
}

#[test]
fn consent_is_bound_to_the_invocation_and_only_header_opt_in_is_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let db = StateDb::open(dir.path()).unwrap();
    let settings = Settings::default();
    let confirmations = Confirmations::default();
    let ctx = context(dir.path(), &db, &settings, &confirmations);
    let fake = Fake::default();
    let root = dir.path().canonicalize().unwrap();
    let a = root.join("a");
    let b = root.join("b");
    fs::write(&a, "fixture").unwrap();
    fs::hard_link(&a, &b).unwrap();
    let moved = token(file_action(
        &fake,
        &confirmations,
        "trash",
        a.to_str().unwrap(),
        None,
    ));
    assert!(
        file_action(
            &fake,
            &confirmations,
            "trash",
            b.to_str().unwrap(),
            Some(&moved)
        )
        .is_err()
    );
    let fallback = script(dir.path(), "fallback", ":");
    let run_fallback = |t: Option<&str>| run(&fake, ctx, &fallback, &[], t, &mut |_| {});
    let once = token(run_fallback(None));
    run_fallback(Some(&once)).unwrap();
    token(run_fallback(None));
    assert_eq!(fake.0.borrow().as_slice(), ["script"]);

    let body = "# bip.inherit_permissions = true\n# bip.argument = Input\nprintf a";
    let target = script(dir.path(), "approved", body);
    let call = |arg: &str, t: Option<&str>| run(&fake, ctx, &target, &[arg.into()], t, &mut |_| {});
    let stale = token(call("first", None));
    assert!(call("different", Some(&stale)).is_err());
    let stale = token(call("first", None));
    script(
        dir.path(),
        "approved",
        &body.replace("printf a", "printf b"),
    );
    assert!(call("first", Some(&stale)).is_err());
    let accepted = token(call("first", None));
    call("first", Some(&accepted)).unwrap();
    call("other", None).unwrap();
    script(dir.path(), "approved", body);
    token(call("first", None));
    assert_eq!(fake.0.borrow().as_slice(), ["script", "script", "script"]);
}

#[test]
fn trash_rejects_replaced_files_and_folders_until_confirmed_again() {
    for folder in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let confirmations = Confirmations::default();
        let path = dir.path().canonicalize().unwrap().join("item");
        let target = path.to_str().unwrap();
        let create = || {
            if folder {
                fs::create_dir(&path).unwrap();
            } else {
                fs::write(&path, "fixture").unwrap();
            }
        };
        let fake = Fake::default();
        let trash = |t: Option<&str>| file_action(&fake, &confirmations, "trash", target, t);
        assert!(trash(None).is_err());
        create();
        let stale = token(trash(None));
        fs::rename(&path, path.with_file_name("original")).unwrap();
        create();
        assert!(trash(Some(&stale)).is_err());
        let wrong = token(trash(None));
        assert!(file_action(&fake, &confirmations, "duplicate", target, Some(&wrong)).is_err());
        assert!(trash(Some(&wrong)).is_err());
        assert!(fake.0.borrow().is_empty());
        let fresh = token(trash(None));
        trash(Some(&fresh)).unwrap();
        assert!(trash(Some(&fresh)).is_err());
        assert_eq!(fake.0.borrow().as_slice(), [format!("trash:{target}")]);
    }
}

#[test]
fn trash_rejects_redirected_paths_even_to_the_original_item() {
    let dir = tempfile::tempdir().unwrap();
    let confirmations = Confirmations::default();
    let root = dir.path().canonicalize().unwrap();
    let parent = root.join("parent");
    let path = parent.join("nested/item");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "fixture").unwrap();
    let fake = Fake::default();
    let trash =
        |t: Option<&str>| file_action(&fake, &confirmations, "trash", path.to_str().unwrap(), t);
    for component in [&parent, &path] {
        let original = root.join("original");
        let stale = token(trash(None));
        fs::rename(component, &original).unwrap();
        std::os::unix::fs::symlink(&original, component).unwrap();
        assert!(trash(Some(&stale)).is_err());
        assert!(trash(None).is_err());
        fs::remove_file(component).unwrap();
        fs::rename(&original, component).unwrap();
        assert!(trash(Some(&stale)).is_err());
    }
    assert!(fake.0.borrow().is_empty());
}

#[test]
fn uninstall_only_trashes_the_same_confirmed_bundle_once() {
    let root = tempfile::tempdir().unwrap();
    let confirmations = Confirmations::default();
    let path = root.path().canonicalize().unwrap().join("Test.app");
    let target = path.to_str().unwrap();
    let install = || {
        fs::create_dir_all(path.join("Contents/MacOS")).unwrap();
        fs::write(
            path.join("Contents/Info.plist"),
            r#"<plist version="1.0"><dict>
            <key>CFBundleIdentifier</key><string>test.bip.disposable</string>
            <key>CFBundlePackageType</key><string>APPL</string>
            <key>CFBundleExecutable</key><string>Fixture</string>
        </dict></plist>"#,
        )
        .unwrap();
        let exe = path.join("Contents/MacOS/Fixture");
        fs::write(&exe, "#!/bin/sh\n").unwrap();
        fs::set_permissions(exe, fs::Permissions::from_mode(0o700)).unwrap();
    };
    let fake = Fake::default();
    let uninstall = |t: Option<&str>| file_action(&fake, &confirmations, "uninstall", target, t);
    assert!(uninstall(None).is_err());
    install();
    let link = path.with_file_name("Link.app");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(fake.uninstall_identity(&link).is_err());
    let alias = path.with_file_name("alias");
    std::os::unix::fs::symlink(path.parent().unwrap(), &alias).unwrap();
    assert!(fake.uninstall_identity(&alias.join("Test.app")).is_err());
    let canceled = token(uninstall(None));
    confirmations.cancel(&canceled);
    assert!(uninstall(Some(&canceled)).is_err());
    let wrong = token(file_action(&fake, &confirmations, "trash", target, None));
    assert!(uninstall(Some(&wrong)).is_err());
    let stale = token(uninstall(None));
    fs::rename(&path, root.path().join("Old.app")).unwrap();
    install();
    assert!(uninstall(Some(&stale)).is_err());
    let accepted = token(uninstall(None));
    assert!(fake.0.borrow().is_empty());
    uninstall(Some(&accepted)).unwrap();
    assert!(uninstall(Some(&accepted)).is_err());
    assert_eq!(fake.0.borrow().as_slice(), [format!("trash:{target}")]);
}

#[test]
fn open_with_only_dispatches_a_current_handler_for_the_resolved_file() {
    struct Apps(RefCell<Vec<Bundle>>, RefCell<Vec<String>>);
    impl OpenWith for Apps {
        fn open_with_apps(&self, _: &Path) -> Result<Vec<Bundle>, String> {
            Ok(self.0.borrow().clone())
        }
        fn open_with(&self, path: &Path, app: &Bundle) -> Result<(), String> {
            self.1
                .borrow_mut()
                .push(format!("{}:{}", app.path.display(), path.display()));
            Ok(())
        }
    }
    let app = Bundle {
        id: "test.editor".into(),
        name: "Editor".into(),
        alternates: vec![],
        controls: vec![],
        path: "/Editor.app".into(),
        settings: false,
    };
    let apps = Apps(RefCell::new(vec![app.clone()]), RefCell::default());
    let run = |args: &[String]| open_with(&apps, "/a # b", args);
    assert_eq!(
        json!(run(&[]).unwrap()),
        json!({"kind":"apps","apps":[{"id":"test.editor","name":"Editor"}]})
    );
    assert!(run(&["/Editor.app".into()]).is_err());
    assert!(run(&[app.id.clone(), "other".into()]).is_err());
    assert!(apps.1.borrow().is_empty());
    let choice = [app.id];
    run(&choice).unwrap();
    apps.0.borrow_mut().clear();
    assert!(run(&choice).is_err());
    assert_eq!(apps.1.borrow().as_slice(), ["/Editor.app:/a # b"]);
}

#[test]
fn parses_valid_script_icons_and_rejects_unsafe_or_malformed_values() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let commands_dir = root.join("commands");
    fs::create_dir_all(commands_dir.join("icons")).unwrap();
    let rel_img = commands_dir.join("icons/helium.png");
    let abs_img = commands_dir.join("badge.svg");
    let outside_img = root.join("outside.png");
    fs::write(&rel_img, b"png").unwrap();
    fs::write(&abs_img, b"<svg/>").unwrap();
    fs::write(&outside_img, b"secret").unwrap();
    let escape_link = commands_dir.join("escape.png");
    std::os::unix::fs::symlink(&outside_img, &escape_link).unwrap();

    let canon_rel = fs::canonicalize(&rel_img).unwrap();
    let canon_abs = fs::canonicalize(&abs_img).unwrap();

    // Valid icon headers: icon name, emoji, space-separated syntax, relative & absolute image inside commands/
    script(root, "name", "# bip.icon = network # inline comment\n:");
    script(root, "emoji", "# bip.icon = 🚀\n:");
    script(root, "space", "# bip.icon globe.americas\n:");
    script(root, "rel", "# bip.icon = icons/helium.png\n:");
    script(
        root,
        "abs",
        &format!("# bip.icon = {}\n:", abs_img.display()),
    );
    script(root, "plain-script", ":");

    // Invalid icon headers must be rejected
    script(root, "bad-ctrl", "# bip.icon = bad\x07icon\n:");
    script(
        root,
        "bad-long",
        &format!("# bip.icon = {}\n:", "a".repeat(300)),
    );
    script(root, "bad-traversal", "# bip.icon = ../outside.png\n:");
    script(
        root,
        "bad-outside",
        &format!("# bip.icon = {}\n:", outside_img.display()),
    );
    script(root, "bad-symlink", "# bip.icon = ./escape.png\n:");
    script(root, "bad-ext", "# bip.icon = ./name\n:");
    script(root, "bad-url", "# bip.icon = https://example.com/a.png\n:");
    script(root, "bad-empty", "# bip.icon =   # comment\n:");

    let found: std::collections::HashMap<_, _> = rows(&Mac, root)
        .into_iter()
        .filter(|r| r.kind == "Script")
        .map(|r| (r.id.clone(), r))
        .collect();

    assert_eq!(found.len(), 6, "unexpected scripts: {:?}", found.keys());
    assert_eq!(found["cmd:name"].icon.as_deref(), Some("network"));
    assert_eq!(found["cmd:emoji"].icon.as_deref(), Some("🚀"));
    assert_eq!(found["cmd:space"].icon.as_deref(), Some("globe.americas"));
    assert_eq!(
        found["cmd:rel"].icon.as_deref(),
        canon_rel.to_str()
    );
    assert_eq!(
        found["cmd:abs"].icon.as_deref(),
        canon_abs.to_str()
    );
    assert_eq!(found["cmd:plain-script"].icon, None);

    // JSON serialization includes `icon` when present and omits it when absent.
    let with_icon = serde_json::to_value(&found["cmd:name"]).unwrap();
    assert_eq!(with_icon["icon"], json!("network"));
    let without_icon = serde_json::to_value(&found["cmd:plain-script"]).unwrap();
    assert!(without_icon.get("icon").is_none());

    // Catalog search and lookup preserve script icon metadata.
    let mut catalog = crate::Catalog::load(&Mac, root.join("data"), root.join("config.toml")).unwrap();
    let cfg = catalog.config().unwrap();
    catalog.apply(&cfg, rows(&Mac, root)).unwrap();
    assert_eq!(
        catalog.find("cmd:emoji").unwrap().icon.as_deref(),
        Some("🚀")
    );
    assert_eq!(catalog.find("cmd:plain-script").unwrap().icon, None);
}

#[test]
fn script_crud_saves_lists_runs_with_cwd_and_deletes_safely() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let work = root.join("workspace");
    fs::create_dir(&work).unwrap();
    let canon_work = fs::canonicalize(&work).unwrap();

    let saved = save_script(
        root,
        SaveScriptSpec {
            slug: None,
            title: "Helium (MCP)".into(),
            icon: Some("globe".into()),
            command: "pwd".into(),
            mode: Some("output".into()),
            cwd: Some(work.to_str().unwrap().into()),
            arguments: vec![],
            show_in_search: true,
        },
    )
    .unwrap();
    assert_eq!(saved.slug, "helium-mcp");
    assert_eq!(saved.id, "cmd:helium-mcp");
    assert_eq!(saved.icon.as_deref(), Some("globe"));
    assert_eq!(saved.mode, "output");

    let listed = list_scripts(&Mac, root, &Settings::default());
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].title, "Helium (MCP)");
    assert_eq!(listed[0].command, "pwd");
    assert_eq!(listed[0].cwd.as_deref(), work.to_str());

    // Executing the saved script runs in the declared `# bip.cwd` directory.
    let db = StateDb::open(root).unwrap();
    let settings = Settings::default();
    let confirmations = Confirmations::default();
    let ctx = context(root, &db, &settings, &confirmations);
    let script_path = root.join("commands").join("helium-mcp");
    let result = run(
        &Mac,
        ctx,
        script_path.to_str().unwrap(),
        &[],
        None,
        &mut |_| {},
    )
    .unwrap();
    match result {
        Outcome::Done { mode, output } => {
            assert_eq!(mode, "output");
            assert_eq!(
                fs::canonicalize(output.trim()).unwrap(),
                canon_work
            );
        }
        other => panic!("expected Done, got {other:?}"),
    }

    // Invalid slugs and traversal attempts are rejected.
    assert!(delete_script(root, "../escape").is_err());
    assert!(delete_script(root, ".hidden").is_err());

    // Valid delete removes the command cleanly.
    delete_script(root, "helium-mcp").unwrap();
    assert!(list_scripts(&Mac, root, &Settings::default()).is_empty());
}
}
