mod accessibility;
pub mod audio;
pub mod cleaning;
pub mod commands;
pub mod crypto;
pub mod island;
pub mod launcher;
pub mod lid;
pub mod login;
#[cfg(target_os = "macos")]
mod macos;
pub mod pasteboard;
pub mod power;
pub mod processes;
pub mod rates;
pub mod secrets;
pub mod shell_env;
pub mod switcher;
pub mod translation;
pub mod util;
pub mod widgets;
#[cfg(target_os = "windows")]
mod windows;

use std::path::{Path, PathBuf};

pub use accessibility::Accessibility;
#[cfg(target_os = "macos")]
pub use macos::{Mac, Mac as Native};
#[cfg(target_os = "windows")]
pub use windows::{Windows, Windows as Native};

/// Static and runtime platform capabilities exposed by the kernel to UI surfaces
/// so views adapt cleanly without branching on the operating system.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub os: &'static str,
    pub config_display_dir: &'static str,
    pub file_manager_name: &'static str,
    pub trash_name: &'static str,
    pub settings_app_name: &'static str,
    pub modifier_style: &'static str,
    pub audio_max_volume: u16,
    pub supports_switcher: bool,
    pub supports_island: bool,
    pub supports_permissions_pane: bool,
    pub supports_accessibility_prompt: bool,
    pub supports_screen_recording_prompt: bool,
    pub supports_audio_recording_prompt: bool,
    pub supports_pasteboard_permission: bool,
    pub supports_quick_look: bool,
    pub supports_package_contents: bool,
    pub supports_haptics: bool,
    pub supports_lid_setup: bool,
    pub supports_thermal_guard: bool,
    pub supports_translation: bool,
}

impl Capabilities {
    pub const fn macos() -> Self {
        Self {
            os: "macos",
            config_display_dir: "~/.config/bip",
            file_manager_name: "Finder",
            trash_name: "Trash",
            settings_app_name: "System Settings",
            modifier_style: "mac",
            audio_max_volume: 200,
            supports_switcher: true,
            supports_island: true,
            supports_permissions_pane: true,
            supports_accessibility_prompt: true,
            supports_screen_recording_prompt: true,
            supports_audio_recording_prompt: true,
            supports_pasteboard_permission: true,
            supports_quick_look: true,
            supports_package_contents: true,
            supports_haptics: true,
            supports_lid_setup: true,
            supports_thermal_guard: true,
            supports_translation: true,
        }
    }

    pub const fn windows() -> Self {
        Self {
            os: "windows",
            config_display_dir: "%APPDATA%\\bip",
            file_manager_name: "Explorer",
            trash_name: "Recycle Bin",
            settings_app_name: "Windows Settings",
            modifier_style: "windows",
            audio_max_volume: 100,
            supports_switcher: false,
            supports_island: false,
            supports_permissions_pane: false,
            supports_accessibility_prompt: false,
            supports_screen_recording_prompt: false,
            supports_audio_recording_prompt: false,
            supports_pasteboard_permission: false,
            supports_quick_look: false,
            supports_package_contents: false,
            supports_haptics: false,
            supports_lid_setup: false,
            supports_thermal_guard: false,
            supports_translation: false,
        }
    }

    pub const fn current() -> Self {
        #[cfg(target_os = "windows")]
        {
            Self::windows()
        }
        #[cfg(not(target_os = "windows"))]
        {
            Self::macos()
        }
    }
}

/// Complete OS capability surface injected into `bip-core`.
pub trait Platform:
    Clone
    + Send
    + Sync
    + 'static
    + Desktop
    + Region
    + Accessibility
    + launcher::Launcher
    + pasteboard::Pasteboard
    + pasteboard::ImageText
    + commands::Commands
    + commands::OpenWith
    + audio::Audio
    + audio::HeadphoneAudio
    + power::Power
    + lid::LidControl
    + cleaning::InputGuard
    + login::Login
    + island::IslandDisplay
    + island::MediaKeys
    + island::Agents
    + processes::LocalSocket
    + processes::Processes
    + rates::Rates
    + secrets::Secrets
    + switcher::Switcher
    + translation::Translation
    + widgets::Widgets
{
}

impl<T> Platform for T where
    T: Clone
        + Send
        + Sync
        + 'static
        + Desktop
        + Region
        + Accessibility
        + launcher::Launcher
        + pasteboard::Pasteboard
        + pasteboard::ImageText
        + commands::Commands
        + commands::OpenWith
        + audio::Audio
        + audio::HeadphoneAudio
        + power::Power
        + lid::LidControl
        + cleaning::InputGuard
        + login::Login
        + island::IslandDisplay
        + island::MediaKeys
        + island::Agents
        + processes::LocalSocket
        + processes::Processes
        + rates::Rates
        + secrets::Secrets
        + switcher::Switcher
        + translation::Translation
        + widgets::Widgets
{
}

#[derive(Clone)]
pub struct Bundle {
    pub id: String,
    pub name: String,
    pub alternates: Vec<String>,
    pub controls: Vec<String>,
    pub path: PathBuf,
    pub settings: bool,
}

pub trait Desktop {
    fn bundles(&self) -> Vec<Bundle>;
    fn icon(&self, path: &Path) -> Option<String>;
    fn open(&self, target: &str, reveal: bool) -> Result<(), String>;
    fn hostname(&self) -> String {
        String::new()
    }
    fn reduce_transparency(&self) -> bool {
        false
    }
    /// Global pointer position in top-left display points (matching `displays()`).
    fn pointer_location(&self) -> Option<(f64, f64)> {
        None
    }
    /// Capability metadata for this OS backend.
    fn capabilities(&self) -> Capabilities {
        Capabilities::current()
    }
    /// Configuration directory (`~/.config/bip` on Unix, `%APPDATA%\bip` on Windows;
    /// `BIP_CONFIG_DIR` overrides on every OS).
    fn config_dir(&self) -> Result<PathBuf, String> {
        if let Some(dir) = std::env::var_os("BIP_CONFIG_DIR").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(dir));
        }
        #[cfg(target_os = "windows")]
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(appdata).join("bip"));
        }
        std::env::home_dir()
            .map(|home| home.join(".config").join("bip"))
            .ok_or_else(|| "Home folder unavailable".into())
    }
    /// Open an OS-specific settings pane by logical provider name (`lock-screen`,
    /// `audio`, `screen-recording`, `pasteboard`, `keyboard`).
    fn open_system_pane(&self, name: &str) -> Result<(), String> {
        match name {
            "lock-screen" => {
                self.open("x-apple.systempreferences:com.apple.Lock-Screen-Settings.extension", false)
            }
            "audio" => {
                self.open("x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture", false)
            }
            "screen-recording" => {
                self.open("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture", false)
            }
            "pasteboard" => {
                self.open("x-apple.systempreferences:com.apple.preference.security?Privacy_Pasteboard", false)
            }
            "keyboard" => {
                self.open("x-apple.systempreferences:com.apple.Keyboard-Settings.extension", false)
            }
            _ => Err("Unknown provider".into()),
        }
    }
    /// Bundle/application ID of the OS Settings app when foreground detection is supported.
    fn system_settings_bundle_id(&self) -> Option<&'static str> {
        Some("com.apple.systempreferences")
    }
    /// Apps permanently excluded from per-app audio mixing on this OS (DAWs, live call apps, etc.).
    fn hard_excluded_audio_apps(&self) -> &'static [&'static str] {
        MACOS_HARD_EXCLUDED_AUDIO_APPS
    }
    /// Call/chat apps excluded from per-app audio mixing unless opted in (Discord, Teams, etc.).
    fn opt_in_excluded_audio_apps(&self) -> &'static [&'static str] {
        MACOS_OPT_IN_EXCLUDED_AUDIO_APPS
    }
    /// Default password managers / sensitive apps excluded from clipboard capture on this OS.
    fn default_clipboard_ignore_apps(&self) -> &'static [&'static str] {
        MACOS_DEFAULT_CLIPBOARD_IGNORE_APPS
    }
    /// Default media player app identifiers for Dynamic Island Now Playing detection.
    fn default_media_players(&self) -> &'static [&'static str] {
        MACOS_DEFAULT_MEDIA_PLAYERS
    }
    /// Default suggested applications shown on a fresh home palette.
    fn default_home_apps(&self) -> &'static [&'static str] {
        MACOS_DEFAULT_HOME_APPS
    }
}

pub const MACOS_HARD_EXCLUDED_AUDIO_APPS: &[&str] = &[
    "com.apple.logic10",
    "com.apple.garageband10",
    "com.ableton.live",
    "com.cockos.reaper",
    "com.avid.ProTools",
    "com.steinberg.cubase",
    "com.bitwig.studio",
    "com.image-line.flstudio",
    "com.presonus.studioone2",
    "com.apple.FaceTime",
    "us.zoom.xos",
    "com.cisco.webexmeetingsapp",
    "com.obsproject.obs-studio",
    "com.rogueamoeba.AudioHijack",
];

pub const MACOS_OPT_IN_EXCLUDED_AUDIO_APPS: &[&str] = &[
    "com.hnc.Discord",
    "com.hnc.DiscordPTB",
    "com.hnc.DiscordCanary",
    "com.microsoft.teams2",
    "com.microsoft.teams",
];

pub const MACOS_DEFAULT_CLIPBOARD_IGNORE_APPS: &[&str] = &[
    "com.1password.1password",
    "com.agilebits.onepassword7",
    "com.bitwarden.desktop",
    "com.apple.Passwords",
    "com.apple.keychainaccess",
];

pub const MACOS_DEFAULT_MEDIA_PLAYERS: &[&str] = &[
    "com.apple.Music",
    "com.spotify.client",
    "com.apple.TV",
    "com.apple.podcasts",
    "com.apple.Safari",
    "com.google.Chrome",
];

pub const MACOS_DEFAULT_HOME_APPS: &[&str] = &[
    "com.apple.Safari",
    "com.apple.finder",
    "com.apple.Terminal",
    "com.apple.Notes",
    "com.apple.systempreferences",
];

pub const WINDOWS_HARD_EXCLUDED_AUDIO_APPS: &[&str] = &[
    "ableton live",
    "reaper",
    "protools",
    "cubase",
    "bitwig studio",
    "fl64",
    "fl",
    "studio one",
    "zoom",
    "webex",
    "obs64",
    "obs32",
];

pub const WINDOWS_OPT_IN_EXCLUDED_AUDIO_APPS: &[&str] = &[
    "discord",
    "discordptb",
    "discordcanary",
    "ms-teams",
    "teams",
];

pub const WINDOWS_DEFAULT_CLIPBOARD_IGNORE_APPS: &[&str] = &[
    "1password",
    "bitwarden",
    "keepass",
    "keepassxc",
    "enpass",
    "dashlane",
];

pub const WINDOWS_DEFAULT_MEDIA_PLAYERS: &[&str] = &[
    "spotify",
    "applemusic",
    "vlc",
    "msedge",
    "chrome",
    "firefox",
];

pub const WINDOWS_DEFAULT_HOME_APPS: &[&str] = &[
    "explorer",
    "windowsterminal",
    "notepad",
    "msedge",
    "calc",
];

pub trait Region {
    fn zone(&self) -> String;
    fn currency(&self) -> String;
}

#[cfg(target_os = "macos")]
impl Region for Mac {
    fn zone(&self) -> String {
        objc2_foundation::NSTimeZone::localTimeZone()
            .name()
            .to_string()
    }

    fn currency(&self) -> String {
        objc2_foundation::NSLocale::currentLocale()
            .currencyCode()
            .map(|s| s.to_string())
            .unwrap_or_else(|| "USD".into())
    }
}

#[cfg(test)]
mod tests {
    use super::{Bundle, Capabilities, Desktop};
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct StubDesktop(Arc<Mutex<Vec<(String, bool)>>>);

    impl Desktop for StubDesktop {
        fn bundles(&self) -> Vec<Bundle> {
            Vec::new()
        }
        fn icon(&self, _: &Path) -> Option<String> {
            None
        }
        fn open(&self, target: &str, reveal: bool) -> Result<(), String> {
            self.0.lock().unwrap().push((target.to_owned(), reveal));
            Ok(())
        }
    }

    #[test]
    fn capabilities_serialize_with_expected_camel_case_fields() {
        let mac = serde_json::to_value(Capabilities::macos()).unwrap();
        assert_eq!(mac["os"], "macos");
        assert_eq!(mac["fileManagerName"], "Finder");
        assert_eq!(mac["audioMaxVolume"], 200);
        assert_eq!(mac["supportsIsland"], true);

        let win = serde_json::to_value(Capabilities::windows()).unwrap();
        assert_eq!(win["os"], "windows");
        assert_eq!(win["fileManagerName"], "Explorer");
        assert_eq!(win["trashName"], "Recycle Bin");
        assert_eq!(win["audioMaxVolume"], 100);
        assert_eq!(win["supportsIsland"], false);
    }

    #[test]
    fn open_system_pane_routes_known_providers_and_rejects_unknown() {
        let stub = StubDesktop::default();
        assert!(stub.open_system_pane("lock-screen").is_ok());
        assert!(stub.open_system_pane("keyboard").is_ok());
        assert!(stub.open_system_pane("unknown").is_err());
        let calls = stub.0.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert!(calls[0].0.contains("Lock-Screen"));
        assert!(calls[1].0.contains("Keyboard"));
    }
}
