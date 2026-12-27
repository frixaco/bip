use super::{
    EXTENSION_HEAP_LIMIT_MB, Extensions, MAX_LOG_ENTRIES, manifest, modules, record_log, runtime,
    status, tasks,
};
use bip_core::extensions::Access;
use nsh_engine::{Bundle, EngineConfig, Limits};
use nsh_testing::Headless;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const SAMPLE_MANIFEST: &str = r#"name = "fixture"
title = "Fixture"
api = "1"

[[command]]
id = "show"
title = "Open Fixture"
mode = "view"
entry = "View.tsx"

[[widget]]
id = "count"
entry = "Card.tsx"
surfaces = ["launcher", "island"]
"#;

const COUNTER_VIEW: &str = r#"import { bip, Button, mount, Text, View } from "@bip/api";
function Counter() {
  const count = bip.state<number>("count", 0);
  return (
    <View>
      <Text>{count()}</Text>
      <Button onPress={() => count.set(0)}><Text>Reset</Text></Button>
      <Button onPress={() => count.set(count() + 1)}><Text>Add one</Text></Button>
    </View>
  );
}
mount(Counter);
"#;

#[test]
fn discovery_needs_no_entry_and_refuses_invalid_manifests() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("fixture");
    fs::create_dir(&dir).unwrap();
    let manifest = SAMPLE_MANIFEST.to_string();
    let scan = |toml: &str| {
        fs::write(dir.join("extension.toml"), toml).unwrap();
        manifest::list_with(root.path(), |_, _| false)
            .into_iter()
            .find(|r| r.name == "fixture")
            .unwrap()
    };
    let row = scan(&manifest);
    assert!(row.enabled);
    assert!(row.approved);
    assert!(row.permissions.is_empty());
    assert_eq!(row.heap_limit_mb, EXTENSION_HEAP_LIMIT_MB);
    assert_eq!(row.commands[0].id, "ext:fixture/show");
    assert_eq!(row.launcher, ["fixture/count"]);
    assert_eq!(row.island, ["fixture/count"]);
    let jobs = format!(
        "{manifest}\n[search]\nentry='Search.ts'\n[[background]]\nentry='Tick.ts'\nevery='3m'\n[[command]]\nid='run'\ntitle='Report'\nmode='action'\nentry='Run.ts'"
    );
    let tasks = scan(&jobs);
    assert!(tasks.search);
    assert_eq!(tasks.background, [180]);
    assert!(!tasks.commands[0].action);
    assert!(tasks.commands[1].action);
    fs::write(dir.join("Run.ts"), "hello").unwrap();
    assert_eq!(
        manifest::source_with(root.path(), "fixture", "run", "action", |_, _| false)
            .unwrap()
            .0[0]
            .source,
        "hello"
    );
    assert!(manifest::source_with(root.path(), "fixture", "run", "ext", |_, _| false).is_err());
    for bad in ["0s", "3ms", "25h", "99999999999h", "λ"] {
        assert!(!scan(&jobs.replace("3m", bad)).enabled);
    }
    assert!(!scan(&jobs.replace("Search.ts", "../Search.ts")).enabled);
    let bad_root = manifest::list_with(&dir.join("extension.toml"), |_, _| false);
    assert!(bad_root.iter().any(|r| r.error.is_some() && !r.enabled));
    assert!(scan("name = [").error.unwrap().contains("line 1"));
    assert!(
        scan(&manifest.replace("\"1\"", "\"2\""))
            .error
            .unwrap()
            .contains("Unsupported API 2")
    );
    // Valid [access] table parses cleanly, lists permissions, stays disabled until approved,
    // and blocks loading source until approval is granted.
    let privileged = format!(
        "{manifest}\n[access]\nexec=['codex', 'agy']\nnet=['api.ampcode.com']\nsecrets=true"
    );
    let gated = scan(&privileged);
    assert!(gated.error.is_none());
    assert!(!gated.approved);
    assert!(!gated.enabled);
    assert_eq!(gated.permissions.len(), 3);
    fs::write(dir.join("View.tsx"), "export {};").unwrap();
    assert!(
        manifest::source_with(root.path(), "fixture", "show", "ext", |_, _| false)
            .unwrap_err()
            .contains("approval")
    );
    let (_, approved_access, is_bundled, surface_meta) =
        manifest::source_with(root.path(), "fixture", "show", "ext", |_, _| true).unwrap();
    assert_eq!(approved_access.exec, ["codex", "agy"]);
    assert_eq!(approved_access.net, ["api.ampcode.com"]);
    assert!(approved_access.secrets);
    assert!(!is_bundled);
    assert_eq!(surface_meta.kind, "view");
    assert_eq!(surface_meta.size, "full");
    // Invalid [access] entries are rejected.
    assert!(scan(&format!("{manifest}\n[access]\nexec=['/bin/sh']")).error.is_some());
    assert!(scan(&format!("{manifest}\n[access]\ninherit_permissions=true")).error.is_some());
    assert!(scan(&format!("{manifest}\n[access]\nnet=['bad host']")).error.is_some());
    assert!(
        scan(&manifest.replace("View.tsx", "../escape.tsx"))
            .commands
            .is_empty()
    );
    scan(&manifest);
    #[cfg(unix)]
    {
        fs::remove_file(dir.join("View.tsx")).unwrap();
        fs::write(root.path().join("outside.tsx"), "outside").unwrap();
        std::os::unix::fs::symlink("../outside.tsx", dir.join("View.tsx")).unwrap();
        assert!(manifest::source_with(root.path(), "fixture", "show", "ext", |_, _| true).is_err());
    }
    Extensions::set_enabled("fixture".into(), false);
    assert!(!scan(&manifest).enabled);
    Extensions::set_enabled("fixture".into(), true);
}

#[test]
fn a_view_can_import_local_modules_and_installed_esm_within_its_own_folder() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("reader");
    let package = dir.join("node_modules/@demo/format");
    fs::create_dir_all(&package).unwrap();
    fs::create_dir(dir.join("src")).unwrap();
    fs::write(
        dir.join("extension.toml"),
        SAMPLE_MANIFEST.replace("fixture", "reader"),
    )
    .unwrap();
    fs::write(
        dir.join("View.tsx"),
        r#"import { mount, Text } from '@bip/api';
        import { label } from './src/message';
        mount(() => <Text>{label}</Text>);"#,
    )
    .unwrap();
    fs::write(
        dir.join("src/message.ts"),
        "import format from '@demo/format';\nexport const label: string = format(73);",
    )
    .unwrap();
    fs::write(
        package.join("package.json"),
        r#"{"exports":{".":{"import":"./esm.mjs","default":"./missing.js"}}}"#,
    )
    .unwrap();
    fs::write(
        package.join("esm.mjs"),
        "export { default } from './label.js';",
    )
    .unwrap();
    let helper = package.join("label.js");
    fs::write(&helper, "export default n => `Read ${n} pages`;").unwrap();
    let compile = || {
        let (sources, access, _, _) =
            manifest::source_with(root.path(), "reader", "show", "ext", |_, _| true)?;
        runtime::compile(&sources, &access)
    };
    let run = |text: &str| {
        let program = compile().unwrap();
        let mut guest = start("reader", runtime::bundle("reader", &program).unwrap());
        guest.wait_for(text).unwrap();
    };
    run("Read 73 pages");
    fs::write(&helper, "export default n => `${n * 2} pages`;").unwrap();
    run("146 pages");
    for (source, expected) in [
        ("import 'node:child_process'", "node:child_process"),
        ("import 'child_process'", "child_process"),
        ("import('bip-native')", "static imports"),
        ("import 'nsh'", "nsh"),
        ("import './missing'", "missing"),
        ("const = ;", "Unexpected"),
    ] {
        fs::write(&helper, format!("// dependency\n{source}")).unwrap();
        let error = compile().unwrap_err();
        assert!(
            error.contains("@demo/format/label.js:2:") && error.contains(expected),
            "{error}"
        );
    }
    fs::write(root.path().join("private.js"), "export default n => n;").unwrap();
    let outside = root.path().join("node_modules/other");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("index.js"), "export default 1;").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.path().join("private.js"), dir.join("escape.js")).unwrap();
        std::os::unix::fs::symlink("../../node_modules/other", dir.join("node_modules/leak"))
            .unwrap();
    }
    for import in [
        "../private.js",
        #[cfg(unix)]
        "./escape.js",
        "/private.js",
        "other",
        #[cfg(unix)]
        "leak",
    ] {
        fs::write(dir.join("View.tsx"), format!("import '{import}'")).unwrap();
        assert!(compile().unwrap_err().contains("View.tsx:1:"));
    }
}

#[test]
fn only_the_api_and_explicit_permission_free_grants_reach_a_guest() {
    for source in [
        "import 'bip-native'",
        "export * from 'nsh'",
        "import('nsh' + '/native')",
        "import '../other'",
    ] {
        assert!(
            modules::load(None, "App.tsx".into(), source.into())
                .unwrap_err()
                .contains("App.tsx:1")
        );
    }
    assert!(
        modules::load(None, "App.tsx".into(), "// first line\nconst = ;".into())
            .unwrap_err()
            .contains("App.tsx:2:")
    );
    let bundle = counter_bundle("guest");
    assert!(bundle.policy.harden);
    let access = bundle.policy.access();
    assert_eq!(
        access.declared.host,
        [
            "bip.subscribe",
            "bip.set",
            "bip.storage.get",
            "bip.storage.set",
            "bip.storage.remove",
            "bip.settings.get",
            "bip.settings.list",
            "bip.open_url",
            "bip.apps.list",
            "bip.apps.frontmost",
            "bip.apps.launch",
            "bip.windows.list",
            "bip.windows.focus",
            "bip.power.hold",
            "bip.power.release",
            "bip.island.push",
            "bip.island.end",
            "bip.fs.read_text",
            "bip.fs.write_text",
            "bip.fs.remove",
            "bip.fs.list",
            "bip.launcher.toast",
            "bip.launcher.hud",
            "bip.launcher.close",
            "bip.launcher.push_view",
            "bip.launcher.set_card_actions",
            "bip.hotkeys.list",
            "bip.audio.snapshot",
            "bip.audio.set_app_volume",
            "bip.audio.set_app_muted",
        ]
    );
    assert_eq!(access.granted.as_ref(), Some(&access.declared));
    assert!(access.allows_host("bip.set"));
    assert!(access.allows_host("bip.settings.get"));
    assert!(access.allows_host("bip.settings.list"));
    assert!(access.allows_host("bip.open_url"));
    assert!(access.allows_host("bip.apps.launch"));
    assert!(access.allows_host("bip.fs.read_text"));
    assert!(access.allows_host("bip.launcher.toast"));
    assert!(access.allows_host("bip.launcher.set_card_actions"));
    assert!(access.allows_host("bip.hotkeys.list"));
    assert!(access.allows_host("bip.audio.snapshot"));
    assert!(!access.allows_host("bip.clipboard.read_text"));
    assert!(!access.allows_host("bip.clipboard.write_text"));
    assert!(!access.allows_host("bip.exec"));
    assert!(!access.allows_host("bip.request"));
    assert!(!access.allows_host("bip.windows.close"));
    assert!(!access.allows_host("bip.power.setup"));
    assert!(!access.allows_host("bip.power.stop"));
    assert!(!access.allows_host("bip.island.list"));
    assert!(!access.allows_home_dir());
    assert!(!access.allows_open_url("https://example.org"));
    assert!(!access.allows_application());
    assert!(!access.allows_process("anything"));
    assert!(!access.allows_clipboard());
    assert!(!access.allows_http("GET", "https://example.org"));
    assert!(!access.allows_webviews());
    assert!(!access.allows_websocket("wss://example.org"));
    assert!(Bundle::default().policy.access().allows_clipboard());

    // Approved [access] grants ONLY the declared host methods and network hosts,
    // while keeping NSH's clipboard, process, fs, and application capabilities off.
    let sources = modules::load(None, "View.tsx".into(), COUNTER_VIEW.into()).unwrap();
    let privileged_program = runtime::compile(
        &sources,
        &Access {
            exec: vec!["codex".into()],
            net: vec!["api.ampcode.com".into()],
            secrets: true,
            clipboard: true,
            inherit_permissions: false,
        },
    )
    .unwrap();
    let privileged = runtime::bundle("priv", &privileged_program).unwrap();
    let p_access = privileged.policy.access();
    assert!(p_access.allows_host("bip.exec"));
    assert!(p_access.allows_host("bip.secrets.get"));
    assert!(p_access.allows_host("bip.secrets.set"));
    assert!(p_access.allows_host("bip.secrets.remove"));
    assert!(p_access.allows_host("bip.clipboard.read_text"));
    assert!(p_access.allows_host("bip.clipboard.write_text"));
    assert!(p_access.allows_http("GET", "https://api.ampcode.com/v1/threads"));
    assert!(!p_access.allows_http("GET", "https://evil.example.org/"));
    assert!(!p_access.allows_clipboard());
    assert!(!p_access.allows_process("codex"));
    assert!(!p_access.allows_application());
}

#[test]
fn guest_api_calls_the_scoped_worker_and_stops_when_disabled() {
    let source = r#"
        import { bip, mount, Button, Text, signal } from "@bip/api";
        function Probe() {
          const result = signal("Ready");
          async function run() {
            try {
              const id = await bip.apps.frontmost();
              const app = (await bip.apps.list()).find(a => a.id === id);
              const target = (await bip.windows.list()).find(w => w.bundle === id);
              await bip.windows.focus(target.id);
              await bip.storage.set("last", app.name);
              const name = await bip.storage.get("last");
              await bip.storage.remove("last");
              if (await bip.storage.get("absent") !== undefined) throw Error("missing");
              await bip.power.hold();
              await bip.power.release();
              await bip.island.push({ id: "job", title: name, progress: 0.4, when: id });
              await bip.island.end("job", "Finished");
              const exec = await bip.exec("codex", ["--version"], { stdin: "hi", timeoutMs: 5000 });
              await bip.secrets.set("token", exec.stdout);
              const secret = await bip.secrets.get("token");
              await bip.secrets.remove("token");
              if (secret !== "ok") throw Error("secret");
              await bip.fs.writeText("notes/info.txt", "hello-fs");
              const content = await bip.fs.readText("notes/info.txt");
              const entries = await bip.fs.list("notes");
              await bip.fs.remove("notes/info.txt");
              if (content !== "hello-fs" || entries.length !== 1) throw Error("fs");
              await bip.clipboard.writeText("copied");
              const clip = await bip.clipboard.readText();
              if (clip !== "copied") throw Error("clip");
              await bip.launcher.toast("Saved");
              await bip.launcher.hud("Done", "All checks");
              await bip.launcher.pushView("show");
              await bip.launcher.close();
              const keys = await bip.hotkeys.list();
              if (keys[0]?.keys !== "cmd+space") throw Error("hotkeys");
              const snap = await bip.audio.snapshot();
              const vol = await bip.audio.setAppVolume("spotify", 120);
              const muted = await bip.audio.setAppMuted("spotify", true);
              if (snap.volume !== 50 || vol.volume !== 50 || muted.volume !== 50) throw Error("audio");
              result.set(name);
            } catch (e) { result.set(e.message); }
          }
          return <Button onPress={run}><Text>Check</Text><Text>{result()}</Text></Button>;
        }
        mount(Probe);
    "#;
    let sources = modules::load(None, "Probe.tsx".into(), source.into()).unwrap();
    let program = runtime::compile(
        &sources,
        &Access {
            exec: vec!["codex".into()],
            secrets: true,
            clipboard: true,
            ..Access::default()
        },
    )
    .unwrap();
    let config = EngineConfig {
        ui_sets: vec![nsh_base::registry()],
        limits: runtime::extension_limits(),
        ..EngineConfig::new(runtime::bundle("probe", &program).unwrap())
    };
    // Replace only the kernel boundary, not the bundled API, policy or channel.
    runtime::connect_with(&config.host, "probe", |scope, method, args| {
        assert_eq!(scope, "probe");
        match method {
            "bip.apps.frontmost" if args.is_null() => return Ok(json!("org.demo")),
            "bip.apps.list" if args.is_null() => {
                return Ok(json!([{"id":"org.demo","name":"Demo","running":true}]));
            }
            "bip.windows.list" if args.is_null() => {
                return Ok(json!([{"id":42,"pid":7,"title":"Draft","minimized":true,
                    "hidden":false,"app":"Demo","bundle":"org.demo"}]));
            }
            "bip.windows.focus" => assert_eq!(args, json!({"id":42})),
            "bip.storage.set" => assert_eq!(args, json!({"key":"last","value":"Demo"})),
            "bip.storage.get" if args == json!({"key":"last"}) => {
                return Ok(json!({"value":"Demo"}));
            }
            "bip.storage.get" => assert_eq!(args, json!({"key":"absent"})),
            "bip.storage.remove" => assert_eq!(args, json!({"key":"last"})),
            "bip.power.hold" | "bip.power.release" => assert!(args.is_null()),
            "bip.island.push" => assert_eq!(
                args,
                json!({"id":"job","title":"Demo","progress":0.4,"when":"org.demo"})
            ),
            "bip.island.end" => assert_eq!(args, json!({"id":"job","title":"Finished"})),
            "bip.exec" => {
                assert_eq!(
                    args,
                    json!({"program":"codex","args":["--version"],"stdin":"hi","timeout_ms":5000})
                );
                return Ok(json!({"status":0,"stdout":"ok","stderr":""}));
            }
            "bip.secrets.set" => assert_eq!(args, json!({"key":"token","value":"ok"})),
            "bip.secrets.get" => {
                assert_eq!(args, json!({"key":"token"}));
                return Ok(json!({"value":"ok"}));
            }
            "bip.secrets.remove" => assert_eq!(args, json!({"key":"token"})),
            "bip.fs.write_text" => {
                assert_eq!(args, json!({"path":"notes/info.txt","text":"hello-fs"}))
            }
            "bip.fs.read_text" => {
                assert_eq!(args, json!({"path":"notes/info.txt"}));
                return Ok(json!("hello-fs"));
            }
            "bip.fs.list" => {
                assert_eq!(args, json!({"path":"notes"}));
                return Ok(json!([{"name":"info.txt","kind":"file","size":8}]));
            }
            "bip.fs.remove" => assert_eq!(args, json!({"path":"notes/info.txt"})),
            "bip.clipboard.write_text" => assert_eq!(args, json!({"text":"copied"})),
            "bip.clipboard.read_text" if args.is_null() => return Ok(json!("copied")),
            "bip.launcher.toast" => assert_eq!(args, json!({"message":"Saved"})),
            "bip.launcher.hud" => assert_eq!(args, json!({"title":"Done","detail":"All checks"})),
            "bip.launcher.push_view" => assert_eq!(args, json!({"command":"show"})),
            "bip.launcher.close" => assert!(args.is_null()),
            "bip.hotkeys.list" if args.is_null() => {
                return Ok(json!([{"keys":"cmd+space","command":"bip.toggle"}]));
            }
            "bip.audio.snapshot" if args.is_null() => {
                return Ok(json!({"outputs":[],"selected":null,"volume":50,"can_set_volume":true,"muted":false,"can_mute":true,"warning":null,"apps":[]}));
            }
            "bip.audio.set_app_volume" => {
                assert_eq!(args, json!({"id":"spotify","percent":120}));
                return Ok(json!({"outputs":[],"selected":null,"volume":50,"can_set_volume":true,"muted":false,"can_mute":true,"warning":null,"apps":[]}));
            }
            "bip.audio.set_app_muted" => {
                assert_eq!(args, json!({"id":"spotify","muted":true}));
                return Ok(json!({"outputs":[],"selected":null,"volume":50,"can_set_volume":true,"muted":false,"can_mute":true,"warning":null,"apps":[]}));
            }
            _ => return Err(format!("Unexpected guest call: {method}")),
        }
        Ok(Value::Null)
    });
    let mut guest = Headless::start(config).unwrap();
    guest.wait_for("Ready").unwrap();
    guest.press("Check").unwrap();
    guest.wait_for("Demo").unwrap();
    assert!(status("probe").calls >= 20);
    Extensions::set_enabled("probe".into(), false);
    guest.press("Check").unwrap();
    guest.wait_for("Extension unavailable").unwrap();
    Extensions::set_enabled("probe".into(), true);
}

#[test]
fn fs_sandbox_confines_io_and_rejects_traversal_and_symlinks() {
    let data = tempfile::tempdir().unwrap();
    let outside = data.path().join("secret.txt");
    fs::write(&outside, "top-secret").unwrap();

    // Empty sandbox lists cleanly without creating directories.
    assert_eq!(
        runtime::fs_call(data.path(), "alpha", "bip.fs.list", json!({})).unwrap(),
        json!([])
    );

    // Basic write / read / list / remove inside <data>/extensions/alpha/files/.
    runtime::fs_call(
        data.path(),
        "alpha",
        "bip.fs.write_text",
        json!({"path": "sub/note.txt", "text": "hello"}),
    )
    .unwrap();
    assert_eq!(
        runtime::fs_call(
            data.path(),
            "alpha",
            "bip.fs.read_text",
            json!({"path": "sub/note.txt"}),
        )
        .unwrap(),
        json!("hello")
    );
    assert_eq!(
        runtime::fs_call(data.path(), "alpha", "bip.fs.list", json!({})).unwrap(),
        json!([{"name": "sub", "kind": "dir", "size": fs::metadata(data.path().join("extensions/alpha/files/sub")).unwrap().len()}])
    );
    assert_eq!(
        runtime::fs_call(
            data.path(),
            "alpha",
            "bip.fs.list",
            json!({"path": "sub"}),
        )
        .unwrap(),
        json!([{"name": "note.txt", "kind": "file", "size": 5}])
    );

    // Another extension cannot read alpha's files.
    assert!(
        runtime::fs_call(
            data.path(),
            "beta",
            "bip.fs.read_text",
            json!({"path": "sub/note.txt"}),
        )
        .is_err()
    );

    // Reject path traversal, absolute paths, backslashes, empty paths, and NUL bytes.
    for bad in [
        "../secret.txt",
        "sub/../../secret.txt",
        "/etc/passwd",
        "\\secret.txt",
        "sub\\note.txt",
        "",
        ".",
        "..",
        "a\0b",
    ] {
        assert!(
            runtime::fs_call(data.path(), "alpha", "bip.fs.read_text", json!({"path": bad})).is_err(),
            "expected read rejection for {bad:?}"
        );
        assert!(
            runtime::fs_call(
                data.path(),
                "alpha",
                "bip.fs.write_text",
                json!({"path": bad, "text": "x"}),
            )
            .is_err(),
            "expected write rejection for {bad:?}"
        );
        assert!(
            runtime::fs_call(data.path(), "alpha", "bip.fs.remove", json!({"path": bad})).is_err(),
            "expected remove rejection for {bad:?}"
        );
    }

    // Reject symlinks escaping outside AND symlinks inside the sandbox.
    #[cfg(unix)]
    {
        let files_root = data.path().join("extensions/alpha/files");
        std::os::unix::fs::symlink(&outside, files_root.join("escape.txt")).unwrap();
        std::os::unix::fs::symlink(data.path(), files_root.join("escape_dir")).unwrap();
        assert!(
            runtime::fs_call(
                data.path(),
                "alpha",
                "bip.fs.read_text",
                json!({"path": "escape.txt"}),
            )
            .unwrap_err()
            .contains("Symlink")
        );
        assert!(
            runtime::fs_call(
                data.path(),
                "alpha",
                "bip.fs.write_text",
                json!({"path": "escape_dir/pwn.txt", "text": "no"}),
            )
            .unwrap_err()
            .contains("Symlink")
        );
        assert!(
            runtime::fs_call(
                data.path(),
                "alpha",
                "bip.fs.remove",
                json!({"path": "escape.txt"}),
            )
            .unwrap_err()
            .contains("Symlink")
        );
        // Symlinks are also omitted from list().
        let listed = runtime::fs_call(data.path(), "alpha", "bip.fs.list", json!({})).unwrap();
        assert_eq!(listed.as_array().unwrap().len(), 1);
    }

    // Reject oversized write (> 256 KiB).
    assert!(
        runtime::fs_call(
            data.path(),
            "alpha",
            "bip.fs.write_text",
            json!({"path": "huge.txt", "text": "a".repeat(256 * 1024 + 1)}),
        )
        .unwrap_err()
        .contains("256 KiB")
    );

    // Clean removal works for regular files and empty dirs.
    runtime::fs_call(
        data.path(),
        "alpha",
        "bip.fs.remove",
        json!({"path": "sub/note.txt"}),
    )
    .unwrap();
    runtime::fs_call(
        data.path(),
        "alpha",
        "bip.fs.remove",
        json!({"path": "sub"}),
    )
    .unwrap();
    assert_eq!(
        runtime::fs_call(data.path(), "alpha", "bip.fs.list", json!({})).unwrap(),
        json!([])
    );
}

#[test]
fn fs_sandbox_nested_symlink_trailing_slash_and_overwrite_quota() {
    let data = tempfile::tempdir().unwrap();
    let outside = data.path().join("outside-dir");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "top-secret").unwrap();

    // Missing root: list() returns [], but list("sub") returns Directory not found.
    assert_eq!(
        runtime::fs_call(data.path(), "quota-ext", "bip.fs.list", json!({})).unwrap(),
        json!([])
    );
    assert!(
        runtime::fs_call(
            data.path(),
            "quota-ext",
            "bip.fs.list",
            json!({"path": "sub"}),
        )
        .unwrap_err()
        .contains("Directory not found")
    );

    // Trailing slash, double slash, and whitespace paths are rejected.
    for bad in ["sub/", "sub//file.txt", " ", "sub/ "] {
        assert!(
            runtime::fs_call(
                data.path(),
                "quota-ext",
                "bip.fs.write_text",
                json!({"path": bad, "text": "x"}),
            )
            .is_err(),
            "expected write rejection for {bad:?}"
        );
        assert!(
            runtime::fs_call(
                data.path(),
                "quota-ext",
                "bip.fs.list",
                json!({"path": bad}),
            )
            .is_err(),
            "expected list rejection for {bad:?}"
        );
    }

    // Symlink in an intermediate directory (sub/link/secret.txt) is rejected on all ops.
    runtime::fs_call(
        data.path(),
        "quota-ext",
        "bip.fs.write_text",
        json!({"path": "sub/ok.txt", "text": "ok"}),
    )
    .unwrap();
    #[cfg(unix)]
    {
        let sub_dir = data.path().join("extensions/quota-ext/files/sub");
        std::os::unix::fs::symlink(&outside, sub_dir.join("link")).unwrap();
        assert!(
            runtime::fs_call(
                data.path(),
                "quota-ext",
                "bip.fs.read_text",
                json!({"path": "sub/link/secret.txt"}),
            )
            .unwrap_err()
            .contains("Symlink")
        );
        assert!(
            runtime::fs_call(
                data.path(),
                "quota-ext",
                "bip.fs.write_text",
                json!({"path": "sub/link/pwn.txt", "text": "no"}),
            )
            .unwrap_err()
            .contains("Symlink")
        );
        assert!(
            runtime::fs_call(
                data.path(),
                "quota-ext",
                "bip.fs.list",
                json!({"path": "sub/link"}),
            )
            .unwrap_err()
            .contains("Symlink")
        );
        assert!(
            runtime::fs_call(
                data.path(),
                "quota-ext",
                "bip.fs.remove",
                json!({"path": "sub/link/secret.txt"}),
            )
            .unwrap_err()
            .contains("Symlink")
        );
    }
    assert_eq!(fs::read_to_string(outside.join("secret.txt")).unwrap(), "top-secret");

    // Overwrite quota accounting: fill to exactly 8 MiB (32 x 256 KiB), then overwrite an
    // existing 200 KiB file without false double-counting; adding a new file over 8 MiB fails.
    runtime::fs_call(
        data.path(),
        "quota-ext",
        "bip.fs.remove",
        json!({"path": "sub/ok.txt"}),
    )
    .unwrap();
    let chunk_256k = "a".repeat(256 * 1024);
    for i in 0..31 {
        runtime::fs_call(
            data.path(),
            "quota-ext",
            "bip.fs.write_text",
            json!({"path": format!("f{i}.txt"), "text": chunk_256k}),
        )
        .unwrap();
    }
    let chunk_200k = "b".repeat(200 * 1024);
    runtime::fs_call(
        data.path(),
        "quota-ext",
        "bip.fs.write_text",
        json!({"path": "target.txt", "text": chunk_200k}),
    )
    .unwrap();
    // Overwriting the existing 200 KiB file with another 200 KiB must succeed (no double count).
    runtime::fs_call(
        data.path(),
        "quota-ext",
        "bip.fs.write_text",
        json!({"path": "target.txt", "text": "c".repeat(200 * 1024)}),
    )
    .unwrap();
    // Writing a brand new file that pushes total past 8 MiB must fail.
    assert!(
        runtime::fs_call(
            data.path(),
            "quota-ext",
            "bip.fs.write_text",
            json!({"path": "overflow.txt", "text": "d".repeat(60 * 1024)}),
        )
        .unwrap_err()
        .contains("8 MiB")
    );
}

#[test]
fn unprivileged_guest_cannot_read_or_write_clipboard() {
    let source = r#"
        import { bip, Button, mount, signal, Text } from "@bip/api";
        function ClipProbe() {
          const out = signal("Ready");
          async function run() {
            let readDenied = false;
            let writeDenied = false;
            try {
              await bip.clipboard.readText();
            } catch {
              readDenied = true;
            }
            try {
              await bip.clipboard.writeText("pwn");
            } catch {
              writeDenied = true;
            }
            out.set(readDenied && writeDenied ? "BothBlocked" : "Leaked");
          }
          return <Button onPress={run}><Text>Probe</Text><Text>{out()}</Text></Button>;
        }
        mount(ClipProbe);
    "#;
    let sources = modules::load(None, "ClipProbe.tsx".into(), source.into()).unwrap();
    let program = runtime::compile(&sources, &Access::default()).unwrap();
    let config = EngineConfig {
        ui_sets: vec![nsh_base::registry()],
        limits: runtime::extension_limits(),
        ..EngineConfig::new(runtime::bundle("clip-denied", &program).unwrap())
    };
    runtime::connect_with(&config.host, "clip-denied", |_scope, method, args| {
        runtime::clipboard_call_with(
            &Access::default(),
            method,
            args,
            || Ok(Some("secret".into())),
            |_| Ok(()),
        )
    });
    let mut guest = Headless::start(config).unwrap();
    guest.wait_for("Ready").unwrap();
    guest.press("Probe").unwrap();
    guest.wait_for("BothBlocked").unwrap();
}

#[test]
fn launcher_rejects_control_chars_and_failed_push_view_does_not_emit() {
    let rx = runtime::subscribe_launcher();
    for bad in [
        "",
        "   ",
        "line1\nline2",
        "line1\rline2",
        "bad\0null",
        "ansi\x1b[31m",
        &"x".repeat(257),
    ] {
        assert!(
            runtime::launcher_call_with(
                "demo",
                None,
                "bip.launcher.toast",
                json!({"message": bad}),
                |_| Ok(()),
            )
            .is_err(),
            "expected toast rejection for {bad:?}"
        );
    }
    for bad in ["bad\ntitle", "bad\x07bell", &"x".repeat(129)] {
        assert!(
            runtime::launcher_call_with(
                "demo",
                None,
                "bip.launcher.hud",
                json!({"title": bad}),
                |_| Ok(()),
            )
            .is_err(),
            "expected hud title rejection for {bad:?}"
        );
    }
    assert!(
        runtime::launcher_call_with(
            "demo",
            None,
            "bip.launcher.hud",
            json!({"title": "Ok", "detail": "line1\nline2"}),
            |_| Ok(()),
        )
        .is_err()
    );
    assert!(
        runtime::launcher_call_with(
            "demo",
            None,
            "bip.launcher.hud",
            json!({"title": "Ok", "detail": "x".repeat(257)}),
            |_| Ok(()),
        )
        .is_err()
    );

    // Failed emit_run must not emit a push-view event to subscribers.
    assert!(
        runtime::launcher_call_with(
            "demo-reject",
            None,
            "bip.launcher.push_view",
            json!({"command": "missing"}),
            |_| Err("Unknown extension view command".into()),
        )
        .is_err()
    );
    while let Ok(ev) = rx.try_recv() {
        assert_ne!(ev["owner"], "demo-reject");
    }

    // Audio bounds: 0 and 200 succeed; -1, 201, whitespace id, control-char id fail.
    assert!(
        runtime::audio_call_with(
            "bip.audio.set_app_volume",
            json!({"id": "spotify", "percent": 0}),
            |_, _, _| Ok(Value::Null),
        )
        .is_ok()
    );
    assert!(
        runtime::audio_call_with(
            "bip.audio.set_app_volume",
            json!({"id": "spotify", "percent": 200}),
            |_, _, _| Ok(Value::Null),
        )
        .is_ok()
    );
    for bad in [
        json!({"id": "spotify", "percent": -1}),
        json!({"id": "spotify", "percent": 201}),
        json!({"id": "   ", "percent": 50}),
        json!({"id": "app\nid", "percent": 50}),
    ] {
        assert!(
            runtime::audio_call_with("bip.audio.set_app_volume", bad, |_, _, _| Ok(Value::Null))
                .is_err()
        );
    }
    assert!(
        runtime::audio_call_with(
            "bip.audio.set_app_muted",
            json!({"id": "bad\x00id", "muted": true}),
            |_, _, _| Ok(Value::Null),
        )
        .is_err()
    );
    assert!(runtime::hotkeys_call(&BTreeMap::new(), json!({"extra": 1})).is_err());
}

#[test]
fn first_party_extensions_match_manifest_and_compile_cleanly() {
    let ext_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions");
    let rows = manifest::list_with(&ext_root, |_, _| true);
    for (name, cmd_id, widget_id) in [("ai-usage", "show", "limits"), ("amp", "show", "threads")] {
        let row = rows
            .iter()
            .find(|r| r.name == name)
            .unwrap_or_else(|| panic!("missing first-party extension {name}"));
        assert!(row.error.is_none(), "{name} manifest error: {:?}", row.error);
        assert!(row.approved);
        assert!(row.enabled);
        assert!(row.commands.iter().any(|c| c.id == format!("ext:{name}/{cmd_id}") && !c.action));
        assert!(row.launcher.contains(&format!("{name}/{widget_id}")));
        assert!(row.island.contains(&format!("{name}/{widget_id}")));

        let (sources, access, _, surface_meta) =
            manifest::source_with(&ext_root, name, cmd_id, "ext", |_, _| true).unwrap();
        let program = runtime::compile_surface(&sources, &access, &surface_meta).unwrap();
        let bundle = runtime::bundle(name, &program).unwrap();
        assert!(bundle.policy.harden);
        assert!(!bundle.policy.access().allows_clipboard());
    }
}

#[test]
fn clipboard_api_requires_manifest_grant() {
    let denied = Access::default();
    let allowed = Access {
        clipboard: true,
        ..Access::default()
    };

    assert!(
        runtime::clipboard_call_with(
            &denied,
            "bip.clipboard.read_text",
            Value::Null,
            || Ok(Some("secret".into())),
            |_| Ok(()),
        )
        .unwrap_err()
        .contains("not permitted")
    );
    assert!(
        runtime::clipboard_call_with(
            &denied,
            "bip.clipboard.write_text",
            json!({"text": "hello"}),
            || Ok(None),
            |_| Ok(()),
        )
        .unwrap_err()
        .contains("not permitted")
    );

    let mut written = String::new();
    runtime::clipboard_call_with(
        &allowed,
        "bip.clipboard.write_text",
        json!({"text": "bip-test"}),
        || Ok(None),
        |t| {
            written = t;
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(written, "bip-test");

    let read = runtime::clipboard_call_with(
        &allowed,
        "bip.clipboard.read_text",
        Value::Null,
        || Ok(Some("bip-test".into())),
        |_| Ok(()),
    )
    .unwrap();
    assert_eq!(read, json!("bip-test"));

    // Oversized clipboard write (> 1 MiB) is rejected.
    assert!(
        runtime::clipboard_call_with(
            &allowed,
            "bip.clipboard.write_text",
            json!({"text": "x".repeat(1024 * 1024 + 1)}),
            || Ok(None),
            |_| Ok(()),
        )
        .is_err()
    );
}

#[test]
fn launcher_hotkeys_and_audio_host_handlers() {
    let rx = runtime::subscribe_launcher();
    let mut pushed = Vec::new();

    runtime::launcher_call_with(
        "demo",
        None,
        "bip.launcher.toast",
        json!({"message": "Synced"}),
        |_| Ok(()),
    )
    .unwrap();
    runtime::launcher_call_with(
        "demo",
        None,
        "bip.launcher.hud",
        json!({"title": "Copied", "detail": "Token"}),
        |_| Ok(()),
    )
    .unwrap();
    runtime::launcher_call_with("demo", None, "bip.launcher.close", Value::Null, |_| Ok(()))
        .unwrap();
    runtime::launcher_call_with(
        "demo",
        None,
        "bip.launcher.push_view",
        json!({"command": "details"}),
        |route| {
            pushed.push(route);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(pushed, ["ext:demo/details"]);

    // Cross-extension pushView and invalid commands are rejected.
    assert!(
        runtime::launcher_call_with(
            "demo",
            None,
            "bip.launcher.push_view",
            json!({"command": "ext:other/details"}),
            |_| Ok(()),
        )
        .is_err()
    );
    assert!(
        runtime::launcher_call_with(
            "demo",
            None,
            "bip.launcher.push_view",
            json!({"command": "system:lock"}),
            |_| Ok(()),
        )
        .is_err()
    );

    let mut demo_events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        if ev["owner"] == "demo" {
            demo_events.push(ev);
        }
    }
    assert_eq!(
        demo_events,
        vec![
            json!({"kind": "toast", "owner": "demo", "message": "Synced"}),
            json!({"kind": "hud", "owner": "demo", "title": "Copied", "detail": "Token"}),
            json!({"kind": "close", "owner": "demo"}),
            json!({"kind": "push-view", "owner": "demo", "command": "ext:demo/details"}),
        ]
    );

    // Hotkeys read-only listing.
    let mut bindings = BTreeMap::new();
    bindings.insert("alt+1".into(), "app:com.superlogical.rex".into());
    bindings.insert("cmd+space".into(), "bip.toggle".into());
    assert_eq!(
        runtime::hotkeys_call(&bindings, Value::Null).unwrap(),
        json!([
            {"keys": "alt+1", "command": "app:com.superlogical.rex"},
            {"keys": "cmd+space", "command": "bip.toggle"},
        ])
    );

    // Audio delegation and bounds checking.
    let mut seen = Vec::new();
    runtime::audio_call_with("bip.audio.snapshot", Value::Null, |a, i, v| {
        seen.push((a.to_owned(), i.to_owned(), v));
        Ok(json!({"volume": 40}))
    })
    .unwrap();
    runtime::audio_call_with(
        "bip.audio.set_app_volume",
        json!({"id": "spotify", "percent": 150}),
        |a, i, v| {
            seen.push((a.to_owned(), i.to_owned(), v));
            Ok(json!({"volume": 40}))
        },
    )
    .unwrap();
    runtime::audio_call_with(
        "bip.audio.set_app_muted",
        json!({"id": "spotify", "muted": true}),
        |a, i, v| {
            seen.push((a.to_owned(), i.to_owned(), v));
            Ok(json!({"volume": 40}))
        },
    )
    .unwrap();
    assert_eq!(
        seen,
        vec![
            ("snapshot".into(), "".into(), 0),
            ("app-volume".into(), "spotify".into(), 150),
            ("app-mute".into(), "spotify".into(), 1),
        ]
    );
    assert!(
        runtime::audio_call_with(
            "bip.audio.set_app_volume",
            json!({"id": "spotify", "percent": 201}),
            |_, _, _| Ok(Value::Null),
        )
        .is_err()
    );
}

#[test]
fn idle_reaper_shuts_down_idle_task_engines_and_keeps_active_ones() {
    struct MockEngine(Arc<AtomicUsize>);
    impl Drop for MockEngine {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    assert_eq!(tasks::IDLE_TIMEOUT, Duration::from_secs(30));
    assert_eq!(tasks::SEARCH_CALL_TIMEOUT, Duration::from_secs(2));
    assert_eq!(tasks::ACTION_CALL_TIMEOUT, Duration::from_secs(15));
    assert_eq!(tasks::BACKGROUND_CALL_TIMEOUT, Duration::from_secs(30));
    assert_eq!(tasks::timeout_for_kind("search"), Duration::from_secs(2));
    assert_eq!(tasks::timeout_for_kind("action"), Duration::from_secs(15));
    assert_eq!(tasks::timeout_for_kind("background"), Duration::from_secs(30));

    let dropped = Arc::new(AtomicUsize::new(0));
    let mut reg = tasks::SlotRegistry::<MockEngine>::new();
    let t0 = Instant::now();

    // Start two task engines: a background poller and a search provider.
    reg.begin("background:alpha/0", "alpha", false, 1, t0)
        .unwrap();
    reg.get_mut("background:alpha/0").unwrap().engine =
        Some((json!({"v": 1}), MockEngine(dropped.clone())));
    reg.begin("search:beta/search", "beta", true, 2, t0)
        .unwrap();
    reg.get_mut("search:beta/search").unwrap().engine =
        Some((json!({"v": 1}), MockEngine(dropped.clone())));
    assert_eq!(reg.count_for_owner("alpha"), 1);
    assert_eq!(reg.count_for_owner("beta"), 1);

    // Concurrent non-search task is rejected while in_flight.
    assert!(reg.begin("background:alpha/0", "alpha", false, 3, t0).is_err());

    // Neither engine is reaped while still in_flight, even well past timeout.
    let t_later = t0 + Duration::from_secs(60);
    assert!(reg.reap_idle_at(t_later, Duration::from_secs(30)).is_empty());
    assert_eq!(dropped.load(Ordering::SeqCst), 0);

    // Complete alpha cleanly at t1; beta stays in_flight.
    let t1 = t0 + Duration::from_secs(1);
    assert!(reg.finish("background:alpha/0", 1, false, t1));
    assert_eq!(reg.count_for_owner("alpha"), 1);

    // Before 30s idle (29s), alpha stays warm.
    assert!(
        reg.reap_idle_at(t1 + Duration::from_secs(29), Duration::from_secs(30))
            .is_empty()
    );
    // Clock edge case: if `now` is earlier than `last_used`, saturating_duration_since
    // does not panic or prematurely reap.
    assert!(reg.reap_idle_at(t0, Duration::from_secs(30)).is_empty());
    assert_eq!(dropped.load(Ordering::SeqCst), 0);

    // At 30s idle, alpha is reaped and dropped while in-flight beta remains alive.
    let reaped = reg.reap_idle_at(t1 + Duration::from_secs(30), Duration::from_secs(30));
    assert_eq!(
        reaped,
        vec![("background:alpha/0".to_owned(), "alpha".to_owned())]
    );
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
    assert_eq!(reg.count_for_owner("alpha"), 0);
    assert_eq!(reg.count_for_owner("beta"), 1);

    // stop_owner immediately drops beta.
    assert_eq!(reg.stop_owner("beta"), 1);
    assert_eq!(dropped.load(Ordering::SeqCst), 2);
    assert!(reg.is_empty());
}

#[test]
fn vm_resource_limits_match_spec_and_interrupt_runaway_js() {
    let limits = runtime::extension_limits();
    assert_eq!(limits.memory_bytes, 256 * 1024 * 1024);
    assert_eq!(limits.call_budget, Duration::from_secs(2));

    // Prove NSH's QuickJS call_budget interrupts a tight infinite loop in an extension.
    let runaway = r#"import { Button, mount, Text } from "@bip/api";
    function Spin() {
      return <Button onPress={() => { while (true) {} }}><Text>Spin</Text></Button>;
    }
    mount(Spin);
    "#;
    let sources = modules::load(None, "Spin.tsx".into(), runaway.into()).unwrap();
    let program = runtime::compile(&sources, &Access::default()).unwrap();
    let config = EngineConfig {
        ui_sets: vec![nsh_base::registry()],
        limits: Limits {
            call_budget: Duration::from_millis(120),
            ..runtime::extension_limits()
        },
        ..EngineConfig::new(runtime::bundle("spin", &program).unwrap())
    };
    let mut guest = Headless::start(config).unwrap();
    guest.wait_for("Spin").unwrap();
    let started = Instant::now();
    let _ = guest.press("Spin");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "call_budget failed to interrupt runaway JS"
    );
}

#[test]
fn log_ring_buffer_caps_at_fifty_entries_and_remove_dir_is_scoped() {
    // Push 65 entries; only the last 50 remain in order.
    let owner = "ring-buffer-test";
    for i in 1..=65 {
        record_log(owner, format!("entry-{i}"));
    }
    let snap = status(owner).snapshot(owner);
    assert_eq!(snap.logs.len(), MAX_LOG_ENTRIES);
    assert_eq!(snap.logs.first().unwrap(), "entry-16");
    assert_eq!(snap.logs.last().unwrap(), "entry-65");
    assert_eq!(snap.heap_limit_mb, 256);

    // manifest::remove_dir deletes only a real directory matching a valid slug.
    let root = tempfile::tempdir().unwrap();
    let ext_dir = root.path().join("removable");
    fs::create_dir_all(ext_dir.join("src")).unwrap();
    fs::write(ext_dir.join("extension.toml"), SAMPLE_MANIFEST).unwrap();
    fs::write(ext_dir.join("src/index.tsx"), "export {};").unwrap();

    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("keep.txt"), "safe").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), root.path().join("linked")).unwrap();

    assert!(manifest::remove_dir(root.path(), "../outside").is_err());
    #[cfg(unix)]
    assert!(manifest::remove_dir(root.path(), "linked").is_err());
    assert!(outside.path().join("keep.txt").exists());

    manifest::remove_dir(root.path(), "removable").unwrap();
    assert!(!ext_dir.exists());
    assert!(manifest::remove_dir(root.path(), "removable").is_err());
}

fn counter_bundle(scope: &str) -> Bundle {
    let sources = modules::load(None, "View.tsx".into(), COUNTER_VIEW.into()).unwrap();
    let program = runtime::compile(&sources, &Access::default()).unwrap();
    runtime::bundle(scope, &program).unwrap()
}

fn start(scope: &str, bundle: Bundle) -> Headless {
    let config = EngineConfig {
        ui_sets: vec![nsh_base::registry()],
        limits: runtime::extension_limits(),
        ..EngineConfig::new(bundle)
    };
    runtime::connect(&config.host, scope, Access::default(), false, None);
    Headless::start(config).unwrap()
}

#[test]
fn extension_state_survives_engine_replacement_and_updates_only_its_own_peers() {
    let counter = |scope| start(scope, counter_bundle(scope));
    let mut first = counter("same");
    let mut peer = counter("same");
    let mut other = counter("different");
    first.wait_for("Add one").unwrap();
    peer.wait_for("0").unwrap();
    first.press("Add one").unwrap();
    peer.wait_for("1").unwrap();
    drop(first);
    let mut replacement = counter("same");
    replacement.wait_for("1").unwrap();
    other.wait_for("0").unwrap();
    replacement.press("Reset").unwrap();
    peer.wait_for("0").unwrap();
}

#[test]
fn bundled_extensions_discover_override_and_protect_from_removal() {
    // Verify .app bundle path resolution from current_exe().
    let fake_bundle = tempfile::tempdir().unwrap();
    let fake_exe = fake_bundle.path().join("Bip.app/Contents/MacOS/Bip");
    fs::create_dir_all(fake_exe.parent().unwrap()).unwrap();
    assert_eq!(manifest::bundled_root_from_exe(&fake_exe), None);
    let bundled_in_app = fake_bundle.path().join("Bip.app/Contents/Resources/Extensions");
    fs::create_dir_all(&bundled_in_app).unwrap();
    assert_eq!(
        manifest::bundled_root_from_exe(&fake_exe),
        Some(bundled_in_app)
    );
    assert_eq!(
        manifest::bundled_root_from_exe(&fake_bundle.path().join("target/debug/bip")),
        None
    );

    let repo_bundled = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions");
    let user_parent = tempfile::tempdir().unwrap();
    let user_root = user_parent.path().join("extensions");

    // Non-existent user_root still discovers bundled extensions with bundled == true:
    // pure bundled extensions are trusted (approved == true without nagging),
    // default_enabled=true (`ai-usage`) is installed+enabled, while opt-in (`amp`) is
    // not installed/enabled yet, and bundled-only extensions refuse removal.
    let rows = manifest::list_in(&user_root, Some(&repo_bundled), |_, _| false);
    let ai = rows.iter().find(|r| r.name == "ai-usage").unwrap();
    let amp = rows.iter().find(|r| r.name == "amp").unwrap();
    assert!(ai.bundled);
    assert!(amp.bundled);
    assert!(ai.error.is_none());
    assert!(amp.error.is_none());
    assert!(ai.approved);
    assert!(ai.installed);
    assert!(ai.enabled);
    assert_eq!(ai.source, "bundled");
    assert!(!ai.can_update);
    assert!(amp.approved);
    assert!(!amp.installed);
    assert!(!amp.enabled);
    assert_eq!(amp.source, "bundled");
    assert!(!amp.can_update);

    let (bundled_sources, bundled_access, is_bundled, surface_meta) =
        manifest::source_in(&user_root, Some(&repo_bundled), "ai-usage", "show", "ext", |_, _| false)
            .unwrap();
    assert!(!bundled_sources.is_empty());
    assert!(bundled_access.secrets);
    assert!(is_bundled);
    assert_eq!(surface_meta.kind, "view");
    assert_eq!(surface_meta.size, "full");
    // Opt-in bundled `amp` is unavailable until installed/enabled.
    assert!(
        manifest::source_in(&user_root, Some(&repo_bundled), "amp", "show", "ext", |_, _| false)
            .is_err()
    );
    assert_eq!(
        manifest::read_access_in(&user_root, Some(&repo_bundled), "amp")
            .unwrap()
            .exec,
        ["amp"]
    );
    assert_eq!(
        manifest::remove_dir_in(&user_root, Some(&repo_bundled), "ai-usage").unwrap_err(),
        "Built-in extensions cannot be removed; disable it instead"
    );
    assert!(repo_bundled.join("ai-usage/extension.toml").exists());

    // User extension with the same name overrides the bundled one with bundled == false,
    // can_update == true, and requires explicit [access] approval if it declares permissions.
    let override_dir = user_root.join("ai-usage");
    fs::create_dir_all(override_dir.join("src")).unwrap();
    fs::write(
        override_dir.join("extension.toml"),
        r#"name = "ai-usage"
title = "Custom AI Usage"
api = "1"

[[command]]
id = "show"
title = "Custom AI Usage"
mode = "view"
entry = "src/index.tsx"

[access]
exec = ["codex"]
"#,
    )
    .unwrap();
    fs::write(
        override_dir.join("src/index.tsx"),
        "import { mount, Text } from '@bip/api';\nmount(() => <Text>Override</Text>);\n",
    )
    .unwrap();

    let rows = manifest::list_in(&user_root, Some(&repo_bundled), |_, _| false);
    assert_eq!(rows.iter().filter(|r| r.name == "ai-usage").count(), 1);
    let ai_override = rows.iter().find(|r| r.name == "ai-usage").unwrap();
    assert!(!ai_override.bundled);
    assert_eq!(ai_override.title, "Custom AI Usage");
    assert_eq!(ai_override.source, "user");
    assert!(ai_override.can_update);
    assert!(ai_override.installed);
    assert!(!ai_override.approved);
    assert!(!ai_override.enabled);
    let amp_bundled = rows.iter().find(|r| r.name == "amp").unwrap();
    assert!(amp_bundled.bundled);

    assert!(
        manifest::source_in(&user_root, Some(&repo_bundled), "ai-usage", "show", "ext", |_, _| false)
            .unwrap_err()
            .contains("approval")
    );
    let (override_sources, override_access, override_bundled, _) =
        manifest::source_in(&user_root, Some(&repo_bundled), "ai-usage", "show", "ext", |_, _| true)
            .unwrap();
    assert!(override_sources[0].source.contains("Override"));
    assert_eq!(override_access.exec, ["codex"]);
    assert!(!override_bundled);
    assert_eq!(
        manifest::read_access_in(&user_root, Some(&repo_bundled), "ai-usage")
            .unwrap()
            .exec,
        ["codex"]
    );

    // Bundled-only extension still cannot be removed even when user_root exists.
    assert_eq!(
        manifest::remove_dir_in(&user_root, Some(&repo_bundled), "amp").unwrap_err(),
        "Built-in extensions cannot be removed; disable it instead"
    );
    assert!(repo_bundled.join("amp/extension.toml").exists());

    // Removing the user override deletes only the user copy and falls back to bundled.
    manifest::remove_dir_in(&user_root, Some(&repo_bundled), "ai-usage").unwrap();
    assert!(!override_dir.exists());
    assert!(repo_bundled.join("ai-usage/extension.toml").exists());
    assert_eq!(
        manifest::remove_dir_in(&user_root, Some(&repo_bundled), "ai-usage").unwrap_err(),
        "Built-in extensions cannot be removed; disable it instead"
    );
    let after = manifest::list_in(&user_root, Some(&repo_bundled), |_, _| true);
    let ai_restored = after.iter().find(|r| r.name == "ai-usage").unwrap();
    assert!(ai_restored.bundled);
    assert_eq!(ai_restored.title, "AI Usage");

    // Bundled extensions enforce the same cap_std symlink sandbox as user extensions.
    #[cfg(unix)]
    {
        let sandbox_bundled = tempfile::tempdir().unwrap();
        let escaped_ext = sandbox_bundled.path().join("escape");
        fs::create_dir(&escaped_ext).unwrap();
        fs::write(
            escaped_ext.join("extension.toml"),
            SAMPLE_MANIFEST.replace("fixture", "escape"),
        )
        .unwrap();
        fs::write(sandbox_bundled.path().join("outside.tsx"), "outside").unwrap();
        std::os::unix::fs::symlink("../outside.tsx", escaped_ext.join("View.tsx")).unwrap();
        assert!(
            manifest::source_in(
                &user_root,
                Some(sandbox_bundled.path()),
                "escape",
                "show",
                "ext",
                |_, _| true,
            )
            .is_err()
        );
    }
}

#[test]
fn bundled_root_env_var_discovers_real_extensions_and_protects_removal() {
    use std::ffi::OsString;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());
    struct EnvGuard {
        key: &'static str,
        prev: Option<OsString>,
    }
    impl EnvGuard {
        fn set(key: &'static str, value: &std::path::Path) -> Self {
            let prev = std::env::var_os(key);
            // SAFETY: serialized by ENV_LOCK across tests in this module.
            unsafe { std::env::set_var(key, value) };
            Self { key, prev }
        }
    }
    impl Drop for EnvGuard {
        fn drop(&mut self) {
            // SAFETY: serialized by ENV_LOCK across tests in this module.
            unsafe {
                match &self.prev {
                    Some(val) => std::env::set_var(self.key, val),
                    None => std::env::remove_var(self.key),
                }
            }
        }
    }

    let _lock = ENV_LOCK.lock().unwrap();
    let repo_bundled = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions");
    let config_dir = tempfile::tempdir().unwrap();

    let _cfg_guard = EnvGuard::set("BIP_CONFIG_DIR", config_dir.path());
    let _bundled_guard = EnvGuard::set("BIP_BUNDLED_EXTENSIONS_DIR", &repo_bundled);

    assert_eq!(manifest::bundled_root(), Some(repo_bundled.clone()));
    let user_root = manifest::root().unwrap();
    let rows = manifest::list_in(&user_root, manifest::bundled_root().as_deref(), |_, _| false);
    assert!(rows.iter().any(|r| r.name == "ai-usage" && r.bundled));
    assert!(rows.iter().any(|r| r.name == "amp" && r.bundled));
    assert_eq!(manifest::read_access(&user_root, "amp").unwrap().exec, ["amp"]);
    assert_eq!(
        manifest::remove_dir(&user_root, "amp").unwrap_err(),
        "Built-in extensions cannot be removed; disable it instead"
    );

    // Override `amp` in user config dir, confirm bundled == false, then remove override cleanly.
    let amp_override = user_root.join("amp");
    fs::create_dir_all(amp_override.join("src")).unwrap();
    fs::write(
        amp_override.join("extension.toml"),
        r#"name = "amp"
title = "Local Amp"
api = "1"

[[command]]
id = "show"
title = "Local Amp"
mode = "view"
entry = "src/index.tsx"
"#,
    )
    .unwrap();
    let rows = manifest::list_in(&user_root, manifest::bundled_root().as_deref(), |_, _| false);
    let local_amp = rows.iter().find(|r| r.name == "amp").unwrap();
    assert!(!local_amp.bundled);
    assert_eq!(local_amp.title, "Local Amp");

    manifest::remove_dir(&user_root, "amp").unwrap();
    assert!(!amp_override.exists());
    assert!(repo_bundled.join("amp/extension.toml").exists());
    assert_eq!(
        manifest::remove_dir(&user_root, "amp").unwrap_err(),
        "Built-in extensions cannot be removed; disable it instead"
    );

    // Missing directory in BIP_BUNDLED_EXTENSIONS_DIR yields None.
    let missing = config_dir.path().join("does-not-exist");
    let _missing_guard = EnvGuard::set("BIP_BUNDLED_EXTENSIONS_DIR", &missing);
    assert_eq!(manifest::bundled_root(), None);
}


#[test]
fn settings_and_extended_widget_manifests_validate_and_expose_metadata() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("meta");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("src/Launcher.tsx"),
        "import { mount, Text } from '@bip/api'; mount(() => <Text>Launcher</Text>);",
    )
    .unwrap();
    fs::write(
        dir.join("src/Island.tsx"),
        "import { mount, Text } from '@bip/api'; mount(() => <Text>Island</Text>);",
    )
    .unwrap();

    let valid_toml = r#"name = "meta"
title = "Meta Demo"
api = "1"

[[widget]]
id = "dual"
title = "Dual Widget"
launcher_entry = "src/Launcher.tsx"
island_entry = "src/Island.tsx"
surfaces = ["launcher", "island"]
launcher_span = 8
island_size = "full"

[[setting]]
key = "enabled_flag"
title = "Enable Feature"
type = "bool"
default = true

[[setting]]
key = "label_text"
title = "Custom Label"
type = "string"
default = "Hello"
placeholder = "Type here"

[[setting]]
key = "mode"
title = "Mode"
type = "choice"
options = ["fast", "accurate"]
default = "fast"
description = "Pick speed or precision."

[[setting]]
key = "api_key"
title = "API Key"
type = "secret"
placeholder = "sk-…"

[access]
secrets = true
"#;
    fs::write(dir.join("extension.toml"), valid_toml).unwrap();

    let approved = |_: &str, _: &Access| true;
    let state = |_: &str| None;
    let settings = |_: &str| {
        let mut m = BTreeMap::new();
        m.insert("mode".into(), json!("accurate"));
        m.insert("api_key".into(), json!("SHOULD_NEVER_LEAK"));
        m
    };
    let has_secret = |owner: &str, key: &str| owner == "meta" && key == "api_key";
    let ctx = manifest::ListContext {
        approved: &approved,
        state: &state,
        settings: &settings,
        has_secret: &has_secret,
    };
    let rows = manifest::list_with_ctx(root.path(), None, &ctx);
    let row = rows.iter().find(|r| r.name == "meta").unwrap();
    assert!(row.error.is_none(), "unexpected error: {:?}", row.error);
    assert_eq!(row.widgets.len(), 1);
    assert_eq!(row.widgets[0].id, "meta/dual");
    assert_eq!(row.widgets[0].title, "Dual Widget");
    assert_eq!(row.widgets[0].surfaces, ["launcher", "island"]);
    assert_eq!(row.widgets[0].launcher_span, 8);
    assert_eq!(row.widgets[0].island_size, "full");

    assert_eq!(row.settings.len(), 4);
    assert_eq!(row.settings[0].key, "enabled_flag");
    assert_eq!(row.settings[0].kind, "bool");
    assert_eq!(row.settings[0].default_value, json!(true));
    assert_eq!(row.settings[0].value, json!(true));
    assert!(!row.settings[0].has_secret);

    assert_eq!(row.settings[1].key, "label_text");
    assert_eq!(row.settings[1].placeholder.as_deref(), Some("Type here"));
    assert_eq!(row.settings[1].value, json!("Hello"));

    assert_eq!(row.settings[2].key, "mode");
    assert_eq!(row.settings[2].options, ["fast", "accurate"]);
    assert_eq!(row.settings[2].default_value, json!("fast"));
    assert_eq!(row.settings[2].value, json!("accurate"));

    assert_eq!(row.settings[3].key, "api_key");
    assert_eq!(row.settings[3].kind, "secret");
    assert_eq!(row.settings[3].value, Value::Null);
    assert_eq!(row.settings[3].default_value, Value::Null);
    assert!(row.settings[3].has_secret);

    // Separate launcher_entry and island_entry resolve per surface with exact SurfaceMeta.
    let (launcher_mods, _, _, launcher_meta) =
        manifest::source_with(root.path(), "meta", "dual", "launcher", |_, _| true).unwrap();
    assert!(launcher_mods[0].source.contains("Launcher"));
    assert_eq!(launcher_meta.kind, "launcher");
    assert_eq!(launcher_meta.size, "compact");

    let (island_mods, _, _, island_meta) =
        manifest::source_with(root.path(), "meta", "dual", "island", |_, _| true).unwrap();
    assert!(island_mods[0].source.contains("Island"));
    assert_eq!(island_meta.kind, "island");
    assert_eq!(island_meta.size, "full");

    // Validation rejections:
    // 1. Secret setting without [access].secrets = true
    fs::write(
        dir.join("extension.toml"),
        valid_toml.replace("secrets = true", "secrets = false"),
    )
    .unwrap();
    assert!(
        manifest::list_with(root.path(), |_, _| true)[0]
            .error
            .as_deref()
            .unwrap()
            .contains("secrets")
    );
    // 2. Invalid launcher_span
    fs::write(
        dir.join("extension.toml"),
        valid_toml.replace("launcher_span = 8", "launcher_span = 5"),
    )
    .unwrap();
    assert!(manifest::list_with(root.path(), |_, _| true)[0].error.is_some());
    // 3. Invalid island_size
    fs::write(
        dir.join("extension.toml"),
        valid_toml.replace("island_size = \"full\"", "island_size = \"wide\""),
    )
    .unwrap();
    assert!(manifest::list_with(root.path(), |_, _| true)[0].error.is_some());
    // 4. Choice without options
    fs::write(
        dir.join("extension.toml"),
        valid_toml.replace("options = [\"fast\", \"accurate\"]", "options = []"),
    )
    .unwrap();
    assert!(manifest::list_with(root.path(), |_, _| true)[0].error.is_some());
    // 5. Missing entry for declared island surface
    fs::write(
        dir.join("extension.toml"),
        valid_toml.replace("island_entry = \"src/Island.tsx\"", ""),
    )
    .unwrap();
    assert!(manifest::list_with(root.path(), |_, _| true)[0].error.is_some());
}

#[test]
fn verify_dir_compiles_real_first_party_extensions_and_rejects_broken_ones() {
    let ext_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions");

    let ai = manifest::verify_dir(&ext_root.join("ai-usage"));
    assert!(ai.ok, "ai-usage verify failed: {:?}", ai.error);
    assert_eq!(ai.name.as_deref(), Some("ai-usage"));
    assert_eq!(ai.title.as_deref(), Some("AI Usage"));
    assert!(ai.entries >= 3);
    assert!(!ai.permissions.is_empty());
    assert!(ai.error.is_none());

    let amp = manifest::verify_dir(&ext_root.join("amp"));
    assert!(amp.ok, "amp verify failed: {:?}", amp.error);
    assert_eq!(amp.name.as_deref(), Some("amp"));
    assert_eq!(amp.title.as_deref(), Some("Amp"));
    assert!(amp.entries >= 3);
    assert!(!amp.permissions.is_empty());
    assert!(amp.error.is_none());

    // Broken TSX entry fails verification with a diagnostic.
    let bad = tempfile::tempdir().unwrap();
    fs::write(bad.path().join("extension.toml"), SAMPLE_MANIFEST).unwrap();
    fs::write(bad.path().join("View.tsx"), "const = ;").unwrap();
    fs::write(bad.path().join("Card.tsx"), "export {};").unwrap();
    let res = manifest::verify_dir(bad.path());
    assert!(!res.ok);
    assert_eq!(res.name.as_deref(), Some("fixture"));
    assert!(res.error.as_deref().unwrap().contains("View.tsx"));
}

#[test]
fn local_and_bundled_install_and_update_work_end_to_end() {
    let temp = tempfile::tempdir().unwrap();
    let user_root = temp.path().join("config/extensions");
    let data_dir = temp.path().join("data");
    let repo_bundled = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions");
    let db = bip_core::store::StateDb::open(&data_dir).unwrap();
    let platform = bip_platform::Native;

    // 1. Install opt-in bundled `amp` -> persisted as enabled + bundled source.
    let installed_name =
        manifest::install_in(&user_root, Some(&repo_bundled), &db, &platform, "bundled:amp")
            .unwrap();
    assert_eq!(installed_name, "amp");
    assert_eq!(
        bip_core::extensions::get_state(&db, "amp").unwrap(),
        Some((true, Some("bundled".into())))
    );
    let approved_fn = |name: &str, access: &Access| {
        bip_core::extensions::is_approved(&db, &platform, name, access).unwrap_or(false)
    };
    let state_fn = |name: &str| bip_core::extensions::get_state(&db, name).ok().flatten();
    let settings_fn = |name: &str| {
        bip_core::extensions::list_settings(&db, name).unwrap_or_default()
    };
    let has_secret_fn = |_: &str, _: &str| false;
    let ctx = manifest::ListContext {
        approved: &approved_fn,
        state: &state_fn,
        settings: &settings_fn,
        has_secret: &has_secret_fn,
    };
    let rows = manifest::list_with_ctx(&user_root, Some(&repo_bundled), &ctx);
    let amp = rows.iter().find(|r| r.name == "amp").unwrap();
    assert!(amp.installed);
    assert!(amp.enabled);
    assert!(amp.approved);
    assert!(amp.bundled);
    assert_eq!(amp.source, "bundled");
    assert!(!amp.can_update);

    // 2. Install from a local directory (skipping .git and .DS_Store).
    let local_src = temp.path().join("my-local-repo");
    fs::create_dir_all(local_src.join(".git")).unwrap();
    fs::write(local_src.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(local_src.join(".DS_Store"), "junk").unwrap();
    let v1_manifest = r#"name = "local-demo"
title = "Local Demo v1"
api = "1"

[[command]]
id = "show"
title = "Show"
mode = "view"
entry = "View.tsx"

[access]
exec = ["echo"]
"#;
    fs::write(local_src.join("extension.toml"), v1_manifest).unwrap();
    fs::write(
        local_src.join("View.tsx"),
        "import { mount, Text } from '@bip/api'; mount(() => <Text>V1</Text>);",
    )
    .unwrap();

    let name = manifest::install_in(
        &user_root,
        Some(&repo_bundled),
        &db,
        &platform,
        local_src.to_str().unwrap(),
    )
    .unwrap();
    assert_eq!(name, "local-demo");
    assert!(!user_root.join("local-demo/.git").exists());
    assert!(!user_root.join("local-demo/.DS_Store").exists());

    // Approve v1 permissions and confirm source/can_update.
    let v1_access = manifest::read_access_in(&user_root, Some(&repo_bundled), "local-demo").unwrap();
    bip_core::extensions::approve(&db, &platform, "local-demo", &v1_access).unwrap();
    let rows = manifest::list_with_ctx(&user_root, Some(&repo_bundled), &ctx);
    let demo = rows.iter().find(|r| r.name == "local-demo").unwrap();
    assert!(demo.installed);
    assert!(demo.approved);
    assert!(demo.enabled);
    assert_eq!(demo.source, "local");
    assert!(demo.can_update);
    assert_eq!(demo.title, "Local Demo v1");

    // 3. Update local source with changed [access] -> code updates AND grant is revoked!
    let v2_manifest = v1_manifest
        .replace("Local Demo v1", "Local Demo v2")
        .replace("exec = [\"echo\"]", "exec = [\"echo\", \"date\"]");
    fs::write(local_src.join("extension.toml"), &v2_manifest).unwrap();
    fs::write(
        local_src.join("View.tsx"),
        "import { mount, Text } from '@bip/api'; mount(() => <Text>V2</Text>);",
    )
    .unwrap();

    manifest::update_in(&user_root, Some(&repo_bundled), &db, &platform, "local-demo").unwrap();
    let rows = manifest::list_with_ctx(&user_root, Some(&repo_bundled), &ctx);
    let demo_v2 = rows.iter().find(|r| r.name == "local-demo").unwrap();
    assert_eq!(demo_v2.title, "Local Demo v2");
    assert!(!demo_v2.approved, "grant must be revoked when [access] changes");
    assert!(!demo_v2.enabled);
    assert!(
        fs::read_to_string(user_root.join("local-demo/View.tsx"))
            .unwrap()
            .contains("V2")
    );
}

#[test]
fn json_state_supports_nested_objects_up_to_64kib_and_rejects_oversized() {
    let source = r#"
        import { bip, Button, mount, signal, Text } from "@bip/api";
        function JsonStateProbe() {
          const snap = bip.state<{ items: number[]; meta: { ok: boolean } } | null>("snap", null);
          const status = signal("Idle");
          async function writeValid() {
            await snap.set({ items: [1, 2, 3], meta: { ok: true } });
          }
          async function writeTooBig() {
            try {
              await bip.state<string>("huge", "").set("x".repeat(65 * 1024));
              status.set("UnexpectedOk");
            } catch (e) {
              status.set("Rejected64K");
            }
          }
          const summary = () => {
            const v = snap();
            return v ? `len=${v.items.length}:${v.meta.ok}` : "empty";
          };
          return (
            <Button onPress={writeValid}>
              <Text>{summary()}</Text>
              <Button onPress={writeTooBig}><Text>Big</Text></Button>
              <Text>{status()}</Text>
            </Button>
          );
        }
        mount(JsonStateProbe);
    "#;
    let sources = modules::load(None, "JsonStateProbe.tsx".into(), source.into()).unwrap();
    let program = runtime::compile(&sources, &Access::default()).unwrap();
    let mut first = start("json-state", runtime::bundle("json-state", &program).unwrap());
    let mut peer = start("json-state", runtime::bundle("json-state", &program).unwrap());
    first.wait_for("empty").unwrap();
    peer.wait_for("empty").unwrap();
    first.press("empty").unwrap();
    peer.wait_for("len=3:true").unwrap();
    first.press("Big").unwrap();
    first.wait_for("Rejected64K").unwrap();
}

#[test]
fn surface_injection_and_settings_broadcast_reach_guest_vm() {
    let source = r#"
        import { bip, mount, signal, Text, View } from "@bip/api";
        function SurfaceProbe() {
          const threshold = signal("unset");
          bip.settings.onChange(next => {
            if ("limit_warning" in next) {
              threshold.set(String(next.limit_warning));
            }
          });
          return (
            <View>
              <Text>{`${bip.surface.kind}/${bip.surface.size}`}</Text>
              <Text>{`setting=${threshold()}`}</Text>
            </View>
          );
        }
        mount(SurfaceProbe);
    "#;
    let sources = modules::load(None, "SurfaceProbe.tsx".into(), source.into()).unwrap();
    let island_program = runtime::compile_surface(
        &sources,
        &Access::default(),
        &manifest::SurfaceMeta {
            kind: "island",
            size: "half".into(),
        },
    )
    .unwrap();
    let mut island_guest = start(
        "surface-probe",
        runtime::bundle("surface-probe", &island_program).unwrap(),
    );
    island_guest.wait_for("island/half").unwrap();
    island_guest.wait_for("setting=unset").unwrap();

    // Broadcasting updated settings pushes immediately to live subscribed surfaces.
    runtime::broadcast_settings("surface-probe", json!({ "limit_warning": "10" }));
    island_guest.wait_for("setting=10").unwrap();

    // Verify launcher surface injection too.
    let launcher_program = runtime::compile_surface(
        &sources,
        &Access::default(),
        &manifest::SurfaceMeta {
            kind: "launcher",
            size: "compact".into(),
        },
    )
    .unwrap();
    let mut launcher_guest = start(
        "surface-probe-launcher",
        runtime::bundle("surface-probe-launcher", &launcher_program).unwrap(),
    );
    launcher_guest.wait_for("launcher/compact").unwrap();
}

#[test]
fn island_theme_forces_dark_palette_and_tile_surface_in_both_modes() {
    let base = include_str!("../../../../theme.json");
    let island_raw = runtime::island_theme_from(base);
    let parsed: Value = serde_json::from_str(&island_raw).unwrap();
    let dark = parsed["cssVars"]["dark"].as_object().unwrap();
    let light = parsed["cssVars"]["light"].as_object().unwrap();

    assert_eq!(light, dark, "island theme must mirror dark tokens into light mode");
    let tile = dark["island-tile"].as_str().unwrap();
    assert_eq!(dark["background"].as_str().unwrap(), tile);
    assert_eq!(dark["card"].as_str().unwrap(), tile);
    assert_eq!(light["background"].as_str().unwrap(), tile);
    assert_eq!(light["card"].as_str().unwrap(), tile);
    assert_eq!(light["foreground"].as_str().unwrap(), dark["foreground"].as_str().unwrap());
}

#[test]
fn card_actions_validate_and_emit_widget_route() {
    let rx = runtime::subscribe_launcher();
    runtime::launcher_call_with(
        "card-actions-test",
        Some("card-actions-test/limits"),
        "bip.launcher.set_card_actions",
        json!({
            "actions": [
                { "id": "codex", "label": "Open Codex Usage", "shortcut": "mod+1" },
                { "id": "refresh", "label": "Refresh AI Limits" }
            ]
        }),
        |_| Ok(()),
    )
    .unwrap();
    let mut ev = None;
    while let Ok(item) = rx.try_recv() {
        if item["owner"] == "card-actions-test" {
            ev = Some(item);
            break;
        }
    }
    assert_eq!(
        ev.expect("expected card-actions event"),
        json!({
            "kind": "card-actions",
            "owner": "card-actions-test",
            "widget": "card-actions-test/limits",
            "actions": [
                { "id": "codex", "label": "Open Codex Usage", "shortcut": "mod+1" },
                { "id": "refresh", "label": "Refresh AI Limits" }
            ]
        })
    );

    // Reject > 12 actions, duplicate ids, invalid slug, bad label, bad shortcut.
    let thirteen: Vec<Value> = (0..13)
        .map(|i| json!({"id": format!("a{i}"), "label": format!("Action {i}")}))
        .collect();
    assert!(
        runtime::launcher_call_with(
            "ai-usage",
            Some("ai-usage/limits"),
            "bip.launcher.set_card_actions",
            json!({"actions": thirteen}),
            |_| Ok(()),
        )
        .is_err()
    );
    for bad in [
        json!({"actions": [{"id": "dup", "label": "One"}, {"id": "dup", "label": "Two"}]}),
        json!({"actions": [{"id": "Bad Id", "label": "One"}]}),
        json!({"actions": [{"id": "ok", "label": "   "}]}),
        json!({"actions": [{"id": "ok", "label": "line1\nline2"}]}),
        json!({"actions": [{"id": "ok", "label": "x".repeat(65)}]}),
        json!({"actions": [{"id": "ok", "label": "Valid", "shortcut": "x".repeat(33)}]}),
    ] {
        assert!(
            runtime::launcher_call_with(
                "ai-usage",
                Some("ai-usage/limits"),
                "bip.launcher.set_card_actions",
                bad,
                |_| Ok(()),
            )
            .is_err()
        );
    }
}

#[test]
fn real_ai_usage_and_amp_widgets_mount_and_render_in_quickjs() {
    let ext_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions");
    let empty_user = tempfile::tempdir().unwrap();

    // 1. ai-usage launcher widget renders Codex and Antigravity with <Ring>.
    let (modules, access, _, surface) = manifest::source_in(
        empty_user.path(),
        Some(&ext_root),
        "ai-usage",
        "limits",
        "launcher",
        |_, _| true,
    )
    .unwrap();
    let program = runtime::compile_surface(&modules, &access, &surface).unwrap();
    let mut launcher_ai = start(
        "ai-usage",
        runtime::bundle("ai-usage", &program).unwrap(),
    );
    launcher_ai.wait_for("Codex").unwrap();
    launcher_ai.wait_for("Antigravity").unwrap();

    // 2. ai-usage island widget renders AI Limits Remaining tile with <Ring>.
    let (modules, access, _, surface) = manifest::source_in(
        empty_user.path(),
        Some(&ext_root),
        "ai-usage",
        "limits",
        "island",
        |_, _| true,
    )
    .unwrap();
    let program = runtime::compile_surface(&modules, &access, &surface).unwrap();
    let mut island_ai = start(
        "ai-usage",
        runtime::bundle("ai-usage", &program).unwrap(),
    );
    island_ai.wait_for("AI Limits Remaining").unwrap();
    island_ai.wait_for("Codex").unwrap();
    island_ai.wait_for("Antigravity").unwrap();

    // 3. amp island widget renders Amp Threads tile cleanly when installed/enabled.
    let (modules, access, _, surface) = manifest::source_with_state(
        empty_user.path(),
        Some(&ext_root),
        "amp",
        "threads",
        "island",
        |_, _| true,
        |_| Some((true, Some("bundled".into()))),
    )
    .unwrap();
    let program = runtime::compile_surface(&modules, &access, &surface).unwrap();
    let mut island_amp = start("amp", runtime::bundle("amp", &program).unwrap());
    island_amp.wait_for("Amp Threads").unwrap();
}
