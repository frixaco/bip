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
    let (_, approved_access) =
        manifest::source_with(root.path(), "fixture", "show", "ext", |_, _| true).unwrap();
    assert_eq!(approved_access.exec, ["codex", "agy"]);
    assert_eq!(approved_access.net, ["api.ampcode.com"]);
    assert!(approved_access.secrets);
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
    fs::remove_file(dir.join("View.tsx")).unwrap();
    fs::write(root.path().join("outside.tsx"), "outside").unwrap();
    std::os::unix::fs::symlink("../outside.tsx", dir.join("View.tsx")).unwrap();
    assert!(manifest::source_with(root.path(), "fixture", "show", "ext", |_, _| true).is_err());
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
        let (sources, access) =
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
    std::os::unix::fs::symlink(root.path().join("private.js"), dir.join("escape.js")).unwrap();
    let outside = root.path().join("node_modules/other");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("index.js"), "export default 1;").unwrap();
    std::os::unix::fs::symlink("../../node_modules/other", dir.join("node_modules/leak")).unwrap();
    for import in [
        "../private.js",
        "./escape.js",
        "/private.js",
        "other",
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
            "bip.apps.list",
            "bip.apps.frontmost",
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
            "bip.hotkeys.list",
            "bip.audio.snapshot",
            "bip.audio.set_app_volume",
            "bip.audio.set_app_muted",
        ]
    );
    assert_eq!(access.granted.as_ref(), Some(&access.declared));
    assert!(access.allows_host("bip.set"));
    assert!(access.allows_host("bip.fs.read_text"));
    assert!(access.allows_host("bip.launcher.toast"));
    assert!(access.allows_host("bip.hotkeys.list"));
    assert!(access.allows_host("bip.audio.snapshot"));
    assert!(!access.allows_host("bip.clipboard.read_text"));
    assert!(!access.allows_host("bip.clipboard.write_text"));
    assert!(!access.allows_host("bip.exec"));
    assert!(!access.allows_host("bip.request"));
    assert!(!access.allows_host("bip.apps.launch"));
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
            "bip.launcher.hud",
            json!({"title": "Ok", "detail": "line1\nline2"}),
            |_| Ok(()),
        )
        .is_err()
    );
    assert!(
        runtime::launcher_call_with(
            "demo",
            "bip.launcher.hud",
            json!({"title": "Ok", "detail": "x".repeat(257)}),
            |_| Ok(()),
        )
        .is_err()
    );

    // Failed emit_run must not emit a push-view event to subscribers.
    assert!(
        runtime::launcher_call_with(
            "demo",
            "bip.launcher.push_view",
            json!({"command": "missing"}),
            |_| Err("Unknown extension view command".into()),
        )
        .is_err()
    );
    assert!(rx.try_recv().is_err());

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

        let (sources, access) =
            manifest::source_with(&ext_root, name, cmd_id, "ext", |_, _| true).unwrap();
        let program = runtime::compile(&sources, &access).unwrap();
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
        "bip.launcher.toast",
        json!({"message": "Synced"}),
        |_| Ok(()),
    )
    .unwrap();
    runtime::launcher_call_with(
        "demo",
        "bip.launcher.hud",
        json!({"title": "Copied", "detail": "Token"}),
        |_| Ok(()),
    )
    .unwrap();
    runtime::launcher_call_with("demo", "bip.launcher.close", Value::Null, |_| Ok(())).unwrap();
    runtime::launcher_call_with(
        "demo",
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
            "bip.launcher.push_view",
            json!({"command": "ext:other/details"}),
            |_| Ok(()),
        )
        .is_err()
    );
    assert!(
        runtime::launcher_call_with(
            "demo",
            "bip.launcher.push_view",
            json!({"command": "system:lock"}),
            |_| Ok(()),
        )
        .is_err()
    );

    let ev1 = rx.try_recv().unwrap();
    let ev2 = rx.try_recv().unwrap();
    let ev3 = rx.try_recv().unwrap();
    let ev4 = rx.try_recv().unwrap();
    assert_eq!(ev1, json!({"kind": "toast", "owner": "demo", "message": "Synced"}));
    assert_eq!(
        ev2,
        json!({"kind": "hud", "owner": "demo", "title": "Copied", "detail": "Token"})
    );
    assert_eq!(ev3, json!({"kind": "close", "owner": "demo"}));
    assert_eq!(
        ev4,
        json!({"kind": "push-view", "owner": "demo", "command": "ext:demo/details"})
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
    assert_eq!(tasks::CALL_TIMEOUT, Duration::from_secs(2));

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
    std::os::unix::fs::symlink(outside.path(), root.path().join("linked")).unwrap();

    assert!(manifest::remove_dir(root.path(), "../outside").is_err());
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
    runtime::connect(&config.host, scope, Access::default());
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

    // Non-existent user_root still discovers bundled extensions with bundled == true,
    // enforces [access] approval, and refuses removal of bundled-only extensions.
    let rows = manifest::list_in(&user_root, Some(&repo_bundled), |_, _| false);
    let ai = rows.iter().find(|r| r.name == "ai-usage").unwrap();
    let amp = rows.iter().find(|r| r.name == "amp").unwrap();
    assert!(ai.bundled);
    assert!(amp.bundled);
    assert!(ai.error.is_none());
    assert!(amp.error.is_none());
    assert!(!ai.approved);
    assert!(!ai.enabled);
    assert!(!amp.approved);
    assert!(!amp.enabled);
    assert!(
        manifest::source_in(&user_root, Some(&repo_bundled), "ai-usage", "show", "ext", |_, _| false)
            .unwrap_err()
            .contains("approval")
    );
    let (bundled_sources, bundled_access) =
        manifest::source_in(&user_root, Some(&repo_bundled), "ai-usage", "show", "ext", |_, _| true)
            .unwrap();
    assert!(!bundled_sources.is_empty());
    assert!(bundled_access.secrets);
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

    // User extension with the same name overrides the bundled one with bundled == false.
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
    assert!(ai_override.approved);
    assert!(ai_override.enabled);
    let amp_bundled = rows.iter().find(|r| r.name == "amp").unwrap();
    assert!(amp_bundled.bundled);

    let (override_sources, override_access) =
        manifest::source_in(&user_root, Some(&repo_bundled), "ai-usage", "show", "ext", |_, _| false)
            .unwrap();
    assert!(override_sources[0].source.contains("Override"));
    assert!(override_access.is_empty());
    assert!(
        manifest::read_access_in(&user_root, Some(&repo_bundled), "ai-usage")
            .unwrap()
            .is_empty()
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
