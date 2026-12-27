use bip_core::{
    api::{self, Event},
    config,
    ipc::{Island, serve, serve_with_events},
    kernel::Kernel,
};
use bip_platform::{Desktop, Native};
use serde_json::{Value, json};
use std::{
    fs,
    process::{Command, Stdio},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

#[test]
fn separate_cli_invocations_share_one_kernel() {
    let data = tempfile::tempdir().unwrap();
    let bip = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_bip"))
            .env("HOME", data.path())
            .env("BIP_DATA_DIR", data.path())
            .args(args)
            .output()
            .unwrap()
    };
    let list = ["island", "list"];
    let offline = bip(&list);
    assert!(!offline.status.success());
    assert!(String::from_utf8_lossy(&offline.stderr).contains("Bip is not running"));

    let store = Island::default();
    let _server = serve(&Native, data.path(), move |req| match req["method"].as_str() {
        Some("run") if req["id"] == "demo" => Ok(req["args"].clone()),
        _ => store.dispatch(&req, None),
    })
    .unwrap();
    let read = |args: &[&str]| {
        let output = bip(args);
        assert!(
            output.status.success(),
            "bip {args:?} failed ({:?}): stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    assert_eq!(
        read(&["run", "demo", "a b", "$(example)"]),
        json!(["a b", "$(example)"])
    );
    assert!(
        bip(&[
            "island",
            "push",
            "--id",
            "a",
            "--title",
            "Build",
            "--progress",
            "0.4"
        ])
        .status
        .success()
    );
    assert_eq!(read(&list)[0]["progress"], 0.4);
    assert!(
        bip(&["island", "end", "--id", "a", "--title", "Passed"])
            .status
            .success()
    );
    assert_eq!(read(&list)[0]["finished"], true);
    assert!(!bip(&["island", "end", "--id", "unknown"]).status.success());
}

#[test]
fn socket_subscriptions_fanout_concurrently_without_blocking_rpc_or_bridge() {
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    let data_dir = dir.path().join("data");
    let kernel = Arc::new(Kernel::open(Native, config_dir.clone(), data_dir.clone()).unwrap());
    let hub = kernel.event_hub();
    let k = kernel.clone();
    let _server = serve_with_events(&Native, &data_dir, move |req| api::dispatch(&k, req), hub.clone())
        .unwrap();

    let spawn_events = || {
        Command::new(env!("CARGO_BIN_EXE_bip"))
            .env("HOME", dir.path())
            .env("BIP_CONFIG_DIR", &config_dir)
            .env("BIP_DATA_DIR", &data_dir)
            .args(["events", "--count", "3"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let bip = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_bip"))
            .env("HOME", dir.path())
            .env("BIP_CONFIG_DIR", &config_dir)
            .env("BIP_DATA_DIR", &data_dir)
            .args(args)
            .output()
            .unwrap()
    };

    let sub1 = spawn_events();
    let sub2 = spawn_events();
    let deadline = Instant::now() + Duration::from_secs(5);
    while hub.subscriber_count() < 2 {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for CLI subscribers (got {})",
            hub.subscriber_count()
        );
        thread::sleep(Duration::from_millis(10));
    }

    // Issue normal RPC calls while both subscribers are live.
    assert!(
        bip(&[
            "island",
            "push",
            "--id",
            "build",
            "--title",
            "Compiling",
            "--progress",
            "0.5",
        ])
        .status
        .success()
    );
    let list_out = bip(&["island", "list"]);
    assert!(list_out.status.success());
    let list: Value = serde_json::from_slice(&list_out.stdout).unwrap();
    assert_eq!(list[0]["id"], "build");

    assert!(bip(&["ext", "reload", "ai-usage"]).status.success());
    assert!(
        bip(&["island", "end", "--id", "build", "--title", "Done"])
            .status
            .success()
    );

    let expected_json = vec![
        json!({"kind": "island"}),
        json!({"kind": "reload", "name": "ai-usage"}),
        json!({"kind": "island"}),
    ];
    for child in [sub1, sub2] {
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "bip events failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let events: Vec<Value> = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(events, expected_json);
    }

    // Verify the NSH bridge receiver also received every emitted event without starvation.
    let mut bridge_events = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    while bridge_events.len() < 3 {
        if let Ok(event) = kernel.events.try_recv() {
            bridge_events.push(event);
        } else {
            assert!(Instant::now() < deadline, "timed out waiting for bridge events");
            thread::sleep(Duration::from_millis(10));
        }
    }
    assert_eq!(
        bridge_events,
        vec![
            Event::Island,
            Event::Reload {
                name: "ai-usage".into()
            },
            Event::Island,
        ]
    );
}

#[test]
fn offline_config_check_and_schema_work_without_running_daemon() {
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    let data_dir = dir.path().join("data");
    let appdata_dir = dir.path().join("appdata");
    fs::create_dir_all(&config_dir).unwrap();

    let bip = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_bip"))
            .env("HOME", dir.path())
            .env("APPDATA", &appdata_dir)
            .env("BIP_CONFIG_DIR", &config_dir)
            .env("BIP_DATA_DIR", &data_dir)
            .args(args)
            .output()
            .unwrap()
    };

    // Confirm no daemon is running.
    let offline_rpc = bip(&["island", "list"]);
    assert!(!offline_rpc.status.success());
    assert!(String::from_utf8_lossy(&offline_rpc.stderr).contains("Bip is not running"));

    // Offline `bip config schema` matches `bip_core::config::schema()` exactly.
    let schema_out = bip(&["config", "schema"]);
    assert!(
        schema_out.status.success(),
        "config schema failed: {}",
        String::from_utf8_lossy(&schema_out.stderr)
    );
    let printed_schema: Value = serde_json::from_slice(&schema_out.stdout).unwrap();
    assert_eq!(printed_schema, config::schema());

    // Offline `bip config check` succeeds on an empty config directory.
    let empty_check = bip(&["config", "check"]);
    assert!(
        empty_check.status.success(),
        "empty config check failed: {}",
        String::from_utf8_lossy(&empty_check.stderr)
    );

    // Valid layered config (`config.toml` + `config.d/` + `hosts/<hostname>.toml` + `theme.toml`).
    fs::write(
        config_dir.join("config.toml"),
        "[hotkeys]\n\"cmd+space\" = \"bip.toggle\"\n\n[island]\nopen_on = \"hover\"\n",
    )
    .unwrap();
    fs::create_dir_all(config_dir.join("config.d")).unwrap();
    fs::write(
        config_dir.join("config.d/10-calc.toml"),
        "[calculator]\ncurrency = \"USD\"\n",
    )
    .unwrap();
    fs::write(
        config_dir.join("theme.toml"),
        "[light]\nprimary = \"#d97706\"\n",
    )
    .unwrap();
    let host = Native.hostname();
    if !host.is_empty() {
        fs::create_dir_all(config_dir.join("hosts")).unwrap();
        fs::write(
            config_dir.join("hosts").join(format!("{host}.toml")),
            "[island]\nmodules = [\"ai-usage/limits\", \"servers\", \"shelf\"]\n",
        )
        .unwrap();
    }
    let valid_check = bip(&["config", "check"]);
    assert!(
        valid_check.status.success(),
        "valid config check failed: {}",
        String::from_utf8_lossy(&valid_check.stderr)
    );

    // Invalid TOML syntax fails offline with non-zero exit and file reference.
    fs::write(config_dir.join("config.toml"), "[hotkeys\nbroken =").unwrap();
    let syntax_err = bip(&["config", "check"]);
    assert!(!syntax_err.status.success());
    assert!(String::from_utf8_lossy(&syntax_err.stderr).contains("config.toml"));

    // Invalid schema value fails offline with non-zero exit.
    fs::write(
        config_dir.join("config.toml"),
        "[island]\nopen_on = \"double-click\"\n",
    )
    .unwrap();
    let schema_err = bip(&["config", "check"]);
    assert!(!schema_err.status.success());
    assert!(String::from_utf8_lossy(&schema_err.stderr).contains("island.open_on"));

    // Duplicate hotkey chord across `config.toml` and `hosts/<hostname>.toml` fails offline.
    if !host.is_empty() {
        fs::write(
            config_dir.join("config.toml"),
            "[hotkeys]\n\"cmd+space\" = \"bip.toggle\"\n",
        )
        .unwrap();
        fs::write(
            config_dir.join("hosts").join(format!("{host}.toml")),
            "[hotkeys]\n\"command+space\" = \"bip.toggle\"\n",
        )
        .unwrap();
        let dup_err = bip(&["config", "check"]);
        assert!(!dup_err.status.success());
        assert!(String::from_utf8_lossy(&dup_err.stderr).contains("duplicate chord"));
        fs::write(
            config_dir.join("hosts").join(format!("{host}.toml")),
            "[island]\nmodules = [\"ai-usage/limits\", \"servers\", \"shelf\"]\n",
        )
        .unwrap();
    } else {
        fs::write(
            config_dir.join("config.toml"),
            "[hotkeys]\n\"cmd+space\" = \"bip.toggle\"\n",
        )
        .unwrap();
    }

    // Invalid `theme.toml` also fails offline with non-zero exit and error on stderr only.
    fs::write(config_dir.join("theme.toml"), "[unknown]\naccent = \"red\"\n").unwrap();
    let theme_err = bip(&["config", "check"]);
    assert!(!theme_err.status.success());
    assert!(theme_err.stdout.is_empty());
    assert!(String::from_utf8_lossy(&theme_err.stderr).contains("theme.toml"));

    // Restore valid theme.toml in BIP_CONFIG_DIR and write a broken config in the OS default
    // config folder (`HOME/.config/bip` on Unix, `%APPDATA%\bip` on Windows) to verify
    // BIP_CONFIG_DIR precedence and empty BIP_CONFIG_DIR fallback.
    fs::write(
        config_dir.join("theme.toml"),
        "[light]\nprimary = \"#d97706\"\n",
    )
    .unwrap();
    let default_config = if cfg!(target_os = "windows") {
        appdata_dir.join("bip")
    } else {
        dir.path().join(".config/bip")
    };
    fs::create_dir_all(&default_config).unwrap();
    fs::write(default_config.join("config.toml"), "[broken =").unwrap();

    // BIP_CONFIG_DIR wins over broken default config dir.
    let override_ok = bip(&["config", "check"]);
    assert!(override_ok.status.success());
    assert!(override_ok.stdout.is_empty());
    assert!(override_ok.stderr.is_empty());

    // Empty BIP_CONFIG_DIR falls back to the OS default config dir (and catches its syntax error).
    let fallback_err = Command::new(env!("CARGO_BIN_EXE_bip"))
        .env("HOME", dir.path())
        .env("APPDATA", &appdata_dir)
        .env("BIP_CONFIG_DIR", "")
        .env("BIP_DATA_DIR", &data_dir)
        .args(["config", "check"])
        .output()
        .unwrap();
    assert!(!fallback_err.status.success());
    assert!(fallback_err.stdout.is_empty());
    assert!(String::from_utf8_lossy(&fallback_err.stderr).contains("config.toml"));

    // `bip events --count 0` fails offline with error on stderr and empty stdout.
    let count_zero = bip(&["events", "--count", "0"]);
    assert!(!count_zero.status.success());
    assert!(count_zero.stdout.is_empty());
    assert!(String::from_utf8_lossy(&count_zero.stderr).contains("positive integer"));
}
