//! Auto-updater core: strict SemVer 2.0.0 comparison, manifest validation,
//! pure-Rust SHA-256 verification, quiet-moment install gating, and persisted
//! Keep Awake / Volume Mixer resume state across update restarts.

use crate::config::{MAX_UPDATE_CHECK_INTERVAL_HOURS, MIN_UPDATE_CHECK_INTERVAL_HOURS};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    collections::HashMap,
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

const RESTART_STATE_FILE: &str = "update-restart.json";
const META_STATE_FILE: &str = "update-meta.json";

/// Target platform/architecture key in an [`UpdateManifest`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateTarget {
    MacosArm64,
    MacosX64,
    WindowsX64,
}

impl UpdateTarget {
    pub const fn current() -> Option<Self> {
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            Some(Self::MacosArm64)
        } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
            Some(Self::MacosX64)
        } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
            Some(Self::WindowsX64)
        } else {
            None
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::MacosArm64 => "macos_arm64",
            Self::MacosX64 => "macos_x64",
            Self::WindowsX64 => "windows_x64",
        }
    }
}

/// A single downloadable platform archive entry inside an [`UpdateManifest`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformAsset {
    pub url: String,
    pub sha256: String,
    pub signature: String,
}

impl PlatformAsset {
    pub fn validate(&self, label: &str) -> Result<(), String> {
        if !valid_https_url(&self.url) {
            return Err(format!(
                "Invalid asset URL for {label}: expected an https:// URL without credentials"
            ));
        }
        if parse_sha256_hex(&self.sha256).is_none() {
            return Err(format!(
                "Invalid SHA-256 digest for {label}: expected 64 hexadecimal characters"
            ));
        }
        if self.signature.trim().is_empty() || self.signature.chars().any(char::is_control) {
            return Err(format!(
                "Invalid signature for {label}: expected a non-empty signature string"
            ));
        }
        Ok(())
    }
}

/// Release manifest published on GitHub Releases (or an overridden HTTPS feed).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    pub published_at: String,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub macos_arm64: Option<PlatformAsset>,
    #[serde(default)]
    pub macos_x64: Option<PlatformAsset>,
    #[serde(default)]
    pub windows_x64: Option<PlatformAsset>,
}

impl UpdateManifest {
    pub fn parse(json: &str) -> Result<Self, String> {
        let manifest: Self =
            serde_json::from_str(json).map_err(|e| format!("Invalid update manifest JSON: {e}"))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<(), String> {
        SemVer::parse(&self.version)?;
        if self.published_at.trim().is_empty() || self.published_at.chars().any(char::is_control) {
            return Err("Invalid update manifest: published_at must be non-empty".into());
        }
        let mut asset_count = 0usize;
        for (label, asset) in [
            ("macos_arm64", self.macos_arm64.as_ref()),
            ("macos_x64", self.macos_x64.as_ref()),
            ("windows_x64", self.windows_x64.as_ref()),
        ] {
            if let Some(asset) = asset {
                asset.validate(label)?;
                asset_count += 1;
            }
        }
        if asset_count == 0 {
            return Err("Invalid update manifest: no platform assets defined".into());
        }
        Ok(())
    }

    pub fn asset_for(&self, target: UpdateTarget) -> Option<&PlatformAsset> {
        match target {
            UpdateTarget::MacosArm64 => self.macos_arm64.as_ref(),
            UpdateTarget::MacosX64 => self.macos_x64.as_ref(),
            UpdateTarget::WindowsX64 => self.windows_x64.as_ref(),
        }
    }
}

/// A single pre-release identifier per SemVer 2.0.0 §9 / §11.4.
/// Variant order enforces §11.4.3: numeric identifiers always sort below alphanumeric ones.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PreId {
    Numeric(u64),
    AlphaNumeric(String),
}

impl fmt::Display for PreId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Numeric(n) => write!(f, "{n}"),
            Self::AlphaNumeric(s) => f.write_str(s),
        }
    }
}

/// Strict Semantic Versioning 2.0.0 parser and comparator.
/// Precedence ignores build metadata per SemVer 2.0.0 §10.
#[derive(Clone, Debug)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Vec<PreId>,
    pub build: Option<String>,
}

impl SemVer {
    pub fn parse(raw: &str) -> Result<Self, String> {
        if raw.is_empty() || raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(format!("Invalid SemVer '{raw}': must not be empty or contain whitespace"));
        }
        let (without_build, build) = match raw.split_once('+') {
            Some((head, b)) => {
                validate_build_metadata(b, raw)?;
                (head, Some(b.to_owned()))
            }
            None => (raw, None),
        };
        let (core, pre_str) = match without_build.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (without_build, None),
        };
        let mut core_parts = core.split('.');
        let major = parse_numeric_id(core_parts.next().unwrap_or_default(), raw)?;
        let minor = parse_numeric_id(core_parts.next().unwrap_or_default(), raw)?;
        let patch = parse_numeric_id(core_parts.next().unwrap_or_default(), raw)?;
        if core_parts.next().is_some() {
            return Err(format!(
                "Invalid SemVer '{raw}': expected MAJOR.MINOR.PATCH"
            ));
        }
        let mut pre = Vec::new();
        if let Some(pre_str) = pre_str {
            if pre_str.is_empty() {
                return Err(format!(
                    "Invalid SemVer '{raw}': empty pre-release identifier"
                ));
            }
            for part in pre_str.split('.') {
                if part.is_empty()
                    || !part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                {
                    return Err(format!(
                        "Invalid SemVer '{raw}': bad pre-release identifier '{part}'"
                    ));
                }
                if part.bytes().all(|b| b.is_ascii_digit()) {
                    pre.push(PreId::Numeric(parse_numeric_id(part, raw)?));
                } else {
                    pre.push(PreId::AlphaNumeric(part.to_owned()));
                }
            }
        }
        Ok(Self {
            major,
            minor,
            patch,
            pre,
            build,
        })
    }

    pub fn is_newer(current: &str, candidate: &str) -> Result<bool, String> {
        let current = Self::parse(current)?;
        let candidate = Self::parse(candidate)?;
        Ok(candidate > current)
    }
}

impl PartialEq for SemVer {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for SemVer {}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            f.write_str("-")?;
            for (idx, part) in self.pre.iter().enumerate() {
                if idx > 0 {
                    f.write_str(".")?;
                }
                write!(f, "{part}")?;
            }
        }
        if let Some(build) = &self.build {
            write!(f, "+{build}")?;
        }
        Ok(())
    }
}

fn parse_numeric_id(part: &str, raw: &str) -> Result<u64, String> {
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("Invalid SemVer '{raw}': expected numeric identifier"));
    }
    if part.len() > 1 && part.starts_with('0') {
        return Err(format!(
            "Invalid SemVer '{raw}': leading zero in numeric identifier '{part}'"
        ));
    }
    part.parse::<u64>()
        .map_err(|_| format!("Invalid SemVer '{raw}': numeric overflow in '{part}'"))
}

fn validate_build_metadata(build: &str, raw: &str) -> Result<(), String> {
    if build.is_empty() {
        return Err(format!("Invalid SemVer '{raw}': empty build metadata"));
    }
    for part in build.split('.') {
        if part.is_empty()
            || !part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(format!(
                "Invalid SemVer '{raw}': bad build metadata identifier '{part}'"
            ));
        }
    }
    Ok(())
}

/// Top-level convenience wrapper for strict SemVer comparison.
pub fn is_newer(current: &str, candidate: &str) -> Result<bool, String> {
    SemVer::is_newer(current, candidate)
}

/// Lifecycle state of the auto-updater.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "data", rename_all = "camelCase")]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    Available {
        version: String,
        notes: Option<String>,
        url: String,
        sha256: String,
    },
    ReadyToRestart {
        version: String,
        notes: Option<String>,
        archive_path: PathBuf,
    },
    UpToDate,
    Error(String),
}

/// Policy deciding whether a background update may restart automatically.
pub struct QuietMomentPolicy;

impl QuietMomentPolicy {
    /// Required user idle duration (5 minutes) for unattended installs.
    pub const DEFAULT_IDLE_SECONDS: u64 = 5 * 60;

    /// Core quiet-moment gate: only auto-install when the palette is hidden,
    /// cleaning mode is inactive, and no script commands are running.
    pub fn can_auto_install(
        palette_visible: bool,
        cleaning_active: bool,
        active_script_count: usize,
    ) -> bool {
        !palette_visible && !cleaning_active && active_script_count == 0
    }

    /// Extended quiet-moment gate matching docs/DESIGN.md: also requires
    /// >= 5 minutes of user idle time, an open lid, and no modified playing audio.
    pub fn can_auto_install_full(
        palette_visible: bool,
        cleaning_active: bool,
        active_script_count: usize,
        idle_seconds: u64,
        lid_closed: bool,
        playing_modified_audio: bool,
    ) -> bool {
        Self::can_auto_install(palette_visible, cleaning_active, active_script_count)
            && idle_seconds >= Self::DEFAULT_IDLE_SECONDS
            && !lid_closed
            && !playing_modified_audio
    }
}

/// Keep Awake state captured immediately before an update restart.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeepAwakeSnapshot {
    pub active: bool,
    pub manual: bool,
    pub until_epoch: Option<i64>,
    pub display_may_sleep: bool,
    pub lid_closed: bool,
    pub suppressed: bool,
}

/// Per-app Volume Mixer state captured immediately before an update restart.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MixerAppSnapshot {
    pub id: String,
    pub bundle: String,
    pub volume: u16,
    pub muted: bool,
}

/// Aggregate Volume Mixer snapshot preserved across an update restart.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MixerSnapshot {
    pub output_id: Option<u32>,
    pub apps: Vec<MixerAppSnapshot>,
}

/// Persisted snapshot restored on the next launch after an update restart.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestartState {
    pub version: Option<String>,
    pub saved_at_epoch: u64,
    pub keep_awake: Option<KeepAwakeSnapshot>,
    pub mixer: Option<MixerSnapshot>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PersistedMeta {
    last_checked_epoch: Option<u64>,
}

#[derive(Default)]
struct Inner {
    state: UpdateState,
    last_checked_epoch: Option<u64>,
    restart_state: Option<RestartState>,
    data_dir: Option<PathBuf>,
}

/// Thread-safe auto-updater state machine owned by the kernel.
pub struct UpdateManager(Mutex<Inner>);

impl Default for UpdateManager {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdateManager {
    pub fn new() -> Self {
        Self(Mutex::new(Inner::default()))
    }

    pub fn open(data_dir: PathBuf) -> Self {
        let meta_path = data_dir.join(META_STATE_FILE);
        let last_checked_epoch = match read_json::<PersistedMeta>(&meta_path) {
            Ok(Some(meta)) => meta.last_checked_epoch,
            Ok(None) => None,
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                let _ = fs::remove_file(&meta_path);
                None
            }
            Err(_) => None,
        };
        let restart_path = data_dir.join(RESTART_STATE_FILE);
        let restart_state = match read_json::<RestartState>(&restart_path) {
            Ok(state) => state,
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                let _ = fs::remove_file(&restart_path);
                None
            }
            Err(_) => None,
        };
        Self(Mutex::new(Inner {
            state: UpdateState::Idle,
            last_checked_epoch,
            restart_state,
            data_dir: Some(data_dir),
        }))
    }

    pub fn status(&self) -> UpdateState {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).state.clone()
    }

    pub fn last_checked_epoch(&self) -> Option<u64> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_checked_epoch
    }

    pub fn set_last_checked_epoch(&self, epoch: u64) {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.last_checked_epoch = Some(epoch);
        persist_meta(&inner);
    }

    pub fn set_checking(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).state = UpdateState::Checking;
    }

    pub fn set_error(&self, message: impl Into<String>) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).state =
            UpdateState::Error(message.into());
    }

    pub fn is_check_due(&self, now_epoch: u64, interval_hours: u32) -> bool {
        let last = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_checked_epoch;
        let Some(last) = last else {
            return true;
        };
        let clamped_hours = interval_hours.clamp(
            MIN_UPDATE_CHECK_INTERVAL_HOURS,
            MAX_UPDATE_CHECK_INTERVAL_HOURS,
        );
        let interval_secs = u64::from(clamped_hours) * 3600;
        now_epoch.saturating_sub(last) >= interval_secs
    }

    pub fn apply_manifest(
        &self,
        current_version: &str,
        manifest_json: &str,
    ) -> Result<UpdateState, String> {
        let target = UpdateTarget::current()
            .ok_or_else(|| "Automatic updates are not supported on this platform".to_owned())?;
        self.apply_manifest_for_target(current_version, manifest_json, target, now_epoch())
    }

    pub fn apply_manifest_for_target(
        &self,
        current_version: &str,
        manifest_json: &str,
        target: UpdateTarget,
        checked_at_epoch: u64,
    ) -> Result<UpdateState, String> {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let parsed = match (
            SemVer::parse(current_version),
            UpdateManifest::parse(manifest_json),
        ) {
            (Ok(current), Ok(manifest)) => (current, manifest),
            (Err(err), _) | (_, Err(err)) => {
                inner.state = UpdateState::Error(err.clone());
                return Err(err);
            }
        };
        let (current, manifest) = parsed;
        let candidate = SemVer::parse(&manifest.version).map_err(|err| {
            inner.state = UpdateState::Error(err.clone());
            err
        })?;
        inner.last_checked_epoch = Some(checked_at_epoch);
        persist_meta(&inner);

        if candidate <= current {
            inner.state = UpdateState::UpToDate;
            return Ok(inner.state.clone());
        }

        let Some(asset) = manifest.asset_for(target) else {
            let err = format!(
                "Update {} has no asset for {}",
                manifest.version,
                target.label()
            );
            inner.state = UpdateState::Error(err.clone());
            return Err(err);
        };
        let url = asset.url.clone();
        let sha256 = asset.sha256.to_ascii_lowercase();

        inner.state = UpdateState::Available {
            version: manifest.version,
            notes: manifest.notes,
            url,
            sha256,
        };
        Ok(inner.state.clone())
    }

    pub fn mark_downloaded(
        &self,
        archive_path: impl Into<PathBuf>,
        actual_sha256: &str,
    ) -> Result<UpdateState, String> {
        let archive_path = archive_path.into();
        if archive_path.as_os_str().is_empty() {
            return Err("Archive path must not be empty".into());
        }
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let (version, notes, expected_sha256) = match &inner.state {
            UpdateState::Available {
                version,
                notes,
                sha256,
                ..
            } => (version.clone(), notes.clone(), sha256.clone()),
            _ => return Err("No available update to mark as downloaded".into()),
        };

        let Some(expected_bytes) = parse_sha256_hex(&expected_sha256) else {
            let err = "Expected SHA-256 digest is invalid".to_owned();
            inner.state = UpdateState::Error(err.clone());
            return Err(err);
        };
        let Some(actual_bytes) = parse_sha256_hex(actual_sha256) else {
            let err = "Downloaded archive SHA-256 digest is malformed".to_owned();
            inner.state = UpdateState::Error(err.clone());
            return Err(err);
        };
        if !constant_time_eq(&expected_bytes, &actual_bytes) {
            let err = format!(
                "Downloaded archive SHA-256 mismatch for version {version}: expected {expected_sha256}"
            );
            inner.state = UpdateState::Error(err.clone());
            return Err(err);
        }

        inner.state = UpdateState::ReadyToRestart {
            version,
            notes,
            archive_path,
        };
        Ok(inner.state.clone())
    }

    pub fn verify_and_mark_downloaded(&self, archive_path: &Path) -> Result<UpdateState, String> {
        let bytes = fs::read(archive_path)
            .map_err(|e| format!("Failed to read {}: {e}", archive_path.display()))?;
        let digest = sha256_hex(&bytes);
        self.mark_downloaded(archive_path, &digest)
    }

    pub fn prepare_restart(
        &self,
        keep_awake_snapshot: Option<KeepAwakeSnapshot>,
        mixer_snapshot: Option<MixerSnapshot>,
    ) -> Result<RestartState, String> {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let version = match &inner.state {
            UpdateState::ReadyToRestart { version, .. }
            | UpdateState::Available { version, .. } => Some(version.clone()),
            _ => None,
        };
        let snapshot = RestartState {
            version,
            saved_at_epoch: now_epoch(),
            keep_awake: keep_awake_snapshot,
            mixer: mixer_snapshot,
        };
        if let Some(dir) = &inner.data_dir {
            let bytes = serde_json::to_vec(&snapshot).map_err(|e| e.to_string())?;
            crate::store::write_atomic(&dir.join(RESTART_STATE_FILE), &bytes)
                .map_err(|e| format!("Failed to persist update restart snapshot: {e}"))?;
        }
        inner.restart_state = Some(snapshot.clone());
        Ok(snapshot)
    }

    pub fn take_restart_snapshot(&self) -> Result<Option<RestartState>, String> {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let disk_path = inner.data_dir.as_ref().map(|d| d.join(RESTART_STATE_FILE));
        let snapshot = match inner.restart_state.take() {
            Some(s) => Some(s),
            None => match &disk_path {
                Some(path) => match read_json::<RestartState>(path) {
                    Ok(state) => state,
                    Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                        let _ = fs::remove_file(path);
                        None
                    }
                    Err(e) => {
                        return Err(format!("Failed to read update restart snapshot: {e}"));
                    }
                },
                None => None,
            },
        };
        if let Some(path) = disk_path {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(format!("Failed to clear update restart snapshot: {e}"));
                }
            }
        }
        Ok(snapshot)
    }

    pub fn has_restart_snapshot(&self) -> bool {
        let inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if inner.restart_state.is_some() {
            return true;
        }
        inner
            .data_dir
            .as_ref()
            .is_some_and(|dir| dir.join(RESTART_STATE_FILE).is_file())
    }
}

/// Shared per-profile `UpdateManager` lookup used by `api::dispatch` until
/// `Kernel` holds `UpdateManager` directly as a field.
pub(crate) fn for_data(data_dir: &Path) -> Arc<UpdateManager> {
    static REGISTRY: OnceLock<Mutex<HashMap<PathBuf, Arc<UpdateManager>>>> = OnceLock::new();
    let registry = REGISTRY.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = registry.lock().unwrap_or_else(|e| e.into_inner());
    map.entry(data_dir.to_path_buf())
        .or_insert_with(|| Arc::new(UpdateManager::open(data_dir.to_path_buf())))
        .clone()
}

fn persist_meta(inner: &Inner) {
    if let Some(dir) = &inner.data_dir {
        let meta = PersistedMeta {
            last_checked_epoch: inner.last_checked_epoch,
        };
        if let Ok(bytes) = serde_json::to_vec(&meta) {
            let _ = crate::store::write_atomic(&dir.join(META_STATE_FILE), &bytes);
        }
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> io::Result<Option<T>> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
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

fn parse_sha256_hex(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let bytes = hex.as_bytes();
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = hex_nibble(bytes[i * 2])?;
        let lo = hex_nibble(bytes[i * 2 + 1])?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn constant_time_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

// Pure-Rust FIPS 180-4 SHA-256 (zero external dependencies).
const SHA256_H0: [u32; 8] = [
    0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a,
    0x510e_527f, 0x9b05_688c, 0x1f83_d9ab, 0x5be0_cd19,
];

const SHA256_K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4, 0xab1c_5ed5,
    0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174,
    0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da,
    0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7, 0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967,
    0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85,
    0xa2bf_e8a1, 0xa81a_664b, 0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070,
    0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7, 0xc671_78f2,
];

fn sha256_compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([
            block[i * 4],
            block[i * 4 + 1],
            block[i * 4 + 2],
            block[i * 4 + 3],
        ]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA256_K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);

        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }

    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

/// Compute the raw 32-byte SHA-256 digest of `bytes`.
pub fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let mut state = SHA256_H0;
    let mut chunks = bytes.chunks_exact(64);
    for chunk in &mut chunks {
        let block: &[u8; 64] = chunk.try_into().expect("64-byte chunk");
        sha256_compress(&mut state, block);
    }

    let rem = chunks.remainder();
    let mut pad = [0u8; 128];
    pad[..rem.len()].copy_from_slice(rem);
    pad[rem.len()] = 0x80;

    let bit_len = (bytes.len() as u64).wrapping_mul(8);
    let total_pad_len = if rem.len() < 56 { 64 } else { 128 };
    pad[total_pad_len - 8..total_pad_len].copy_from_slice(&bit_len.to_be_bytes());

    let first: &[u8; 64] = pad[..64].try_into().expect("first padded block");
    sha256_compress(&mut state, first);
    if total_pad_len == 128 {
        let second: &[u8; 64] = pad[64..128].try_into().expect("second padded block");
        sha256_compress(&mut state, second);
    }

    let mut out = [0u8; 32];
    for (i, word) in state.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// Compute the lowercase 64-character hexadecimal SHA-256 digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = sha256_bytes(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Verify `bytes` against an expected 64-character hex SHA-256 digest in constant time.
pub fn verify_sha256(bytes: &[u8], expected_hex: &str) -> bool {
    let Some(expected) = parse_sha256_hex(expected_hex) else {
        return false;
    };
    let actual = sha256_bytes(bytes);
    constant_time_eq(&actual, &expected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const VALID_SHA: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    fn sample_manifest(version: &str) -> String {
        json!({
            "version": version,
            "published_at": "2026-12-25T10:00:00Z",
            "notes": "Bug fixes and performance improvements.",
            "macos_arm64": {
                "url": "https://github.com/frixaco/bip/releases/download/v0.2.0/Bip-macos-arm64.tar.gz",
                "sha256": VALID_SHA,
                "signature": "ed25519:dGVzdC1zaWduYXR1cmU="
            },
            "macos_x64": {
                "url": "https://github.com/frixaco/bip/releases/download/v0.2.0/Bip-macos-x64.tar.gz",
                "sha256": VALID_SHA,
                "signature": "ed25519:dGVzdC1zaWduYXR1cmU="
            },
            "windows_x64": {
                "url": "https://github.com/frixaco/bip/releases/download/v0.2.0/Bip-windows-x64.zip",
                "sha256": VALID_SHA,
                "signature": "ed25519:dGVzdC1zaWduYXR1cmU="
            }
        })
        .to_string()
    }

    #[test]
    fn semver_parsing_and_prerelease_precedence() {
        // Basic ordering
        assert!(is_newer("0.1.0", "0.2.0").unwrap());
        assert!(is_newer("0.1.0", "0.1.1").unwrap());
        assert!(is_newer("0.9.9", "1.0.0").unwrap());
        assert!(!is_newer("0.2.0", "0.2.0").unwrap());
        assert!(!is_newer("0.2.0", "0.1.9").unwrap());

        // SemVer 2.0.0 §11 pre-release ordering chain
        let chain = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
        ];
        for pair in chain.windows(2) {
            assert!(
                is_newer(pair[0], pair[1]).unwrap(),
                "expected {} < {}",
                pair[0],
                pair[1]
            );
            assert!(
                !is_newer(pair[1], pair[0]).unwrap(),
                "expected {} not < {}",
                pair[1],
                pair[0]
            );
        }

        // Numeric pre-release < alphanumeric pre-release
        assert!(is_newer("1.0.0-1", "1.0.0-alpha").unwrap());
        // Build metadata is ignored for precedence
        assert!(!is_newer("1.0.0+build.1", "1.0.0+build.2").unwrap());
        assert_eq!(
            SemVer::parse("1.0.0+20130313144700").unwrap(),
            SemVer::parse("1.0.0+exp.sha.5114f85").unwrap()
        );

        // Strict rejections
        for bad in [
            "",
            "v1.0.0",
            "1.0",
            "1.0.0.0",
            "01.0.0",
            "1.02.0",
            "1.0.03",
            "1.0.0-01",
            "1.0.0-",
            "1.0.0+",
            "1.0.0-alpha..1",
            "1.0.0+build..1",
            "1.0.0-alpha_1",
            " 1.0.0",
        ] {
            assert!(SemVer::parse(bad).is_err(), "expected SemVer error for '{bad}'");
        }
    }

    #[test]
    fn sha256_matches_nist_vectors_and_verifies_constant_time() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // 56-byte boundary (forces two padded blocks)
        let len_56 = b"0123456789abcdef0123456789abcdef0123456789abcdef01234567";
        assert_eq!(len_56.len(), 56);
        let expected_56 = sha256_hex(len_56);
        assert!(verify_sha256(len_56, &expected_56));
        assert!(verify_sha256(len_56, &expected_56.to_ascii_uppercase()));

        // Million 'a's NIST vector
        let million_a = vec![b'a'; 1_000_000];
        assert!(verify_sha256(
            &million_a,
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        ));

        // Mismatch and malformed hex rejected
        assert!(!verify_sha256(b"abc", VALID_SHA));
        assert!(!verify_sha256(b"", "not-hex"));
        assert!(!verify_sha256(b"", &VALID_SHA[..62]));
    }

    #[test]
    fn manifest_rejects_non_https_urls_and_bad_sha256() {
        assert!(UpdateManifest::parse(&sample_manifest("0.2.0")).is_ok());

        // Non-HTTPS URL rejected
        let http_manifest = json!({
            "version": "0.2.0",
            "published_at": "2026-12-25T10:00:00Z",
            "macos_arm64": {
                "url": "http://github.com/frixaco/bip/releases/download/v0.2.0/Bip.tar.gz",
                "sha256": VALID_SHA,
                "signature": "sig"
            }
        })
        .to_string();
        assert!(UpdateManifest::parse(&http_manifest).is_err());

        // URL with embedded credentials rejected
        let creds_manifest = json!({
            "version": "0.2.0",
            "published_at": "2026-12-25T10:00:00Z",
            "macos_arm64": {
                "url": "https://user:pass@example.com/Bip.tar.gz",
                "sha256": VALID_SHA,
                "signature": "sig"
            }
        })
        .to_string();
        assert!(UpdateManifest::parse(&creds_manifest).is_err());

        // Bad SHA-256 rejected
        let bad_sha_manifest = json!({
            "version": "0.2.0",
            "published_at": "2026-12-25T10:00:00Z",
            "macos_arm64": {
                "url": "https://example.com/Bip.tar.gz",
                "sha256": "deadbeef",
                "signature": "sig"
            }
        })
        .to_string();
        assert!(UpdateManifest::parse(&bad_sha_manifest).is_err());

        // Empty signature rejected
        let empty_sig_manifest = json!({
            "version": "0.2.0",
            "published_at": "2026-12-25T10:00:00Z",
            "macos_arm64": {
                "url": "https://example.com/Bip.tar.gz",
                "sha256": VALID_SHA,
                "signature": "   "
            }
        })
        .to_string();
        assert!(UpdateManifest::parse(&empty_sig_manifest).is_err());

        // Missing all assets rejected
        let no_assets = json!({
            "version": "0.2.0",
            "published_at": "2026-12-25T10:00:00Z"
        })
        .to_string();
        assert!(UpdateManifest::parse(&no_assets).is_err());
    }

    #[test]
    fn daily_schedule_gating_and_manifest_application() {
        let dir = tempfile::tempdir().unwrap();
        let manager = UpdateManager::open(dir.path().to_path_buf());
        assert_eq!(manager.status(), UpdateState::Idle);
        assert!(manager.is_check_due(1_700_000_000, 24));

        // Up-to-date check records timestamp and gates further checks for 24h
        let state = manager
            .apply_manifest_for_target(
                "0.2.0",
                &sample_manifest("0.2.0"),
                UpdateTarget::MacosArm64,
                1_700_000_000,
            )
            .unwrap();
        assert_eq!(state, UpdateState::UpToDate);
        assert!(!manager.is_check_due(1_700_000_000 + 23 * 3600, 24));
        assert!(manager.is_check_due(1_700_000_000 + 24 * 3600, 24));
        // Clock moving backward does not trigger a spurious check
        assert!(!manager.is_check_due(1_699_999_000, 24));

        // Re-opening from disk preserves last_checked_epoch
        let reopened = UpdateManager::open(dir.path().to_path_buf());
        assert_eq!(reopened.last_checked_epoch(), Some(1_700_000_000));
        assert!(!reopened.is_check_due(1_700_000_000 + 3600, 24));

        // Newer manifest transitions to Available and then ReadyToRestart after SHA-256 verification
        let available = manager
            .apply_manifest_for_target(
                "0.1.0",
                &sample_manifest("0.2.0"),
                UpdateTarget::MacosArm64,
                1_700_100_000,
            )
            .unwrap();
        assert!(matches!(
            available,
            UpdateState::Available { ref version, .. } if version == "0.2.0"
        ));

        // Bad SHA fails and transitions to Error
        let bad = manager.mark_downloaded("/tmp/Bip.tar.gz", &"0".repeat(64));
        assert!(bad.is_err());
        assert!(matches!(manager.status(), UpdateState::Error(_)));

        // Re-apply and verify real file on disk
        manager
            .apply_manifest_for_target(
                "0.1.0",
                &sample_manifest("0.2.0"),
                UpdateTarget::MacosArm64,
                1_700_100_001,
            )
            .unwrap();
        let archive = dir.path().join("Bip-0.2.0.tar.gz");
        fs::write(&archive, b"").unwrap(); // SHA-256 of empty bytes == VALID_SHA
        let ready = manager.verify_and_mark_downloaded(&archive).unwrap();
        assert_eq!(
            ready,
            UpdateState::ReadyToRestart {
                version: "0.2.0".into(),
                notes: Some("Bug fixes and performance improvements.".into()),
                archive_path: archive,
            }
        );
    }

    #[test]
    fn quiet_moment_policy_gates_auto_install() {
        assert!(QuietMomentPolicy::can_auto_install(false, false, 0));
        assert!(!QuietMomentPolicy::can_auto_install(true, false, 0));
        assert!(!QuietMomentPolicy::can_auto_install(false, true, 0));
        assert!(!QuietMomentPolicy::can_auto_install(false, false, 1));

        assert!(QuietMomentPolicy::can_auto_install_full(
            false, false, 0, 300, false, false
        ));
        assert!(!QuietMomentPolicy::can_auto_install_full(
            false, false, 0, 299, false, false
        ));
        assert!(!QuietMomentPolicy::can_auto_install_full(
            false, false, 0, 600, true, false
        ));
        assert!(!QuietMomentPolicy::can_auto_install_full(
            false, false, 0, 600, false, true
        ));
    }

    #[test]
    fn restart_snapshot_preserves_keep_awake_and_mixer_across_restart() {
        let dir = tempfile::tempdir().unwrap();
        let manager = UpdateManager::open(dir.path().to_path_buf());
        manager
            .apply_manifest_for_target(
                "0.1.0",
                &sample_manifest("0.2.0"),
                UpdateTarget::MacosArm64,
                1_700_000_000,
            )
            .unwrap();
        manager
            .mark_downloaded(dir.path().join("Bip.tar.gz"), VALID_SHA)
            .unwrap();

        let keep_awake = KeepAwakeSnapshot {
            active: true,
            manual: true,
            until_epoch: Some(1_700_007_200),
            display_may_sleep: false,
            lid_closed: true,
            suppressed: false,
        };
        let mixer = MixerSnapshot {
            output_id: Some(42),
            apps: vec![
                MixerAppSnapshot {
                    id: "com.spotify.client".into(),
                    bundle: "com.spotify.client".into(),
                    volume: 140,
                    muted: false,
                },
                MixerAppSnapshot {
                    id: "com.apple.Safari".into(),
                    bundle: "com.apple.Safari".into(),
                    volume: 100,
                    muted: true,
                },
            ],
        };

        let saved = manager
            .prepare_restart(Some(keep_awake.clone()), Some(mixer.clone()))
            .unwrap();
        assert_eq!(saved.version.as_deref(), Some("0.2.0"));
        assert!(manager.has_restart_snapshot());

        // Simulate fresh process launch reading from the same data directory
        let relaunched = UpdateManager::open(dir.path().to_path_buf());
        assert!(relaunched.has_restart_snapshot());
        let restored = relaunched.take_restart_snapshot().unwrap().unwrap();
        assert_eq!(restored.version.as_deref(), Some("0.2.0"));
        assert_eq!(restored.keep_awake, Some(keep_awake));
        assert_eq!(restored.mixer, Some(mixer));

        // Consumed once: second take returns None and file is removed
        assert!(!relaunched.has_restart_snapshot());
        assert_eq!(relaunched.take_restart_snapshot().unwrap(), None);
        assert!(!dir.path().join(RESTART_STATE_FILE).exists());
    }

    #[test]
    fn semver_overflow_uppercase_sha_permissions_0600_and_corrupt_json_recovery() {
        // SemVer overflow and boundary identifiers
        assert!(SemVer::parse(&format!("{}.0.0", u64::MAX)).is_ok());
        assert!(SemVer::parse("18446744073709551616.0.0").is_err());
        assert!(SemVer::parse("1.0.0-18446744073709551616").is_err());
        assert!(SemVer::parse("1.0.0-0").is_ok());
        assert!(SemVer::parse("1.0.0-00").is_err());
        assert!(SemVer::parse("1.0.0-0a").is_ok());
        assert!(SemVer::parse("1.0.0+001").is_ok());
        assert!(SemVer::parse("1.0.0+a+b").is_err());
        assert!(is_newer("1.0.0-alpha.1", "1.0.0-alpha.beta").unwrap());

        let dir = tempfile::tempdir().unwrap();
        let manager = UpdateManager::open(dir.path().to_path_buf());

        // Uppercase SHA-256 in both manifest and mark_downloaded works case-insensitively.
        let upper_manifest = sample_manifest("0.2.0").replace(VALID_SHA, &VALID_SHA.to_ascii_uppercase());
        manager
            .apply_manifest_for_target(
                "0.1.0",
                &upper_manifest,
                UpdateTarget::MacosArm64,
                1_700_000_000,
            )
            .unwrap();
        manager
            .mark_downloaded(dir.path().join("Bip.tar.gz"), &VALID_SHA.to_ascii_uppercase())
            .unwrap();
        manager.prepare_restart(None, None).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let restart_mode = fs::metadata(dir.path().join(RESTART_STATE_FILE))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            let meta_mode = fs::metadata(dir.path().join(META_STATE_FILE))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(restart_mode, 0o600);
            assert_eq!(meta_mode, 0o600);
        }

        // Corrupt JSON before open() is cleaned up cleanly.
        let restart_path = dir.path().join(RESTART_STATE_FILE);
        let meta_path = dir.path().join(META_STATE_FILE);
        fs::write(&restart_path, b"{truncated").unwrap();
        fs::write(&meta_path, b"not-json").unwrap();
        let recovered = UpdateManager::open(dir.path().to_path_buf());
        assert!(!recovered.has_restart_snapshot());
        assert_eq!(recovered.last_checked_epoch(), None);
        assert_eq!(recovered.take_restart_snapshot().unwrap(), None);
        assert!(!restart_path.exists());
        assert!(!meta_path.exists());

        // Corrupt JSON written after open() is also recovered cleanly on take_restart_snapshot().
        fs::write(&restart_path, b"{bad-json").unwrap();
        assert_eq!(recovered.take_restart_snapshot().unwrap(), None);
        assert!(!recovered.has_restart_snapshot());
        assert!(!restart_path.exists());
    }
}
