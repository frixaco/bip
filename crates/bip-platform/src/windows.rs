//! Windows 11 platform backend foundation (M5).
//!
//! Provides real cross-platform path resolution, capabilities, `ms-settings:`
//! routing, pure-Rust SHA-256 digests, and safe defaults today, while marking
//! Win32/WASAPI-native hooks cleanly for M5 milestone tasks.

use crate::{
    Accessibility, Bundle, Capabilities, Desktop, Region,
    audio::{Audio, Endpoint, HeadphoneAudio, Output, Outputs, Process as AudioProcess, Speakers, Stream},
    cleaning::{Input, InputGuard},
    commands::{Commands, OpenWith, Script},
    island::{Agents, IslandDisplay, MediaKeys},
    launcher::Launcher,
    lid::{LidControl, LidSession},
    login::{Launch, Login, LoginStatus},
    pasteboard::{ImageText, Item, Pasteboard},
    power::{Conditions, Power},
    processes::{LocalSocket, LocalStream, Process, Processes, SocketServer},
    rates::Rates,
    secrets::Secrets,
    switcher::Switcher,
    translation::Translation,
    widgets::Widgets,
};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::SyncSender,
    },
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Default)]
pub struct Windows;

impl Desktop for Windows {
    fn hostname(&self) -> String {
        env::var("COMPUTERNAME").unwrap_or_default()
    }

    fn bundles(&self) -> Vec<Bundle> {
        // M5-08: Enumerate Shell:AppsFolder classic + packaged apps and ms-settings: table.
        Vec::new()
    }

    fn icon(&self, _path: &Path) -> Option<String> {
        None
    }

    fn open(&self, target: &str, reveal: bool) -> Result<(), String> {
        if reveal {
            let status = Command::new("explorer.exe")
                .arg(format!("/select,{target}"))
                .status()
                .map_err(|e| e.to_string())?;
            if status.success() {
                return Ok(());
            }
            return Err("Windows Explorer could not reveal this item".into());
        }
        let status = Command::new("cmd.exe")
            .args(["/C", "start", "", target])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("Windows could not open this item".into())
        }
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
}

impl Region for Windows {
    fn zone(&self) -> String {
        "UTC".into()
    }

    fn currency(&self) -> String {
        "USD".into()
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
        Vec::new()
    }

    fn watch_apps(
        &self,
        _changed: impl Fn() + Send + Sync + 'static,
    ) -> Result<Box<dyn Send>, String> {
        Ok(Box::new(()))
    }

    fn latin(&self, _text: &str) -> Option<String> {
        None
    }

    fn emoji_coverage(&self) -> impl Fn(&str) -> bool {
        |_| true
    }

    fn app_action(&self, _id: &str, _action: &str) -> Result<(), String> {
        Err("Application actions are not implemented on Windows yet (M5-08)".into())
    }

    fn bind(
        &self,
        _bindings: BTreeMap<String, String>,
        _notify: impl Fn(String) + Send + Sync + 'static,
    ) -> Vec<String> {
        Vec::new()
    }
}

impl Pasteboard for Windows {
    fn always_allowed(&self) -> bool {
        true
    }

    fn change_count(&self) -> Option<isize> {
        None
    }

    fn frontmost_bundle_id(&self) -> Option<String> {
        None
    }

    fn read(&self, _max_bytes: usize) -> Option<Vec<Item>> {
        None
    }

    fn write(&self, _items: &[Item]) -> Result<(), String> {
        Err("Clipboard writing is not implemented on Windows yet (M5-10)".into())
    }

    fn paste(&self) -> Result<(), String> {
        Err("Clipboard paste is not implemented on Windows yet (M5-11)".into())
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
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let hash = sha256(format!("{pid}:{seq}:{nanos}").as_bytes());
        let mut hex = String::with_capacity(32);
        for byte in &hash[..16] {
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
        _script: Script<'_>,
        _output: &mut dyn FnMut(&[u8]),
    ) -> Result<String, String> {
        Err("Script execution is not implemented on Windows yet (M5-09)".into())
    }

    fn system_action(&self, _id: &str) -> Result<(), String> {
        Err("System actions are not implemented on Windows yet (M5-13)".into())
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
        let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        Ok((meta.len(), 0))
    }

    fn uninstall_identity(&self, _path: &Path) -> Result<(u64, u64), String> {
        Err("App uninstall is not implemented on Windows yet (M5)".into())
    }

    fn trash(&self, _path: &Path, _expected: (u64, u64)) -> Result<(), String> {
        Err("Moving files to the Recycle Bin is not implemented on Windows yet (M5-14)".into())
    }

    fn file_action(&self, _action: &str, _path: &Path) -> Result<(), String> {
        Err("File actions are not implemented on Windows yet (M5-14)".into())
    }
}

impl OpenWith for Windows {
    fn open_with_apps(&self, _path: &Path) -> Result<Vec<Bundle>, String> {
        Ok(Vec::new())
    }

    fn open_with(&self, _path: &Path, _app: &Bundle) -> Result<(), String> {
        Err("Open With is not implemented on Windows yet (M5-14)".into())
    }
}

impl Audio for Windows {
    fn outputs(&self) -> Result<Outputs, String> {
        Ok(Outputs {
            devices: Vec::new(),
            selected: None,
            volume: None,
            can_set_volume: false,
            muted: None,
            can_mute: false,
        })
    }

    fn set_output(&self, _id: u32) -> Result<(), String> {
        Err("WASAPI output switching is not implemented on Windows yet (M5-25)".into())
    }

    fn set_volume(&self, _id: u32, _percent: u16) -> Result<(), String> {
        Err("WASAPI volume control is not implemented on Windows yet (M5-25)".into())
    }

    fn set_muted(&self, _id: u32, _muted: bool) -> Result<(), String> {
        Err("WASAPI mute control is not implemented on Windows yet (M5-25)".into())
    }

    fn processes(&self) -> Result<Vec<AudioProcess>, String> {
        Ok(Vec::new())
    }

    fn alive(&self, _app: &AudioProcess) -> bool {
        false
    }

    fn recording_allowed(&self) -> Result<(), String> {
        Ok(())
    }

    fn start(
        &self,
        _app: &AudioProcess,
        _device: &Output,
        _percent: u16,
    ) -> Result<Box<dyn Stream>, String> {
        Err("WASAPI per-app volume mixing is not implemented on Windows yet (M5-25)".into())
    }
}

impl HeadphoneAudio for Windows {
    fn listen(&self, _changed: SyncSender<()>) -> Result<Box<dyn Send>, String> {
        Ok(Box::new(()))
    }

    fn endpoint(&self) -> Result<Endpoint, String> {
        Ok(Endpoint::Other)
    }

    fn set_speaker_mute(&self, _expected: &Speakers, _mute: bool) -> Result<(), String> {
        Err("Headphone disconnect protection is not implemented on Windows yet (M5-26)".into())
    }

    fn pause(&self) -> Result<(), String> {
        Err("Media pause is not implemented on Windows yet (M5-26)".into())
    }

    fn confirm_quiet(&self) -> Result<(), String> {
        Ok(())
    }
}

impl Power for Windows {
    fn observe(&self, _apps: &[String]) -> Result<Conditions, String> {
        Ok(Conditions::default())
    }

    fn assert_awake(&self, _display: bool) -> Result<Box<dyn Send>, String> {
        Err("Keep Awake power requests are not implemented on Windows yet (M5-22)".into())
    }

    fn move_pointer(&self) -> Result<(), String> {
        Err("Pointer movement is not implemented on Windows yet (M5-22)".into())
    }

    fn display_warning(&self) -> Option<String> {
        None
    }

    fn notify_power(&self, _message: &str) {}
}

impl LidControl for Windows {
    fn recover_lid(&self, _data: &Path) -> Result<bool, String> {
        Ok(false)
    }

    fn lid_ready(&self) -> bool {
        false
    }

    fn setup_lid(&self) -> Result<(), String> {
        Err("Closed-lid power plan setup is not implemented on Windows yet (M5-23)".into())
    }

    fn enable_lid(&self, _data: &Path) -> Result<Box<dyn LidSession>, String> {
        Err("Closed-lid mode is not implemented on Windows yet (M5-23)".into())
    }
}

impl InputGuard for Windows {
    fn check_start(&self) -> Result<(), String> {
        Err("Cleaning mode keyboard hook is not implemented on Windows yet (M5-24)".into())
    }

    fn run(self, _notify: &mut dyn FnMut(Input) -> bool) -> Result<(), String> {
        Err("Cleaning mode keyboard hook is not implemented on Windows yet (M5-24)".into())
    }
}

impl Login for Windows {
    fn login_status(&self) -> LoginStatus {
        LoginStatus::Unavailable
    }

    fn set_login_enabled(&self, _enabled: bool) -> Result<LoginStatus, String> {
        Err("Start at login is not implemented on Windows yet (M5-12)".into())
    }

    fn launch(&self) -> Result<Launch, String> {
        Ok(Launch::Ordinary)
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
        _data: &Path,
        _accept: impl Fn(LocalStream) + Send + 'static,
    ) -> io::Result<SocketServer> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "Named pipe IPC is not implemented on Windows yet (M5-04)",
        ))
    }

    fn connect(&self, _data: &Path) -> io::Result<LocalStream> {
        Err(io::Error::new(
            ErrorKind::NotFound,
            "Named pipe IPC is not implemented on Windows yet (M5-04)",
        ))
    }
}

impl Processes for Windows {
    fn processes(&self, _names: &[String]) -> Result<Vec<Process>, String> {
        Ok(Vec::new())
    }

    fn open_server(&self, _names: &[String], _id: &str) -> Result<(), String> {
        Err("Dev server listing is not implemented on Windows yet (M5-21)".into())
    }

    fn stop_server(&self, _names: &[String], _id: &str, _force: bool) -> Result<(), String> {
        Err("Dev server controls are not implemented on Windows yet (M5-21)".into())
    }
}

impl Rates for Windows {
    fn fiat(&self) -> Result<Vec<u8>, String> {
        Err("Exchange rate download is not implemented on Windows yet (M5-15)".into())
    }

    fn crypto(&self, _date: (i32, u8, u8), _mirror: bool) -> Result<Option<Vec<u8>>, String> {
        Err("Exchange rate download is not implemented on Windows yet (M5-15)".into())
    }
}

impl Secrets for Windows {
    fn secret_get(&self, _service: &str, _account: &str) -> Result<Option<String>, String> {
        Err("Windows Credential Manager integration is not implemented yet (M5-17)".into())
    }

    fn secret_set(&self, _service: &str, _account: &str, _value: &str) -> Result<(), String> {
        Err("Windows Credential Manager integration is not implemented yet (M5-17)".into())
    }

    fn secret_delete(&self, _service: &str, _account: &str) -> Result<(), String> {
        Err("Windows Credential Manager integration is not implemented yet (M5-17)".into())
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
        Err("No current player".into())
    }

    fn control(&self, _action: &str) -> Result<(), String> {
        Err("Now Playing controls are not implemented on Windows yet (M5-26)".into())
    }
}

/// Pure-Rust SHA-256 (FIPS 180-4) so Windows never depends on CommonCrypto or OpenSSL.
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity((data.len() + 9 + 63) & !63);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}
