use super::Marker;
use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

const STATE: &str = "lid-restore.json";
const LOCK: &str = "lid.lock";

pub(super) fn pending(data: &Path, can_lock: bool) -> Result<bool, String> {
    // A dying guard may have acknowledged readiness without publishing its
    // first marker yet. In that case wait for it under the same lock.
    Ok(data.join(STATE).try_exists().map_err(|e| e.to_string())?
        || can_lock && data.join(LOCK).try_exists().map_err(|e| e.to_string())?)
}

// The marker is atomically replaced on each change. Lock a separate inode
// so a launchd restart cannot race the previous guard's EOF handler.
pub(super) struct Journal {
    data: PathBuf,
    pub(super) lock: File,
}

impl Journal {
    pub(super) fn lock(data: &Path, recovering: bool) -> Result<Self, String> {
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(data.join(LOCK))
            .map_err(|e| e.to_string())?;
        if !lock.metadata().is_ok_and(|m| m.is_file() && m.len() == 0) {
            return Err("Invalid lid recovery lock".into());
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match lock.try_lock() {
                Ok(()) => {
                    return Ok(Self {
                        data: data.into(),
                        lock,
                    });
                }
                Err(fs::TryLockError::WouldBlock) if recovering && Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(50));
                }
                Err(e) => return Err(format!("Cannot reserve lid recovery: {e}")),
            }
        }
    }

    pub(super) fn read(&self) -> io::Result<Option<Marker>> {
        let file = match File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.data.join(STATE))
        {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let meta = file.metadata()?;
        if !meta.is_file()
            || meta.uid() != unsafe { libc::geteuid() }
            || meta.mode() & 0o077 != 0
            || meta.len() > 128
        {
            return Err(io::Error::other("Untrusted lid recovery file"));
        }
        let (version, sleep, brightness): (u8, bool, Option<f32>) =
            serde_json::from_reader(file.take(129))?;
        if version != 1 || brightness.is_some_and(|n| !(0.0..=1.0).contains(&n)) {
            return Err(io::Error::other("Invalid lid recovery file"));
        }
        Ok(Some(Marker { sleep, brightness }))
    }

    pub(super) fn write(&self, marker: Option<Marker>) -> io::Result<()> {
        let path = self.data.join(STATE);
        if let Some(m) = marker {
            let tmp = self.data.join(".lid-restore.tmp");
            // Only an interrupted write under this same lock can be stale.
            if let Err(e) = fs::remove_file(&tmp)
                && e.kind() != ErrorKind::NotFound
            {
                return Err(e);
            }
            let file = File::options()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            serde_json::to_writer(&file, &(1u8, m.sleep, m.brightness))?;
            file.sync_all()?;
            fs::rename(tmp, path)?;
        } else {
            fs::remove_file(path)?;
        }
        File::open(&self.data)?.sync_all()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn journal_round_trips_and_removes_marker() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::lock(dir.path(), false).unwrap();
        assert_eq!(journal.read().unwrap(), None);

        let marker = Marker {
            sleep: true,
            brightness: Some(0.5),
        };
        journal.write(Some(marker)).unwrap();
        assert_eq!(journal.read().unwrap(), Some(marker));

        journal.write(None).unwrap();
        assert_eq!(journal.read().unwrap(), None);
    }

    #[test]
    fn journal_rejects_corrupt_json_wrong_version_bad_permissions_and_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::lock(dir.path(), false).unwrap();
        let state = dir.path().join(STATE);

        // Corrupt JSON
        fs::write(&state, b"{not json").unwrap();
        fs::set_permissions(&state, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(journal.read().is_err());

        // Version != 1
        fs::write(&state, b"[2,true,null]").unwrap();
        fs::set_permissions(&state, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(journal.read().is_err());

        // Brightness out of range
        fs::write(&state, b"[1,true,1.5]").unwrap();
        fs::set_permissions(&state, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(journal.read().is_err());

        // Overly permissive file mode (0o644)
        fs::write(&state, b"[1,true,0.5]").unwrap();
        fs::set_permissions(&state, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(journal.read().is_err());

        // Oversized file (> 128 bytes)
        fs::write(&state, vec![b' '; 200]).unwrap();
        fs::set_permissions(&state, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(journal.read().is_err());

        // Symlink rejected via O_NOFOLLOW
        fs::remove_file(&state).unwrap();
        let target = dir.path().join("real.json");
        fs::write(&target, b"[1,true,0.5]").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
        symlink(&target, &state).unwrap();
        assert!(journal.read().is_err());
    }
}
