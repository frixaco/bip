use super::{
    EXTENSION_HEAP_LIMIT_MB, MAX_LOG_ENTRIES, cleanup_extension_data, clear_status, manifest,
    modules, record_log, runtime, set_active_tasks, set_enabled_in_status_only,
    set_enabled_with_db, status, tasks,
};
use bip_core::extensions::Access;
use bip_platform::secrets::Secrets;
use nsh_engine::{Bundle, EngineConfig, Limits};
use nsh_testing::Headless;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    future::Future,
    path::Path,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context, Poll, Waker},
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

/// RAII cleanup for process-global `STATUS`, `STATES`, and compile cache entries
/// mutated by unit tests.
struct ScopeGuard {
    names: Vec<String>,
}

impl ScopeGuard {
    fn new(names: &[&str]) -> Self {
        for &name in names {
            clear_status(name);
            runtime::clear_state(name);
            tasks::invalidate_cache_for(name);
        }
        Self {
            names: names.iter().map(|s| (*s).to_owned()).collect(),
        }
    }
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        for name in &self.names {
            clear_status(name);
            runtime::clear_state(name);
            tasks::invalidate_cache_for(name);
        }
    }
}

#[derive(Default)]
struct MemorySecrets {
    entries: Mutex<BTreeMap<(String, String), String>>,
}

impl Secrets for MemorySecrets {
    fn secret_get(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        Ok(self
            .entries
            .lock()
            .unwrap()
            .get(&(service.to_owned(), account.to_owned()))
            .cloned())
    }

    fn secret_set(&self, service: &str, account: &str, value: &str) -> Result<(), String> {
        self.entries
            .lock()
            .unwrap()
            .insert((service.to_owned(), account.to_owned()), value.to_owned());
        Ok(())
    }

    fn secret_delete(&self, service: &str, account: &str) -> Result<(), String> {
        self.entries
            .lock()
            .unwrap()
            .remove(&(service.to_owned(), account.to_owned()));
        Ok(())
    }
}

fn counter_bundle(scope: &str) -> Bundle {
    let sources = modules::load(None, "View.tsx".into(), COUNTER_VIEW.into()).unwrap();
    let program = runtime::compile(&sources, &Access::default()).unwrap();
    runtime::bundle(scope, &program).unwrap()
}

/// Start a headless guest connected to an isolated in-memory host stub.
/// NEVER initializes `crate::kernel()` or opens real `state.sqlite`.
fn start(scope: &str, bundle: Bundle) -> Headless {
    let config = EngineConfig {
        ui_sets: runtime::guest_ui_sets(),
        limits: runtime::extension_limits(),
        ..EngineConfig::new(bundle)
    };
    let storage: Arc<Mutex<BTreeMap<String, Value>>> = Arc::new(Mutex::new(BTreeMap::new()));
    let settings: Arc<Mutex<BTreeMap<String, Value>>> = Arc::new(Mutex::new(BTreeMap::new()));
    runtime::connect_with(&config.host, scope, move |owner, method, args| {
        match method {
            "bip.storage.get" => {
                let key = args["key"].as_str().unwrap_or("");
                let val = storage.lock().unwrap().get(key).cloned();
                Ok(val.map_or(Value::Null, |v| json!({ "value": v })))
            }
            "bip.storage.set" => {
                if let Some(key) = args["key"].as_str() {
                    storage
                        .lock()
                        .unwrap()
                        .insert(key.to_owned(), args["value"].clone());
                }
                Ok(Value::Null)
            }
            "bip.storage.remove" => {
                if let Some(key) = args["key"].as_str() {
                    storage.lock().unwrap().remove(key);
                }
                Ok(Value::Null)
            }
            "bip.settings.get" => {
                let key = args["key"].as_str().unwrap_or("");
                let val = settings.lock().unwrap().get(key).cloned();
                Ok(val.map_or(Value::Null, |v| json!({ "value": v })))
            }
            "bip.settings.list" => Ok(json!(*settings.lock().unwrap())),
            "bip.island.push" | "bip.island.end" | "bip.power.hold" | "bip.power.release" => {
                Ok(Value::Null)
            }
            "bip.launcher.set_card_actions"
            | "bip.launcher.toast"
            | "bip.launcher.hud"
            | "bip.launcher.close"
            | "bip.launcher.push_view" => {
                runtime::launcher_call_with(owner, None, method, args, |_| Ok(()))
            }
            "bip.apps.list" | "bip.windows.list" | "bip.hotkeys.list" => Ok(json!([])),
            "bip.apps.frontmost" => Ok(Value::Null),
            "bip.exec" => Err("exec stubbed in isolated unit test".into()),
            "bip.secrets.get" => Ok(Value::Null),
            _ => Ok(Value::Null),
        }
    });
    Headless::start(config).unwrap()
}

#[test]
fn discovery_needs_no_entry_and_refuses_invalid_manifests() {
    let _guard = ScopeGuard::new(&["fixture"]);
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
    set_enabled_in_status_only("fixture", false);
    assert!(!scan(&manifest).enabled);
    set_enabled_in_status_only("fixture", true);
    assert!(scan(&manifest).enabled);
}

#[test]
fn valid_entry_and_valid_task_reject_backslashes_and_traversal() {
    assert!(manifest::valid_entry("View.tsx"));
    assert!(manifest::valid_entry("src/View.tsx"));
    assert!(manifest::valid_task("Run.ts"));
    assert!(manifest::valid_task("src/tasks/poll.ts"));

    for bad_entry in [
        "src\\View.tsx",
        "..\\escape.tsx",
        "\\View.tsx",
        "../escape.tsx",
        "./View.tsx",
        "/View.tsx",
        "src//View.tsx",
        "View.ts",
        "",
    ] {
        assert!(
            !manifest::valid_entry(bad_entry),
            "expected valid_entry rejection for {bad_entry:?}"
        );
    }

    for bad_task in [
        "src\\Run.ts",
        "..\\escape.ts",
        "\\Run.ts",
        "../escape.ts",
        "./Run.ts",
        "/Run.ts",
        "src//Run.ts",
        "Run.tsx",
        "",
    ] {
        assert!(
            !manifest::valid_task(bad_task),
            "expected valid_task rejection for {bad_task:?}"
        );
    }
}

#[test]
fn validate_git_url_rejects_userinfo_bad_ports_and_private_hosts() {
    for good in [
        "https://github.com/frixaco/bip-ext.git",
        "https://gitlab.example.com:8443/team/ext",
        "https://codeberg.org/alice/widget",
        "https://172.32.0.1/ext.git",
        "https://[2606:2800:220:1:248:1893:25c8:1946]/ext.git",
    ] {
        assert!(
            manifest::validate_git_url(good).is_ok(),
            "expected valid git url: {good}"
        );
    }

    for bad in [
        "http://github.com/frixaco/ext.git",
        "file:///etc/passwd",
        "https://user:pass@github.com/frixaco/ext.git",
        "https://token@github.com/frixaco/ext.git",
        "https://github.com:bogus/frixaco/ext.git",
        "https://github.com:0/frixaco/ext.git",
        "https://localhost/repo.git",
        "https://LOCALHOST:8443/repo.git",
        "https://api.localhost/repo.git",
        "https://intranet/repo.git",
        "https://127.0.0.1/repo.git",
        "https://127.42.0.1:443/repo.git",
        "https://[::1]/repo.git",
        "https://[::1]:8443/repo.git",
        "https://[::ffff:127.0.0.1]/repo.git",
        "https://[fe80::1]/repo.git",
        "https://[fc00::1]/repo.git",
        "https://0.0.0.0/repo.git",
        "https://10.0.0.1/repo.git",
        "https://192.168.1.10/repo.git",
        "https://169.254.169.254/latest/meta-data",
        "https://172.16.0.1/repo.git",
        "https://172.31.255.255/repo.git",
        "https://100.64.0.1/repo.git",
        "https://github.com/repo with spaces",
        "https://github.com/repo\n.git",
    ] {
        assert!(
            manifest::validate_git_url(bad).is_err(),
            "expected git url rejection for {bad:?}"
        );
    }
}

#[test]
fn copy_dir_bounded_enforces_file_size_depth_and_strips_symlinks_and_git() {
    let temp = tempfile::tempdir().unwrap();

    // 1. Strips .git, .DS_Store, and symlinks while copying real files.
    let src = temp.path().join("src-clean");
    fs::create_dir_all(src.join(".git/objects")).unwrap();
    fs::write(src.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(src.join(".DS_Store"), "junk").unwrap();
    fs::write(src.join("ok.txt"), "hello").unwrap();
    let outside = temp.path().join("outside.txt");
    fs::write(&outside, "secret").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, src.join("link.txt")).unwrap();

    let dst = temp.path().join("dst-clean");
    let (mut files, mut bytes) = (0usize, 0u64);
    manifest::copy_dir_bounded(&src, &dst, 0, &mut files, &mut bytes).unwrap();
    assert_eq!(files, 1);
    assert_eq!(bytes, 5);
    assert!(dst.join("ok.txt").is_file());
    assert!(!dst.join(".git").exists());
    assert!(!dst.join(".DS_Store").exists());
    assert!(!dst.join("link.txt").exists());

    // 2. File count cap.
    let src_files = temp.path().join("src-files");
    fs::create_dir(&src_files).unwrap();
    for i in 0..4 {
        fs::write(src_files.join(format!("f{i}.txt")), "x").unwrap();
    }
    let (mut f, mut b) = (0usize, 0u64);
    let err = manifest::copy_dir_bounded_with(
        &src_files,
        &temp.path().join("dst-files"),
        0,
        manifest::CopyLimits {
            max_depth: 4,
            max_files: 3,
            max_bytes: 1024,
        },
        &mut f,
        &mut b,
    )
    .unwrap_err();
    assert!(err.contains("3 files"), "{err}");

    // 3. Total byte size cap.
    let src_bytes = temp.path().join("src-bytes");
    fs::create_dir(&src_bytes).unwrap();
    fs::write(src_bytes.join("a.bin"), vec![b'a'; 600]).unwrap();
    fs::write(src_bytes.join("b.bin"), vec![b'b'; 600]).unwrap();
    let (mut f, mut b) = (0usize, 0u64);
    let err = manifest::copy_dir_bounded_with(
        &src_bytes,
        &temp.path().join("dst-bytes"),
        0,
        manifest::CopyLimits {
            max_depth: 4,
            max_files: 10,
            max_bytes: 1000,
        },
        &mut f,
        &mut b,
    )
    .unwrap_err();
    assert!(err.contains("size limit"), "{err}");

    // 4. Depth cap.
    let src_deep = temp.path().join("src-deep");
    fs::create_dir_all(src_deep.join("a/b/c")).unwrap();
    fs::write(src_deep.join("a/b/c/leaf.txt"), "x").unwrap();
    let (mut f, mut b) = (0usize, 0u64);
    let err = manifest::copy_dir_bounded_with(
        &src_deep,
        &temp.path().join("dst-deep"),
        0,
        manifest::CopyLimits {
            max_depth: 2,
            max_files: 10,
            max_bytes: 1024,
        },
        &mut f,
        &mut b,
    )
    .unwrap_err();
    assert!(err.contains("nesting"), "{err}");
}

#[test]
fn a_view_can_import_local_modules_and_installed_esm_within_its_own_folder() {
    let _guard = ScopeGuard::new(&["reader"]);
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
    // while keeping NSH's clipboard, webviews, process, fs, and application capabilities off.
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
    assert!(p_access.allows_websocket("wss://api.ampcode.com/events"));
    assert!(!p_access.allows_websocket("wss://evil.example.org/events"));
    assert!(!p_access.allows_webviews());
    assert!(!p_access.allows_clipboard());
    assert!(!p_access.allows_process("codex"));
    assert!(!p_access.allows_application());
}

#[test]
fn guest_api_calls_the_scoped_worker_and_stops_when_disabled() {
    let _guard = ScopeGuard::new(&["probe"]);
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
        ui_sets: runtime::guest_ui_sets(),
        limits: runtime::extension_limits(),
        ..EngineConfig::new(runtime::bundle("probe", &program).unwrap())
    };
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
    set_enabled_in_status_only("probe", false);
    guest.press("Check").unwrap();
    guest.wait_for("Extension unavailable").unwrap();
    set_enabled_in_status_only("probe", true);
}

#[test]
fn runtime_worker_pool_runs_concurrent_host_calls_in_parallel() {
    let _guard = ScopeGuard::new(&["parallel-pool"]);
    let source = r#"
        import { bip, Button, mount, signal, Text } from "@bip/api";
        function ParallelProbe() {
          const out = signal("Ready");
          async function run() {
            const [a, b, c] = await Promise.all([
              bip.storage.get("k1"),
              bip.storage.get("k2"),
              bip.storage.get("k3"),
            ]);
            out.set(`${a}-${b}-${c}`);
          }
          return <Button onPress={run}><Text>Go</Text><Text>{out()}</Text></Button>;
        }
        mount(ParallelProbe);
    "#;
    let sources = modules::load(None, "Parallel.tsx".into(), source.into()).unwrap();
    let program = runtime::compile(&sources, &Access::default()).unwrap();
    let config = EngineConfig {
        ui_sets: runtime::guest_ui_sets(),
        limits: runtime::extension_limits(),
        ..EngineConfig::new(runtime::bundle("parallel-pool", &program).unwrap())
    };
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_concurrent = Arc::new(AtomicUsize::new(0));
    let in_flight_cb = in_flight.clone();
    let max_cb = max_concurrent.clone();
    runtime::connect_with(&config.host, "parallel-pool", move |_, method, args| {
        if method == "bip.storage.get" {
            let now = in_flight_cb.fetch_add(1, Ordering::SeqCst) + 1;
            max_cb.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(80));
            in_flight_cb.fetch_sub(1, Ordering::SeqCst);
            return Ok(json!({ "value": args["key"] }));
        }
        Ok(Value::Null)
    });
    let mut guest = Headless::start(config).unwrap();
    guest.wait_for("Ready").unwrap();
    guest.press("Go").unwrap();
    guest.wait_for("k1-k2-k3").unwrap();
    assert!(
        max_concurrent.load(Ordering::SeqCst) >= 2,
        "expected concurrent worker execution for Promise.all, got max_concurrent={}",
        max_concurrent.load(Ordering::SeqCst)
    );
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
    let root_list = runtime::fs_call(data.path(), "alpha", "bip.fs.list", json!({})).unwrap();
    let entries = root_list.as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["name"], "sub");
    assert_eq!(entries[0]["kind"], "dir");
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
        for (method, args) in [
            ("bip.fs.read_text", json!({"path": "sub/link/secret.txt"})),
            (
                "bip.fs.write_text",
                json!({"path": "sub/link/pwn.txt", "text": "no"}),
            ),
            ("bip.fs.list", json!({"path": "sub/link"})),
            ("bip.fs.remove", json!({"path": "sub/link/secret.txt"})),
        ] {
            assert!(
                runtime::fs_call(data.path(), "quota-ext", method, args)
                    .unwrap_err()
                    .contains("Symlink")
            );
        }
    }
    assert_eq!(
        fs::read_to_string(outside.join("secret.txt")).unwrap(),
        "top-secret"
    );

    // Overwrite quota accounting using small test limits (avoids multi-MiB disk writes):
    // cap = 2048 B total, 4 files max, 1024 B per file.
    let small_limits = runtime::FsLimits {
        max_file_bytes: 1024,
        max_files: 4,
        max_total_bytes: 2048,
    };
    runtime::fs_call_with_limits(
        data.path(),
        "quota-small",
        "bip.fs.write_text",
        json!({"path": "f1.txt", "text": "a".repeat(1000)}),
        small_limits,
    )
    .unwrap();
    runtime::fs_call_with_limits(
        data.path(),
        "quota-small",
        "bip.fs.write_text",
        json!({"path": "target.txt", "text": "b".repeat(900)}),
        small_limits,
    )
    .unwrap();
    // Overwriting an existing 900 B file with another 900 B must succeed (no double count).
    runtime::fs_call_with_limits(
        data.path(),
        "quota-small",
        "bip.fs.write_text",
        json!({"path": "target.txt", "text": "c".repeat(900)}),
        small_limits,
    )
    .unwrap();
    // Adding a new file that pushes total past 2048 B must fail.
    assert!(
        runtime::fs_call_with_limits(
            data.path(),
            "quota-small",
            "bip.fs.write_text",
            json!({"path": "overflow.txt", "text": "d".repeat(200)}),
            small_limits,
        )
        .unwrap_err()
        .contains("quota")
    );
    // File count cap (4 files) rejects the 5th file even when total bytes fit.
    for i in 2..=3 {
        runtime::fs_call_with_limits(
            data.path(),
            "quota-small",
            "bip.fs.write_text",
            json!({"path": format!("tiny{i}.txt"), "text": "x"}),
            small_limits,
        )
        .unwrap();
    }
    assert!(
        runtime::fs_call_with_limits(
            data.path(),
            "quota-small",
            "bip.fs.write_text",
            json!({"path": "fifth.txt", "text": "x"}),
            small_limits,
        )
        .unwrap_err()
        .contains("file limit")
    );
}

#[test]
fn unprivileged_guest_cannot_read_or_write_clipboard() {
    let _guard = ScopeGuard::new(&["clip-denied"]);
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
        ui_sets: runtime::guest_ui_sets(),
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
    let _guard = ScopeGuard::new(&["demo", "demo-reject"]);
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
    let _guard = ScopeGuard::new(&["demo-handlers"]);
    let rx = runtime::subscribe_launcher();
    let mut pushed = Vec::new();

    runtime::launcher_call_with(
        "demo-handlers",
        None,
        "bip.launcher.toast",
        json!({"message": "Synced"}),
        |_| Ok(()),
    )
    .unwrap();
    runtime::launcher_call_with(
        "demo-handlers",
        None,
        "bip.launcher.hud",
        json!({"title": "Copied", "detail": "Token"}),
        |_| Ok(()),
    )
    .unwrap();
    runtime::launcher_call_with(
        "demo-handlers",
        None,
        "bip.launcher.close",
        Value::Null,
        |_| Ok(()),
    )
    .unwrap();
    runtime::launcher_call_with(
        "demo-handlers",
        None,
        "bip.launcher.push_view",
        json!({"command": "details"}),
        |route| {
            pushed.push(route);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(pushed, ["ext:demo-handlers/details"]);

    // Cross-extension pushView and invalid commands are rejected.
    assert!(
        runtime::launcher_call_with(
            "demo-handlers",
            None,
            "bip.launcher.push_view",
            json!({"command": "ext:other/details"}),
            |_| Ok(()),
        )
        .is_err()
    );
    assert!(
        runtime::launcher_call_with(
            "demo-handlers",
            None,
            "bip.launcher.push_view",
            json!({"command": "system:lock"}),
            |_| Ok(()),
        )
        .is_err()
    );

    let mut demo_events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        if ev["owner"] == "demo-handlers" {
            demo_events.push(ev);
        }
    }
    assert_eq!(
        demo_events,
        vec![
            json!({"kind": "toast", "owner": "demo-handlers", "message": "Synced"}),
            json!({"kind": "hud", "owner": "demo-handlers", "title": "Copied", "detail": "Token"}),
            json!({"kind": "close", "owner": "demo-handlers"}),
            json!({"kind": "push-view", "owner": "demo-handlers", "command": "ext:demo-handlers/details"}),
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

    assert_eq!(tasks::timeout_for_kind("search"), Duration::from_secs(2));
    assert_eq!(tasks::timeout_for_kind("action"), Duration::from_secs(15));
    assert_eq!(tasks::timeout_for_kind("background"), Duration::from_secs(30));

    let dropped = Arc::new(AtomicUsize::new(0));
    let mut reg = tasks::SlotRegistry::<MockEngine>::new();
    let t0 = Instant::now();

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

    // Before 30s idle (29s), alpha stays warm; backward clock does not panic.
    assert!(
        reg.reap_idle_at(t1 + Duration::from_secs(29), Duration::from_secs(30))
            .is_empty()
    );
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
fn tasks_in_flight_guard_clears_slot_on_dropped_future_and_preemption_reports_superseded() {
    let _guard = ScopeGuard::new(&["cancel-owner"]);
    let registry = Arc::new(Mutex::new(tasks::SlotRegistry::<()>::new()));
    let route = "action:cancel-owner/run";
    let t0 = Instant::now();
    {
        let mut reg = registry.lock().unwrap();
        reg.begin(route, "cancel-owner", false, 1, t0).unwrap();
        reg.get_mut(route).unwrap().engine = Some((json!({}), ()));
        set_active_tasks("cancel-owner", reg.count_for_owner("cancel-owner"));
    }
    assert_eq!(status("cancel-owner").active_tasks, 1);

    // Poll a future holding InFlightGuard once (Pending), then drop/cancel it.
    let reg_for_drop = registry.clone();
    let mut fut = Box::pin(async move {
        let _in_flight = tasks::InFlightGuard::new(move || {
            let mut reg = reg_for_drop.lock().unwrap();
            if reg.finish(route, 1, true, Instant::now()) {
                set_active_tasks("cancel-owner", reg.count_for_owner("cancel-owner"));
            }
        });
        std::future::pending::<()>().await;
    });
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    assert!(matches!(Pin::as_mut(&mut fut).poll(&mut cx), Poll::Pending));
    // While in flight, a second non-search call is rejected.
    assert!(
        registry
            .lock()
            .unwrap()
            .begin(route, "cancel-owner", false, 2, t0)
            .is_err()
    );
    // Cancelling (dropping) the future triggers InFlightGuard and frees the route!
    drop(fut);
    assert_eq!(status("cancel-owner").active_tasks, 0);
    assert!(
        registry
            .lock()
            .unwrap()
            .begin(route, "cancel-owner", false, 2, t0)
            .is_ok()
    );

    // Search preemption (channel closed without deadline firing) reports "Task superseded",
    // whereas timer expiry reports "Extension timed out after Ns".
    let (tx, rx) = async_channel::bounded::<Result<Value, String>>(1);
    drop(tx);
    let closed_err = rx.recv_blocking();
    assert_eq!(
        tasks::classify_reply(closed_err, false, Duration::from_secs(2)).unwrap_err(),
        "Task superseded"
    );
    assert_eq!(
        tasks::classify_reply(Err(async_channel::RecvError), true, Duration::from_secs(2))
            .unwrap_err(),
        "Extension timed out after 2s"
    );
    assert_eq!(
        tasks::classify_reply(Ok(Ok(json!(["ok"]))), true, Duration::from_secs(2)).unwrap(),
        json!(["ok"])
    );

    // Task compile cache reuses compiled program at the same revision and recompiles on bump.
    let compiles = AtomicUsize::new(0);
    let run_compile = |rev: u64| {
        tasks::compile_cached_with("cancel-owner", "search", "search", rev, || {
            let n = compiles.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(json!({ "build": n, "revision": rev }))
        })
        .unwrap()
    };
    assert_eq!(run_compile(0), json!({ "build": 1, "revision": 0 }));
    assert_eq!(run_compile(0), json!({ "build": 1, "revision": 0 }));
    assert_eq!(compiles.load(Ordering::SeqCst), 1);
    assert_eq!(run_compile(1), json!({ "build": 2, "revision": 1 }));
    assert_eq!(compiles.load(Ordering::SeqCst), 2);
    tasks::invalidate_cache_for("cancel-owner");
    assert_eq!(run_compile(1), json!({ "build": 3, "revision": 1 }));
}

#[test]
fn vm_resource_limits_match_spec_and_interrupt_runaway_js() {
    let _guard = ScopeGuard::new(&["spin"]);
    let limits = runtime::extension_limits();
    assert_eq!(limits.memory_bytes, 256 * 1024 * 1024);
    assert_eq!(limits.call_budget, Duration::from_secs(2));

    let runaway = r#"import { Button, mount, Text } from "@bip/api";
    function Spin() {
      return <Button onPress={() => { while (true) {} }}><Text>Spin</Text></Button>;
    }
    mount(Spin);
    "#;
    let sources = modules::load(None, "Spin.tsx".into(), runaway.into()).unwrap();
    let program = runtime::compile(&sources, &Access::default()).unwrap();
    let config = EngineConfig {
        ui_sets: runtime::guest_ui_sets(),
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
    let owner = "ring-buffer-test";
    let _guard = ScopeGuard::new(&[owner]);
    for i in 1..=65 {
        record_log(owner, format!("entry-{i}"));
    }
    let snap = status(owner).snapshot(owner);
    assert_eq!(snap.logs.len(), MAX_LOG_ENTRIES);
    assert_eq!(snap.logs.first().unwrap(), "entry-16");
    assert_eq!(snap.logs.last().unwrap(), "entry-65");
    assert_eq!(snap.heap_limit_mb, 256);

    let root = tempfile::tempdir().unwrap();
    let ext_dir = root.path().join("removable");
    fs::create_dir_all(ext_dir.join("src")).unwrap();
    fs::write(ext_dir.join("extension.toml"), SAMPLE_MANIFEST).unwrap();
    fs::write(ext_dir.join("src/index.tsx"), "export {};").unwrap();

    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("keep.txt"), "safe").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), root.path().join("linked")).unwrap();

    assert!(manifest::remove_dir_in(root.path(), None, "../outside").is_err());
    #[cfg(unix)]
    assert!(manifest::remove_dir_in(root.path(), None, "linked").is_err());
    assert!(outside.path().join("keep.txt").exists());

    manifest::remove_dir_in(root.path(), None, "removable").unwrap();
    assert!(!ext_dir.exists());
    assert!(manifest::remove_dir_in(root.path(), None, "removable").is_err());
}

#[test]
fn remove_cleanup_deletes_sandbox_files_keychain_secrets_and_db_state() {
    let _guard = ScopeGuard::new(&["secret-ext"]);
    let temp = tempfile::tempdir().unwrap();
    let user_root = temp.path().join("config/extensions");
    let data_dir = temp.path().join("data");
    let ext_dir = user_root.join("secret-ext");
    fs::create_dir_all(&ext_dir).unwrap();
    fs::write(
        ext_dir.join("extension.toml"),
        r#"name = "secret-ext"
title = "Secret Ext"
api = "1"

[[command]]
id = "show"
title = "Show"
mode = "view"
entry = "View.tsx"

[[setting]]
key = "api_token"
title = "API Token"
type = "secret"

[[setting]]
key = "refresh_key"
title = "Refresh Key"
type = "secret"

[[setting]]
key = "label"
title = "Label"
type = "string"

[access]
secrets = true
"#,
    )
    .unwrap();
    fs::write(ext_dir.join("View.tsx"), "export {};").unwrap();

    let db = bip_core::store::StateDb::open(&data_dir).unwrap();
    let secrets = MemorySecrets::default();
    let service = bip_core::extensions::secret_service_for(&data_dir, "secret-ext");

    // Populate sandbox file, secrets, DB state, and settings.
    runtime::fs_call(
        &data_dir,
        "secret-ext",
        "bip.fs.write_text",
        json!({"path": "cache/data.json", "text": "{\"a\":1}"}),
    )
    .unwrap();
    secrets.secret_set(&service, "api_token", "sk-123").unwrap();
    secrets
        .secret_set(&service, "refresh_key", "rk-456")
        .unwrap();
    set_enabled_with_db(&db, "secret-ext", false).unwrap();
    assert_eq!(
        bip_core::extensions::get_state(&db, "secret-ext").unwrap(),
        Some((false, None))
    );
    bip_core::extensions::set_setting(&db, "secret-ext", "label", &json!("hi")).unwrap();

    let secret_keys = manifest::secret_setting_keys(&user_root, "secret-ext");
    assert_eq!(secret_keys, vec!["api_token", "refresh_key"]);

    manifest::remove_dir_in(&user_root, None, "secret-ext").unwrap();
    cleanup_extension_data(&data_dir, &db, &secrets, "secret-ext", &secret_keys).unwrap();

    assert!(!data_dir.join("extensions/secret-ext").exists());
    assert_eq!(secrets.secret_get(&service, "api_token").unwrap(), None);
    assert_eq!(secrets.secret_get(&service, "refresh_key").unwrap(), None);
    assert_eq!(
        bip_core::extensions::get_state(&db, "secret-ext").unwrap(),
        None
    );
    assert!(
        bip_core::extensions::list_settings(&db, "secret-ext")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn connect_respects_explicit_revoke_for_bundled_extensions() {
    let temp = tempfile::tempdir().unwrap();
    let db = bip_core::store::StateDb::open(temp.path()).unwrap();
    let platform = bip_platform::Native;
    let access = Access {
        exec: vec!["amp".into()],
        ..Access::default()
    };

    // 1. Fresh bundled extension (no DB row) auto-approves cleanly.
    runtime::check_access_in(&db, &platform, "amp", &access, true).unwrap();
    assert!(bip_core::extensions::is_approved(&db, &platform, "amp", &access).unwrap());

    // 2. After explicit revoke + disable, bundled connect MUST NOT silently re-approve.
    bip_core::extensions::revoke(&db, "amp").unwrap();
    bip_core::extensions::set_enabled(&db, "amp", false).unwrap();
    bip_core::extensions::set_source(&db, "amp", Some("bundled:revoked")).unwrap();
    assert!(
        runtime::check_access_in(&db, &platform, "amp", &access, true)
            .unwrap_err()
            .contains("revoked")
    );
    assert!(!bip_core::extensions::is_approved(&db, &platform, "amp", &access).unwrap());

    // 3. Even if re-enabled without explicit re-approval, `bundled:revoked` still blocks.
    bip_core::extensions::set_enabled(&db, "amp", true).unwrap();
    assert!(
        runtime::check_access_in(&db, &platform, "amp", &access, true)
            .unwrap_err()
            .contains("revoked")
    );

    // 4. Explicit approval restores access.
    bip_core::extensions::approve(&db, &platform, "amp", &access).unwrap();
    bip_core::extensions::set_source(&db, "amp", Some("bundled")).unwrap();
    runtime::check_access_in(&db, &platform, "amp", &access, true).unwrap();

    // 5. User override (`bundled_trusted = false`) with `source = "bundled"` is rejected until re-approved.
    assert!(runtime::check_access_in(&db, &platform, "amp", &access, false).is_err());
}

#[test]
fn extension_state_survives_engine_replacement_and_updates_only_its_own_peers() {
    let _guard = ScopeGuard::new(&["same", "different"]);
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
    let _guard = ScopeGuard::new(&["ai-usage", "amp", "escape"]);

    // Verify pure bundled_root_from (env override + .app bundle exe fallback, zero set_var).
    let fake_bundle = tempfile::tempdir().unwrap();
    let fake_exe = fake_bundle.path().join("Bip.app/Contents/MacOS/Bip");
    fs::create_dir_all(fake_exe.parent().unwrap()).unwrap();
    assert_eq!(manifest::bundled_root_from(None, Some(&fake_exe)), None);
    let bundled_in_app = fake_bundle.path().join("Bip.app/Contents/Resources/Extensions");
    fs::create_dir_all(&bundled_in_app).unwrap();
    assert_eq!(
        manifest::bundled_root_from(None, Some(&fake_exe)),
        Some(bundled_in_app.clone())
    );
    assert_eq!(
        manifest::bundled_root_from(None, Some(&fake_bundle.path().join("target/debug/bip"))),
        None
    );
    let repo_bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions");
    assert_eq!(
        manifest::bundled_root_from(Some(repo_bundled.clone()), Some(&fake_exe)),
        Some(repo_bundled.clone())
    );
    // Explicit env pointing to a missing dir returns None (does NOT fall back to exe).
    let missing = fake_bundle.path().join("does-not-exist");
    assert_eq!(
        manifest::bundled_root_from(Some(missing), Some(&fake_exe)),
        None
    );

    let user_parent = tempfile::tempdir().unwrap();
    let user_root = user_parent.path().join("extensions");

    // Non-existent user_root still discovers bundled extensions with bundled == true.
    let rows = manifest::list_in(&user_root, Some(&repo_bundled), |_, _| false);
    let ai = rows.iter().find(|r| r.name == "ai-usage").unwrap();
    let amp = rows.iter().find(|r| r.name == "amp").unwrap();
    assert!(ai.bundled && amp.bundled);
    assert!(ai.error.is_none() && amp.error.is_none());
    assert!(ai.approved && ai.installed && ai.enabled);
    assert_eq!(ai.source, "bundled");
    assert!(!ai.can_update);
    assert!(ai.commands.iter().any(|c| c.id == "ext:ai-usage/show" && !c.action));
    assert!(ai.launcher.contains(&"ai-usage/limits".to_owned()));
    assert!(ai.island.contains(&"ai-usage/limits".to_owned()));
    assert!(amp.approved && !amp.installed && !amp.enabled);
    assert_eq!(amp.source, "bundled");
    assert!(!amp.can_update);
    assert!(amp.commands.iter().any(|c| c.id == "ext:amp/show" && !c.action));
    assert!(amp.launcher.contains(&"amp/threads".to_owned()));
    assert!(amp.island.contains(&"amp/threads".to_owned()));

    let (bundled_sources, bundled_access, is_bundled, surface_meta) = manifest::source_in(
        &user_root,
        Some(&repo_bundled),
        "ai-usage",
        "show",
        "ext",
        |_, _| false,
    )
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

    // User extension with the same name overrides bundled with bundled == false,
    // can_update == true, and requires explicit [access] approval.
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

    assert!(
        manifest::source_in(&user_root, Some(&repo_bundled), "ai-usage", "show", "ext", |_, _| false)
            .unwrap_err()
            .contains("approval")
    );
    let (override_sources, override_access, override_bundled, _) = manifest::source_in(
        &user_root,
        Some(&repo_bundled),
        "ai-usage",
        "show",
        "ext",
        |_, _| true,
    )
    .unwrap();
    assert!(override_sources[0].source.contains("Override"));
    assert_eq!(override_access.exec, ["codex"]);
    assert!(!override_bundled);

    // Bundled-only extension still cannot be removed even when user_root exists.
    assert_eq!(
        manifest::remove_dir_in(&user_root, Some(&repo_bundled), "amp").unwrap_err(),
        "Built-in extensions cannot be removed; disable it instead"
    );

    // Removing the user override deletes only the user copy and falls back to bundled.
    manifest::remove_dir_in(&user_root, Some(&repo_bundled), "ai-usage").unwrap();
    assert!(!override_dir.exists());
    assert!(repo_bundled.join("ai-usage/extension.toml").exists());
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
    fs::write(
        dir.join("extension.toml"),
        valid_toml.replace("launcher_span = 8", "launcher_span = 5"),
    )
    .unwrap();
    assert!(manifest::list_with(root.path(), |_, _| true)[0].error.is_some());
    fs::write(
        dir.join("extension.toml"),
        valid_toml.replace("island_size = \"full\"", "island_size = \"wide\""),
    )
    .unwrap();
    assert!(manifest::list_with(root.path(), |_, _| true)[0].error.is_some());
    fs::write(
        dir.join("extension.toml"),
        valid_toml.replace("options = [\"fast\", \"accurate\"]", "options = []"),
    )
    .unwrap();
    assert!(manifest::list_with(root.path(), |_, _| true)[0].error.is_some());
    fs::write(
        dir.join("extension.toml"),
        valid_toml.replace("island_entry = \"src/Island.tsx\"", ""),
    )
    .unwrap();
    assert!(manifest::list_with(root.path(), |_, _| true)[0].error.is_some());
}

#[test]
fn verify_dir_compiles_real_first_party_extensions_and_rejects_broken_ones() {
    let ext_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions");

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
    let _guard = ScopeGuard::new(&["amp", "local-demo"]);
    let temp = tempfile::tempdir().unwrap();
    let user_root = temp.path().join("config/extensions");
    let data_dir = temp.path().join("data");
    let repo_bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions");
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
    assert!(amp.installed && amp.enabled && amp.approved && amp.bundled);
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

    let v1_access =
        manifest::read_access_in(&user_root, Some(&repo_bundled), "local-demo").unwrap();
    bip_core::extensions::approve(&db, &platform, "local-demo", &v1_access).unwrap();
    let rows = manifest::list_with_ctx(&user_root, Some(&repo_bundled), &ctx);
    let demo = rows.iter().find(|r| r.name == "local-demo").unwrap();
    assert!(demo.installed && demo.approved && demo.enabled);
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
    let _guard = ScopeGuard::new(&["json-state"]);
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
    let _guard = ScopeGuard::new(&["surface-probe", "surface-probe-launcher"]);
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

    runtime::broadcast_settings("surface-probe", json!({ "limit_warning": "10" }));
    island_guest.wait_for("setting=10").unwrap();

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

    assert_eq!(
        light, dark,
        "island theme must mirror dark tokens into light mode"
    );
    let tile = dark["island-tile"].as_str().unwrap();
    assert_eq!(dark["background"].as_str().unwrap(), tile);
    assert_eq!(dark["card"].as_str().unwrap(), tile);
    assert_eq!(light["background"].as_str().unwrap(), tile);
    assert_eq!(light["card"].as_str().unwrap(), tile);
    assert_eq!(
        light["foreground"].as_str().unwrap(),
        dark["foreground"].as_str().unwrap()
    );
}

#[test]
fn card_actions_validate_and_emit_widget_route() {
    let _guard = ScopeGuard::new(&["card-actions-test"]);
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
    let _guard = ScopeGuard::new(&["ai-usage", "amp"]);
    let ext_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions");
    let empty_user = tempfile::tempdir().unwrap();

    // 1. The launcher keeps both providers in place as the pointer changes targets.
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
    let ai_bundle = runtime::bundle("ai-usage", &program).unwrap();
    assert!(ai_bundle.policy.harden);
    assert!(!ai_bundle.policy.access().allows_clipboard());
    assert!(!ai_bundle.policy.access().allows_webviews());
    let mut launcher_ai = start("ai-usage", ai_bundle);
    launcher_ai.wait_for("Codex").unwrap();
    launcher_ai.wait_for("Antigravity").unwrap();

    // 2. The Island shows the same two links under its heading.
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
    let mut island_ai = start("ai-usage", runtime::bundle("ai-usage", &program).unwrap());
    island_ai.wait_for("AI Limits Remaining").unwrap();
    island_ai.wait_for("Codex").unwrap();
    island_ai.wait_for("Antigravity").unwrap();

    for widget in [&mut launcher_ai, &mut island_ai] {
        widget
            .set_environment("desktop", |env| {
                env.os = nsh_core::platform::Os::MacOs;
                env.idiom = nsh_core::platform::Idiom::Desktop;
            })
            .unwrap();
        let before = widget.screen().layout("Antigravity").unwrap().unwrap();
        widget.hover("Codex").unwrap();
        widget.wait_for("↗").unwrap();
        widget.hover("Antigravity").unwrap();
        let arrow = widget.screen().layout("↗").unwrap().unwrap();
        assert_eq!(widget.screen().layout("Antigravity").unwrap(), Some(before));
        assert!(arrow.bounds.origin.x >= before.bounds.origin.x + before.bounds.size.width);
    }
    island_ai.hover("AI Limits Remaining").unwrap();
    assert!(!island_ai.shows("↗"));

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
    let amp_bundle = runtime::bundle("amp", &program).unwrap();
    assert!(amp_bundle.policy.harden);
    assert!(!amp_bundle.policy.access().allows_clipboard());
    assert!(!amp_bundle.policy.access().allows_webviews());
    let mut island_amp = start("amp", amp_bundle);
    island_amp.wait_for("Amp Threads").unwrap();

    // Prove unit tests never initialized the process-global Kernel or touched real state.sqlite.
    assert!(
        crate::kernel_if_initialized().is_none(),
        "unit tests must never initialize global Kernel or open production state.sqlite"
    );
}

#[test]
fn real_ai_usage_and_amp_shared_logic_runs_cleanly_in_quickjs() {
    let _guard = ScopeGuard::new(&["amp-shared-test", "ai-usage-shared-test"]);
    let ext_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions");

    // 1. Exercise real extensions/amp/src/shared.ts inside QuickJS:
    //    - parseCliOutput + mergeThreads
    //    - transient local CLI failure does NOT end tracked island activities with "Finished"
    //    - clean completion DOES end tracked island activities
    let amp_dir = cap_std::fs::Dir::open_ambient_dir(
        ext_root.join("amp"),
        cap_std::ambient_authority(),
    )
    .unwrap();
    let amp_probe = r#"
        import { mount, signal, Text } from "@bip/api";
        import { pollThreads, mergeThreads } from "./src/shared";

        function AmpSharedProbe() {
          const out = signal("running");
          void (async () => {
            try {
              const merged = mergeThreads(
                [{ id: "t-1", title: "Build feature", phase: "working", progress: 0.5, updatedAt: 0, url: "https://ampcode.com/threads/t-1", source: "local" }],
                [{ id: "t-1", title: "Build feature", phase: "awaiting_approval", progress: null, updatedAt: 0, url: "https://ampcode.com/threads/t-1", source: "api" }],
              );
              if (merged.length !== 1 || merged[0].phase !== "awaiting_approval") {
                throw new Error("mergeThreads priority failed");
              }
              // First poll succeeds -> parses JSON CLI output and pushes island activity
              const snap1 = await pollThreads();
              if (snap1.threads.length !== 1 || snap1.threads[0].id !== "T-42") {
                throw new Error("expected T-42 on poll 1, got: " + JSON.stringify(snap1));
              }
              // Second poll hits transient CLI failure -> must preserve prior thread & NOT call bip.island.end
              const snap2 = await pollThreads(snap1.threads);
              if (!snap2.error || snap2.threads.length !== 1) {
                throw new Error("expected preserved thread + error on poll 2: " + JSON.stringify(snap2));
              }
              // Third poll succeeds with empty list -> cleanly ends island activity
              await pollThreads(snap2.threads);
              out.set("AMP_OK");
            } catch (err) {
              out.set("AMP_ERR:" + String(err));
            }
          })();
          return <Text>{out()}</Text>;
        }
        mount(AmpSharedProbe);
    "#;
    let amp_sources = modules::load(Some(amp_dir), "Probe.tsx".into(), amp_probe.into()).unwrap();
    let amp_access = Access {
        exec: vec!["amp".into()],
        secrets: true,
        ..Access::default()
    };
    let amp_program = runtime::compile(&amp_sources, &amp_access).unwrap();
    let amp_bundle = runtime::bundle("amp-shared-test", &amp_program).unwrap();

    let storage = Arc::new(std::sync::Mutex::new(BTreeMap::<String, Value>::new()));
    let island_events = Arc::new(std::sync::Mutex::new(Vec::<(String, Value)>::new()));
    let poll_step = Arc::new(AtomicUsize::new(0));
    let storage_c = storage.clone();
    let island_c = island_events.clone();
    let poll_c = poll_step.clone();

    let config = EngineConfig {
        ui_sets: runtime::guest_ui_sets(),
        limits: runtime::extension_limits(),
        ..EngineConfig::new(amp_bundle)
    };
    runtime::connect_with(&config.host, "amp-shared-test", move |_owner, method, params| {
        match method {
            "bip.settings.get" => Ok(json!({ "value": null })),
            "bip.secrets.get" => Ok(json!({ "value": null })),
            "bip.storage.get" => {
                let key = params["key"].as_str().unwrap_or("");
                let val = storage_c.lock().unwrap().get(key).cloned().unwrap_or(Value::Null);
                Ok(json!({ "value": val }))
            }
            "bip.storage.set" => {
                let key = params["key"].as_str().unwrap_or("").to_owned();
                storage_c.lock().unwrap().insert(key, params["value"].clone());
                Ok(Value::Null)
            }
            "bip.exec" => {
                let step = poll_c.fetch_add(1, Ordering::SeqCst);
                if step == 0 {
                    Ok(json!({
                        "status": 0,
                        "stdout": "[{\"id\":\"T-42\",\"title\":\"Refactor\",\"status\":\"working\",\"progress\":0.4}]",
                        "stderr": ""
                    }))
                } else if step == 1 {
                    Err("temporary amp CLI timeout".into())
                } else {
                    Ok(json!({ "status": 0, "stdout": "[]", "stderr": "" }))
                }
            }
            "bip.island.push" | "bip.island.end" => {
                island_c.lock().unwrap().push((method.to_owned(), params));
                Ok(Value::Null)
            }
            _ => Ok(Value::Null),
        }
    });
    let mut amp_vm = Headless::start(config).unwrap();
    amp_vm.wait_for("AMP_OK").unwrap();
    let events = island_events.lock().unwrap();
    assert_eq!(events.len(), 2, "expected 1 push + 1 final end, got: {events:?}");
    assert_eq!(events[0].0, "bip.island.push");
    assert_eq!(events[1].0, "bip.island.end");
    // Ensure transient poll 2 never fired an extra end; only poll 3 ended it.
    assert!(events[0].1.get("when").is_none(), "no hardcoded personal bundle ID");

    // 2. Exercise real extensions/ai-usage/src/shared.ts inside QuickJS:
    //    - fetchCodex sends untilStdout: '"rateLimits' (without closing quote)
    let ai_dir = cap_std::fs::Dir::open_ambient_dir(
        ext_root.join("ai-usage"),
        cap_std::ambient_authority(),
    )
    .unwrap();
    let ai_probe = r#"
        import { mount, signal, Text } from "@bip/api";
        import { fetchCodex } from "./src/shared";

        function AiProbe() {
          const out = signal("running");
          void (async () => {
            try {
              const report = await fetchCodex();
              if (report.status !== "Connected" || report.windows.length === 0) {
                throw new Error("unexpected report: " + JSON.stringify(report));
              }
              out.set("AI_OK");
            } catch (err) {
              out.set("AI_ERR:" + String(err));
            }
          })();
          return <Text>{out()}</Text>;
        }
        mount(AiProbe);
    "#;
    let ai_sources = modules::load(Some(ai_dir), "Probe.tsx".into(), ai_probe.into()).unwrap();
    let ai_access = Access {
        exec: vec!["codex".into()],
        ..Access::default()
    };
    let ai_program = runtime::compile(&ai_sources, &ai_access).unwrap();
    let ai_bundle = runtime::bundle("ai-usage-shared-test", &ai_program).unwrap();

    let seen_until = Arc::new(std::sync::Mutex::new(Option::<String>::None));
    let seen_until_c = seen_until.clone();
    let ai_config = EngineConfig {
        ui_sets: runtime::guest_ui_sets(),
        limits: runtime::extension_limits(),
        ..EngineConfig::new(ai_bundle)
    };
    runtime::connect_with(&ai_config.host, "ai-usage-shared-test", move |_owner, method, params| {
        if method == "bip.exec" {
            *seen_until_c.lock().unwrap() = params["until_stdout"].as_str().map(str::to_owned);
            return Ok(json!({
                "status": 0,
                "stdout": "{\"id\":1,\"result\":{\"rateLimitsByLimitId\":{\"codex\":{\"primary\":{\"usedPercent\":25,\"windowDurationMins\":300,\"resetsAt\":1800000000}}}}}\n",
                "stderr": ""
            }));
        }
        Ok(Value::Null)
    });
    let mut ai_vm = Headless::start(ai_config).unwrap();
    ai_vm.wait_for("AI_OK").unwrap();
    assert_eq!(seen_until.lock().unwrap().as_deref(), Some("\"rateLimits"));
}
