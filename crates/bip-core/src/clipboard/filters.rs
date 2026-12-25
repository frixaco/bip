use crate::config::{ClipboardSettings, parse_bytes};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filters {
    pub enabled: bool,
    pub ignore_apps: Vec<String>,
    pub max_item: usize,
    pub keep_days: Option<u32>,
}

impl Default for Filters {
    fn default() -> Self {
        Self {
            enabled: true,
            ignore_apps: [
                "com.apple.Passwords",
                "com.apple.keychainaccess",
                "com.1password.1password",
                "com.1password.safari",
                "com.agilebits.onepassword7",
            ]
            .map(str::to_owned)
            .into(),
            max_item: 1_000_000_000,
            keep_days: None,
        }
    }
}

impl Filters {
    /// Do not silently substitute defaults for an invalid privacy or retention rule.
    pub fn from_settings(s: &ClipboardSettings) -> Result<Self, String> {
        let mut filters = Self::default();
        if let Some(enabled) = s.enabled {
            filters.enabled = enabled;
        }
        if let Some(list) = &s.ignore_apps {
            if list.iter().any(|id| id.trim().is_empty()) {
                return Err("Expected a list of bundle identifiers for clipboard.ignore_apps".into());
            }
            filters.ignore_apps = list.clone();
        }
        if let Some(keep) = s.keep.as_deref() {
            filters.keep_days = match keep {
                "forever" => None,
                "1d" => Some(1),
                "3d" => Some(3),
                "1w" => Some(7),
                "2w" => Some(14),
                "1mo" => Some(30),
                "3mo" => Some(90),
                "1y" => Some(365),
                _ => return Err("Invalid clipboard.keep".into()),
            };
        }
        if let Some(size) = s.max_item.as_deref() {
            filters.max_item = parse_bytes(size)
                .and_then(|n| usize::try_from(n).ok())
                .ok_or("Invalid clipboard.max_item")?;
        }
        Ok(filters)
    }

    pub(super) fn ignored(&self, app: &str) -> bool {
        app.is_empty()
            || self
                .ignore_apps
                .iter()
                .any(|id| id.trim().eq_ignore_ascii_case(app))
    }
}
