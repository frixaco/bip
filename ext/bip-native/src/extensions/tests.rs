use super::{Extensions, manifest, runtime};
use nsh_engine::{Bundle, EngineConfig};
use nsh_testing::Headless;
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
fn only_the_api_and_explicit_state_grants_reach_a_guest() {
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
    assert!(access.allows_host("bip.set"));
    assert!(!access.allows_host("bip.exec"));
    assert!(!access.allows_application());
    assert!(!access.allows_process("anything"));
    assert!(!access.allows_clipboard());
    assert!(!access.allows_http("GET", "https://example.org"));
    assert!(!access.allows_webviews());
    assert!(!access.allows_websocket("wss://example.org"));
    assert!(Bundle::default().policy.access().allows_clipboard());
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
