use std::{
    env, fs,
    io::{self, Write},
    path::Path,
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

pub fn create(name: &str) -> Result<(), String> {
    if !bip_core::extensions::valid_key(name) {
        return Err("Use 1–64 lowercase letters, digits, - or _.".into());
    }
    let sdk = env::current_exe()
        .map_err(|e| e.to_string())?
        .parent()
        .and_then(Path::parent)
        .ok_or("No app bundle")?
        .join("Resources/ExtensionSDK");
    if !sdk.join("index.tsx").is_file() {
        return Err(
            "Run ext new with the packaged app's Contents/Helpers/bip for editor types".into(),
        );
    }
    let root = env::var_os("BIP_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(Into::into)
        .or_else(|| env::home_dir().map(|p| p.join(".config/bip")))
        .ok_or("No configuration folder")?;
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
}
