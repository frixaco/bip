use super::{Extensions, manifest, runtime};
use nsh_engine::{Bundle, EngineConfig};
use nsh_testing::Headless;
use serde_json::{Value, json};
use std::{fs, path::Path};

#[test]
fn discovery_needs_no_entry_and_refuses_invalid_manifests() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("fixture");
    fs::create_dir(&dir).unwrap();
    let manifest =
        include_str!("../../../../extensions/tally/extension.toml").replace("tally", "fixture");
    let scan = |toml: &str| {
        fs::write(dir.join("extension.toml"), toml).unwrap();
        manifest::list(root.path())
            .into_iter()
            .find(|r| r.name == "fixture")
            .unwrap()
    };
    let row = scan(&manifest);
    assert!(row.enabled);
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
        manifest::source(root.path(), "fixture", "run", "action")
            .unwrap()
            .1,
        "hello"
    );
    assert!(manifest::source(root.path(), "fixture", "run", "ext").is_err());
    for bad in ["0s", "3ms", "25h", "99999999999h", "λ"] {
        assert!(!scan(&jobs.replace("3m", bad)).enabled);
    }
    assert!(!scan(&jobs.replace("Search.ts", "../Search.ts")).enabled);
    let bad_root = manifest::list(&dir.join("extension.toml"));
    assert!(bad_root.iter().any(|r| r.name == "tally" && r.enabled));
    assert!(bad_root.iter().any(|r| r.error.is_some() && !r.enabled));
    assert!(scan("name = [").error.unwrap().contains("line 1"));
    assert!(
        scan(&manifest.replace("\"1\"", "\"2\""))
            .error
            .unwrap()
            .contains("Unsupported API 2")
    );
    assert!(
        scan(&format!("{manifest}\n[access]\nclipboard=true"))
            .error
            .unwrap()
            .contains("approval")
    );
    assert!(
        scan(&manifest.replace("Tally.tsx", "../escape.tsx"))
            .commands
            .is_empty()
    );
    scan(&manifest);
    fs::write(root.path().join("outside.tsx"), "outside").unwrap();
    std::os::unix::fs::symlink("../outside.tsx", dir.join("Tally.tsx")).unwrap();
    assert!(manifest::source(root.path(), "fixture", "show", "ext").is_err());
    Extensions::set_enabled("fixture".into(), false);
    assert!(!scan(&manifest).enabled);
    Extensions::set_enabled("fixture".into(), true);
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
            runtime::compile("App.tsx", source)
                .unwrap_err()
                .contains("App.tsx:1")
        );
    }
    assert!(
        runtime::compile("App.tsx", "// first line\nconst = ;")
            .unwrap_err()
            .contains("App.tsx:2:")
    );
    let bundle = tally("guest");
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
            "bip.island.push",
            "bip.island.end",
        ]
    );
    assert_eq!(access.granted.as_ref(), Some(&access.declared));
    assert!(access.allows_host("bip.set"));
    assert!(!access.allows_host("bip.exec"));
    assert!(!access.allows_host("bip.request"));
    assert!(!access.allows_host("bip.apps.launch"));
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
              await bip.storage.set("last", app.name);
              const name = await bip.storage.get("last");
              await bip.storage.remove("last");
              if (await bip.storage.get("absent") !== undefined) throw Error("missing");
              await bip.island.push({ id: "job", title: name, progress: 0.4, when: id });
              await bip.island.end("job", "Finished");
              result.set(name);
            } catch (e) { result.set(e.message); }
          }
          return <Button onPress={run}><Text>Check</Text><Text>{result()}</Text></Button>;
        }
        mount(Probe);
    "#;
    let program = runtime::compile("Probe.tsx", source).unwrap();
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
            "bip.storage.set" => assert_eq!(args, json!({"key":"last","value":"Demo"})),
            "bip.storage.get" if args == json!({"key":"last"}) => {
                return Ok(json!({"value":"Demo"}));
            }
            "bip.storage.get" => assert_eq!(args, json!({"key":"absent"})),
            "bip.storage.remove" => assert_eq!(args, json!({"key":"last"})),
            "bip.island.push" => assert_eq!(
                args,
                json!({"id":"job","title":"Demo","progress":0.4,"when":"org.demo"})
            ),
            "bip.island.end" => assert_eq!(args, json!({"id":"job","title":"Finished"})),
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

fn tally(scope: &str) -> Bundle {
    let (path, source) = manifest::source(Path::new("."), "tally", "show", "ext").unwrap();
    let program = runtime::compile(&path, &source).unwrap();
    runtime::bundle(scope, &program).unwrap()
}

fn start(scope: &str) -> Headless {
    let config = EngineConfig {
        ui_sets: vec![nsh_base::registry()],
        ..EngineConfig::new(tally(scope))
    };
    runtime::connect(&config.host, scope);
    Headless::start(config).unwrap()
}

#[test]
fn tally_survives_engine_replacement_and_updates_only_its_own_peers() {
    let mut first = start("same");
    let mut peer = start("same");
    let mut other = start("different");
    first.wait_for("Add one").unwrap();
    peer.wait_for("0").unwrap();
    first.press("Add one").unwrap();
    peer.wait_for("1").unwrap();
    drop(first);
    let mut replacement = start("same");
    replacement.wait_for("1").unwrap();
    other.wait_for("0").unwrap();
    replacement.press("Reset").unwrap();
    peer.wait_for("0").unwrap();
}
