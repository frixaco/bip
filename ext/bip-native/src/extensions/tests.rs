use super::{Extensions, manifest, modules, runtime};
use bip_core::extensions::Access;
use nsh_engine::{Bundle, EngineConfig};
use nsh_testing::Headless;
use serde_json::{Value, json};
use std::fs;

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
    let privileged = format!("{manifest}\n[access]\nexec=['codex', 'agy']\nnet=['api.ampcode.com']\nsecrets=true");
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
        ]
    );
    assert_eq!(access.granted.as_ref(), Some(&access.declared));
    assert!(access.allows_host("bip.set"));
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
            ..Access::default()
        },
    )
    .unwrap();
    let config = EngineConfig {
        ui_sets: vec![nsh_base::registry()],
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
            _ => return Err("Unexpected guest call".into()),
        }
        Ok(Value::Null)
    });
    let mut guest = Headless::start(config).unwrap();
    guest.wait_for("Ready").unwrap();
    guest.press("Check").unwrap();
    guest.wait_for("Demo").unwrap();
    Extensions::set_enabled("probe".into(), false);
    guest.press("Check").unwrap();
    guest.wait_for("Extension unavailable").unwrap();
    Extensions::set_enabled("probe".into(), true);
}

fn counter_bundle(scope: &str) -> Bundle {
    let sources = modules::load(None, "View.tsx".into(), COUNTER_VIEW.into()).unwrap();
    let program = runtime::compile(&sources, &Access::default()).unwrap();
    runtime::bundle(scope, &program).unwrap()
}

fn start(scope: &str, bundle: Bundle) -> Headless {
    let config = EngineConfig {
        ui_sets: vec![nsh_base::registry()],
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
