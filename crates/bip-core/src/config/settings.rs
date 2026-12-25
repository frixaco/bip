//! Strongly typed configuration model deserialized from validated TOML documents.
//! Explicit fields serialize back with the same sparse shape the UI expects,
//! while helper methods provide single-source-of-truth defaults for every subsystem.

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Duration};
use toml_edit::DocumentMut;

pub const ISLAND_MODULES: &[&str] = &["ai_limits", "servers", "shelf"];
pub const DEFAULT_UPDATE_FEED_URL: &str =
    "https://github.com/frixaco/bip/releases/latest/download/manifest.json";
pub const DEFAULT_UPDATE_CHECK_INTERVAL_HOURS: u32 = 24;
pub const MIN_UPDATE_CHECK_INTERVAL_HOURS: u32 = 1;
pub const MAX_UPDATE_CHECK_INTERVAL_HOURS: u32 = 168;

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(skip_serializing_if = "is_default")]
    pub favorites: BTreeMap<String, bool>,
    #[serde(skip_serializing_if = "is_default")]
    pub hidden: BTreeMap<String, bool>,
    #[serde(skip_serializing_if = "is_default")]
    pub window_access: BTreeMap<String, bool>,
    #[serde(skip_serializing_if = "is_default")]
    pub aliases: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "is_default")]
    pub quicklinks: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "is_default")]
    pub hotkeys: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "is_default")]
    pub env: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "is_default")]
    pub launcher: LauncherSettings,
    #[serde(skip_serializing_if = "is_default")]
    pub clipboard: ClipboardSettings,
    #[serde(skip_serializing_if = "is_default")]
    pub files: FilesSettings,
    #[serde(skip_serializing_if = "is_default")]
    pub calculator: CalculatorSettings,
    #[serde(skip_serializing_if = "is_default")]
    pub web_search: WebSearchSettings,
    #[serde(skip_serializing_if = "is_default")]
    pub actions: ActionsSettings,
    #[serde(skip_serializing_if = "is_default")]
    pub keep_awake: KeepAwakeSettings,
    #[serde(skip_serializing_if = "is_default")]
    pub audio: AudioSettings,
    #[serde(skip_serializing_if = "is_default")]
    pub mixer: MixerSettings,
    #[serde(skip_serializing_if = "is_default")]
    pub switcher: SwitcherSettings,
    #[serde(skip_serializing_if = "is_default")]
    pub island: IslandSettings,
    #[serde(skip_serializing_if = "is_default")]
    pub sounds: SoundsSettings,
    #[serde(skip_serializing_if = "is_default")]
    pub updates: UpdatesSettings,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reopen_within: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub favorite_order: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub widgets: Option<Vec<Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub widgets_hidden: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipboardSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_item: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignore_apps: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilesSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roots: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enter: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalculatorSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fiat_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crypto_url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebSearchSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActionsSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirm: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeepAwakeSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_may_sleep: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lid_closed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_off_when_lid_closed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_at_battery: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_when_hot: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_on_power: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_on_external_display: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_with_apps: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r#match: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unplug_delay: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pause_while_locked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_at_launch: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub move_pointer: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pointer_interval: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    #[serde(skip_serializing_if = "is_default")]
    pub pause_on_disconnect: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MixerSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_excluded: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SwitcherSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_pictures: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hide_apps_without_windows: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IslandSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agents: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub widgets: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_keys: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_on: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub haptics: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full_screen: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_for: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit_warning: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub processes: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modules: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_awake: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_ai_limits: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_servers: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_shelf: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_media_hud: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundsSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agents: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatesSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feed_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_interval_hours: Option<u32>,
}

impl Settings {
    pub fn from_doc(doc: &DocumentMut) -> Result<Self, String> {
        toml_edit::de::from_document(doc.clone()).map_err(|e| e.to_string())
    }

    pub fn is_hidden(&self, id: &str) -> bool {
        self.hidden.get(id) == Some(&true)
    }

    pub fn window_access_allowed(&self, owner: &str) -> bool {
        self.window_access.get(owner) == Some(&true)
    }

    pub fn clipboard_enabled(&self) -> bool {
        self.clipboard.enabled == Some(true)
    }

    pub fn files_hidden(&self) -> bool {
        self.files.hidden == Some(true)
    }

    pub fn calculator_enabled(&self) -> bool {
        self.calculator.enabled != Some(false)
    }

    pub fn calculator_fiat_url(&self) -> &str {
        self.calculator
            .fiat_url
            .as_deref()
            .unwrap_or(bip_platform::rates::DEFAULT_FIAT_URL)
    }

    pub fn calculator_crypto_url(&self) -> &str {
        self.calculator
            .crypto_url
            .as_deref()
            .unwrap_or(bip_platform::rates::DEFAULT_CRYPTO_URL)
    }

    pub fn mixer_allow_excluded(&self) -> &[String] {
        self.mixer.allow_excluded.as_deref().unwrap_or(&[])
    }

    pub fn web_search_with(&self) -> &str {
        self.web_search.with.as_deref().unwrap_or("google")
    }

    pub fn island_enabled(&self) -> bool {
        self.island.enabled == Some(true)
    }

    pub fn island_agents_enabled(&self) -> bool {
        self.island_enabled() && self.island.agents == Some(true)
    }

    pub fn island_media_keys(&self) -> bool {
        self.island_enabled() && self.island.media_keys == Some(true)
    }

    pub fn island_haptics(&self) -> bool {
        self.island.haptics != Some(false)
    }

    pub fn island_hide_fullscreen(&self) -> bool {
        self.island.full_screen.as_deref() != Some("show")
    }

    pub fn island_limit_warning(&self) -> u64 {
        self.island.limit_warning.unwrap_or(80)
    }

    pub fn island_processes(&self) -> &[String] {
        self.island.processes.as_deref().unwrap_or(&[])
    }

    pub fn island_modules(&self) -> Vec<String> {
        self.island
            .modules
            .clone()
            .unwrap_or_else(|| ISLAND_MODULES.iter().map(|m| (*m).to_owned()).collect())
    }

    pub fn island_show_awake(&self) -> bool {
        self.island.show_awake != Some(false)
    }

    pub fn island_show_ai_limits(&self) -> bool {
        self.island.show_ai_limits != Some(false)
    }

    pub fn island_show_servers(&self) -> bool {
        self.island.show_servers != Some(false)
    }

    pub fn island_show_shelf(&self) -> bool {
        self.island.show_shelf != Some(false)
    }

    pub fn island_show_media_hud(&self) -> bool {
        self.island.show_media_hud != Some(false)
    }

    pub fn island_finished_for(&self) -> Duration {
        let ms = self
            .island
            .finished_for
            .as_deref()
            .and_then(super::parse_duration_ms)
            .unwrap_or(5000);
        Duration::from_millis(ms)
    }

    pub fn agent_sounds_enabled(&self) -> bool {
        self.sounds.agents != Some(false)
    }

    pub fn switcher_enabled(&self) -> bool {
        self.switcher.enabled == Some(true)
    }

    pub fn switcher_window_pictures(&self) -> bool {
        self.switcher.window_pictures != Some(false)
    }

    pub fn switcher_hide_apps(&self) -> &str {
        self.switcher
            .hide_apps_without_windows
            .as_deref()
            .unwrap_or("all")
    }

    pub fn should_confirm_action(&self, target: &str, default_confirm: bool) -> bool {
        self.actions
            .confirm
            .as_ref()
            .map_or(default_confirm, |list| list.iter().any(|v| v == target))
    }

    pub fn updates_mode(&self) -> &str {
        self.updates.mode.as_deref().unwrap_or("ask")
    }

    pub fn updates_feed_url(&self) -> &str {
        self.updates
            .feed_url
            .as_deref()
            .unwrap_or(DEFAULT_UPDATE_FEED_URL)
    }

    pub fn updates_check_interval_hours(&self) -> u32 {
        self.updates
            .check_interval_hours
            .unwrap_or(DEFAULT_UPDATE_CHECK_INTERVAL_HOURS)
            .clamp(
                MIN_UPDATE_CHECK_INTERVAL_HOURS,
                MAX_UPDATE_CHECK_INTERVAL_HOURS,
            )
    }
}
