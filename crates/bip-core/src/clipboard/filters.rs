use toml_edit::DocumentMut;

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
    pub fn from_config(doc: &DocumentMut) -> Result<Self, String> {
        let mut filters = Self::default();
        let Some(table) = doc.get("clipboard") else {
            return Ok(filters);
        };
        let table = table
            .as_table_like()
            .ok_or("Expected a [clipboard] table")?;
        if let Some(value) = table.get("enabled") {
            filters.enabled = value
                .as_bool()
                .ok_or("Expected a boolean for clipboard.enabled")?;
        }
        if let Some(value) = table.get("ignore_apps") {
            let error = "Expected a list of bundle identifiers for clipboard.ignore_apps";
            filters.ignore_apps = value
                .as_array()
                .ok_or(error)?
                .iter()
                .map(|v| {
                    v.as_str()
                        .filter(|id| !id.trim().is_empty())
                        .map(str::to_owned)
                        .ok_or(error)
                })
                .collect::<Result<_, _>>()?;
        }
        if let Some(value) = table.get("keep") {
            filters.keep_days = match value.as_str() {
                Some("forever") => None,
                Some("1d") => Some(1),
                Some("3d") => Some(3),
                Some("1w") => Some(7),
                Some("2w") => Some(14),
                Some("1mo") => Some(30),
                Some("3mo") => Some(90),
                Some("1y") => Some(365),
                _ => return Err("Invalid clipboard.keep".into()),
            };
        }
        if let Some(value) = table.get("max_item") {
            let size = value
                .as_str()
                .ok_or("Expected a size for clipboard.max_item")?;
            filters.max_item = [
                ("GB", 1_000_000_000),
                ("MB", 1_000_000),
                ("KB", 1_000),
                ("B", 1),
            ]
            .iter()
            .find_map(|(unit, scale)| {
                size.strip_suffix(unit)?
                    .parse::<usize>()
                    .ok()?
                    .checked_mul(*scale)
            })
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
