use bip_platform::{Desktop, Native};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

const MANIFEST: &str = include_str!("template/extension.toml");
const CARD: &str = include_str!("template/Card.tsx");
const VIEW: &str = include_str!("template/View.tsx");

fn render(template: &str, name: &str) -> String {
    let title: String = name
        .split(['-', '_'])
        .filter(|s| !s.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    template
        .replace("{{name}}", name)
        .replace("{{title}}", if title.is_empty() { name } else { &title })
}

fn write(dir: &Path, name: &str, sdk: &Path) -> io::Result<()> {
    let config = serde_json::json!({
        "extends": sdk.join("tsconfig.json"),
        "compilerOptions": {"paths": {
            "@bip/api": [sdk.join("index.tsx")],
            "nsh": [sdk.join("types/nsh/index.d.ts")],
            "nsh/*": [sdk.join("types/nsh/*.d.ts")]
        }},
        "include": ["**/*.tsx", "**/*.ts"]
    });
    fs::create_dir_all(dir.parent().unwrap())?;
    fs::create_dir(dir)?;
    // Publish the manifest last, so the watcher never runs an incomplete entry.
    let file = |path: &str, contents: &str| {
        fs::File::create_new(dir.join(path))?.write_all(contents.as_bytes())
    };
    file("tsconfig.json", &serde_json::to_string_pretty(&config)?)?;
    file("Card.tsx", &render(CARD, name))?;
    file("View.tsx", &render(VIEW, name))?;
    file("extension.toml", &render(MANIFEST, name))
}

fn extension_sdk_dir(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    let candidates = [
        dir.parent().map(|p| p.join("Resources").join("ExtensionSDK")),
        dir.parent().map(|p| p.join("ExtensionSDK")),
        Some(dir.join("ExtensionSDK")),
    ];
    candidates
        .into_iter()
        .flatten()
        .find(|sdk| sdk.join("index.tsx").is_file())
}

pub fn create(name: &str) -> Result<(), String> {
    if !bip_core::extensions::valid_key(name) {
        return Err("Use 1–64 lowercase letters, digits, - or _.".into());
    }
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let sdk = extension_sdk_dir(&exe).ok_or(
        "Run ext new with the packaged app's bip CLI (Contents/Helpers/bip on macOS or bin\\bip.exe on Windows) for editor types",
    )?;
    let root = Native.config_dir()?;
    write(&root.join("extensions").join(name), name, &sdk).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaffold_uses_a_new_namespace_and_never_replaces_existing_work() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("my-count");
        write(&dir, "my-count", temp.path()).unwrap();
        let manifest = fs::read_to_string(dir.join("extension.toml")).unwrap();
        assert!(manifest.contains("name = \"my-count\""));
        assert!(manifest.contains("Open My Count"));
        fs::write(dir.join("Card.tsx"), "edited").unwrap();
        assert!(write(&dir, "my-count", temp.path()).is_err());
        assert_eq!(fs::read_to_string(dir.join("Card.tsx")).unwrap(), "edited");
    }

    #[test]
    fn extension_sdk_dir_supports_macos_and_windows_package_layouts() {
        let mac = tempfile::tempdir().unwrap();
        let mac_sdk = mac.path().join("Contents/Resources/ExtensionSDK");
        fs::create_dir_all(&mac_sdk).unwrap();
        fs::write(mac_sdk.join("index.tsx"), "// sdk").unwrap();
        let mac_cli = mac.path().join("Contents/Helpers/bip");
        assert_eq!(extension_sdk_dir(&mac_cli), Some(mac_sdk));

        let win = tempfile::tempdir().unwrap();
        let win_sdk = win.path().join("ExtensionSDK");
        fs::create_dir_all(&win_sdk).unwrap();
        fs::write(win_sdk.join("index.tsx"), "// sdk").unwrap();
        let win_cli = win.path().join("bin/bip.exe");
        assert_eq!(extension_sdk_dir(&win_cli), Some(win_sdk));
    }
}
