//! Discovery reads manifests only. Resolve a selected entry *again* inside its
//! own directory handle: neither a command id nor an import is a file path.

use super::{ExtensionCommand, ExtensionInfo, modules, status};
use cap_std::{ambient_authority, fs::Dir};
use serde::Deserialize;
use std::{collections::HashSet, io::Read, path::PathBuf};

const BUILTIN: &str = "tally";
const MANIFEST: &str = include_str!("../../../../extensions/tally/extension.toml");
const ENTRY: &str = include_str!("../../../../extensions/tally/Tally.tsx");
const CARD: &str = include_str!("../../../../extensions/tally/Card.tsx");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    name: String,
    title: String,
    api: String,
    #[serde(default)]
    command: Vec<Command>,
    #[serde(default)]
    widget: Vec<Widget>,
    search: Option<Provider>,
    #[serde(default)]
    background: Vec<Background>,
    // Never imply that an unimplemented permission was granted.
    access: Option<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Provider {
    entry: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Background {
    entry: String,
    every: String,
}

fn interval(value: &str) -> Option<u32> {
    let (amount, units) = value.split_at_checked(value.len().checked_sub(1)?)?;
    let factor = match units {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        _ => return None,
    };
    amount
        .parse::<u32>()
        .ok()?
        .checked_mul(factor)
        .filter(|seconds| (1..=86400).contains(seconds))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Command {
    id: String,
    title: String,
    mode: String,
    entry: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Widget {
    id: String,
    entry: String,
    surfaces: Vec<String>,
}

fn valid_entry(path: &str) -> bool {
    path.ends_with(".tsx") && !path.split('/').any(|s| matches!(s, "" | "." | ".."))
}

fn valid_task(path: &str) -> bool {
    path.ends_with(".ts") && !path.split('/').any(|s| matches!(s, "" | "." | ".."))
}

pub(super) use bip_core::extensions::valid_key as slug;

fn parse(name: &str, source: &str) -> Result<Manifest, String> {
    let manifest: Manifest = toml_edit::de::from_str(source).map_err(|e| e.to_string())?;
    if manifest.api != "1" {
        return Err(format!("Unsupported API {}; expected 1", manifest.api));
    }
    if manifest.access.is_some() {
        return Err(
            "[access] needs approval; this prototype runs only permission-free entries".into(),
        );
    }
    if !slug(name)
        || manifest.name != name
        || manifest.title.trim().is_empty()
        || (manifest.command.is_empty()
            && manifest.widget.is_empty()
            && manifest.search.is_none()
            && manifest.background.is_empty())
    {
        return Err("Expected a matching folder name, title and at least one entry".into());
    }
    if manifest
        .search
        .as_ref()
        .is_some_and(|p| !valid_task(&p.entry))
        || manifest
            .background
            .iter()
            .any(|b| !valid_task(&b.entry) || interval(&b.every).is_none())
    {
        return Err("Use relative .ts task entries and intervals from 1s to 24h".into());
    }
    let mut ids = HashSet::new();
    for command in &manifest.command {
        if !slug(&command.id) || !ids.insert(&command.id) || command.title.trim().is_empty() {
            return Err("Expected unique command IDs and nonempty titles".into());
        }
        match command.mode.as_str() {
            "view" if valid_entry(&command.entry) => (),
            "action" if valid_task(&command.entry) => (),
            _ => return Err("Expected a relative .tsx view or .ts action".into()),
        }
    }
    ids.clear();
    for widget in &manifest.widget {
        if !slug(&widget.id)
            || !ids.insert(&widget.id)
            || !valid_entry(&widget.entry)
            || widget.surfaces.is_empty()
            || widget
                .surfaces
                .iter()
                .any(|s| !matches!(s.as_str(), "launcher" | "island"))
        {
            return Err(
                "Expected a unique widget ID, relative .tsx entry and launcher or island surface"
                    .into(),
            );
        }
    }
    Ok(manifest)
}

pub(super) fn root() -> Result<PathBuf, String> {
    std::env::var_os("BIP_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".config/bip-prototype")))
        .map(|config| config.join("extensions"))
        .ok_or_else(|| "Config folder unavailable".into())
}

pub(super) fn read(dir: &Dir, path: &str) -> Result<String, String> {
    const LIMIT: u64 = 256 * 1024;
    if !dir.metadata(path).is_ok_and(|m| m.is_file()) {
        return Err(format!("{path}: expected a file inside the extension"));
    }
    let mut text = String::new();
    dir.open(path)
        .and_then(|f| f.take(LIMIT + 1).read_to_string(&mut text))
        .map_err(|e| format!("{path}: {e}"))?;
    if text.len() as u64 > LIMIT {
        return Err(format!("{path}: exceeds 256 KiB"));
    }
    Ok(text)
}

fn manifest(dir: Option<&Dir>, name: &str) -> Result<Manifest, String> {
    let text = match dir {
        Some(dir) => read(dir, "extension.toml")?,
        None => MANIFEST.to_owned(),
    };
    parse(name, &text).map_err(|e| format!("extension.toml: {e}"))
}

fn info(name: &str, dir: Option<&Dir>) -> ExtensionInfo {
    let mut row = ExtensionInfo {
        name: name.into(),
        title: name.into(),
        ..Default::default()
    };
    match manifest(dir, name) {
        Ok(manifest) => {
            let status = status(name);
            row.enabled = !status.disabled;
            row.error = status.error;
            row.title = manifest.title;
            row.search = manifest.search.is_some();
            row.background = manifest
                .background
                .iter()
                .map(|job| interval(&job.every).unwrap())
                .collect();
            for widget in manifest.widget {
                let route = format!("{name}/{}", widget.id);
                if widget.surfaces.iter().any(|s| s == "launcher") {
                    row.launcher.push(route.clone());
                }
                if widget.surfaces.iter().any(|s| s == "island") {
                    row.island.push(route);
                }
            }
            row.commands = manifest
                .command
                .into_iter()
                .map(|cmd| ExtensionCommand {
                    id: format!("ext:{name}/{}", cmd.id),
                    title: cmd.title,
                    action: cmd.mode == "action",
                })
                .collect();
        }
        Err(error) => row.error = Some(error),
    }
    row
}

// A broken configuration must not prevent the palette or bundled commands
// from starting. Return the error in Manage Extensions, not to Bip.start.
pub(super) fn list(path: &std::path::Path) -> Vec<ExtensionInfo> {
    let mut rows = vec![info(BUILTIN, None)];
    if let Err(error) = scan(path, &mut rows) {
        rows.push(ExtensionInfo {
            title: "Extensions folder".into(),
            error: Some(error.to_string()),
            ..Default::default()
        });
    }
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    rows
}

fn scan(path: &std::path::Path, rows: &mut Vec<ExtensionInfo>) -> std::io::Result<()> {
    let root = match Dir::open_ambient_dir(path, ambient_authority()) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        result => result?,
    };
    for entry in root.entries()? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|s| !s.starts_with('.')) else {
            continue;
        };
        if entry.file_type()?.is_dir() {
            if name == BUILTIN {
                rows[0].error = Some("The name tally is reserved for the bundled extension".into());
            } else {
                rows.push(match entry.open_dir() {
                    Ok(dir) => info(name, Some(&dir)),
                    Err(error) => ExtensionInfo {
                        name: name.into(),
                        title: name.into(),
                        error: Some(error.to_string()),
                        ..Default::default()
                    },
                });
            }
        }
    }
    Ok(())
}

pub(super) fn source(
    root: &std::path::Path,
    name: &str,
    id: &str,
    surface: &str,
) -> Result<Vec<modules::Module>, String> {
    if !slug(name) || !slug(id) || status(name).disabled {
        return Err("Extension unavailable".into());
    }
    let dir = if name == BUILTIN {
        None
    } else {
        let root = Dir::open_ambient_dir(root, ambient_authority()).map_err(|e| e.to_string())?;
        if !root.symlink_metadata(name).is_ok_and(|m| m.is_dir()) {
            return Err("Extension folder unavailable".into());
        }
        Some(root.open_dir(name).map_err(|e| e.to_string())?)
    };
    let manifest = manifest(dir.as_ref(), name)?;
    let entry = match surface {
        "search" if id == "search" => manifest.search.ok_or("Unknown search provider")?.entry,
        "background" => manifest
            .background
            .get(id.parse::<usize>().map_err(|_| "Invalid task id")?)
            .ok_or("Unknown background task")?
            .entry
            .clone(),
        "ext" | "action" => {
            let mode = if surface == "ext" { "view" } else { "action" };
            manifest
                .command
                .into_iter()
                .find(|c| c.id == id && c.mode == mode)
                .ok_or("Unknown extension command")?
                .entry
        }
        _ => {
            manifest
                .widget
                .into_iter()
                .find(|w| w.id == id && w.surfaces.iter().any(|s| s == surface))
                .ok_or("Widget unavailable on this surface")?
                .entry
        }
    };
    let source = match &dir {
        Some(dir) => read(dir, &entry)?,
        None if entry == "Card.tsx" => CARD.into(),
        None => ENTRY.into(),
    };
    modules::load(dir, entry, source)
}
