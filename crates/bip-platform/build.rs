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
        "src/Translation.swift",
        "src/Windows.swift",
        "src/SwitcherPanel.swift",
        "src/Switcher.swift",
    ];
    for source in sources {
        println!("cargo:rerun-if-changed={source}");
    }
    let status = Command::new("xcrun")
        .args([
            "swiftc",
            "-parse-as-library",
            "-emit-library",
            "-static",
            "-O",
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
