//! Auto-updater coordination owned by the kernel: check-cadence persistence,
//! update lifecycle state, quiet-moment install gating, and one-shot
//! Keep Awake / Volume Mixer resume snapshots across update restarts.
//!
//! Cryptographic verification (Ed25519 manifest/package/delta signatures) and
//! archive downloads are handled by NSH 0.11's `nsh/updater` runtime.

use crate::config::{MAX_UPDATE_CHECK_INTERVAL_HOURS, MIN_UPDATE_CHECK_INTERVAL_HOURS};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

const RESTART_STATE_FILE: &str = "update-restart.json";
const META_STATE_FILE: &str = "update-meta.json";

/// Lifecycle state of the auto-updater.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "data", rename_all = "camelCase")]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    ReadyToRestart {
        version: String,
        notes: Option<String>,
    },
    UpToDate,
    Error(String),
}

/// Policy deciding whether a background update may restart automatically.
pub struct QuietMomentPolicy;

impl QuietMomentPolicy {
    /// Core quiet-moment gate: only auto-install when the palette is hidden,
    /// cleaning mode is inactive, and no script commands are running.
    pub fn can_auto_install(
        palette_visible: bool,
        cleaning_active: bool,
        active_script_count: usize,
    ) -> bool {
        !palette_visible && !cleaning_active && active_script_count == 0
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

/// Thread-safe auto-updater state machine owned directly by `Kernel`.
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
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .state
            .clone()
    }

    pub fn last_checked_epoch(&self) -> Option<u64> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_checked_epoch
    }

    pub fn set_checking(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).state = UpdateState::Checking;
    }

    pub fn set_error(&self, message: impl Into<String>) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).state =
            UpdateState::Error(message.into());
    }

    /// Record a completed update check timestamp and mark the current status up-to-date
    /// (unless a verified update is already marked ready to restart).
    pub fn record_check(&self, now_epoch: u64) -> UpdateState {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.last_checked_epoch = Some(now_epoch);
        if !matches!(inner.state, UpdateState::ReadyToRestart { .. }) {
            inner.state = UpdateState::UpToDate;
        }
        persist_meta(&inner);
        inner.state.clone()
    }

    /// Mark an update verified and downloaded by `nsh/updater` as ready to restart.
    pub fn mark_ready(&self, version: impl Into<String>, notes: Option<String>) -> UpdateState {
        let version = version.into();
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.last_checked_epoch = Some(now_epoch());
        inner.state = UpdateState::ReadyToRestart { version, notes };
        persist_meta(&inner);
        inner.state.clone()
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

    pub fn prepare_restart(
        &self,
        keep_awake_snapshot: Option<KeepAwakeSnapshot>,
        mixer_snapshot: Option<MixerSnapshot>,
    ) -> Result<RestartState, String> {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let version = match &inner.state {
            UpdateState::ReadyToRestart { version, .. } => Some(version.clone()),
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

/// Restore Keep Awake and Volume Mixer resume state captured prior to an update restart.
pub(crate) fn restore_restart_snapshot(
    data: &Path,
    mixer: &crate::audio::Mixer,
    snapshot: &RestartState,
) {
    if let Some(keep_awake) = &snapshot.keep_awake
        && keep_awake.active
    {
        crate::power::restore_restart_snapshot(data, keep_awake);
    }
    if let Some(mixer_snap) = &snapshot.mixer {
        if let Some(output_id) = mixer_snap.output_id {
            let _ = mixer.set_output(output_id);
        }
        for app in &mixer_snap.apps {
            if app.volume != 100 {
                let _ = mixer.set_app_volume(&app.id, app.volume);
            }
            if app.muted {
                let _ = mixer.set_app_muted(&app.id, true);
            }
        }
    }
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

pub(crate) fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn quiet_moment_policy_blocks_when_user_is_active() {
        assert!(QuietMomentPolicy::can_auto_install(false, false, 0));
        assert!(!QuietMomentPolicy::can_auto_install(true, false, 0));
        assert!(!QuietMomentPolicy::can_auto_install(false, true, 0));
        assert!(!QuietMomentPolicy::can_auto_install(false, false, 1));
    }

    #[test]
    fn record_check_persists_cadence_and_clamps_interval() {
        let dir = tempdir().unwrap();
        let mgr = UpdateManager::open(dir.path().to_path_buf());
        assert_eq!(mgr.status(), UpdateState::Idle);
        assert_eq!(mgr.last_checked_epoch(), None);
        assert!(mgr.is_check_due(1_700_000_000, 24));

        let state = mgr.record_check(1_700_000_000);
        assert_eq!(state, UpdateState::UpToDate);
        assert_eq!(mgr.last_checked_epoch(), Some(1_700_000_000));
        assert!(!mgr.is_check_due(1_700_000_000 + 3600 * 23, 24));
        assert!(mgr.is_check_due(1_700_000_000 + 3600 * 24, 24));

        // Clamping: 0 hours clamps to MIN (1h), 999 clamps to MAX (168h).
        assert!(!mgr.is_check_due(1_700_000_000 + 1800, 0));
        assert!(mgr.is_check_due(1_700_000_000 + 3600, 0));
        assert!(!mgr.is_check_due(1_700_000_000 + 3600 * 167, 999));
        assert!(mgr.is_check_due(1_700_000_000 + 3600 * 168, 999));

        // Persisted across reopen.
        let reopened = UpdateManager::open(dir.path().to_path_buf());
        assert_eq!(reopened.last_checked_epoch(), Some(1_700_000_000));
        assert!(!reopened.is_check_due(1_700_000_000 + 1000, 24));
    }

    #[test]
    fn mark_ready_transitions_state_and_is_preserved_by_record_check() {
        let dir = tempdir().unwrap();
        let mgr = UpdateManager::open(dir.path().to_path_buf());
        let ready = mgr.mark_ready("0.2.0", Some("Faster search".into()));
        assert_eq!(
            ready,
            UpdateState::ReadyToRestart {
                version: "0.2.0".into(),
                notes: Some("Faster search".into()),
            }
        );
        assert!(mgr.last_checked_epoch().is_some());

        // Recording another check timestamp does not erase an already-downloaded ReadyToRestart state.
        let after = mgr.record_check(1_700_050_000);
        assert_eq!(after, ready);
        assert_eq!(mgr.last_checked_epoch(), Some(1_700_050_000));
    }

    #[test]
    fn restart_state_persists_once_across_reopen_and_recovers_from_corruption() {
        let dir = tempdir().unwrap();
        let mgr = UpdateManager::open(dir.path().to_path_buf());
        mgr.mark_ready("0.2.1", None);
        assert!(!mgr.has_restart_snapshot());

        let keep_awake = KeepAwakeSnapshot {
            active: true,
            manual: true,
            until_epoch: Some(1_800_000_000),
            display_may_sleep: false,
            lid_closed: true,
            suppressed: false,
        };
        let mixer = MixerSnapshot {
            output_id: Some(42),
            apps: vec![MixerAppSnapshot {
                id: "app:spotify".into(),
                bundle: "com.spotify.client".into(),
                volume: 135,
                muted: false,
            }],
        };

        let saved = mgr
            .prepare_restart(Some(keep_awake.clone()), Some(mixer.clone()))
            .unwrap();
        assert_eq!(saved.version.as_deref(), Some("0.2.1"));
        assert!(mgr.has_restart_snapshot());

        // Simulate next launch reopening from disk and consuming snapshot once.
        let relaunched = UpdateManager::open(dir.path().to_path_buf());
        assert!(relaunched.has_restart_snapshot());
        let restored = relaunched.take_restart_snapshot().unwrap().unwrap();
        assert_eq!(restored.version.as_deref(), Some("0.2.1"));
        assert_eq!(restored.keep_awake, Some(keep_awake));
        assert_eq!(restored.mixer, Some(mixer));
        assert!(!relaunched.has_restart_snapshot());
        assert_eq!(relaunched.take_restart_snapshot().unwrap(), None);

        // Corrupt meta & restart files are quarantined cleanly on open.
        fs::write(dir.path().join(META_STATE_FILE), b"{corrupt").unwrap();
        fs::write(dir.path().join(RESTART_STATE_FILE), b"not json").unwrap();
        let recovered = UpdateManager::open(dir.path().to_path_buf());
        assert_eq!(recovered.last_checked_epoch(), None);
        assert!(!recovered.has_restart_snapshot());
        assert!(!dir.path().join(META_STATE_FILE).exists());
        assert!(!dir.path().join(RESTART_STATE_FILE).exists());
    }
}
