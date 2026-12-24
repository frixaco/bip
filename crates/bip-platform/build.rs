use std::{env, path::PathBuf, process::Command};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => panic!("Unsupported Mac architecture"),
    };
    println!("cargo:rerun-if-changed=src/Translation.swift");
    let status = Command::new("xcrun")
        .args([
            "swiftc",
            "-parse-as-library",
            "-emit-library",
            "-static",
            "-O",
        ])
        .args(["-target", &format!("{arch}-apple-macosx26.0")])
        .args(["src/Translation.swift", "-o"])
        .arg(out.join("libBipTranslation.a"))
        .status()
        .expect("Bip needs the macOS 26 Swift SDK");
    assert!(status.success(), "Could not build the Translation bridge");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-search=native=/usr/lib/swift");
    println!("cargo:rustc-link-lib=static=BipTranslation");
}
