//! Windows 11 platform backend foundation (M5).
//!
//! Provides real cross-platform path resolution, capabilities, `ms-settings:`
//! routing, pure-Rust SHA-256 digests, and safe defaults today, while marking
//! Win32/WASAPI-native hooks cleanly for M5 milestone tasks.

mod apps;
mod audio;
mod cleaning;
mod clipboard;
mod commands;
mod focus;
mod hotkeys;
pub(crate) mod ipc;
mod login;
mod power;
mod processes;
mod secrets;
mod win_util;

use crate::{
    Accessibility, Bundle, Capabilities, Desktop, Region, WINDOWS_DEFAULT_CLIPBOARD_IGNORE_APPS,
    WINDOWS_DEFAULT_HOME_APPS, WINDOWS_DEFAULT_MEDIA_PLAYERS, WINDOWS_HARD_EXCLUDED_AUDIO_APPS,
    WINDOWS_OPT_IN_EXCLUDED_AUDIO_APPS,
    audio::{Audio, Endpoint, HeadphoneAudio, Output, Outputs, Process as AudioProcess, Speakers, Stream},
    cleaning::{Input, InputGuard},
    commands::{Commands, ExecOutput, ExecSpec, OpenWith, Script},
    crypto::sha256,
    island::{Agents, IslandDisplay, MediaKeys},
    launcher::Launcher,
    lid::{LidControl, LidSession},
    login::{Launch, Login, LoginStatus},
    pasteboard::{ImageText, Item, Pasteboard},
    power::{Conditions, Power},
    processes::{LocalSocket, LocalStream, Process, Processes, SocketServer},
    rates::{Rates, resolve_crypto_url, resolve_fiat_url},
    secrets::Secrets,
    switcher::Switcher,
    translation::Translation,
    widgets::Widgets,
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
    sync::mpsc::SyncSender,
};
use windows::{
    Win32::{
        Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom},
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            GetFileInformationByHandle, OPEN_EXISTING,
        },
    },
    core::PCWSTR,
};

#[derive(Clone, Default)]
pub struct Windows;

impl Desktop for Windows {
    fn hostname(&self) -> String {
        env::var("COMPUTERNAME").unwrap_or_default()
    }

    fn bundles(&self) -> Vec<Bundle> {
        apps::bundles()
    }

    fn icon(&self, path: &Path) -> Option<String> {
        apps::icon_data_uri(path)
    }

    fn open(&self, target: &str, reveal: bool) -> Result<(), String> {
        apps::open_target(target, reveal)
    }

    fn reduce_transparency(&self) -> bool {
        focus::reduce_transparency()
    }

    fn pointer_location(&self) -> Option<(f64, f64)> {
        focus::pointer_location()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::windows()
    }

    fn open_system_pane(&self, name: &str) -> Result<(), String> {
        let uri = match name {
            "lock-screen" => "ms-settings:powersleep",
            "audio" => "ms-settings:sound",
            "screen-recording" => "ms-settings:privacy",
            "pasteboard" => "ms-settings:clipboard",
            "keyboard" => "ms-settings:typing",
            _ => return Err("Unknown provider".into()),
        };
        self.open(uri, false)
    }

    fn system_settings_bundle_id(&self) -> Option<&'static str> {
        None
    }

    fn hard_excluded_audio_apps(&self) -> &'static [&'static str] {
        WINDOWS_HARD_EXCLUDED_AUDIO_APPS
    }

    fn opt_in_excluded_audio_apps(&self) -> &'static [&'static str] {
        WINDOWS_OPT_IN_EXCLUDED_AUDIO_APPS
    }

    fn default_clipboard_ignore_apps(&self) -> &'static [&'static str] {
        WINDOWS_DEFAULT_CLIPBOARD_IGNORE_APPS
    }

    fn default_media_players(&self) -> &'static [&'static str] {
        WINDOWS_DEFAULT_MEDIA_PLAYERS
    }

    fn default_home_apps(&self) -> &'static [&'static str] {
        WINDOWS_DEFAULT_HOME_APPS
    }
}

impl Region for Windows {
    fn zone(&self) -> String {
        focus::iana_timezone()
    }

    fn currency(&self) -> String {
        focus::locale_currency()
    }
}

impl Accessibility for Windows {
    fn full_access(&self) -> bool {
        // Windows does not gate paste/cleaning/media keys behind a macOS Accessibility prompt.
        true
    }

    fn request_access(&self) -> Result<(), String> {
        Ok(())
    }

    fn reveal_app(&self) -> Result<(), String> {
        let exe = env::current_exe().map_err(|e| e.to_string())?;
        self.open(&exe.to_string_lossy(), true)
    }
}

impl Launcher for Windows {
    fn running(&self) -> Vec<Bundle> {
        apps::running()
    }

    fn watch_apps(
        &self,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Result<Box<dyn Send>, String> {
        apps::watch_apps(changed)
    }

    fn latin(&self, _text: &str) -> Option<String> {
        None
    }

    fn emoji_coverage(&self) -> impl Fn(&str) -> bool {
        |_| true
    }

    fn app_action(&self, id: &str, action: &str) -> Result<(), String> {
        apps::app_action(id, action)
    }

    fn bind(
        &self,
        bindings: BTreeMap<String, String>,
        notify: impl Fn(String) + Send + Sync + 'static,
    ) -> Vec<String> {
        hotkeys::bind(bindings, notify)
    }

    fn set_hotkey_capture(
        &self,
        active: bool,
        on_chord: Option<Box<dyn Fn(String) + Send + Sync + 'static>>,
    ) {
        hotkeys::set_capture(active, on_chord);
    }
}

impl Pasteboard for Windows {
    fn always_allowed(&self) -> bool {
        true
    }

    fn change_count(&self) -> Option<isize> {
        clipboard::change_count()
    }

    fn frontmost_bundle_id(&self) -> Option<String> {
        focus::frontmost_process_name()
    }

    fn read(&self, max_bytes: usize) -> Option<Vec<Item>> {
        clipboard::read(max_bytes)
    }

    fn write(&self, items: &[Item]) -> Result<(), String> {
        clipboard::write(items)
    }

    fn paste(&self) -> Result<(), String> {
        clipboard::paste()
    }

    fn remember_target(&self) {
        focus::remember_foreground();
    }
}

impl ImageText for Windows {
    fn recognize_text(&self, _image: &Path) -> Result<String, String> {
        Err("Image OCR is not implemented on Windows yet (M5)".into())
    }
}

impl Commands for Windows {
    fn executable(&self, path: &Path) -> io::Result<fs::File> {
        let file = fs::File::open(path)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::other("Expected a regular script file"));
        }
        Ok(file)
    }

    fn digest(&self, bytes: &[u8]) -> [u8; 32] {
        sha256(bytes)
    }

    fn confirmation_token(&self) -> String {
        let mut bytes = [0u8; 16];
        // SAFETY: `bytes` is a writable 16-byte buffer; system preferred RNG needs no alg handle.
        let status = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
        assert!(
            status.is_ok(),
            "BCryptGenRandom failed with NTSTATUS 0x{:08x}",
            status.0 as u32
        );
        let mut hex = String::with_capacity(32);
        for byte in bytes {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{byte:02x}");
        }
        hex
    }

    fn can_disclaim(&self) -> bool {
        true
    }

    fn script(
        &self,
        script: Script<'_>,
        output: &mut dyn FnMut(&[u8]),
    ) -> Result<String, String> {
        commands::run_script(script, output)
    }

    fn exec(&self, spec: ExecSpec<'_>) -> Result<ExecOutput, String> {
        commands::exec_program(spec)
    }

    fn system_action(&self, id: &str) -> Result<(), String> {
        commands::system_action(id)
    }

    fn system_action_confirm_prompt(&self, id: &str) -> Option<&'static str> {
        match id {
            "restart" => Some("Restart this PC?"),
            "shut-down" => Some("Shut down this PC?"),
            "log-out" => Some("Sign out of Windows?"),
            "empty-trash" => Some("Permanently delete everything in the Recycle Bin?"),
            "quit-all" => Some("Close all open applications?"),
            _ => None,
        }
    }

    fn trash_identity(&self, path: &Path) -> Result<(u64, u64), String> {
        file_identity(path)
    }

    fn uninstall_identity(&self, _path: &Path) -> Result<(u64, u64), String> {
        Err("App uninstall is not implemented on Windows yet (M5)".into())
    }

    fn trash(&self, path: &Path, expected: (u64, u64)) -> Result<(), String> {
        commands::trash(path, expected)
    }

    fn file_action(&self, action: &str, path: &Path) -> Result<(), String> {
        commands::file_action(action, path)
    }
}

impl OpenWith for Windows {
    fn open_with_apps(&self, path: &Path) -> Result<Vec<Bundle>, String> {
        commands::open_with_apps(path)
    }

    fn open_with(&self, path: &Path, app: &Bundle) -> Result<(), String> {
        commands::open_with(path, app)
    }
}

impl Audio for Windows {
    fn outputs(&self) -> Result<Outputs, String> {
        audio::outputs()
    }

    fn set_output(&self, id: u32) -> Result<(), String> {
        audio::set_output(id)
    }

    fn set_volume(&self, id: u32, percent: u16) -> Result<(), String> {
        audio::set_volume(id, percent)
    }

    fn set_muted(&self, id: u32, muted: bool) -> Result<(), String> {
        audio::set_muted(id, muted)
    }

    fn processes(&self) -> Result<Vec<AudioProcess>, String> {
        audio::processes_list()
    }

    fn alive(&self, app: &AudioProcess) -> bool {
        audio::alive(app)
    }

    fn recording_allowed(&self) -> Result<(), String> {
        Ok(())
    }

    fn start(
        &self,
        app: &AudioProcess,
        device: &Output,
        percent: u16,
    ) -> Result<Box<dyn Stream>, String> {
        audio::start(app, device, percent)
    }

    fn max_app_volume(&self) -> u16 {
        100
    }

    fn bluetooth_mixable(&self) -> bool {
        true
    }
}

impl HeadphoneAudio for Windows {
    fn listen(&self, changed: SyncSender<()>) -> Result<Box<dyn Send>, String> {
        audio::listen_headphones(changed)
    }

    fn endpoint(&self) -> Result<Endpoint, String> {
        audio::endpoint()
    }

    fn set_speaker_mute(&self, expected: &Speakers, mute: bool) -> Result<(), String> {
        audio::set_speaker_mute(expected, mute)
    }

    fn pause(&self) -> Result<(), String> {
        audio::pause_media()
    }

    fn confirm_quiet(&self) -> Result<(), String> {
        audio::confirm_quiet()
    }
}

impl Power for Windows {
    fn observe(&self, apps: &[String]) -> Result<Conditions, String> {
        power::observe(apps)
    }

    fn assert_awake(&self, display: bool) -> Result<Box<dyn Send>, String> {
        power::assert_awake(display)
    }

    fn move_pointer(&self) -> Result<(), String> {
        power::move_pointer()
    }

    fn display_warning(&self) -> Option<String> {
        power::display_warning()
    }

    fn notify_power(&self, _message: &str) {}
}

impl LidControl for Windows {
    fn recover_lid(&self, data: &Path) -> Result<bool, String> {
        power::recover_lid(data)
    }

    fn lid_ready(&self) -> bool {
        power::lid_ready()
    }

    fn setup_lid(&self) -> Result<(), String> {
        power::setup_lid()
    }

    fn enable_lid(&self, data: &Path) -> Result<Box<dyn LidSession>, String> {
        power::enable_lid(data)
    }
}

impl InputGuard for Windows {
    fn check_start(&self) -> Result<(), String> {
        cleaning::check_start()
    }

    fn run(self, notify: &mut dyn FnMut(Input) -> bool) -> Result<(), String> {
        cleaning::run(notify)
    }
}

impl Login for Windows {
    fn login_status(&self) -> LoginStatus {
        login::login_status()
    }

    fn set_login_enabled(&self, enabled: bool) -> Result<LoginStatus, String> {
        login::set_login_enabled(enabled)
    }

    fn launch(&self) -> Result<Launch, String> {
        login::launch()
    }

    fn notify_crash_limit(&self) {}

    fn guard_exit(&self) -> Result<(), String> {
        // M5-12: Windows crash-restart exit guarding (ExitProcess bypasses C atexit).
        Ok(())
    }

    fn expect_exit(&self, _expected: bool) {}
}

impl IslandDisplay for Windows {
    fn interactive(&self) -> bool {
        !cfg!(test)
    }

    fn covered(&self, _bounds: [f64; 4]) -> bool {
        false
    }

    fn feedback(&self, _opening: bool) {}
}

impl MediaKeys for Windows {
    fn watch_media_keys(
        &self,
        _notify: impl Fn(&'static str, f32, bool) + Send + Sync + 'static,
    ) -> Result<Box<dyn Send>, String> {
        Err("Media key HUD is not implemented on Windows yet (M5-01)".into())
    }

    fn check_media_key_conflicts(&self) -> Result<(), &'static str> {
        Ok(())
    }

    fn media_keys_visible(&self, _visible: bool) {}
}

impl Agents for Windows {
    fn agent_sound(&self, _waiting: bool) {}
}

impl LocalSocket for Windows {
    fn data_dir(&self) -> Result<PathBuf, String> {
        if let Some(data) = env::var_os("BIP_DATA_DIR").filter(|v| !v.is_empty()) {
            return Ok(data.into());
        }
        if let Some(local) = env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(local).join("bip"));
        }
        env::home_dir()
            .map(|home| home.join("AppData").join("Local").join("bip"))
            .ok_or_else(|| "Local application data folder unavailable".into())
    }

    fn listen(
        &self,
        data: &Path,
        accept: impl Fn(LocalStream) + Send + 'static,
    ) -> io::Result<SocketServer> {
        ipc::listen(data, accept)
    }

    fn connect(&self, data: &Path) -> io::Result<LocalStream> {
        ipc::connect(data)
    }
}

impl Processes for Windows {
    fn processes(&self, names: &[String]) -> Result<Vec<Process>, String> {
        processes::list(names)
    }

    fn open_server(&self, names: &[String], id: &str) -> Result<(), String> {
        processes::open_server(names, id)
    }

    fn stop_server(&self, names: &[String], id: &str, force: bool) -> Result<(), String> {
        processes::stop_server(names, id, force)
    }
}

impl Rates for Windows {
    fn fiat(&self) -> Result<Vec<u8>, String> {
        self.fiat_from(None)
    }

    fn crypto(&self, date: (i32, u8, u8), mirror: bool) -> Result<Option<Vec<u8>>, String> {
        self.crypto_from(date, mirror, None)
    }

    fn fiat_from(&self, url: Option<&str>) -> Result<Vec<u8>, String> {
        let target = resolve_fiat_url(url)?;
        commands::download_https(&target)?
            .ok_or_else(|| "Fiat exchange rates unavailable".into())
    }

    fn crypto_from(
        &self,
        date: (i32, u8, u8),
        mirror: bool,
        url: Option<&str>,
    ) -> Result<Option<Vec<u8>>, String> {
        let target = resolve_crypto_url(date, mirror, url)?;
        commands::download_https(&target)
    }
}

impl Secrets for Windows {
    fn secret_get(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        secrets::get(service, account)
    }

    fn secret_set(&self, service: &str, account: &str, value: &str) -> Result<(), String> {
        secrets::set(service, account, value)
    }

    fn secret_delete(&self, service: &str, account: &str) -> Result<(), String> {
        secrets::delete(service, account)
    }
}

impl Switcher for Windows {
    fn configure_switcher(&self, _enabled: bool, _pictures: bool, _hide: &str) -> Result<(), String> {
        Ok(())
    }

    fn windows(&self) -> Result<Value, String> {
        Err("Window enumeration is not implemented on Windows yet (M5)".into())
    }

    fn focus_window(&self, _id: u32) -> Result<(), String> {
        Err("Window focus is not implemented on Windows yet (M5)".into())
    }

    fn screen_access(&self) -> bool {
        true
    }

    fn request_screen_access(&self) {}
}

impl Translation for Windows {
    fn translate(&self, _text: &str, _language: &str) -> Result<String, String> {
        Err("On-device translation is only available on macOS".into())
    }
}

impl Widgets for Windows {
    fn media(&self) -> Result<Value, String> {
        audio::media()
    }

    fn control(&self, action: &str) -> Result<(), String> {
        audio::control(action)
    }
}

/// Identify a file, folder, or reparse point by its NTFS `(volume_serial, file_index)`
/// without following symbolic links or junctions.
pub(crate) fn file_identity(path: &Path) -> Result<(u64, u64), String> {
    let wpath = win_util::wide_os(path.as_os_str());
    // SAFETY: `wpath` is null-terminated UTF-16; zero desired access queries metadata only,
    // `FILE_FLAG_BACKUP_SEMANTICS` allows directories, and `FILE_FLAG_OPEN_REPARSE_POINT`
    // avoids following symlinks/junctions.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wpath.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    }
    .map_err(|e| e.to_string())?;
    let handle = win_util::OwnedHandle(handle);

    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: `handle` is open and `info` is writable.
    unsafe { GetFileInformationByHandle(handle.raw(), &mut info) }.map_err(|e| e.to_string())?;
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Ok((u64::from(info.dwVolumeSerialNumber), index))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_token_is_csprng_hex_and_unique() {
        let win = Windows;
        let a = win.confirmation_token();
        let b = win.confirmation_token();
        assert_eq!(a.len(), 32);
        assert_eq!(b.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert!(b.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn trash_identity_distinguishes_files_and_directories() {
        let dir = tempfile::tempdir().unwrap();
        let f1 = dir.path().join("a.txt");
        let f2 = dir.path().join("b.txt");
        let d1 = dir.path().join("sub1");
        let d2 = dir.path().join("sub2");
        fs::write(&f1, "same").unwrap();
        fs::write(&f2, "same").unwrap();
        fs::create_dir(&d1).unwrap();
        fs::create_dir(&d2).unwrap();

        let win = Windows;
        let id_f1 = win.trash_identity(&f1).unwrap();
        let id_f2 = win.trash_identity(&f2).unwrap();
        let id_d1 = win.trash_identity(&d1).unwrap();
        let id_d2 = win.trash_identity(&d2).unwrap();

        assert_eq!(id_f1, win.trash_identity(&f1).unwrap());
        assert_ne!(id_f1, id_f2);
        assert_ne!(id_d1, id_d2);
        assert_ne!(id_d1.1, 0);
    }

    #[test]
    fn desktop_exposes_windows_app_lists() {
        let win = Windows;
        assert_eq!(win.hard_excluded_audio_apps(), WINDOWS_HARD_EXCLUDED_AUDIO_APPS);
        assert_eq!(win.opt_in_excluded_audio_apps(), WINDOWS_OPT_IN_EXCLUDED_AUDIO_APPS);
        assert_eq!(win.default_clipboard_ignore_apps(), WINDOWS_DEFAULT_CLIPBOARD_IGNORE_APPS);
        assert_eq!(win.default_media_players(), WINDOWS_DEFAULT_MEDIA_PLAYERS);
        assert_eq!(win.default_home_apps(), WINDOWS_DEFAULT_HOME_APPS);
        assert_eq!(
            win.digest(b"abc"),
            crate::crypto::sha256(b"abc")
        );
    }
}
