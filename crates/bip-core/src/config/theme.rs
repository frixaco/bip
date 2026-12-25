//! Optional `~/.config/bip/theme.toml` token overrides merged onto `theme.json`.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as JsonValue};
use std::{collections::BTreeMap, fs, io, path::Path};
use toml_edit::{Document, Item, Value as TomlValue};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ThemeOverrides {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub theme: BTreeMap<String, JsonValue>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub light: BTreeMap<String, JsonValue>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dark: BTreeMap<String, JsonValue>,
}

impl ThemeOverrides {
    pub fn is_empty(&self) -> bool {
        self.theme.is_empty() && self.light.is_empty() && self.dark.is_empty()
    }
}

pub fn load_theme(config_dir: &Path) -> Result<ThemeOverrides, String> {
    let path = config_dir.join("theme.toml");
    let target = match path.canonicalize() {
        Ok(target) => target,
        Err(e) if e.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
            return Ok(ThemeOverrides::default());
        }
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if !target.is_file() {
        return Err(format!("{}: expected a regular file", path.display()));
    }
    let text = fs::read_to_string(&target).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_theme(&path, &text)
}

pub fn parse_theme(path: &Path, text: &str) -> Result<ThemeOverrides, String> {
    let doc = Document::parse(text).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = ThemeOverrides::default();
    for (section, item) in doc.iter() {
        let Some(table) = item.as_table_like() else {
            return Err(format!("{}: [{section}] must be a table", path.display()));
        };
        let target = match section {
            "theme" => &mut out.theme,
            "light" => &mut out.light,
            "dark" => &mut out.dark,
            _ => {
                return Err(format!(
                    "{}: unknown theme section [{section}] (expected [theme], [light], or [dark])",
                    path.display()
                ));
            }
        };
        for (key, item) in table.iter() {
            let value = match item {
                Item::Value(TomlValue::String(s)) => JsonValue::String(s.value().clone()),
                Item::Value(TomlValue::Integer(n)) => JsonValue::from(*n.value()),
                Item::Value(TomlValue::Float(n)) if n.value().is_finite() => {
                    JsonValue::from(*n.value())
                }
                _ => {
                    return Err(format!(
                        "{}: [{section}].{key} must be a string or finite number",
                        path.display()
                    ));
                }
            };
            target.insert(key.to_owned(), value);
        }
    }
    Ok(out)
}

/// Merge overrides onto a copy of `theme.json`, preserving all untouched tokens.
pub fn merge_theme(base_json: &str, overrides: &ThemeOverrides) -> Result<JsonValue, String> {
    let mut root: JsonValue =
        serde_json::from_str(base_json).map_err(|e| format!("Invalid base theme.json: {e}"))?;
    let css_vars = root
        .as_object_mut()
        .and_then(|obj| obj.get_mut("cssVars"))
        .and_then(JsonValue::as_object_mut)
        .ok_or("Base theme.json missing cssVars object")?;
    for (section, values) in [
        ("theme", &overrides.theme),
        ("light", &overrides.light),
        ("dark", &overrides.dark),
    ] {
        if values.is_empty() {
            continue;
        }
        let map = css_vars
            .entry(section)
            .or_insert_with(|| JsonValue::Object(Map::new()))
            .as_object_mut()
            .ok_or_else(|| format!("Base theme.json cssVars.{section} is not an object"))?;
        for (k, v) in values {
            map.insert(k.clone(), v.clone());
        }
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn missing_theme_toml_returns_empty_overrides() {
        let dir = PathBuf::from("/tmp/bip-nonexistent-theme-test-dir");
        assert_eq!(load_theme(&dir).unwrap(), ThemeOverrides::default());
    }

    #[test]
    fn merges_theme_light_and_dark_overrides() {
        let base = r##"{"name":"Bip","cssVars":{"theme":{"radius":12},"light":{"primary":"#d97706","background":"#ffffff"},"dark":{"primary":"#f59e0b","background":"#151619"}}}"##;
        let parsed = parse_theme(
            Path::new("theme.toml"),
            "[theme]\nradius = 16\n[dark]\nprimary = \"#38bdf8\"\n",
        )
        .unwrap();
        let merged = merge_theme(base, &parsed).unwrap();
        assert_eq!(merged["cssVars"]["theme"]["radius"], 16);
        assert_eq!(merged["cssVars"]["dark"]["primary"], "#38bdf8");
        assert_eq!(merged["cssVars"]["dark"]["background"], "#151619");
        assert_eq!(merged["cssVars"]["light"]["primary"], "#d97706");
    }

    #[test]
    fn load_theme_follows_symlink_and_reloads() {
        let dir = std::env::temp_dir().join(format!("bip-theme-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let real = dir.join("dotfiles-theme.toml");
        fs::write(&real, "[dark]\nprimary = \"#22c55e\"\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, dir.join("theme.toml")).unwrap();
        #[cfg(not(unix))]
        fs::copy(&real, dir.join("theme.toml")).unwrap();
        let loaded = load_theme(&dir).unwrap();
        assert_eq!(loaded.dark.get("primary").unwrap(), "#22c55e");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_unknown_section_and_bad_types() {
        let bad_sec = parse_theme(Path::new("theme.toml"), "[colors]\nprimary = \"#fff\"\n");
        assert!(bad_sec.unwrap_err().contains("unknown theme section"));

        let bad_val = parse_theme(Path::new("theme.toml"), "[dark]\nprimary = true\n");
        assert!(bad_val.unwrap_err().contains("must be a string or finite number"));
    }

    #[test]
    fn real_theme_json_has_light_dark_parity_and_merges_cleanly() {
        let base_json = include_str!("../../../../theme.json");
        let parsed_base: JsonValue = serde_json::from_str(base_json).unwrap();
        let light = parsed_base["cssVars"]["light"].as_object().unwrap();
        let dark = parsed_base["cssVars"]["dark"].as_object().unwrap();

        let light_keys: std::collections::BTreeSet<_> = light.keys().collect();
        let dark_keys: std::collections::BTreeSet<_> = dark.keys().collect();
        assert_eq!(light_keys, dark_keys, "light and dark token sets must match");

        for required in [
            "background",
            "foreground",
            "secondary-foreground",
            "muted",
            "muted-foreground",
            "surface",
            "surface-opaque",
            "surface-subtle",
            "card",
            "popover",
            "popover-foreground",
            "primary",
            "primary-foreground",
            "primary-soft",
            "primary-border",
            "secondary",
            "accent",
            "border",
            "divider",
            "input",
            "ring",
            "keycap",
            "blackout",
            "on-blackout",
            "island-tile",
            "island-border",
            "destructive",
        ] {
            assert!(light.contains_key(required), "missing light token: {required}");
            assert!(dark.contains_key(required), "missing dark token: {required}");
        }

        let overrides = parse_theme(
            Path::new("theme.toml"),
            "[theme]\nradius = 14\n[dark]\nprimary = \"#38bdf8\"\n",
        )
        .unwrap();
        let merged = merge_theme(base_json, &overrides).unwrap();
        assert_eq!(merged["cssVars"]["theme"]["radius"], 14);
        assert_eq!(merged["cssVars"]["dark"]["primary"], "#38bdf8");
        assert_eq!(merged["cssVars"]["dark"]["surface-opaque"], "#18191c");
        assert_eq!(merged["cssVars"]["light"]["primary"], "#d97706");
    }
}
