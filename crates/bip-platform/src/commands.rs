//! OS command providers. Call these on a worker, not the UI thread.
mod files;
#[cfg(target_os = "macos")]
mod process;

#[cfg(target_os = "macos")]
pub(crate) use process::disclaim;
pub use files::OpenWith;
use std::{fs, io, path::Path, time::Duration};

pub const SYSTEM_ACTIONS: &[(&str, &str)] = &[
    ("lock", "Lock Screen"),
    ("sleep", "Sleep"),
    ("restart", "Restart"),
    ("shut-down", "Shut Down"),
    ("log-out", "Log Out"),
    ("toggle-appearance", "Toggle System Appearance"),
    ("toggle-bluetooth", "Toggle Bluetooth"),
    ("mute", "Toggle Mute"),
    ("hide-others", "Hide Other Applications"),
    ("eject", "Eject Removable Disks"),
    ("empty-trash", "Empty Trash"),
    ("quit-all", "Quit All Applications"),
];

pub struct Script<'a> {
    pub path: &'a Path,
    pub args: &'a [String],
    pub env: &'a serde_json::Value,
    pub cwd: Option<&'a Path>,
    pub silent: bool,
    /// Only this exact file content is cleared to use the launcher's permissions.
    pub approved: Option<&'a [u8]>,
    pub timeout: Duration,
}

pub struct ExecSpec<'a> {
    pub program: &'a str,
    pub args: &'a [String],
    pub env: &'a serde_json::Value,
    pub stdin: Option<&'a [u8]>,
    pub until_stdout: Option<&'a str>,
    pub inherit_permissions: bool,
    pub timeout: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecOutput {
    pub status: i32,
    pub stdout: String,
    pub stderr: String,
}

pub trait Commands {
    fn warm_env(&self) {}
    fn executable(&self, path: &Path) -> io::Result<fs::File>;
    fn digest(&self, bytes: &[u8]) -> [u8; 32];
    fn confirmation_token(&self) -> String;
    fn can_disclaim(&self) -> bool;
    fn script(&self, script: Script<'_>, output: &mut dyn FnMut(&[u8])) -> Result<String, String>;
    fn exec(&self, _spec: ExecSpec<'_>) -> Result<ExecOutput, String> {
        Err("Program execution unavailable".into())
    }
    fn system_action(&self, id: &str) -> Result<(), String>;
    /// Default confirmation prompt for destructive system actions, or None when unconfirmed by default.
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
    /// Identify a file or folder without following links anywhere in its path.
    fn trash_identity(&self, path: &Path) -> Result<(u64, u64), String>;
    /// Validate a standalone application and identify it across the confirmation dialog.
    fn uninstall_identity(&self, path: &Path) -> Result<(u64, u64), String>;
    /// Recheck the confirmed identity immediately before handing the URL to macOS.
    fn trash(&self, path: &Path, expected: (u64, u64)) -> Result<(), String>;
    fn file_action(&self, action: &str, path: &Path) -> Result<(), String>;
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{Commands, ExecOutput, ExecSpec, Script, files, process};
    use crate::{Mac, audio::Audio};
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};
    use objc2_foundation::{
        NSArray, NSBundle, NSFileManager, NSNumber, NSString, NSURL, NSURLVolumeIsEjectableKey,
        NSVolumeEnumerationOptions, ns_string,
    };
    use std::{
        fs, io,
        os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
        path::Path,
        process::{Command, Stdio},
        time::Duration,
    };

    impl Commands for Mac {
    fn warm_env(&self) {
        crate::shell_env::warm();
    }

    fn executable(&self, path: &Path) -> io::Result<fs::File> {
        // Even a FIFO accidentally placed in commands/ must not hang discovery,
        // and symlinks are rejected on script discovery/approval checks.
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
            .open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
            return Err(io::Error::other("Expected an executable file"));
        }
        Ok(file)
    }

    fn digest(&self, bytes: &[u8]) -> [u8; 32] {
        crate::crypto::sha256(bytes)
    }

    fn confirmation_token(&self) -> String {
        let mut bytes = [0; 16];
        // SAFETY: the array is writable for exactly the requested length.
        unsafe { libc::arc4random_buf(bytes.as_mut_ptr().cast(), bytes.len()) };
        format!("{:032x}", u128::from_ne_bytes(bytes))
    }

    fn can_disclaim(&self) -> bool {
        process::disclaim().is_some()
    }

    fn script(&self, script: Script<'_>, output: &mut dyn FnMut(&[u8])) -> Result<String, String> {
        process::run(script, output).map_err(|e| e.to_string())
    }

    fn exec(&self, spec: ExecSpec<'_>) -> Result<ExecOutput, String> {
        process::exec(spec).map_err(|e| e.to_string())
    }

    fn system_action(&self, id: &str) -> Result<(), String> {
        autoreleasepool(|_| match id {
            "lock" => lock(),
            "sleep" => tool("/usr/bin/pmset", &["sleepnow"]),
            // Without this option System Events always saves open windows.
            "restart" => tool(
                "/usr/bin/osascript",
                &[
                    "-e",
                    "tell application \"System Events\" to restart with state saving preference",
                ],
            ),
            "shut-down" => tool(
                "/usr/bin/osascript",
                &[
                    "-e",
                    "tell application \"System Events\" to shut down with state saving preference",
                ],
            ),
            "log-out" => tool(
                "/usr/bin/osascript",
                &["-e", "tell application \"System Events\" to log out"],
            ),
            "toggle-bluetooth" => bluetooth(),
            "toggle-appearance" => tool(
                "/usr/bin/osascript",
                &[
                    "-e",
                    "tell application \"System Events\" to tell appearance preferences to set dark mode to not dark mode",
                ],
            ),
            "mute" => toggle_mute(self),
            "empty-trash" => tool(
                "/usr/bin/osascript",
                &["-e", "tell application \"Finder\" to empty trash"],
            ),
            "hide-others" | "quit-all" => applications(id == "quit-all"),
            "eject" => eject(),
            _ => Err("Unknown system action".into()),
        })
    }

    fn trash_identity(&self, path: &Path) -> Result<(u64, u64), String> {
        let (_, meta) = trash_item(path)?;
        Ok((meta.dev(), meta.ino()))
    }

    fn uninstall_identity(&self, path: &Path) -> Result<(u64, u64), String> {
        let (name, meta) = trash_item(path)?;
        // Removing a nested developer tool would break its enclosing app's signature.
        let app = |p: &Path| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("app"));
        if !meta.is_dir() || !app(path) || path.ancestors().skip(1).any(app) {
            return Err("Only standalone applications can be uninstalled".into());
        }
        autoreleasepool(|_| {
            NSBundle::bundleWithPath(&NSString::from_str(name))
                .filter(|b| b.bundleIdentifier().is_some() && b.executableURL().is_some())
                .ok_or("Not an application bundle")?;
            Ok((meta.dev(), meta.ino()))
        })
    }

    fn trash(&self, path: &Path, expected: (u64, u64)) -> Result<(), String> {
        let name = files::checked_name(path)?;
        autoreleasepool(|_| {
            let manager = NSFileManager::defaultManager();
            let source = NSURL::fileURLWithPath(&NSString::from_str(name));
            if self.trash_identity(path)? != expected {
                return Err("The item changed; try again".into());
            }
            manager
                .trashItemAtURL_resultingItemURL_error(&source, None)
                .map_err(|e| e.localizedDescription().to_string())
        })
    }

    fn file_action(&self, action: &str, path: &Path) -> Result<(), String> {
        let name = files::checked_name(path)?;
        autoreleasepool(|_| match action {
            "info" => tool(
                "/usr/bin/osascript",
                &[
                    "-e",
                    r#"on run argv
                        set theItem to (POSIX file (item 1 of argv)) as alias
                        tell application "Finder"
                            activate
                            open information window of theItem
                        end tell
                    end run"#,
                    name,
                ],
            ),
            "copy-file" | "paste-file" | "share" => {
                let url = files::file_url(path)?;
                if action == "share" {
                    files::share(url)
                } else {
                    files::copy(self, &url, action == "paste-file")
                }
            }
            "quick-look" => {
                let mut preview = Command::new("/usr/bin/qlmanage")
                    .args(["-p", name])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|e| e.to_string())?;
                std::thread::spawn(move || preview.wait());
                Ok(())
            }
            "edit" => tool("/usr/bin/open", &["-t", "--", name]),
            "terminal" => {
                let dir = if path.is_dir() {
                    path
                } else {
                    path.parent().unwrap()
                };
                tool(
                    "/usr/bin/open",
                    &["-b", "com.apple.Terminal", "--", dir.to_str().unwrap()],
                )
            }
            "duplicate" => {
                let manager = NSFileManager::defaultManager();
                let source = NSURL::fileURLWithPath(&NSString::from_str(name));
                let copy = copy_name(path)?;
                let dest = NSURL::fileURLWithPath(&NSString::from_str(&copy));
                // Unlike fs::copy, this never overwrites an existing destination.
                manager
                    .copyItemAtURL_toURL_error(&source, &dest)
                    .map_err(|e| e.localizedDescription().to_string())
            }
            _ => Err("Unknown file action".into()),
        })
    }
}

fn toggle_mute(mac: &Mac) -> Result<(), String> {
    if let Ok(outputs) = mac.outputs()
        && let (Some(id), Some(muted)) = (outputs.selected, outputs.muted)
        && outputs.can_mute
        && mac.set_muted(id, !muted).is_ok()
    {
        return Ok(());
    }
    tool(
        "/usr/bin/osascript",
        &[
            "-e",
            "set volume output muted (not (output muted of (get volume settings)))",
        ],
    )
}

fn trash_item(path: &Path) -> Result<(&str, fs::Metadata), String> {
    let name = files::checked_name(path)?;
    // Resolve every component without symlinks and stat that same descriptor.
    // O_EVTONLY avoids opening file contents; a FIFO must not block the worker.
    let meta = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_EVTONLY | libc::O_NONBLOCK)
        .open(path)
        .and_then(|file| file.metadata())
        .map_err(|e| e.to_string())?;
    if !meta.is_file() && !meta.is_dir() {
        return Err("Expected a file or folder".into());
    }
    Ok((name, meta))
}

fn copy_name(path: &Path) -> Result<String, String> {
    let name = path.file_name().unwrap().to_str().unwrap();
    let stem = if path.is_dir() {
        name
    } else {
        path.file_stem().unwrap().to_str().unwrap()
    };
    let suffix = &name[stem.len()..];
    for i in 1..=1000 {
        let number = if i == 1 {
            String::new()
        } else {
            format!(" {i}")
        };
        let dest = path.with_file_name(format!("{stem} copy{number}{suffix}"));
        if !dest.try_exists().map_err(|e| e.to_string())? && !dest.is_symlink() {
            return Ok(dest.to_str().unwrap().to_owned());
        }
    }
    Err("Could not find an unused name for the copy".into())
}

fn tool(program: &str, args: &[&str]) -> Result<(), String> {
    let result = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !result.status.success() {
        let message = String::from_utf8_lossy(&result.stderr);
        return Err(format!(
            "macOS refused the action ({}): {}",
            result.status,
            message.trim()
        ));
    }
    Ok(())
}

fn lock() -> Result<(), String> {
    // SAFETY: the private login framework exports int SACLockScreenImmediate(void).
    // Resolve it at use, so a removed framework or symbol does not break launch.
    unsafe {
        let path = c"/System/Library/PrivateFrameworks/login.framework/Versions/Current/login";
        let handle = libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if handle.is_null() {
            return Err("Lock Screen is unavailable".into());
        }
        let symbol = libc::dlsym(handle, c"SACLockScreenImmediate".as_ptr());
        let result = if symbol.is_null() {
            Err("Lock Screen is unavailable".into())
        } else {
            let call: unsafe extern "C" fn() -> i32 = std::mem::transmute(symbol);
            match call() {
                0 => Ok(()),
                status => Err(format!("macOS could not lock the screen ({status})")),
            }
        };
        libc::dlclose(handle);
        result
    }
}

fn bluetooth() -> Result<(), String> {
    // Don't provoke a privacy request without the necessary usage string.
    if NSBundle::mainBundle()
        .objectForInfoDictionaryKey(ns_string!("NSBluetoothAlwaysUsageDescription"))
        .and_then(|v| v.downcast::<NSString>().ok())
        .is_none_or(|s| s.is_empty())
    {
        return Err("Bluetooth needs a packaged build with a Bluetooth usage description".into());
    }
    // SAFETY: these private IOBluetooth exports take and return C integers
    // (the setter returns void). Neither address outlives the framework handle.
    unsafe {
        let path = c"/System/Library/Frameworks/IOBluetooth.framework/IOBluetooth";
        let handle = libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if handle.is_null() {
            return Err("Bluetooth is unavailable".into());
        }
        let get = libc::dlsym(
            handle,
            c"IOBluetoothPreferenceGetControllerPowerState".as_ptr(),
        );
        let set = libc::dlsym(
            handle,
            c"IOBluetoothPreferenceSetControllerPowerState".as_ptr(),
        );
        let result = (|| {
            if get.is_null() || set.is_null() {
                return Err("Bluetooth control is unavailable".into());
            }
            let read: unsafe extern "C" fn() -> i32 = std::mem::transmute(get);
            let write: unsafe extern "C" fn(i32) = std::mem::transmute(set);
            let next = match read() {
                0 => 1,
                1 => 0,
                _ => return Err("Cannot determine Bluetooth power state".into()),
            };
            write(next);
            let start = std::time::Instant::now();
            while read() != next {
                if start.elapsed() >= Duration::from_secs(5) {
                    return Err("macOS did not change Bluetooth power".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Ok(())
        })();
        libc::dlclose(handle);
        result
    }
}

fn applications(quit: bool) -> Result<(), String> {
    let workspace = NSWorkspace::sharedWorkspace();
    let own = NSRunningApplication::currentApplication();
    let front = workspace.frontmostApplication();
    if !quit && (front.is_none() || front.as_ref() == Some(&own)) {
        return Err("No frontmost application to keep visible".into());
    }
    let mut refused = 0;
    for app in workspace.runningApplications().to_vec() {
        if app == own || app.activationPolicy() != NSApplicationActivationPolicy::Regular {
            continue;
        }
        if quit {
            if app
                .bundleIdentifier()
                .is_some_and(|id| id.to_string() == "com.apple.finder")
            {
                continue;
            }
            refused += usize::from(!app.terminate());
        } else if front.as_ref() != Some(&app) && !app.isHidden() {
            refused += usize::from(!app.hide());
        }
    }
    if refused > 0 {
        return Err(format!("{refused} application(s) refused the request"));
    }
    Ok(())
}

fn eject() -> Result<(), String> {
    // SAFETY: Foundation exports a static, immutable resource key.
    let key = unsafe { NSURLVolumeIsEjectableKey };
    let keys = NSArray::from_slice(&[key]);
    let volumes = NSFileManager::defaultManager()
        .mountedVolumeURLsIncludingResourceValuesForKeys_options(
            Some(&keys),
            NSVolumeEnumerationOptions::SkipHiddenVolumes,
        )
        .ok_or("Could not list mounted volumes")?;
    for volume in volumes.to_vec() {
        let values = volume
            .resourceValuesForKeys_error(&keys)
            .map_err(|e| e.to_string())?;
        let ejectable = values.objectForKey(key).is_some_and(|v| {
            v.downcast_ref::<NSNumber>()
                .is_some_and(NSNumber::boolValue)
        });
        if ejectable {
            NSWorkspace::sharedWorkspace()
                .unmountAndEjectDeviceAtURL_error(&volume)
                .map_err(|e| e.localizedDescription().to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::SYSTEM_ACTIONS;
    use std::os::unix::fs::symlink;

    #[test]
    fn copy_name_increments_and_preserves_extensions_and_dir_names() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("report.tar.gz");
        fs::write(&file, b"x").unwrap();
        assert_eq!(
            copy_name(&file).unwrap(),
            dir.path().join("report.tar copy.gz").to_str().unwrap()
        );
        fs::write(dir.path().join("report.tar copy.gz"), b"x").unwrap();
        assert_eq!(
            copy_name(&file).unwrap(),
            dir.path().join("report.tar copy 2.gz").to_str().unwrap()
        );

        let folder = dir.path().join("archive.v1");
        fs::create_dir(&folder).unwrap();
        assert_eq!(
            copy_name(&folder).unwrap(),
            dir.path().join("archive.v1 copy").to_str().unwrap()
        );
    }

    #[test]
    fn digest_matches_sha256_and_confirmation_tokens_are_unique_hex() {
        let digest = Mac.digest(b"abc");
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(Mac.digest(b""), crate::crypto::sha256(b""));

        let first = Mac.confirmation_token();
        let second = Mac.confirmation_token();
        assert_eq!(first.len(), 32);
        assert!(first.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert_ne!(first, second);
    }

    #[test]
    fn executable_accepts_regular_exec_and_rejects_symlinks_and_non_exec() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("ok.sh");
        fs::write(&script, b"#!/bin/sh\necho ok\n").unwrap();
        assert!(Mac.executable(&script).is_err());

        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Mac.executable(&script).is_ok());

        let link = dir.path().join("link.sh");
        symlink(&script, &link).unwrap();
        assert!(Mac.executable(&link).is_err());
    }

    #[test]
    fn system_actions_list_and_confirm_prompts_are_consistent() {
        let mut seen = std::collections::HashSet::new();
        for &(id, title) in SYSTEM_ACTIONS {
            assert!(!id.is_empty() && !title.is_empty());
            assert!(seen.insert(id), "duplicate system action {id}");
        }
        for destructive in ["restart", "shut-down", "log-out", "empty-trash", "quit-all"] {
            assert!(seen.contains(destructive));
            assert!(Mac.system_action_confirm_prompt(destructive).is_some());
        }
        for safe in ["lock", "sleep", "mute", "toggle-appearance"] {
            assert!(seen.contains(safe));
            assert!(Mac.system_action_confirm_prompt(safe).is_none());
        }
    }
}
}
