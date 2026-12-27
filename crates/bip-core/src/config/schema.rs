use serde_json::{Value as Json, json};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::Path,
};
use toml_edit::{Document, DocumentMut, Item};

use Rule::*;

enum Rule {
    Bool,
    Text,
    Strings,
    Roots,
    Choice(&'static [&'static str]),
    Duration,
    Bytes,
    Percent,
    IntRange(i64, i64),
    Currency,
    HttpsUrl,
    HttpsUrlTemplate,
    UpdateFeedUrl,
    Provider,
    Widgets,
    IslandModules,
}

// `*` describes a user-named setting, not an open-ended section of preferences.
const SECTIONS: &[(&str, &[(&str, Rule)])] = &[
    ("favorites", &[("*", Bool)]),
    ("hidden", &[("*", Bool)]),
    ("window_access", &[("*", Bool)]),
    ("aliases", &[("*", Text)]),
    ("quicklinks", &[("*", Text)]),
    ("hotkeys", &[("*", Text)]),
    ("env", &[("*", Text)]),
    (
        "launcher",
        &[
            ("reopen_within", Duration),
            ("favorite_order", Strings),
            ("widgets", Widgets),
            ("widgets_hidden", Bool),
        ],
    ),
    (
        "clipboard",
        &[
            ("enabled", Bool),
            (
                "keep",
                Choice(&["1d", "3d", "1w", "2w", "1mo", "3mo", "1y", "forever"]),
            ),
            ("max_item", Bytes),
            ("ignore_apps", Strings),
        ],
    ),
    (
        "files",
        &[
            ("enabled", Bool),
            ("roots", Roots),
            ("hidden", Bool),
            ("enter", Choice(&["reveal", "open"])),
        ],
    ),
    (
        "calculator",
        &[
            ("enabled", Bool),
            ("currency", Currency),
            ("fiat_url", HttpsUrl),
            ("crypto_url", HttpsUrlTemplate),
        ],
    ),
    ("web_search", &[("with", Provider)]),
    ("actions", &[("confirm", Strings)]),
    (
        "keep_awake",
        &[
            ("display_may_sleep", Bool),
            ("lid_closed", Bool),
            ("display_off_when_lid_closed", Bool),
            ("stop_at_battery", Percent),
            ("stop_when_hot", Bool),
            ("start_on_power", Bool),
            ("start_on_external_display", Bool),
            ("start_with_apps", Strings),
            ("match", Choice(&["any", "all"])),
            (
                "unplug_delay",
                Choice(&[
                    "0s", "5s", "10s", "15s", "20s", "25s", "30s", "35s", "40s", "45s", "50s",
                    "55s", "60s",
                ]),
            ),
            ("pause_while_locked", Bool),
            ("start_at_launch", Bool),
            ("move_pointer", Bool),
            (
                "pointer_interval",
                Choice(&["1m", "2m", "5m", "10m", "15m"]),
            ),
        ],
    ),
    ("audio", &[("pause_on_disconnect", Bool)]),
    ("mixer", &[("allow_excluded", Strings)]),
    (
        "switcher",
        &[
            ("enabled", Bool),
            ("window_pictures", Bool),
            (
                "hide_apps_without_windows",
                Choice(&["all", "finder", "none"]),
            ),
        ],
    ),
    (
        "island",
        &[
            ("enabled", Bool),
            ("media_keys", Bool),
            ("open_on", Choice(&["hover", "click"])),
            ("haptics", Bool),
            ("full_screen", Choice(&["hide", "show"])),
            ("finished_for", Duration),
            ("limit_warning", Percent),
            ("processes", Strings),
            ("modules", IslandModules),
            ("show_awake", Bool),
            ("show_servers", Bool),
            ("show_shelf", Bool),
            ("show_media_hud", Bool),
        ],
    ),
    (
        "updates",
        &[
            ("mode", Choice(&["install", "ask", "off"])),
            ("feed_url", UpdateFeedUrl),
            ("check_interval_hours", IntRange(1, 168)),
        ],
    ),
];

pub fn schema() -> Json {
    let mut root = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Bip configuration", "type": "object", "additionalProperties": false
    });
    for (name, fields) in SECTIONS {
        let mut section = json!({"type": "object", "additionalProperties": false});
        for (key, rule) in *fields {
            if *key == "*" {
                section["additionalProperties"] = rule.schema();
                section["propertyNames"] = json!({"pattern": "\\S"});
            } else {
                section["properties"][key] = rule.schema();
            }
        }
        root["properties"][name] = section;
    }
    root
}

impl Rule {
    fn schema(&self) -> Json {
        match self {
            Bool => json!({"type": "boolean"}),
            Text => json!({"type": "string"}),
            Strings => json!({"type": "array", "items": {"type": "string", "pattern": "\\S"}}),
            Roots => {
                json!({"type": "array", "items": {"type": "string", "pattern": "^(~([/\\\\][^/\\\\].*|[/\\\\])?|/.+|[A-Za-z]:[/\\\\].+)$"}})
            }
            Choice(options) => json!({"type": "string", "enum": options}),
            Duration => json!({"type": "string", "pattern": "^[0-9]+(ms|s|m|h|d)$"}),
            Bytes => json!({"type": "string", "pattern": "^[0-9]+[KMG]?B$"}),
            Percent => json!({"type": "integer", "minimum": 0, "maximum": 100}),
            IntRange(min, max) => json!({"type": "integer", "minimum": min, "maximum": max}),
            Currency => json!({"type": "string", "pattern": "^[a-zA-Z]{3}$"}),
            HttpsUrl => json!({"type": "string", "format": "uri", "pattern": "^https://\\S+$"}),
            HttpsUrlTemplate => json!({"type": "string", "pattern": "^https://\\S+$"}),
            UpdateFeedUrl => json!({
                "type": "string",
                "format": "uri",
                "pattern": "^(https://\\S+|http://(127\\.0\\.0\\.1|localhost|\\[::1\\])(:[0-9]+)?(/\\S*)?)$"
            }),
            Provider => json!({"type": "string", "anyOf": [
                {"enum": ["google", "claude", "chatgpt"]}, {"pattern": "^https?://.+\\{query\\}"}
            ]}),
            Widgets => json!({"type": "array", "maxItems": 2, "items": {
                "type": "array", "minItems": 1, "maxItems": 4, "description": "Widths 3..=12 totaling at most 12",
                "items": {"type": "string", "pattern": "^.+:(3|4|5|6|7|8|9|10|11|12)$"}
            }}),
            IslandModules => json!({
                "type": "array",
                "uniqueItems": true,
                "items": {
                    "type": "string",
                    "pattern": "^(servers|shelf|[a-z0-9_-]{1,64}/[a-z0-9_-]{1,64})$"
                }
            }),
        }
    }

    fn expected(&self) -> String {
        match self {
            Bool => "a boolean",
            Text => "a string",
            Strings => "a list of non-empty strings",
            Roots => "a list of absolute paths, ~ or ~/folder",
            Choice(options) => return options.join(" or "),
            Duration => "a duration such as 30s",
            Bytes => "a size in B, KB, MB or GB",
            Percent => "an integer from 0 to 100",
            IntRange(min, max) => return format!("an integer from {min} to {max}"),
            Currency => "a three-letter currency code",
            HttpsUrl => "an https:// URL",
            HttpsUrlTemplate => "an https:// URL (optionally containing {date})",
            UpdateFeedUrl => "an https:// URL or local http://127.0.0.1 / http://localhost feed URL",
            Provider => "google, claude, chatgpt or a web address containing {query}",
            Widgets => "up to two rows of widget:width strings (3..=12), each row totaling at most 12",
            IslandModules => "a list of unique island modules (servers, shelf, or <extension>/<widget>)",
        }
        .to_owned()
    }

    fn accepts(&self, item: &Item) -> bool {
        let text = item.as_str().unwrap_or_default();
        match self {
            Bool => item.is_bool(),
            Text => item.is_str(),
            Strings => item.as_array().is_some_and(|list| {
                list.iter()
                    .all(|v| v.as_str().is_some_and(|s| !s.trim().is_empty()))
            }),
            Roots => item.as_array().is_some_and(|list| {
                list.iter().all(|v| {
                    let Some(root) = v.as_str() else { return false };
                    let path = Path::new(root);
                    let is_windows_drive = root.len() >= 3
                        && root.as_bytes()[0].is_ascii_alphabetic()
                        && root.as_bytes()[1] == b':'
                        && matches!(root.as_bytes()[2], b'\\' | b'/');
                    let is_unix_abs = root.starts_with('/') && root.len() > 1 && !root.starts_with("//");
                    (root == "~"
                        || root.strip_prefix("~/").is_some_and(|s| !s.starts_with('/'))
                        || root.strip_prefix("~\\").is_some_and(|s| !s.starts_with('\\'))
                        || is_windows_drive
                        || is_unix_abs
                        || (path.is_absolute() && path.parent().is_some()))
                        && !path
                            .components()
                            .any(|c| c == std::path::Component::ParentDir)
                        && !root.split(['/', '\\']).any(|segment| segment == "..")
                })
            }),
            Choice(options) => options.contains(&text),
            Duration => parse_duration_ms(text).is_some(),
            Bytes => parse_bytes(text).is_some(),
            Percent => item.as_integer().is_some_and(|n| (0..=100).contains(&n)),
            IntRange(min, max) => item
                .as_integer()
                .is_some_and(|n| (*min..=*max).contains(&n)),
            Currency => text.len() == 3 && text.bytes().all(|b| b.is_ascii_alphabetic()),
            HttpsUrl => valid_https_url(text),
            HttpsUrlTemplate => {
                text.starts_with("https://") && {
                    let probe = text.replace("{date}", "2024-02-29");
                    !probe.contains(['{', '}']) && valid_https_url(&probe)
                }
            }
            UpdateFeedUrl => valid_https_url(text) || valid_loopback_http_url(text),
            Provider => {
                matches!(text, "google" | "claude" | "chatgpt")
                    || (text.contains("{query}")
                        && url::Url::parse(text)
                            .is_ok_and(|url| matches!(url.scheme(), "http" | "https")))
            }
            Widgets => item.as_array().is_some_and(|rows| {
                rows.len() <= 2
                    && rows.iter().all(|row| {
                        let Some(cards) = row.as_array() else {
                            return false;
                        };
                        if cards.is_empty() || cards.len() > 4 {
                            return false;
                        }
                        let mut sum = 0;
                        for card in cards {
                            let Some((id, width)) = card.as_str().and_then(|s| s.rsplit_once(':'))
                            else {
                                return false;
                            };
                            let Ok(cols) = width.parse::<usize>() else {
                                return false;
                            };
                            if id.trim().is_empty() || !(3..=12).contains(&cols) {
                                return false;
                            }
                            sum += cols;
                        }
                        sum > 0 && sum <= 12
                    })
            }),
            IslandModules => item.as_array().is_some_and(|list| {
                let mut seen = HashSet::new();
                list.iter()
                    .all(|v| v.as_str().is_some_and(|s| valid_island_module(s) && seen.insert(s)))
            }),
        }
    }
}

fn valid_island_module(s: &str) -> bool {
    super::ISLAND_MODULES.contains(&s)
        || s.split_once('/').is_some_and(|(ext, widget)| {
            crate::extensions::valid_key(ext) && crate::extensions::valid_key(widget)
        })
}

fn valid_https_url(text: &str) -> bool {
    !text.is_empty()
        && !text.chars().any(|c| c.is_whitespace() || c.is_control())
        && url::Url::parse(text).is_ok_and(|u| {
            u.scheme() == "https"
                && u.host_str().is_some()
                && u.username().is_empty()
                && u.password().is_none()
        })
}

fn valid_loopback_http_url(text: &str) -> bool {
    !text.is_empty()
        && !text.chars().any(|c| c.is_whitespace() || c.is_control())
        && url::Url::parse(text).is_ok_and(|u| {
            u.scheme() == "http"
                && matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
                && u.username().is_empty()
                && u.password().is_none()
        })
}

fn quantity(text: &str, units: &[(&str, u64)]) -> Option<u64> {
    let (number, suffix) = text.split_at(text.bytes().take_while(u8::is_ascii_digit).count());
    let number = number.parse::<u64>().ok()?;
    units
        .iter()
        .find_map(|&(unit, scale)| (unit == suffix).then(|| number.checked_mul(scale)).flatten())
}

pub fn parse_duration_ms(text: &str) -> Option<u64> {
    quantity(
        text,
        &[
            ("ms", 1),
            ("s", 1000),
            ("m", 60_000),
            ("h", 3_600_000),
            ("d", 86_400_000),
        ],
    )
}

pub fn parse_bytes(text: &str) -> Option<u64> {
    quantity(
        text,
        &[
            ("B", 1),
            ("KB", 1_000),
            ("MB", 1_000_000),
            ("GB", 1_000_000_000),
        ],
    )
}

fn chord(key: &str) -> Option<String> {
    let lower = key.to_ascii_lowercase();
    let mut parts = lower.split('+').map(str::trim);
    let key = match parts.next_back()? {
        "cmd" | "command" | "meta" | "super" | "ctrl" | "control" | "opt" | "option" | "alt"
        | "shift" | "" => return None,
        "return" => "enter",
        "escape" => "esc",
        s @ ("arrowup" | "arrowdown" | "arrowleft" | "arrowright") => &s[5..],
        "comma" => ",",
        "period" => ".",
        "minus" => "-",
        "equal" => "=",
        "slash" => "/",
        "backslash" => "\\",
        "bracketleft" => "[",
        "bracketright" => "]",
        "semicolon" => ";",
        "quote" => "'",
        "backquote" => "`",
        s if s.starts_with("key") && s.len() == 4 => &s[3..],
        s if s.starts_with("digit") && s.len() == 6 => &s[5..],
        s if s.contains(char::is_whitespace) => return None,
        s => s,
    };
    let mut modifiers = vec![];
    for part in parts {
        let name = match part {
            "cmd" | "command" | "meta" | "super" | "cmdorctrl" | "commandorcontrol"
            | "cmdorcontrol" | "commandorctrl" => "cmd",
            "ctrl" | "control" => "ctrl",
            "alt" | "option" | "opt" => "alt",
            "shift" => "shift",
            _ => return None,
        };
        if modifiers.contains(&name) {
            return None;
        }
        modifiers.push(name);
    }
    modifiers.sort_unstable();
    modifiers.push(key);
    Some(modifiers.join("+"))
}

pub(super) fn validate(
    path: &Path,
    text: &str,
    chords: &mut HashMap<String, String>,
) -> Result<DocumentMut, String> {
    let location = |span: Option<Range<usize>>| {
        let start = span.map_or(0, |r| r.start.min(text.len()));
        let line = 1 + text.as_bytes()[..start]
            .iter()
            .filter(|&&b| b == b'\n')
            .count();
        format!("{}:{line}", path.display())
    };
    let doc =
        Document::parse(text).map_err(|e| format!("{}: {}", location(e.span()), e.message()))?;
    for (name, item) in doc.iter() {
        let section = || location(doc.key(name).and_then(|k| k.span()));
        let Some((_, fields)) = SECTIONS.iter().find(|(s, _)| *s == name) else {
            return Err(format!("{}: unknown section [{name}]", section()));
        };
        let table = item
            .as_table_like()
            .ok_or_else(|| format!("{}: expected a [{name}] table", section()))?;
        for (key, value) in table.iter() {
            let at = || location(table.key(key).and_then(|k| k.span()));
            let Some((_, rule)) = fields.iter().find(|(k, _)| *k == key || *k == "*") else {
                return Err(format!("{}: unknown key {name}.{key}", at()));
            };
            if key.trim().is_empty() || !rule.accepts(value) {
                return Err(format!(
                    "{}: invalid {name}.{key}; expected {}",
                    at(),
                    rule.expected()
                ));
            }
            if name == "quicklinks" {
                let template = value.as_str().unwrap();
                if key == "web" || key.contains(char::is_whitespace) || key.to_lowercase() != key {
                    return Err(format!(
                        "{}: use a lowercase shortcut without spaces (web is reserved)",
                        at()
                    ));
                }
                if !template.is_empty() && crate::catalog::quicklink_url(template).is_none() {
                    return Err(format!(
                        "{}: invalid quicklink URL; clipboard links need a fixed HTTPS destination",
                        at()
                    ));
                }
            }
            if name == "hotkeys" {
                if value.as_str().unwrap().trim().is_empty() {
                    return Err(format!("{}: missing command for {key}", at()));
                }
                let code = chord(key).ok_or_else(|| format!("{}: invalid hotkey {key}", at()))?;
                let other = chords.entry(code).or_insert_with(|| key.to_owned());
                if other != key {
                    return Err(format!("{}: duplicate chord {key} (also {other})", at()));
                }
            }
        }
    }
    Ok(doc.into_mut())
}
