//! External links select a catalog row, never an action, path or approval.
//! Approved rows still go through the launcher's normal command confirmations.
use crate::{Row, commands::Confirmations, kernel::Kernel, store::StateDb};
use bip_platform::{Platform, commands::Commands};
use serde_json::{Value, json};

const LIMIT: usize = 8192;
const INVALID: &str = "Invalid Bip link";
const EXPIRED: &str = "Link expired or changed; open it again";

// Accept one encodeURIComponent component. URL normalization (dot segments,
// stripped controls, lossy UTF-8) must not silently select a different command.
fn decode(raw: &str) -> Result<String, &'static str> {
    let mut input = raw.bytes();
    let mut bytes = Vec::new();
    while let Some(b) = input.next() {
        bytes.push(match b {
            b'%' => {
                let mut digit = || (input.next()? as char).to_digit(16);
                (digit().ok_or(INVALID)? * 16 + digit().ok_or(INVALID)?) as u8
            }
            b if b.is_ascii_alphanumeric() || b"-_.!~*'():+".contains(&b) => b,
            _ => return Err(INVALID),
        });
    }
    let value = String::from_utf8(bytes).map_err(|_| INVALID)?;
    if value.is_empty() || value.contains(char::is_control) {
        return Err(INVALID);
    }
    Ok(value)
}

#[derive(serde::Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Link {
    Search { text: String },
    Run { row: Row, args: Vec<String> },
}

fn parse(url: &str, find: impl FnOnce(&str) -> Option<Row>) -> Result<Link, &'static str> {
    if url.len() > LIMIT {
        return Err("Bip link exceeds 8 KiB");
    }
    let route = url.strip_prefix("bip://").ok_or(INVALID)?;
    if route.is_empty() || route == "search" {
        return Ok(Link::Search {
            text: String::new(),
        });
    }
    if let Some(text) = route.strip_prefix("search?text=") {
        return Ok(Link::Search {
            text: decode(text)?,
        });
    }
    let route = route.strip_prefix("run/").ok_or(INVALID)?;
    let (id, query) = route
        .split_once('?')
        .map_or((route, None), |(i, q)| (i, Some(q)));
    let mut args = vec![];
    for field in query.into_iter().flat_map(|q| q.split('&')) {
        if args.len() == 3 {
            return Err(INVALID);
        }
        args.push(decode(field.strip_prefix("arg=").ok_or(INVALID)?)?);
    }
    let id = decode(id)?;
    let row = find(&id).ok_or("Unknown Bip command")?;
    if row.id != id
        || !row.actions.contains(&"deeplink")
        || (!args.is_empty() && row.kind != "Script")
    {
        return Err(INVALID);
    }
    Ok(Link::Run { row, args })
}

impl Link {
    fn screen_only(&self) -> bool {
        match self {
            Self::Search { text } => text.is_empty(),
            Self::Run { row, args } => {
                args.is_empty()
                    && row.kind == "Command"
                    && row.actions.first() == Some(&"view")
                    && matches!(
                        row.id.as_str(),
                        "bip.settings"
                            | "files.search"
                            | "files.settings"
                            | "clipboard.history"
                            | "clipboard.settings"
                            | "keep-awake.settings"
                            | "web.search"
                            | "emoji"
                            | "calc.history"
                            | "widgets"
                            | "links"
                            | "hotkeys"
                            | "extensions"
                            | "island"
                            | "switcher"
                            | "mixer"
                    )
            }
        }
    }

    // Exclude ranking, favorites and secondary actions. Include the primary
    // action and resolved target, so reusing an id cannot transfer a grant.
    fn key(&self, platform: &impl Commands) -> [u8; 32] {
        let invocation = match self {
            Self::Search { text } => json!(["search", text]),
            Self::Run { row, args } => json!([
                "run",
                row.id,
                row.kind,
                row.actions.first(),
                row.target,
                args
            ]),
        };
        platform.digest(invocation.to_string().as_bytes())
    }

    fn description(&self) -> String {
        match self {
            Self::Search { text } => format!("Search Bip for {text:?}"),
            Self::Run { row, args } => {
                let mut lines = vec![
                    format!("{}: {:?}", row.kind, row.label),
                    format!("Command: {:?}", row.id),
                ];
                if !row.target.is_empty() {
                    lines.push(format!("Target: {:?}", row.target));
                }
                for (i, value) in args.iter().enumerate() {
                    lines.push(format!("Argument {}: {value:?}", i + 1));
                }
                lines.join("\n")
            }
        }
    }
}

fn grant(db: &StateDb, key: &[u8], remember: bool) -> rusqlite::Result<bool> {
    db.with(|conn| {
        if remember {
            conn.execute("INSERT OR IGNORE INTO link_grants VALUES (?1)", [key])?;
            return Ok(true);
        }
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM link_grants WHERE invocation=?1)",
            [key],
            |r| r.get(0),
        )
    })
}

#[derive(Default)]
pub struct PendingLink(Confirmations);

/// `check` returns a search, a row to run, or a question. Only the UI answers
/// with `once:<token>`, `always:<token>` or `cancel:<token>`, never the URL.
pub fn link<P: Platform>(k: &Kernel<P>, url: &str, decision: &str) -> Result<Value, String> {
    k.links
        .authorize(&k.platform, &k.state_db, url, decision, |id| {
            k.catalog.read().ok()?.find(id)
        })
}

impl PendingLink {
    fn authorize(
        &self,
        platform: &impl Commands,
        db: &StateDb,
        url: &str,
        decision: &str,
        find: impl FnOnce(&str) -> Option<Row>,
    ) -> Result<Value, String> {
        if decision == "check" {
            self.0.clear();
            let request = parse(url, find)?;
            if request.screen_only() {
                return Ok(json!(request));
            }
            let key = request.key(platform);
            if grant(db, &key, false).map_err(|e| e.to_string())? {
                return Ok(json!(request));
            }
            let token = self.0.issue(platform, key);
            return Ok(json!({"kind":"confirm", "token":token, "message":request.description()}));
        }
        let (choice, token) = decision.split_once(':').ok_or(INVALID)?;
        let (key, fresh) = self.0.take_token(token).ok_or(EXPIRED)?;
        if choice == "cancel" {
            return Ok(Value::Null);
        }
        let request = parse(url, find)?;
        if !fresh || key != request.key(platform) {
            return Err(EXPIRED.into());
        }
        match choice {
            "once" => (),
            "always" => {
                grant(db, &key, true).map_err(|e| e.to_string())?;
            }
            _ => return Err(INVALID.into()),
        }
        Ok(json!(request))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bip_platform::Native;

    fn find(id: &str) -> Option<Row> {
        let (kind, action) = match id {
            "emoji" | "cleaning.start" | "keep-awake.settings" => ("Command", "view"),
            "keep-awake" => ("Command", "start"),
            "keep-awake.stop" => ("Command", "stop"),
            "demo.app" => ("Application", "open"),
            "cmd:demo" | "cmd:second" => ("Script", "run"),
            "system:lock" => ("System Action", "run"),
            "ext:demo/show" => ("Extension", "view"),
            _ => return None,
        };
        Some(Row {
            id: id.into(),
            label: "Demo".into(),
            kind,
            group: "Results",
            actions: vec![action, "deeplink"],
            target: format!("/demo/{id}"),
            icon: None,
        })
    }

    #[test]
    fn rejects_malformed_or_oversized_links() {
        for url in [
            "https://run/emoji",
            "bip://run/",
            "bip://run/quit",
            "bip://run/../emoji",
            "bip://user@run/emoji",
            "bip://run/emoji#extra",
            "bip://run/emoji?arg=hi",
            "bip://run/emoji?decision=always",
            "bip://search?text=a&text=b",
            "bip://search?text=%",
            "bip://search?text=%GG",
            "bip://search?text=%FF",
            "bip://run/cmd:demo?arg=%00",
            "bip://run/cmd:demo?arg=",
            "bip://run/cmd:demo?arg=a&arg=b&arg=c&arg=d",
        ] {
            assert!(parse(url, find).is_err(), "{url}");
        }
        let prefix = "bip://search?text=";
        let full = format!("{prefix}{}", "a".repeat(LIMIT - prefix.len()));
        assert!(parse(&full, find).is_ok());
        assert!(parse(&(full + "x"), find).is_err());
    }

    #[test]
    fn only_bare_builtin_screens_skip_consent() {
        for url in [
            "bip://",
            "bip://search",
            "bip://run/emoji",
            "bip://run/keep-awake.settings",
        ] {
            assert!(parse(url, find).unwrap().screen_only());
        }
        for url in [
            "bip://run/cleaning.start",
            "bip://run/keep-awake",
            "bip://run/keep-awake.stop",
            "bip://run/demo.app",
            "bip://run/cmd:demo",
            "bip://run/system%3Alock",
            "bip://run/ext%3Ademo%2Fshow",
            "bip://search?text=%20",
        ] {
            assert!(!parse(url, find).unwrap().screen_only());
        }
    }

    #[test]
    fn answers_are_single_use_and_allowances_match_the_resolved_command_and_exact_input() {
        let dir = tempfile::tempdir().unwrap();
        let db = StateDb::open(dir.path()).unwrap();
        let pending = PendingLink::default();
        let send = |url: &str, decision: &str| {
            pending.authorize(&Native, &db, url, decision, find)
        };
        let ask = |url: &str| {
            let prompt = send(url, "check").unwrap();
            assert_eq!(prompt["kind"], "confirm");
            prompt["token"].as_str().unwrap().to_owned()
        };
        let url = "bip://run/cmd%3Ademo?arg=x%20&arg=%26%3D";
        let changed = "bip://run/cmd%3Ademo?arg=x&arg=%26%3D";
        assert!(send(url, "always").is_err());
        let token = ask(url);
        assert_eq!(send(url, &format!("cancel:{token}")).unwrap(), Value::Null);
        assert!(send(url, &format!("once:{token}")).is_err());
        let token = ask(url);
        assert!(send(changed, &format!("always:{token}")).is_err());
        let once = format!("once:{}", ask(url));
        assert_eq!(send(url, &once).unwrap()["args"], json!(["x ", "&="]));
        assert!(send(url, &once).is_err());
        let always = format!("always:{}", ask(url));
        assert_eq!(send(url, &always).unwrap()["kind"], "run");
        assert_eq!(send(url, "check").unwrap()["row"]["id"], "cmd:demo");
        ask(changed);
        ask(&url.replace("demo", "second"));
        ask("bip://run/cmd:demo?arg=x%20%26%3D");
        let moved = pending
            .authorize(&Native, &db, url, "check", |id| {
                Some(Row {
                    target: "/new/path".into(),
                    ..find(id)?
                })
            })
            .unwrap();
        assert_eq!(moved["kind"], "confirm");
        let search = "bip://search?text=%C3%A9%20";
        let allowed = send(search, &format!("always:{}", ask(search))).unwrap();
        assert_eq!(allowed, json!({"kind":"search", "text":"é "}));
        assert_eq!(send(search, "check").unwrap(), allowed);
        ask("bip://search?text=%C3%A9");
    }
}
