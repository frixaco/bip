//! Shared entry point for catalog selections and hotkeys. Never take a script
//! path from a view: resolve a fresh catalog row first and pass its target here.
use crate::{Row, config::Settings, store::StateDb};
use bip_platform::commands::{Commands, OpenWith, SYSTEM_ACTIONS, Script};
use rusqlite::OptionalExtension;
use serde_json::json;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

#[cfg(test)]
mod tests;

const MAX_ICON_LEN: usize = 256;
const ICON_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "svg", "icns", "gif", "ico"];

struct Header {
    title: String,
    icon: Option<String>,
    mode: &'static str,
    cwd: Option<String>,
    arguments: Vec<String>,
    inherit: bool,
    timeout: Duration,
}

fn has_image_extension(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
        ICON_EXTENSIONS
            .iter()
            .any(|allowed| ext.eq_ignore_ascii_case(allowed))
    })
}

fn looks_like_path(value: &str) -> bool {
    value.starts_with('/')
        || value.starts_with('.')
        || value.starts_with('~')
        || value.contains('/')
        || value.contains('\\')
        || has_image_extension(Path::new(value))
}

fn validate_icon(raw: &str, script_dir: Option<&Path>) -> Option<String> {
    if raw.is_empty() || raw.len() > MAX_ICON_LEN || raw.chars().any(char::is_control) {
        return None;
    }
    if raw.contains("://") {
        return None;
    }
    if looks_like_path(raw) {
        if raw.contains('\\') || raw.starts_with('~') {
            return None;
        }
        let path = Path::new(raw);
        if path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return None;
        }
        if !has_image_extension(path) {
            return None;
        }
        let dir = script_dir?;
        let canon_dir = fs::canonicalize(dir).ok()?;
        let candidate = if path.is_absolute() {
            path.to_path_buf()
        } else {
            dir.join(path)
        };
        let canon_candidate = fs::canonicalize(&candidate).ok()?;
        if !canon_candidate.starts_with(&canon_dir) || !canon_candidate.is_file() {
            return None;
        }
        return canon_candidate.to_str().map(str::to_owned);
    }
    if emojis::get(raw).is_some() {
        return Some(raw.to_owned());
    }
    if !raw.is_ascii()
        && raw.len() <= 32
        && !raw.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Some(raw.to_owned());
    }
    if raw.len() <= 64
        && !raw.starts_with('.')
        && !raw.ends_with('.')
        && !raw.contains("..")
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Some(raw.to_owned());
    }
    None
}

fn header(bytes: &[u8], script_dir: Option<&Path>) -> Option<Header> {
    let mut h = Header {
        title: String::new(),
        icon: None,
        mode: "silent",
        cwd: None,
        arguments: vec![],
        inherit: false,
        timeout: Duration::from_secs(30),
    };
    for line in bytes.split(|&b| b == b'\n') {
        let raw_line = std::str::from_utf8(line).ok()?;
        let line = raw_line.trim_end_matches('\r').trim_start();
        if line.is_empty() || line.eq_ignore_ascii_case("@echo off") {
            continue;
        }
        let comment = if let Some(rest) = line.strip_prefix('#') {
            rest
        } else if let Some(rest) = line.strip_prefix("::") {
            rest
        } else if line.len() >= 4
            && line[..3].eq_ignore_ascii_case("rem")
            && line.as_bytes()[3].is_ascii_whitespace()
        {
            &line[4..]
        } else {
            break;
        };
        let Some(field) = comment.trim_start().strip_prefix("bip.") else {
            continue;
        };
        let (name, value) = match field.split_once('=') {
            Some((n, v)) if !n.trim().contains(char::is_whitespace) => (n.trim(), v.trim_start()),
            _ => {
                let rest = field.strip_prefix("icon")?;
                if !rest.starts_with(char::is_whitespace) {
                    return None;
                }
                ("icon", rest.trim_start())
            }
        };
        let value = value.trim_end_matches([' ', '\t']);
        if value.is_empty() {
            return None;
        }
        let scalar = value
            .split_once(" #")
            .map_or(value, |(v, _)| v.trim_end_matches([' ', '\t']));
        match name {
            "title" => h.title = value.trim().into(),
            "icon" => h.icon = Some(validate_icon(scalar, script_dir)?),
            "cwd" => {
                let raw = value.trim();
                if raw.contains('\0') || raw.contains('\n') || raw.contains('\r') {
                    return None;
                }
                h.cwd = Some(raw.into());
            }
            "argument" if h.arguments.len() < 3 => h.arguments.push(value.trim().into()),
            "argument" => return None,
            "mode" => {
                h.mode = match scalar {
                    "hud" => "hud",
                    "output" => "output",
                    "silent" => "silent",
                    _ => return None,
                }
            }
            "inherit_permissions" => h.inherit = scalar.parse().ok()?,
            "timeout" => {
                let seconds = scalar.strip_suffix('s').unwrap_or(scalar).parse().ok()?;
                if !(1..=3600).contains(&seconds) {
                    return None;
                }
                h.timeout = Duration::from_secs(seconds);
            }
            _ => {}
        }
    }
    (!h.title.is_empty()).then_some(h)
}

pub fn system_rows() -> Vec<Row> {
    SYSTEM_ACTIONS
        .iter()
        .map(|&(id, label)| Row {
            id: format!("system:{id}"),
            label: label.into(),
            kind: "System Action",
            group: "Results",
            actions: vec!["run"],
            target: id.into(),
            icon: None,
        })
        .collect()
}

struct LoadedScript {
    slug: String,
    path: PathBuf,
    header: Header,
    bytes: Vec<u8>,
}

fn load_scripts(platform: &impl Commands, config_dir: &Path) -> Vec<LoadedScript> {
    let Ok(directory) = std::path::absolute(config_dir.join("commands")) else {
        return vec![];
    };
    let Ok(entries) = fs::read_dir(&directory) else {
        return vec![];
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let slug = path.file_name()?.to_str()?.to_owned();
            if slug.starts_with('.') {
                return None;
            }
            let mut bytes = vec![];
            platform
                .executable(&path)
                .ok()?
                .take(65536)
                .read_to_end(&mut bytes)
                .ok()?;
            let parsed = header(&bytes, Some(&directory))?;
            Some(LoadedScript {
                slug,
                path,
                header: parsed,
                bytes,
            })
        })
        .collect()
}

pub fn rows(platform: &impl Commands, config_dir: &Path) -> Vec<Row> {
    let mut rows = system_rows();
    let mut scripts: Vec<_> = load_scripts(platform, config_dir)
        .into_iter()
        .filter_map(|s| {
            Some(Row {
                id: format!("cmd:{}", s.slug),
                label: s.header.title,
                kind: "Script",
                group: "Results",
                actions: vec!["run", "reveal", "edit", "path"],
                target: s.path.to_str()?.into(),
                icon: s.header.icon,
            })
        })
        .collect();
    scripts.sort_by(|a, b| a.id.cmp(&b.id));
    rows.extend(scripts);
    rows
}

#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub config_dir: &'a Path,
    pub state_db: &'a StateDb,
    pub settings: &'a Settings,
    pub started: &'a dyn Fn(),
    pub confirmations: &'a Confirmations,
}

#[derive(Debug, serde::Serialize)]
pub struct AppChoice {
    pub id: String,
    pub name: String,
}

#[derive(Debug, serde::Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Outcome {
    Arguments { labels: Vec<String> },
    Apps { apps: Vec<AppChoice> },
    Confirm { message: String, token: String },
    Done { mode: &'static str, output: String },
}

fn silent() -> Outcome {
    Outcome::Done {
        mode: "silent",
        output: String::new(),
    }
}

struct Pending {
    token: String,
    request: [u8; 32],
    issued: Instant,
}

/// Per-kernel single-use confirmation token guard (120s TTL, bound to a SHA-256 request digest).
#[derive(Default)]
pub struct Confirmations(Mutex<Option<Pending>>);

impl Confirmations {
    pub fn cancel(&self, token: &str) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take_if(|p| p.token == token);
    }

    pub(crate) fn clear(&self) {
        if let Ok(mut pending) = self.0.lock() {
            *pending = None;
        }
    }

    pub(crate) fn issue(&self, platform: &impl Commands, request: [u8; 32]) -> String {
        let token = platform.confirmation_token();
        if let Ok(mut pending) = self.0.lock() {
            *pending = Some(Pending {
                token: token.clone(),
                request,
                issued: Instant::now(),
            });
        }
        token
    }

    pub(crate) fn take_token(&self, token: &str) -> Option<([u8; 32], bool)> {
        let p = self.0.lock().ok()?.take_if(|p| p.token == token)?;
        Some((p.request, p.issued.elapsed() < Duration::from_secs(120)))
    }

    pub(crate) fn confirm(
        &self,
        platform: &impl Commands,
        token: Option<&str>,
        request: impl serde::Serialize,
        message: String,
    ) -> Result<Option<Outcome>, String> {
        let request = platform.digest(&serde_json::to_vec(&request).map_err(|e| e.to_string())?);
        if let Some(token) = token {
            let accepted = self
                .take_token(token)
                .is_some_and(|(digest, fresh)| fresh && digest == request);
            if !accepted {
                return Err("Confirmation expired or the command changed; try again".into());
            }
            return Ok(None);
        }
        let token = self.issue(platform, request);
        Ok(Some(Outcome::Confirm { message, token }))
    }
}

fn grant(db: &StateDb, target: &str, hash: &[u8], record: bool) -> rusqlite::Result<bool> {
    db.with(|conn| {
        if record {
            conn.execute(
                "INSERT OR REPLACE INTO script_grants VALUES (?1, ?2)",
                rusqlite::params![target, hash],
            )?;
            return Ok(true);
        }
        Ok(conn
            .query_row(
                "SELECT hash FROM script_grants WHERE path=?1",
                [target],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()?
            .as_deref()
            == Some(hash))
    })
}

/// Pass `None` on the first call. On explicit acceptance only, repeat with
/// exactly the same target and argv, supplying the returned confirmation token.
/// In `output` mode the callback receives an empty chunk at start, then raw stdout.
pub fn run(
    platform: &impl Commands,
    context: Context<'_>,
    target: &str,
    args: &[String],
    confirmation: Option<&str>,
    output: &mut dyn FnMut(&[u8]),
) -> Result<Outcome, String> {
    if let Some(&(_, label)) = SYSTEM_ACTIONS.iter().find(|&&(id, _)| id == target) {
        if !args.is_empty() {
            return Err("System actions take no arguments".into());
        }
        let default_prompt = platform.system_action_confirm_prompt(target);
        let ask = context
            .settings
            .should_confirm_action(target, default_prompt.is_some());
        if ask || confirmation.is_some() {
            let message = default_prompt.map_or_else(|| format!("{label}?"), String::from);
            if let Some(question) =
                context
                    .confirmations
                    .confirm(platform, confirmation, ("system", target), message)?
            {
                return Ok(question);
            }
        }
        platform.system_action(target)?;
        return Ok(silent());
    }

    let path = Path::new(target);
    let directory =
        std::path::absolute(context.config_dir.join("commands")).map_err(|e| e.to_string())?;
    if !path.is_absolute()
        || path.parent() != Some(&directory)
        || path
            .file_name()
            .is_none_or(|s| s.as_encoded_bytes().starts_with(b"."))
    {
        return Err("Not a script in the commands folder".into());
    }
    let mut bytes = vec![];
    const MAX_BYTES: u64 = 16 * 1024 * 1024;
    platform
        .executable(path)
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_BYTES as usize {
        return Err("Script exceeds 16 MiB".into());
    }
    let h = header(&bytes, Some(&directory)).ok_or("Invalid script header")?;
    if args.is_empty() && !h.arguments.is_empty() {
        return Ok(Outcome::Arguments {
            labels: h.arguments,
        });
    }
    if args.len() != h.arguments.len() || args.iter().any(|s| s.contains('\0') || s.is_empty()) {
        return Err(format!(
            "Expected {} nonempty script arguments",
            h.arguments.len()
        ));
    }
    if args.iter().any(|arg| arg.len() > 128 * 1024) {
        return Err("Script argument exceeds 128 KiB".into());
    }

    let fallback = !h.inherit && !platform.can_disclaim();
    if h.inherit || fallback {
        let hash = platform.digest(&bytes);
        let approved = h.inherit
            && grant(context.state_db, target, &hash, false).map_err(|e| e.to_string())?;
        if !approved || confirmation.is_some() {
            let message = if fallback {
                format!(
                    "macOS cannot isolate this script. Run {target} once with bip's permissions?"
                )
            } else {
                format!(
                    "Allow {target} to use bip's permissions, including any Full Disk Access, until the script changes?"
                )
            };
            if let Some(question) = context.confirmations.confirm(
                platform,
                confirmation,
                ("script", target, hash, args, fallback),
                message,
            )? {
                return Ok(question);
            }
            if h.inherit {
                grant(context.state_db, target, &hash, true).map_err(|e| e.to_string())?;
            }
        }
    } else if confirmation.is_some() {
        return Err("Script changed; try again".into());
    }
    let env = json!(context.settings.env);
    let resolved_cwd = resolve_cwd(h.cwd.as_deref());
    let script = Script {
        path,
        args,
        env: &env,
        cwd: resolved_cwd.as_deref(),
        silent: h.mode == "silent",
        approved: (h.inherit || fallback).then_some(&bytes),
        timeout: h.timeout,
    };
    (context.started)();
    if h.mode == "output" {
        output(&[]);
    }
    let text = platform.script(script, &mut |bytes| {
        if h.mode == "output" {
            output(bytes);
        }
    })?;
    let output = match h.mode {
        "output" => text,
        "hud" => text.lines().next_back().unwrap_or_default().into(),
        _ => String::new(),
    };
    Ok(Outcome::Done {
        mode: h.mode,
        output,
    })
}

/// Resolve the row in the catalog before dispatch, just as for `run`.
pub fn file_action(
    platform: &impl Commands,
    confirmations: &Confirmations,
    action: &str,
    target: &str,
    confirmation: Option<&str>,
) -> Result<Outcome, String> {
    let path = Path::new(target);
    let uninstall = action == "uninstall";
    if uninstall || action == "trash" {
        let mut message = format!("Move {target} to the Trash?");
        let identity = if uninstall {
            message.push_str(" Its support files will stay in place.");
            platform.uninstall_identity(path)
        } else {
            platform.trash_identity(path)
        }
        .inspect_err(|_| {
            if let Some(token) = confirmation {
                confirmations.cancel(token);
            }
        })?;
        let request = ("file", action, target, identity);
        if let Some(question) = confirmations.confirm(platform, confirmation, request, message)? {
            return Ok(question);
        }
        platform.trash(path, identity)?;
    } else if let Some(token) = confirmation {
        confirmations.cancel(token);
        return Err("File action changed; try again".into());
    } else {
        platform.file_action(action, path)?;
    }
    Ok(silent())
}

/// `open-with` with no arguments lists handlers. Resolve the file row again
/// on selection and accept only a bundle ID still offered for that file.
pub fn open_with(
    platform: &impl OpenWith,
    target: &str,
    args: &[String],
) -> Result<Outcome, String> {
    let path = Path::new(target);
    let apps = platform.open_with_apps(path)?;
    match args {
        [] => Ok(Outcome::Apps {
            apps: apps
                .into_iter()
                .map(|app| AppChoice {
                    id: app.id,
                    name: app.name,
                })
                .collect(),
        }),
        [id] => {
            let app = apps
                .iter()
                .find(|app| app.id == *id)
                .ok_or("That application is no longer available for this file")?;
            platform.open_with(path, app)?;
            Ok(silent())
        }
        _ => Err("Choose one application".into()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptRecord {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub icon: Option<String>,
    pub command: String,
    pub mode: String,
    pub cwd: Option<String>,
    pub arguments: Vec<String>,
    pub show_in_search: bool,
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveScriptSpec {
    #[serde(default)]
    pub slug: Option<String>,
    pub title: String,
    #[serde(default)]
    pub icon: Option<String>,
    pub command: String,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub arguments: Vec<String>,
    #[serde(default = "default_show_in_search")]
    pub show_in_search: bool,
}

fn default_show_in_search() -> bool {
    true
}

fn resolve_cwd(raw: Option<&str>) -> Option<PathBuf> {
    let trimmed = raw.map(str::trim).filter(|s| !s.is_empty());
    let candidate = match trimmed {
        None => std::env::home_dir()?,
        Some(path) => bip_platform::util::expand_tilde(path).ok()?,
    };
    candidate.is_dir().then_some(candidate)
}

fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 64
        && !slug.starts_with('.')
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

fn slugify(title: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !out.is_empty() && !last_dash {
            out.push('-');
            last_dash = true;
        }
        if out.len() >= 48 {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_owned();
    if trimmed.is_empty() {
        "command".into()
    } else {
        trimmed
    }
}

fn extract_body(bytes: &[u8]) -> String {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return String::new();
    };
    let mut lines = text.lines().peekable();
    // Skip leading shebang, `@echo off`, blank lines, and `#` / `::` / `rem` `bip.*` metadata lines.
    while let Some(&raw) = lines.peek() {
        let trimmed = raw.trim_start();
        let is_bip_meta = trimmed
            .strip_prefix('#')
            .or_else(|| trimmed.strip_prefix("::"))
            .or_else(|| {
                (trimmed.len() >= 4
                    && trimmed[..3].eq_ignore_ascii_case("rem")
                    && trimmed.as_bytes()[3].is_ascii_whitespace())
                .then(|| &trimmed[4..])
            })
            .is_some_and(|c| c.trim_start().starts_with("bip."));
        if trimmed.is_empty()
            || trimmed.starts_with("#!")
            || trimmed.eq_ignore_ascii_case("@echo off")
            || is_bip_meta
        {
            lines.next();
        } else {
            break;
        }
    }
    lines.collect::<Vec<_>>().join("\n")
}

pub fn list_scripts(
    platform: &impl Commands,
    config_dir: &Path,
    settings: &Settings,
) -> Vec<ScriptRecord> {
    let mut out: Vec<ScriptRecord> = load_scripts(platform, config_dir)
        .into_iter()
        .map(|s| {
            let id = format!("cmd:{}", s.slug);
            let show_in_search = !settings.hidden.get(&id).copied().unwrap_or(false);
            ScriptRecord {
                id,
                slug: s.slug,
                title: s.header.title,
                icon: s.header.icon,
                command: extract_body(&s.bytes),
                mode: s.header.mode.to_owned(),
                cwd: s.header.cwd,
                arguments: s.header.arguments,
                show_in_search,
            }
        })
        .collect();
    out.sort_by_key(|a| a.title.to_lowercase());
    out
}

pub fn save_script(config_dir: &Path, spec: SaveScriptSpec) -> Result<ScriptRecord, String> {
    let title = spec.title.trim();
    if title.is_empty() || title.contains('\n') || title.contains('\r') {
        return Err("Enter a single-line command name".into());
    }
    let command = spec.command.trim();
    if command.is_empty() || command.contains('\0') {
        return Err("Enter a shell command to run".into());
    }
    let mode = match spec.mode.as_deref().unwrap_or("silent").trim() {
        "silent" | "" => "silent",
        "hud" => "hud",
        "output" => "output",
        other => return Err(format!("Unsupported output mode: {other}")),
    };
    let cwd = spec
        .cwd
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if cwd
        .as_deref()
        .is_some_and(|c| c.contains('\0') || c.contains('\n') || c.contains('\r'))
    {
        return Err("Invalid working directory".into());
    }
    let arguments: Vec<String> = spec
        .arguments
        .into_iter()
        .map(|a| a.trim().to_owned())
        .filter(|a| !a.is_empty())
        .collect();
    if arguments.len() > 3 {
        return Err("Commands support at most three arguments".into());
    }
    if arguments.iter().any(|a| a.contains('\n') || a.contains('\r')) {
        return Err("Argument names must be single-line".into());
    }

    let directory =
        std::path::absolute(config_dir.join("commands")).map_err(|e| e.to_string())?;
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;

    let icon = match spec.icon.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(validate_icon(raw, Some(&directory)).ok_or("Invalid icon name")?),
        None => None,
    };

    let slug = match spec.slug.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(existing) => {
            if !valid_slug(existing) {
                return Err("Invalid command identifier".into());
            }
            existing.to_owned()
        }
        None => {
            let base = slugify(title);
            let mut candidate = base.clone();
            let mut suffix = 2usize;
            while directory.join(&candidate).exists() {
                candidate = format!("{base}-{suffix}");
                suffix += 1;
            }
            candidate
        }
    };

    let target = directory.join(&slug);
    if let Ok(meta) = fs::symlink_metadata(&target)
        && meta.file_type().is_symlink()
    {
        return Err("Refusing to overwrite symlinked command file".into());
    }

    let mut content = if cfg!(target_os = "windows") {
        String::new()
    } else {
        String::from("#!/bin/sh\n")
    };
    content.push_str(&format!("# bip.title = {title}\n"));
    content.push_str(&format!("# bip.mode = {mode}\n"));
    if let Some(ref ic) = icon {
        content.push_str(&format!("# bip.icon = {ic}\n"));
    }
    if let Some(ref dir) = cwd {
        content.push_str(&format!("# bip.cwd = {dir}\n"));
    }
    for arg in &arguments {
        content.push_str(&format!("# bip.argument = {arg}\n"));
    }
    content.push('\n');
    content.push_str(command);
    content.push('\n');

    let tmp = directory.join(format!(".{slug}.tmp"));
    fs::write(&tmp, content.as_bytes()).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp, &target).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })?;

    Ok(ScriptRecord {
        id: format!("cmd:{slug}"),
        slug,
        title: title.to_owned(),
        icon,
        command: command.to_owned(),
        mode: mode.to_owned(),
        cwd,
        arguments,
        show_in_search: spec.show_in_search,
    })
}

pub fn delete_script(config_dir: &Path, slug: &str) -> Result<(), String> {
    if !valid_slug(slug) {
        return Err("Invalid command identifier".into());
    }
    let directory =
        std::path::absolute(config_dir.join("commands")).map_err(|e| e.to_string())?;
    let target = directory.join(slug);
    let meta = fs::symlink_metadata(&target).map_err(|_| "Command not found".to_owned())?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("Refusing to delete non-regular command file".into());
    }
    fs::remove_file(&target).map_err(|e| e.to_string())
}
