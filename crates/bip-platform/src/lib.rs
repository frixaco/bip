mod accessibility;
pub mod audio;
pub mod cleaning;
pub mod commands;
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
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// OS-specific default confirmation wording for destructive system actions.
    fn system_action_confirm_prompt(&self, id: &str) -> Option<&'static str> {
        match id {
            "restart" => Some("Restart this Mac?"),
            "shut-down" => Some("Shut down this Mac?"),
            "log-out" => Some("Log out of this Mac?"),
            "empty-trash" => Some("Permanently delete everything in the Trash?"),
            "quit-all" => Some("Quit all applications except Finder and bip?"),
            _ => None,
        }
    }
}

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
