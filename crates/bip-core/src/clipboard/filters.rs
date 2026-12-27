use crate::config::{ClipboardSettings, parse_bytes};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filters {
    pub enabled: bool,
    pub ignore_apps: Vec<String>,
    pub max_item: usize,
    pub keep_days: Option<u32>,
}

pub const DEFAULT_MAX_ITEM: usize = 50_000_000;

impl Default for Filters {
    fn default() -> Self {
        Self::with_default_ignore_apps(bip_platform::MACOS_DEFAULT_CLIPBOARD_IGNORE_APPS)
    }
}

impl Filters {
    pub fn with_default_ignore_apps(default_ignore_apps: &[&str]) -> Self {
        let mut ignore_apps: Vec<String> =
            default_ignore_apps.iter().map(|s| (*s).to_owned()).collect();
        // Preserve 1Password Safari extension exclusion alongside the macOS 1Password bundle.
        if ignore_apps.iter().any(|s| s == "com.1password.1password")
            && !ignore_apps.iter().any(|s| s == "com.1password.safari")
        {
            ignore_apps.push("com.1password.safari".into());
        }
        Self {
            enabled: true,
            ignore_apps,
            max_item: DEFAULT_MAX_ITEM,
            keep_days: None,
        }
    }

    /// Do not silently substitute defaults for an invalid privacy or retention rule.
    pub fn from_settings(s: &ClipboardSettings) -> Result<Self, String> {
        Self::from_settings_with_defaults(s, bip_platform::MACOS_DEFAULT_CLIPBOARD_IGNORE_APPS)
    }

    pub fn from_settings_with_defaults(
        s: &ClipboardSettings,
        default_ignore_apps: &[&str],
    ) -> Result<Self, String> {
        let mut filters = Self::with_default_ignore_apps(default_ignore_apps);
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
