use bip_core::ipc::{Island, serve};
use bip_platform::Mac;
use serde_json::{Value, json};
use std::process::Command;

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
    let _server = serve(&Mac, data.path(), move |req| match req["method"].as_str() {
        Some("run") if req["id"] == "demo" => Ok(req["args"].clone()),
        _ => store.dispatch(&req, None),
    })
    .unwrap();
    let read = |args: &[&str]| {
        let output = bip(args);
        assert!(output.status.success());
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
