use std::{env, path::PathBuf, process::Command};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => panic!("Unsupported Mac architecture"),
    };
    let sources = [
        "src/Share.swift",
        "src/Translation.swift",
        "src/Windows.swift",
        "src/SwitcherPanel.swift",
        "src/Switcher.swift",
    ];
    for source in sources {
        println!("cargo:rerun-if-changed={source}");
    }
    for var in [
        "PROFILE",
        "OPT_LEVEL",
        "SDKROOT",
        "DEVELOPER_DIR",
        "MACOSX_DEPLOYMENT_TARGET",
        "CARGO_CFG_TARGET_ARCH",
        "CARGO_CFG_TARGET_OS",
    ] {
        println!("cargo:rerun-if-env-changed={var}");
    }
    let opt_flag = if env::var("PROFILE").as_deref() == Ok("release") {
        "-O"
    } else {
        "-Onone"
    };
    let status = Command::new("xcrun")
        .args([
            "swiftc",
            "-parse-as-library",
            "-emit-library",
            "-static",
            opt_flag,
        ])
        .args(["-target", &format!("{arch}-apple-macosx26.0")])
        .args(sources)
        .arg("-o")
        .arg(out.join("libBipMac.a"))
        .status()
        .expect("Bip needs the macOS 26 Swift SDK");
    assert!(status.success(), "Could not build the Mac bridge");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-search=native=/usr/lib/swift");
    println!("cargo:rustc-link-lib=static=BipMac");
}
