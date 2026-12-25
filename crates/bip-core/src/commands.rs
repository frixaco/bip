//! Shared entry point for catalog selections and hotkeys. Never take a script
//! path from a view: resolve a fresh catalog row first and pass its target here.
use crate::{Row, config::Settings, store::StateDb};
use bip_platform::commands::{Commands, OpenWith, SYSTEM_ACTIONS, Script};
use rusqlite::OptionalExtension;
use serde_json::json;
use std::{
    fs,
    io::Read,
    path::Path,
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
        arguments: vec![],
        inherit: false,
        timeout: Duration::from_secs(30),
    };
    for line in bytes.split(|&b| b == b'\n') {
        let raw_line = std::str::from_utf8(line).ok()?;
        let line = raw_line.trim_end_matches('\r').trim_start();
        if line.is_empty() {
            continue;
        }
        let Some(comment) = line.strip_prefix('#') else {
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

pub fn rows(platform: &impl Commands, config_dir: &Path) -> Vec<Row> {
    let mut rows = system_rows();
    let Ok(directory) = std::path::absolute(config_dir.join("commands")) else {
        return rows;
    };
    let Ok(entries) = fs::read_dir(&directory) else {
        return rows;
    };
    let mut scripts: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_str()?;
            if name.starts_with('.') {
                return None;
            }
            let mut bytes = vec![];
            platform
                .executable(&path)
                .ok()?
                .take(16384)
                .read_to_end(&mut bytes)
                .ok()?;
            let parsed = header(&bytes, Some(&directory))?;
            Some(Row {
                id: format!("cmd:{name}"),
                label: parsed.title,
                kind: "Script",
                group: "Results",
                actions: vec!["run", "reveal", "edit", "path"],
                target: path.to_str()?.into(),
                icon: parsed.icon,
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
        self.0.lock().unwrap().take_if(|p| p.token == token);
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
        let default_prompt = match target {
            "restart" => Some("Restart this Mac?"),
            "shut-down" => Some("Shut down this Mac?"),
            "log-out" => Some("Log out of this Mac?"),
            "empty-trash" => Some("Permanently delete everything in the Trash?"),
            "quit-all" => Some("Quit all applications except Finder and bip?"),
            _ => None,
        };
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
    let script = Script {
        path,
        args,
        env: &env,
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
