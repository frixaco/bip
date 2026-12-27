//! Discovery reads manifests only. Resolve a selected entry *again* inside its
//! own directory handle: neither a command id nor an import is a file path.

use super::{
    ExtensionCommand, ExtensionInfo, ExtensionSettingInfo, ExtensionVerifyResult,
    ExtensionWidgetInfo, modules, runtime, status,
};
use bip_core::{extensions::Access, store::StateDb};
use bip_platform::{Desktop, Native, commands::Commands, secrets::Secrets};
use cap_std::{ambient_authority, fs::Dir};
use nsh_core::{JsonValue, access::HostPattern};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::Read,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::{Path, PathBuf},
    process::{Command as ProcessCommand, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

const INSTALL_MAX_FILES: usize = 128;
const INSTALL_MAX_BYTES: u64 = 8 * 1024 * 1024;
const INSTALL_MAX_DEPTH: usize = 16;
const GIT_CLONE_TIMEOUT: Duration = Duration::from_secs(60);
const GIT_OUTPUT_CAP: usize = 64 * 1024;

static SECRET_PRESENCE_CACHE: Mutex<BTreeMap<(String, String), bool>> = Mutex::new(BTreeMap::new());

pub(super) fn invalidate_secret_cache(owner: &str, key: Option<&str>) {
    let mut cache = crate::lock_mutex(&SECRET_PRESENCE_CACHE);
    match key {
        Some(k) => {
            cache.remove(&(owner.to_owned(), k.to_owned()));
        }
        None => {
            cache.retain(|(o, _), _| o != owner);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SurfaceMeta {
    pub kind: &'static str,
    pub size: String,
}

impl SurfaceMeta {
    pub(super) fn view() -> Self {
        Self {
            kind: "view",
            size: "full".into(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    name: String,
    title: String,
    #[serde(default)]
    version: Option<String>,
    api: String,
    #[serde(default)]
    default_enabled: bool,
    #[serde(default)]
    command: Vec<Command>,
    #[serde(default)]
    widget: Vec<Widget>,
    search: Option<Provider>,
    #[serde(default)]
    background: Vec<Background>,
    #[serde(default)]
    setting: Vec<SettingDef>,
    #[serde(default)]
    access: Access,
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
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    entry: Option<String>,
    #[serde(default)]
    launcher_entry: Option<String>,
    #[serde(default)]
    island_entry: Option<String>,
    surfaces: Vec<String>,
    #[serde(default)]
    launcher_span: Option<u8>,
    #[serde(default)]
    island_size: Option<String>,
}

impl Widget {
    fn entry_for(&self, surface: &str) -> Option<&str> {
        match surface {
            "launcher" => self.launcher_entry.as_deref().or(self.entry.as_deref()),
            "island" => self.island_entry.as_deref().or(self.entry.as_deref()),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingDef {
    key: String,
    title: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    default: Option<JsonValue>,
    #[serde(default)]
    options: Vec<String>,
    #[serde(default)]
    placeholder: Option<String>,
}

pub(super) fn valid_entry(path: &str) -> bool {
    path.ends_with(".tsx")
        && !path.contains('\\')
        && !path.split('/').any(|s| matches!(s, "" | "." | ".."))
}

pub(super) fn valid_task(path: &str) -> bool {
    path.ends_with(".ts")
        && !path.contains('\\')
        && !path.split('/').any(|s| matches!(s, "" | "." | ".."))
}

pub(super) use bip_core::extensions::valid_key as slug;

fn parse_manifest(expected_name: Option<&str>, source: &str) -> Result<Manifest, String> {
    let manifest: Manifest = toml_edit::de::from_str(source).map_err(|e| e.to_string())?;
    if manifest.api != "1" {
        return Err(format!("Unsupported API {}; expected 1", manifest.api));
    }
    manifest.access.validate()?;
    for host in &manifest.access.net {
        HostPattern::new(host)?;
    }
    let name_matches = match expected_name {
        Some(expected) => slug(expected) && manifest.name == expected,
        None => slug(&manifest.name),
    };
    if !name_matches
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
        if !slug(&widget.id) || !ids.insert(&widget.id) {
            return Err(
                "Expected a unique widget ID, relative .tsx entry and launcher or island surface"
                    .into(),
            );
        }
        if widget
            .title
            .as_deref()
            .is_some_and(|title| title.trim().is_empty())
        {
            return Err("Widget title must not be empty".into());
        }
        if let Some(span) = widget.launcher_span
            && !matches!(span, 3 | 4 | 6 | 8 | 9 | 12)
        {
            return Err("Widget launcher_span must be 3, 4, 6, 8, 9, or 12".into());
        }
        if let Some(ref size) = widget.island_size
            && !matches!(size.as_str(), "half" | "full")
        {
            return Err("Widget island_size must be \"half\" or \"full\"".into());
        }
        if widget.surfaces.is_empty() {
            return Err(
                "Expected a unique widget ID, relative .tsx entry and launcher or island surface"
                    .into(),
            );
        }
        for optional_path in [
            widget.entry.as_deref(),
            widget.launcher_entry.as_deref(),
            widget.island_entry.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            if !valid_entry(optional_path) {
                return Err(
                    "Expected a unique widget ID, relative .tsx entry and launcher or island surface"
                        .into(),
                );
            }
        }
        let mut seen_surfaces = HashSet::new();
        for surface in &widget.surfaces {
            if !matches!(surface.as_str(), "launcher" | "island")
                || !seen_surfaces.insert(surface.as_str())
            {
                return Err(
                    "Expected a unique widget ID, relative .tsx entry and launcher or island surface"
                        .into(),
                );
            }
            if !widget.entry_for(surface).is_some_and(valid_entry) {
                return Err(format!(
                    "Widget `{}` is missing a valid .tsx entry for surface `{surface}`",
                    widget.id
                ));
            }
        }
    }
    let mut setting_keys = HashSet::new();
    for setting in &manifest.setting {
        if !slug(&setting.key) || !setting_keys.insert(setting.key.as_str()) {
            return Err("Expected unique setting keys (1–64 lowercase slug chars)".into());
        }
        if setting.title.trim().is_empty() {
            return Err(format!("Setting `{}` must have a nonempty title", setting.key));
        }
        match setting.kind.as_str() {
            "bool" => {
                if setting
                    .default
                    .as_ref()
                    .is_some_and(|v| !v.is_boolean())
                {
                    return Err(format!("Setting `{}` default must be a boolean", setting.key));
                }
            }
            "string" => {
                if setting.default.as_ref().is_some_and(|v| !v.is_string()) {
                    return Err(format!("Setting `{}` default must be a string", setting.key));
                }
            }
            "choice" => {
                if setting.options.is_empty()
                    || setting.options.iter().any(|opt| opt.trim().is_empty())
                {
                    return Err(format!(
                        "Choice setting `{}` must declare non-empty options",
                        setting.key
                    ));
                }
                if let Some(ref def) = setting.default {
                    let valid = def
                        .as_str()
                        .is_some_and(|s| setting.options.iter().any(|opt| opt == s));
                    if !valid {
                        return Err(format!(
                            "Choice setting `{}` default must match one of its options",
                            setting.key
                        ));
                    }
                }
            }
            "secret" => {
                if !manifest.access.secrets {
                    return Err(format!(
                        "Secret setting `{}` requires [access].secrets = true",
                        setting.key
                    ));
                }
            }
            other => {
                return Err(format!(
                    "Unsupported setting type `{other}` for `{}`; expected bool, string, choice, or secret",
                    setting.key
                ));
            }
        }
    }
    Ok(manifest)
}

pub(super) fn root() -> Result<PathBuf, String> {
    Native.config_dir().map(|config| config.join("extensions"))
}

pub(super) fn bundled_root_from_exe(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    if dir.file_name().is_some_and(|n| n == "MacOS")
        && let Some(contents) = dir.parent()
        && contents.file_name().is_some_and(|n| n == "Contents")
    {
        let mac_dir = contents.join("Resources").join("Extensions");
        return mac_dir.is_dir().then_some(mac_dir);
    }
    [
        dir.join("Extensions"),
        dir.join("resources").join("Extensions"),
    ]
    .into_iter()
    .find(|candidate| candidate.is_dir())
}

pub(super) fn bundled_root_from(env: Option<PathBuf>, exe: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = env.filter(|v| !v.as_os_str().is_empty()) {
        return path.is_dir().then_some(path);
    }
    bundled_root_from_exe(exe?)
}

pub fn bundled_root() -> Option<PathBuf> {
    let env = std::env::var_os("BIP_BUNDLED_EXTENSIONS_DIR").map(PathBuf::from);
    let exe = std::env::current_exe().ok();
    bundled_root_from(env, exe.as_deref())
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

fn manifest(dir: &Dir, expected_name: Option<&str>) -> Result<Manifest, String> {
    let text = read(dir, "extension.toml")?;
    parse_manifest(expected_name, &text).map_err(|e| format!("extension.toml: {e}"))
}

fn open_dir(root: &Path, name: &str) -> Result<Dir, String> {
    if !slug(name) {
        return Err("Invalid extension name".into());
    }
    let root = match Dir::open_ambient_dir(root, ambient_authority()) {
        Ok(dir) => dir,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err("Extension folder unavailable".into());
        }
        Err(e) => return Err(e.to_string()),
    };
    if !root.symlink_metadata(name).is_ok_and(|m| m.is_dir()) {
        return Err("Extension folder unavailable".into());
    }
    root.open_dir(name).map_err(|e| e.to_string())
}

fn open_dir_in(
    user_root: &Path,
    bundled_root: Option<&Path>,
    name: &str,
) -> Result<(Dir, bool), String> {
    if !slug(name) {
        return Err("Invalid extension name".into());
    }
    match open_dir(user_root, name) {
        Ok(dir) => Ok((dir, false)),
        Err(user_err) => {
            if let Some(bundled) = bundled_root
                && let Ok(dir) = open_dir(bundled, name)
            {
                return Ok((dir, true));
            }
            Err(user_err)
        }
    }
}

#[cfg(test)]
pub(super) fn read_access_in(
    user_root: &Path,
    bundled_root: Option<&Path>,
    name: &str,
) -> Result<Access, String> {
    let (dir, _) = open_dir_in(user_root, bundled_root, name)?;
    Ok(manifest(&dir, Some(name))?.access)
}

pub(super) fn read_access_with_bundled(
    user_root: &Path,
    bundled_root: Option<&Path>,
    name: &str,
) -> Result<(Access, bool), String> {
    let (dir, is_bundled) = open_dir_in(user_root, bundled_root, name)?;
    Ok((manifest(&dir, Some(name))?.access, is_bundled))
}

pub(super) fn validate_setting_value(
    user_root: &Path,
    bundled_root: Option<&Path>,
    name: &str,
    key: &str,
    value: &JsonValue,
) -> Result<(), String> {
    let (dir, _) = open_dir_in(user_root, bundled_root, name)?;
    let m = manifest(&dir, Some(name))?;
    let def = m
        .setting
        .iter()
        .find(|s| s.key == key)
        .ok_or_else(|| format!("Unknown setting `{key}`"))?;
    if def.kind == "secret" {
        return Err("Use set_secret for secret settings".into());
    }
    if value.is_null() {
        return Ok(());
    }
    match def.kind.as_str() {
        "bool" if value.is_boolean() => Ok(()),
        "string" if value.is_string() => Ok(()),
        "choice"
            if value
                .as_str()
                .is_some_and(|s| def.options.iter().any(|opt| opt == s)) =>
        {
            Ok(())
        }
        _ => Err(format!(
            "Invalid value for `{}` setting `{key}`",
            def.kind
        )),
    }
}

pub(super) fn validate_secret_setting(
    user_root: &Path,
    bundled_root: Option<&Path>,
    name: &str,
    key: &str,
) -> Result<(), String> {
    let (dir, _) = open_dir_in(user_root, bundled_root, name)?;
    let m = manifest(&dir, Some(name))?;
    if !m.access.secrets {
        return Err("Extension does not declare [access].secrets = true".into());
    }
    let def = m
        .setting
        .iter()
        .find(|s| s.key == key && s.kind == "secret")
        .ok_or_else(|| format!("Unknown secret setting `{key}`"))?;
    let _ = def;
    Ok(())
}

/// Read all declared `type = "secret"` setting keys from `<user_root>/<name>/extension.toml`.
pub(super) fn secret_setting_keys(user_root: &Path, name: &str) -> Vec<String> {
    let Ok(dir) = open_dir(user_root, name) else {
        return Vec::new();
    };
    let Ok(m) = manifest(&dir, Some(name)) else {
        return Vec::new();
    };
    m.setting
        .into_iter()
        .filter(|s| s.kind == "secret")
        .map(|s| s.key)
        .collect()
}

fn exists_in_bundled(bundled_root: Option<&Path>, name: &str) -> bool {
    bundled_root.is_some_and(|root| open_dir(root, name).is_ok())
}

/// Verify `<user_root>/<name>` exists and is a real, non-symlinked directory.
/// Refuses bundled-only extensions without touching the app bundle.
pub(super) fn check_removable_dir_in(
    user_root: &Path,
    bundled_root: Option<&Path>,
    name: &str,
) -> Result<Dir, String> {
    if !slug(name) {
        return Err("Invalid extension name".into());
    }
    let root = match Dir::open_ambient_dir(user_root, ambient_authority()) {
        Ok(dir) => dir,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if exists_in_bundled(bundled_root, name) {
                return Err("Built-in extensions cannot be removed; disable it instead".into());
            }
            return Err("Extension folder unavailable".into());
        }
        Err(e) => return Err(e.to_string()),
    };
    let meta = match root.symlink_metadata(name) {
        Ok(meta) => meta,
        Err(_) => {
            if exists_in_bundled(bundled_root, name) {
                return Err("Built-in extensions cannot be removed; disable it instead".into());
            }
            return Err("Extension folder unavailable".into());
        }
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err("Refusing to remove non-directory or symlinked extension folder".into());
    }
    Ok(root)
}

/// Verify `<root>/<name>` exists and is a real, non-symlinked directory.
pub(super) fn check_removable_dir(root: &Path, name: &str) -> Result<Dir, String> {
    check_removable_dir_in(root, bundled_root().as_deref(), name)
}

/// Safely remove only `<user_root>/<name>`, refusing invalid slugs, symlinks,
/// and bundled-only extensions.
pub(super) fn remove_dir_in(
    user_root: &Path,
    bundled_root: Option<&Path>,
    name: &str,
) -> Result<(), String> {
    let root = check_removable_dir_in(user_root, bundled_root, name)?;
    root.remove_dir_all(name).map_err(|e| e.to_string())
}

/// Safely remove only `<root>/<name>`, refusing invalid slugs, symlinks,
/// and bundled-only extensions.
pub(super) fn remove_dir(root: &Path, name: &str) -> Result<(), String> {
    remove_dir_in(root, bundled_root().as_deref(), name)
}

pub(super) type StateLookup<'a> = &'a dyn Fn(&str) -> Option<(bool, Option<String>)>;

pub(super) struct ListContext<'a> {
    pub approved: &'a dyn Fn(&str, &Access) -> bool,
    pub state: StateLookup<'a>,
    pub settings: &'a dyn Fn(&str) -> BTreeMap<String, JsonValue>,
    pub has_secret: &'a dyn Fn(&str, &str) -> bool,
}

fn resolve_install_and_source(
    name: &str,
    bundled: bool,
    default_enabled: bool,
    bundled_root: Option<&Path>,
    db_state: Option<(bool, Option<String>)>,
) -> (bool, bool, String, bool, Option<String>) {
    let (installed, enabled_persisted, db_source) = match db_state {
        Some((en, src)) => (true, en, src),
        None if bundled => (default_enabled, default_enabled, None),
        None => (true, true, None),
    };
    let source = if bundled {
        "bundled".to_owned()
    } else if db_source.as_deref().is_some_and(|s| s.starts_with("git:")) {
        "git".to_owned()
    } else if db_source
        .as_deref()
        .is_some_and(|s| s.starts_with("local:"))
    {
        "local".to_owned()
    } else {
        "user".to_owned()
    };
    let can_update = !bundled
        && (db_source
            .as_deref()
            .is_some_and(|s| s.starts_with("git:") || s.starts_with("local:"))
            || exists_in_bundled(bundled_root, name));
    (installed, enabled_persisted, source, can_update, db_source)
}

fn is_effective_approved(
    name: &str,
    bundled: bool,
    access: &Access,
    db_source: Option<&str>,
    approved_check: &dyn Fn(&str, &Access) -> bool,
) -> bool {
    if access.is_empty() {
        return true;
    }
    if bundled {
        if db_source == Some("bundled:revoked") {
            return approved_check(name, access);
        }
        return true;
    }
    // A user override replacing a previously auto-approved bundled extension
    // must be explicitly approved again before gaining [access].
    if matches!(db_source, Some("bundled") | Some("bundled:revoked")) {
        return false;
    }
    approved_check(name, access)
}

fn info(
    name: &str,
    dir: &Dir,
    bundled: bool,
    bundled_root: Option<&Path>,
    ctx: &ListContext<'_>,
) -> ExtensionInfo {
    let current = status(name);
    let db_state = (ctx.state)(name);
    let mut row = ExtensionInfo {
        name: name.into(),
        title: name.into(),
        bundled,
        source: if bundled { "bundled" } else { "user" }.into(),
        running: current.running(),
        active_views: current.active_views,
        last_used_ms: current.last_used_ms,
        calls: current.calls,
        heap_limit_mb: super::EXTENSION_HEAP_LIMIT_MB,
        logs: current.logs.iter().cloned().collect(),
        ..Default::default()
    };
    match manifest(dir, Some(name)) {
        Ok(manifest) => {
            let (installed, enabled_persisted, source, can_update, db_source) =
                resolve_install_and_source(
                    name,
                    bundled,
                    manifest.default_enabled,
                    bundled_root,
                    db_state,
                );
            let approved = is_effective_approved(
                name,
                bundled,
                &manifest.access,
                db_source.as_deref(),
                ctx.approved,
            );
            row.installed = installed;
            row.source = source;
            row.can_update = can_update;
            row.approved = approved;
            row.permissions = manifest.access.describe();
            row.enabled = approved && !super::is_disabled_with(name, enabled_persisted);
            row.error = current.error;
            row.title = manifest.title;
            row.version = manifest
                .version
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty());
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
                    row.island.push(route.clone());
                }
                row.widgets.push(ExtensionWidgetInfo {
                    id: route,
                    title: widget.title.unwrap_or_else(|| widget.id.clone()),
                    surfaces: widget.surfaces,
                    launcher_span: u32::from(widget.launcher_span.unwrap_or(6)),
                    island_size: widget.island_size.unwrap_or_else(|| "half".into()),
                });
            }
            let stored_settings = if manifest.setting.is_empty() {
                BTreeMap::new()
            } else {
                (ctx.settings)(name)
            };
            row.settings = manifest
                .setting
                .into_iter()
                .map(|setting| {
                    let is_secret = setting.kind == "secret";
                    let default_value = if is_secret {
                        JsonValue::Null
                    } else {
                        setting.default.unwrap_or(JsonValue::Null)
                    };
                    let value = if is_secret {
                        JsonValue::Null
                    } else {
                        stored_settings
                            .get(&setting.key)
                            .cloned()
                            .unwrap_or_else(|| default_value.clone())
                    };
                    let has_secret = if is_secret {
                        (ctx.has_secret)(name, &setting.key)
                    } else {
                        false
                    };
                    ExtensionSettingInfo {
                        key: setting.key,
                        title: setting.title,
                        kind: setting.kind,
                        description: setting.description,
                        options: setting.options,
                        placeholder: setting.placeholder,
                        default_value,
                        value,
                        has_secret,
                    }
                })
                .collect();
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

pub(super) fn list_with_ctx(
    user_root: &Path,
    bundled_root: Option<&Path>,
    ctx: &ListContext<'_>,
) -> Vec<ExtensionInfo> {
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    if let Err(error) = scan(user_root, false, bundled_root, &mut seen, &mut rows, ctx) {
        rows.push(ExtensionInfo {
            title: "Extensions folder".into(),
            error: Some(error.to_string()),
            ..Default::default()
        });
    }
    if let Some(bundled) = bundled_root
        && let Err(error) = scan(bundled, true, bundled_root, &mut seen, &mut rows, ctx)
    {
        rows.push(ExtensionInfo {
            title: "Bundled extensions folder".into(),
            bundled: true,
            source: "bundled".into(),
            error: Some(error.to_string()),
            ..Default::default()
        });
    }
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    rows
}

#[cfg(test)]
pub(super) fn list_in(
    user_root: &Path,
    bundled_root: Option<&Path>,
    approved_check: impl Fn(&str, &Access) -> bool,
) -> Vec<ExtensionInfo> {
    let state = |_: &str| None;
    let settings = |_: &str| BTreeMap::new();
    let has_secret = |_: &str, _: &str| false;
    let ctx = ListContext {
        approved: &approved_check,
        state: &state,
        settings: &settings,
        has_secret: &has_secret,
    };
    list_with_ctx(user_root, bundled_root, &ctx)
}

#[cfg(test)]
pub(super) fn list_with(
    path: &Path,
    approved_check: impl Fn(&str, &Access) -> bool,
) -> Vec<ExtensionInfo> {
    list_in(path, None, approved_check)
}

// A broken configuration must not prevent the palette or built-in commands
// from starting. Return the error in Manage Extensions, not to Bip.start.
pub(super) fn list(path: &Path) -> Vec<ExtensionInfo> {
    let approved = |name: &str, access: &Access| {
        crate::kernel()
            .and_then(|k| bip_core::extensions::is_approved(&k.state_db, &k.platform, name, access))
            .unwrap_or(false)
    };
    let state = |name: &str| {
        crate::kernel()
            .ok()
            .and_then(|k| bip_core::extensions::get_state(&k.state_db, name).ok().flatten())
    };
    let settings = |name: &str| {
        crate::kernel()
            .ok()
            .and_then(|k| bip_core::extensions::list_settings(&k.state_db, name).ok())
            .unwrap_or_default()
    };
    let has_secret = |name: &str, key: &str| {
        let cache_key = (name.to_owned(), key.to_owned());
        if let Some(&present) = crate::lock_mutex(&SECRET_PRESENCE_CACHE).get(&cache_key) {
            return present;
        }
        let present = crate::kernel()
            .ok()
            .and_then(|k| {
                let service = bip_core::extensions::secret_service_for(&k.data, name);
                k.platform.secret_get(&service, key).ok().flatten()
            })
            .is_some();
        crate::lock_mutex(&SECRET_PRESENCE_CACHE).insert(cache_key, present);
        present
    };
    let ctx = ListContext {
        approved: &approved,
        state: &state,
        settings: &settings,
        has_secret: &has_secret,
    };
    list_with_ctx(path, bundled_root().as_deref(), &ctx)
}

fn scan(
    path: &Path,
    bundled: bool,
    bundled_root: Option<&Path>,
    seen: &mut HashSet<String>,
    rows: &mut Vec<ExtensionInfo>,
    ctx: &ListContext<'_>,
) -> std::io::Result<()> {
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
            if !seen.insert(name.to_owned()) {
                continue;
            }
            rows.push(match entry.open_dir() {
                Ok(dir) => info(name, &dir, bundled, bundled_root, ctx),
                Err(error) => ExtensionInfo {
                    name: name.into(),
                    title: name.into(),
                    bundled,
                    source: if bundled { "bundled" } else { "user" }.into(),
                    error: Some(error.to_string()),
                    ..Default::default()
                },
            });
        }
    }
    Ok(())
}

pub(super) fn source_with_state(
    user_root: &Path,
    bundled_root: Option<&Path>,
    name: &str,
    id: &str,
    surface: &str,
    approved_check: impl Fn(&str, &Access) -> bool,
    state_lookup: impl Fn(&str) -> Option<(bool, Option<String>)>,
) -> Result<(Vec<modules::Module>, Access, bool, SurfaceMeta), String> {
    if !slug(name) || !slug(id) {
        return Err("Extension unavailable".into());
    }
    let (dir, is_bundled) = open_dir_in(user_root, bundled_root, name)?;
    let manifest = manifest(&dir, Some(name))?;
    let db_state = state_lookup(name);
    let (_, enabled_persisted, _, _, db_source) = resolve_install_and_source(
        name,
        is_bundled,
        manifest.default_enabled,
        bundled_root,
        db_state,
    );
    if super::is_disabled_with(name, enabled_persisted) {
        return Err("Extension unavailable".into());
    }
    if !is_effective_approved(
        name,
        is_bundled,
        &manifest.access,
        db_source.as_deref(),
        &approved_check,
    ) {
        return Err("Extension permissions require approval in Manage Extensions".into());
    }
    let (entry, surface_meta) = match surface {
        "search" if id == "search" => (
            manifest.search.ok_or("Unknown search provider")?.entry,
            SurfaceMeta::view(),
        ),
        "background" => (
            manifest
                .background
                .get(id.parse::<usize>().map_err(|_| "Invalid task id")?)
                .ok_or("Unknown background task")?
                .entry
                .clone(),
            SurfaceMeta::view(),
        ),
        "ext" | "action" => {
            let mode = if surface == "ext" { "view" } else { "action" };
            let entry = manifest
                .command
                .into_iter()
                .find(|c| c.id == id && c.mode == mode)
                .ok_or("Unknown extension command")?
                .entry;
            (entry, SurfaceMeta::view())
        }
        "launcher" => {
            let widget = manifest
                .widget
                .into_iter()
                .find(|w| w.id == id && w.surfaces.iter().any(|s| s == "launcher"))
                .ok_or("Widget unavailable on this surface")?;
            let entry = widget
                .entry_for("launcher")
                .ok_or("Widget unavailable on this surface")?
                .to_owned();
            (
                entry,
                SurfaceMeta {
                    kind: "launcher",
                    size: "compact".into(),
                },
            )
        }
        "island" => {
            let widget = manifest
                .widget
                .into_iter()
                .find(|w| w.id == id && w.surfaces.iter().any(|s| s == "island"))
                .ok_or("Widget unavailable on this surface")?;
            let entry = widget
                .entry_for("island")
                .ok_or("Widget unavailable on this surface")?
                .to_owned();
            let size = widget.island_size.unwrap_or_else(|| "half".into());
            (
                entry,
                SurfaceMeta {
                    kind: "island",
                    size,
                },
            )
        }
        _ => return Err("Widget unavailable on this surface".into()),
    };
    let source = read(&dir, &entry)?;
    let modules = modules::load(Some(dir), entry, source)?;
    Ok((modules, manifest.access, is_bundled, surface_meta))
}

#[cfg(test)]
pub(super) fn source_in(
    user_root: &Path,
    bundled_root: Option<&Path>,
    name: &str,
    id: &str,
    surface: &str,
    approved_check: impl Fn(&str, &Access) -> bool,
) -> Result<(Vec<modules::Module>, Access, bool, SurfaceMeta), String> {
    source_with_state(
        user_root,
        bundled_root,
        name,
        id,
        surface,
        approved_check,
        |_| None,
    )
}

#[cfg(test)]
pub(super) fn source_with(
    root: &Path,
    name: &str,
    id: &str,
    surface: &str,
    approved_check: impl Fn(&str, &Access) -> bool,
) -> Result<(Vec<modules::Module>, Access, bool, SurfaceMeta), String> {
    source_in(root, None, name, id, surface, approved_check)
}

pub(super) fn source(
    root: &Path,
    name: &str,
    id: &str,
    surface: &str,
) -> Result<(Vec<modules::Module>, Access, bool, SurfaceMeta), String> {
    source_with_state(
        root,
        bundled_root().as_deref(),
        name,
        id,
        surface,
        |name, access| {
            crate::kernel()
                .and_then(|k| {
                    bip_core::extensions::is_approved(&k.state_db, &k.platform, name, access)
                })
                .unwrap_or(false)
        },
        |name| {
            crate::kernel()
                .ok()
                .and_then(|k| bip_core::extensions::get_state(&k.state_db, name).ok().flatten())
        },
    )
}

// --- Verify, Install & Update ---

fn verify_open_dir(dir: &Dir, expected_name: Option<&str>) -> ExtensionVerifyResult {
    let m = match manifest(dir, expected_name) {
        Ok(m) => m,
        Err(error) => {
            return ExtensionVerifyResult {
                ok: false,
                error: Some(error),
                ..Default::default()
            };
        }
    };
    let name = Some(m.name.clone());
    let title = Some(m.title.clone());
    let permissions = m.access.describe();

    let mut entry_paths: Vec<(String, SurfaceMeta)> = Vec::new();
    let mut seen_paths = HashSet::new();
    let mut push_entry = |entry: String, surface: SurfaceMeta| {
        if seen_paths.insert(entry.clone()) {
            entry_paths.push((entry, surface));
        }
    };

    for cmd in &m.command {
        push_entry(cmd.entry.clone(), SurfaceMeta::view());
    }
    for widget in &m.widget {
        for surface in &widget.surfaces {
            if let Some(entry) = widget.entry_for(surface) {
                let meta = if surface == "island" {
                    SurfaceMeta {
                        kind: "island",
                        size: widget.island_size.clone().unwrap_or_else(|| "half".into()),
                    }
                } else {
                    SurfaceMeta {
                        kind: "launcher",
                        size: "compact".into(),
                    }
                };
                push_entry(entry.to_owned(), meta);
            }
        }
    }
    if let Some(ref search) = m.search {
        push_entry(search.entry.clone(), SurfaceMeta::view());
    }
    for bg in &m.background {
        push_entry(bg.entry.clone(), SurfaceMeta::view());
    }

    let mut compiled = 0u32;
    for (entry, meta) in entry_paths {
        let cloned = match dir.try_clone() {
            Ok(d) => d,
            Err(e) => {
                return ExtensionVerifyResult {
                    ok: false,
                    name,
                    title,
                    permissions,
                    entries: compiled,
                    error: Some(e.to_string()),
                };
            }
        };
        let src = match read(dir, &entry) {
            Ok(s) => s,
            Err(e) => {
                return ExtensionVerifyResult {
                    ok: false,
                    name,
                    title,
                    permissions,
                    entries: compiled,
                    error: Some(e),
                };
            }
        };
        let mods = match modules::load(Some(cloned), entry, src) {
            Ok(mods) => mods,
            Err(e) => {
                return ExtensionVerifyResult {
                    ok: false,
                    name,
                    title,
                    permissions,
                    entries: compiled,
                    error: Some(e),
                };
            }
        };
        if let Err(e) = runtime::compile_surface(&mods, &m.access, &meta) {
            return ExtensionVerifyResult {
                ok: false,
                name,
                title,
                permissions,
                entries: compiled,
                error: Some(e),
            };
        }
        compiled += 1;
    }

    ExtensionVerifyResult {
        ok: true,
        name,
        title,
        permissions,
        entries: compiled,
        error: None,
    }
}

pub(super) fn verify_dir(path: &Path) -> ExtensionVerifyResult {
    verify_dir_named(path, None)
}

fn verify_dir_named(path: &Path, expected_name: Option<&str>) -> ExtensionVerifyResult {
    let dir = match Dir::open_ambient_dir(path, ambient_authority()) {
        Ok(d) => d,
        Err(e) => {
            return ExtensionVerifyResult {
                ok: false,
                error: Some(format!("Unable to open extension folder: {e}")),
                ..Default::default()
            };
        }
    };
    verify_open_dir(&dir, expected_name)
}

pub(super) fn verify_installed(
    user_root: &Path,
    bundled_root: Option<&Path>,
    name: &str,
) -> ExtensionVerifyResult {
    if !slug(name) {
        return ExtensionVerifyResult {
            ok: false,
            error: Some("Invalid extension name".into()),
            ..Default::default()
        };
    }
    match open_dir_in(user_root, bundled_root, name) {
        Ok((dir, _)) => verify_open_dir(&dir, Some(name)),
        Err(e) => ExtensionVerifyResult {
            ok: false,
            error: Some(e),
            ..Default::default()
        },
    }
}

fn expand_tilde(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Expected a non-empty path".into());
    }
    bip_platform::util::expand_tilde(trimmed)
}

pub(super) fn verify_target(
    user_root: &Path,
    bundled_root: Option<&Path>,
    target: &str,
) -> ExtensionVerifyResult {
    let trimmed = target.trim();
    if slug(trimmed) && open_dir_in(user_root, bundled_root, trimmed).is_ok() {
        return verify_installed(user_root, bundled_root, trimmed);
    }
    match expand_tilde(trimmed) {
        Ok(path) => verify_dir(&path),
        Err(e) => ExtensionVerifyResult {
            ok: false,
            error: Some(e),
            ..Default::default()
        },
    }
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn create_in(parent: &Path, prefix: &str) -> Result<Self, String> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let pid = std::process::id();
        for _ in 0..32 {
            let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(".tmp-{prefix}-{pid}-{seq}"));
            match fs::create_dir(&candidate) {
                Ok(()) => return Ok(Self(candidate)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.to_string()),
            }
        }
        Err("Unable to allocate staging directory".into())
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn disarm(self) -> PathBuf {
        let path = self.0.clone();
        std::mem::forget(self);
        path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    let is_cgnat = a == 100 && (b & 0xc0) == 64;
    !ip.is_loopback()
        && !ip.is_private()
        && !ip.is_link_local()
        && !ip.is_unspecified()
        && !ip.is_broadcast()
        && !ip.is_multicast()
        && !is_cgnat
}

fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_ipv4(v4);
    }
    let seg0 = ip.segments()[0];
    let is_unique_local = (seg0 & 0xfe00) == 0xfc00;
    let is_link_local = (seg0 & 0xffc0) == 0xfe80;
    !ip.is_loopback()
        && !ip.is_unspecified()
        && !ip.is_multicast()
        && !is_unique_local
        && !is_link_local
}

pub(super) fn validate_git_url(url: &str) -> Result<&str, String> {
    if url.len() > 1024 || !bip_platform::util::valid_https_url(url) {
        return Err("Git source must be a valid https:// URL".into());
    }
    let rest = &url["https://".len()..];
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((v6, _)) = after_open.split_once(']') else {
            return Err("Git source must include a valid hostname".into());
        };
        let ip: Ipv6Addr = v6
            .parse()
            .map_err(|_| "Git source must include a valid IPv6 address".to_string())?;
        if !is_public_ipv6(ip) {
            return Err("Git source must use a public host".into());
        }
        return Ok(url);
    } else {
        match authority.split_once(':') {
            Some((h, _)) => h,
            None => authority,
        }
    };
    let lower = host.to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") || !lower.contains('.') {
        return Err("Git source must use a public host".into());
    }
    if let Ok(ip) = lower.parse::<IpAddr>() {
        let public = match ip {
            IpAddr::V4(v4) => is_public_ipv4(v4),
            IpAddr::V6(v6) => is_public_ipv6(v6),
        };
        if !public {
            return Err("Git source must use a public host".into());
        }
    }
    Ok(url)
}

fn drain_capped(mut reader: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut captured = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if captured.len() < GIT_OUTPUT_CAP {
                        let take = n.min(GIT_OUTPUT_CAP - captured.len());
                        captured.extend_from_slice(&buf[..take]);
                    }
                }
            }
        }
        captured
    })
}

fn git_clone_into(url: &str, dest: &Path) -> Result<(), String> {
    let mut child = ProcessCommand::new("git")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "protocol.file.allow=never",
            "-c",
            "core.fsmonitor=false",
            "clone",
            "--depth",
            "1",
            "--no-recurse-submodules",
            "--",
            url,
        ])
        .arg(dest)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to start git: {e}"))?;

    let stdout_handle = child.stdout.take().map(drain_capped);
    let stderr_handle = child.stderr.take().map(drain_capped);

    let deadline = Instant::now() + GIT_CLONE_TIMEOUT;
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => {
                if let Some(h) = stdout_handle {
                    let _ = h.join();
                }
                let stderr_bytes = stderr_handle
                    .and_then(|h| h.join().ok())
                    .unwrap_or_default();
                if status.success() {
                    return Ok(());
                }
                let stderr = String::from_utf8_lossy(&stderr_bytes);
                let msg = stderr.trim();
                return Err(if msg.is_empty() {
                    format!("git clone exited with status {status}")
                } else {
                    format!("git clone failed: {msg}")
                });
            }
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(h) = stdout_handle {
                    let _ = h.join();
                }
                if let Some(h) = stderr_handle {
                    let _ = h.join();
                }
                return Err("git clone timed out".into());
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct CopyLimits {
    pub max_depth: usize,
    pub max_files: usize,
    pub max_bytes: u64,
}

const DEFAULT_COPY_LIMITS: CopyLimits = CopyLimits {
    max_depth: INSTALL_MAX_DEPTH,
    max_files: INSTALL_MAX_FILES,
    max_bytes: INSTALL_MAX_BYTES,
};

pub(super) fn copy_dir_bounded_with(
    src: &Path,
    dst: &Path,
    depth: usize,
    limits: CopyLimits,
    files: &mut usize,
    bytes: &mut u64,
) -> Result<(), String> {
    if depth > limits.max_depth {
        return Err("Extension directory nesting exceeds limit".into());
    }
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let file_name = entry.file_name();
        if file_name == ".git" || file_name == ".DS_Store" {
            continue;
        }
        let ft = entry.file_type().map_err(|e| e.to_string())?;
        if ft.is_symlink() {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&file_name);
        if ft.is_dir() {
            copy_dir_bounded_with(&from, &to, depth + 1, limits, files, bytes)?;
        } else if ft.is_file() {
            let meta = entry.metadata().map_err(|e| e.to_string())?;
            *files += 1;
            if *files > limits.max_files {
                return Err(format!("Extension exceeds {} files limit", limits.max_files));
            }
            *bytes = bytes.saturating_add(meta.len());
            if *bytes > limits.max_bytes {
                return Err("Extension exceeds 8 MiB size limit".into());
            }
            fs::copy(&from, &to).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub(super) fn copy_dir_bounded(
    src: &Path,
    dst: &Path,
    depth: usize,
    files: &mut usize,
    bytes: &mut u64,
) -> Result<(), String> {
    copy_dir_bounded_with(src, dst, depth, DEFAULT_COPY_LIMITS, files, bytes)
}

fn swap_staged_into(user_root: &Path, name: &str, staged: TempDirGuard) -> Result<(), String> {
    let target = user_root.join(name);
    let mut backup: Option<PathBuf> = None;

    if let Ok(meta) = fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err("Refusing to overwrite symlinked or non-directory extension".into());
        }
        let backup_guard = TempDirGuard::create_in(user_root, "backup")?;
        let backup_path = backup_guard.disarm();
        let _ = fs::remove_dir(&backup_path);
        fs::rename(&target, &backup_path).map_err(|e| e.to_string())?;
        backup = Some(backup_path);
    }

    let staged_path = staged.path().to_path_buf();
    if let Err(err) = fs::rename(&staged_path, &target) {
        if let Some(ref b) = backup {
            let _ = fs::rename(b, &target);
        }
        return Err(err.to_string());
    }
    let _ = staged.disarm();
    if let Some(b) = backup {
        let _ = fs::remove_dir_all(b);
    }
    Ok(())
}

fn maybe_revoke_on_replace(
    user_root: &Path,
    bundled_root: Option<&Path>,
    db: &StateDb,
    platform: &impl Commands,
    name: &str,
    new_access: &Access,
) -> Result<(), String> {
    let prev = read_access_with_bundled(user_root, bundled_root, name).ok();
    match prev {
        Some((_, true)) => {
            // Replacing a bundled extension with a user copy must require explicit approval.
            bip_core::extensions::revoke(db, name)?;
        }
        Some((old_access, false))
            if old_access.digest(platform) != new_access.digest(platform) =>
        {
            bip_core::extensions::revoke(db, name)?;
        }
        Some((_, false)) | None => {}
    }
    Ok(())
}

fn stage_git(
    user_root: &Path,
    url: &str,
    expected_name: Option<&str>,
) -> Result<(String, Access, TempDirGuard), String> {
    let url = validate_git_url(url)?;
    let raw_clone = TempDirGuard::create_in(user_root, "git-raw")?;
    // `git clone` needs the target directory to be empty or absent; raw_clone is empty.
    git_clone_into(url, raw_clone.path())?;
    let staging = TempDirGuard::create_in(user_root, "git")?;
    let mut files = 0usize;
    let mut bytes = 0u64;
    // Copy through copy_dir_bounded to enforce file/byte/depth caps and strip symlinks + .git.
    copy_dir_bounded(raw_clone.path(), staging.path(), 0, &mut files, &mut bytes)?;
    drop(raw_clone);
    let verification = verify_dir_named(staging.path(), expected_name);
    if !verification.ok {
        return Err(verification
            .error
            .unwrap_or_else(|| "Extension verification failed".into()));
    }
    let name = verification
        .name
        .ok_or_else(|| "Extension manifest missing name".to_string())?;
    let dir = Dir::open_ambient_dir(staging.path(), ambient_authority()).map_err(|e| e.to_string())?;
    let access = manifest(&dir, Some(&name))?.access;
    Ok((name, access, staging))
}

fn stage_local(
    user_root: &Path,
    raw_path: &str,
    expected_name: Option<&str>,
) -> Result<(String, PathBuf, Access, TempDirGuard), String> {
    let expanded = expand_tilde(raw_path)?;
    let canonical = fs::canonicalize(&expanded)
        .map_err(|e| format!("{}: {e}", expanded.display()))?;
    if !canonical.is_dir() || !canonical.join("extension.toml").is_file() {
        return Err("Expected a directory containing extension.toml".into());
    }
    let pre = verify_dir_named(&canonical, expected_name);
    if !pre.ok {
        return Err(pre
            .error
            .unwrap_or_else(|| "Extension verification failed".into()));
    }
    let name = pre
        .name
        .ok_or_else(|| "Extension manifest missing name".to_string())?;
    let staging = TempDirGuard::create_in(user_root, "local")?;
    let mut files = 0usize;
    let mut bytes = 0u64;
    copy_dir_bounded(&canonical, staging.path(), 0, &mut files, &mut bytes)?;
    let post = verify_dir_named(staging.path(), Some(&name));
    if !post.ok {
        return Err(post
            .error
            .unwrap_or_else(|| "Staged extension verification failed".into()));
    }
    let dir = Dir::open_ambient_dir(staging.path(), ambient_authority()).map_err(|e| e.to_string())?;
    let access = manifest(&dir, Some(&name))?.access;
    Ok((name, canonical, access, staging))
}

pub(super) fn install_in(
    user_root: &Path,
    bundled_root: Option<&Path>,
    db: &StateDb,
    platform: &impl Commands,
    source: &str,
) -> Result<String, String> {
    let trimmed = source.trim();
    if let Some(name) = trimmed.strip_prefix("bundled:") {
        if !slug(name) {
            return Err("Invalid bundled extension name".into());
        }
        let Some(bundled) = bundled_root else {
            return Err("Bundled extensions directory unavailable".into());
        };
        let dir = open_dir(bundled, name)
            .map_err(|_| format!("Bundled extension `{name}` not found"))?;
        let res = verify_open_dir(&dir, Some(name));
        if !res.ok {
            return Err(res
                .error
                .unwrap_or_else(|| "Bundled extension failed verification".into()));
        }
        bip_core::extensions::set_enabled(db, name, true)?;
        bip_core::extensions::set_source(db, name, Some("bundled"))?;
        return Ok(name.to_owned());
    }

    if trimmed.starts_with("https://") {
        let (name, new_access, staging) = stage_git(user_root, trimmed, None)?;
        maybe_revoke_on_replace(user_root, bundled_root, db, platform, &name, &new_access)?;
        swap_staged_into(user_root, &name, staging)?;
        bip_core::extensions::set_enabled(db, &name, true)?;
        bip_core::extensions::set_source(db, &name, Some(&format!("git:{trimmed}")))?;
        return Ok(name);
    }

    let (name, canonical, new_access, staging) = stage_local(user_root, trimmed, None)?;
    maybe_revoke_on_replace(user_root, bundled_root, db, platform, &name, &new_access)?;
    swap_staged_into(user_root, &name, staging)?;
    bip_core::extensions::set_enabled(db, &name, true)?;
    bip_core::extensions::set_source(
        db,
        &name,
        Some(&format!("local:{}", canonical.display())),
    )?;
    Ok(name)
}

pub(super) fn update_in(
    user_root: &Path,
    bundled_root: Option<&Path>,
    db: &StateDb,
    platform: &impl Commands,
    name: &str,
) -> Result<(), String> {
    if !slug(name) {
        return Err("Invalid extension name".into());
    }
    let db_source = bip_core::extensions::get_state(db, name)?
        .and_then(|(_, src)| src);

    if let Some(url) = db_source.as_deref().and_then(|s| s.strip_prefix("git:")) {
        let (_, new_access, staging) = stage_git(user_root, url, Some(name))?;
        maybe_revoke_on_replace(user_root, bundled_root, db, platform, name, &new_access)?;
        swap_staged_into(user_root, name, staging)?;
        bip_core::extensions::set_source(db, name, Some(&format!("git:{url}")))?;
        return Ok(());
    }

    if let Some(local_path) = db_source.as_deref().and_then(|s| s.strip_prefix("local:")) {
        let (_, canonical, new_access, staging) = stage_local(user_root, local_path, Some(name))?;
        maybe_revoke_on_replace(user_root, bundled_root, db, platform, name, &new_access)?;
        swap_staged_into(user_root, name, staging)?;
        bip_core::extensions::set_source(
            db,
            name,
            Some(&format!("local:{}", canonical.display())),
        )?;
        return Ok(());
    }

    // User override of a bundled extension: verify bundled copy and remove user override.
    if open_dir(user_root, name).is_ok() && exists_in_bundled(bundled_root, name) {
        let bundled = bundled_root.unwrap();
        let dir = open_dir(bundled, name)?;
        let res = verify_open_dir(&dir, Some(name));
        if !res.ok {
            return Err(res
                .error
                .unwrap_or_else(|| "Bundled extension failed verification".into()));
        }
        remove_dir_in(user_root, bundled_root, name)?;
        bip_core::extensions::revoke(db, name)?;
        bip_core::extensions::set_source(db, name, Some("bundled"))?;
        return Ok(());
    }

    Err("Extension does not have an update source".into())
}
