//! A successful sudo probe says nothing about who granted it. Check Bip's
//! actual per-user file before *each* write, including crash recovery.
use std::{
    fs::{self, File},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    process::Command,
};

const DIR: &str = "/private/etc/sudoers.d";
const PMSET: &str = "/usr/bin/pmset";

fn path(uid: u32) -> String {
    format!("{DIR}/bip-lid-{uid}")
}

fn rule(uid: u32) -> String {
    format!("#{uid} ALL=(root) NOPASSWD: {PMSET} disablesleep 1, {PMSET} disablesleep 0\n")
}

fn matches(uid: u32, owner: u32, group: u32, mode: u32, contents: &str) -> bool {
    uid != 0 && owner == 0 && group == 0 && mode & 0o7777 == 0o440 && contents == rule(uid)
}

fn trusted_directory() -> bool {
    fs::symlink_metadata(DIR).is_ok_and(|d| d.is_dir() && d.uid() == 0 && d.mode() & 0o022 == 0)
}

pub(super) fn ready() -> bool {
    let uid = unsafe { libc::getuid() };
    if !trusted_directory() {
        return false;
    }
    let Ok(file) = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path(uid))
    else {
        return false;
    };
    let Ok(m) = file.metadata() else { return false };
    let mut text = String::new();
    m.is_file()
        && file.take(512).read_to_string(&mut text).is_ok()
        && matches(uid, m.uid(), m.gid(), m.mode(), &text)
}

pub(super) fn setup() -> Result<(), String> {
    if ready() {
        return Ok(());
    }
    if !trusted_directory() {
        return Err("Bip needs a trusted macOS sudoers directory".into());
    }
    // No app paths, environment variables or UI strings enter root's script.
    // The dot in the staging name excludes it from sudoers.d. A read-only ACL
    // lets this user verify the 0440 root:wheel file without another grant.
    let uid = unsafe { libc::getuid() };
    let script = format!(
        r#"set -eu
umask 077
dst={dst}
test ! -e "$dst" && test ! -L "$dst" || exit 1
tmp=$(/usr/bin/mktemp "$dst.XXXXXXXX")
trap '/bin/rm -f "$tmp"' EXIT
printf '%s' '{rule}' > "$tmp"
/usr/sbin/chown root:wheel "$tmp"
/bin/chmod 0440 "$tmp"
user=$(/usr/bin/id -nu {uid})
/bin/chmod +a "user:$user allow read" "$tmp"
/usr/sbin/visudo -c -f "$tmp"
/bin/ln "$tmp" "$dst"
if ! parsed=$(LC_ALL=C /usr/sbin/visudo -c) ||
   ! printf '%s\n' "$parsed" | /usr/bin/grep -Fqx -e "$dst: parsed OK" -e "${{dst#/private}}: parsed OK"; then
    /bin/rm -f "$dst"
    exit 1
fi"#,
        dst = path(uid),
        rule = rule(uid)
    );
    let output = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "do shell script (item 1 of argv) with administrator privileges",
            "-e",
            "end run",
        ])
        .arg(script)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() || !ready() {
        return Err("Bip’s closed-lid rule was not approved or could not be verified".into());
    }
    Ok(())
}

pub(super) fn set_disabled(disabled: bool, lock: &File) -> Result<(), String> {
    if !ready() {
        return Err("Bip’s closed-lid rule is missing or changed".into());
    }
    // With a command, -k ignores cached credentials. Never ask or fall back
    // to the administrator prompt here, even when restoring sleep.
    let output = Command::new("/usr/bin/sudo")
        // Keep the flock through the write even if the guard itself is
        // killed. The empty lock file provides EOF, not the protocol pipe.
        .stdin(lock.try_clone().map_err(|e| e.to_string())?)
        .args([
            "-n",
            "-k",
            "--",
            PMSET,
            "disablesleep",
            if disabled { "1" } else { "0" },
        ])
        .output()
        .map_err(|e| e.to_string())?;
    output
        .status
        .success()
        .then_some(())
        .ok_or_else(|| "macOS refused Bip’s lid sleep change".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_exact_owned_rule_for_this_uid() {
        let expected =
            "#501 ALL=(root) NOPASSWD: /usr/bin/pmset disablesleep 1, /usr/bin/pmset disablesleep 0\n";
        assert!(matches(501, 0, 0, 0o100440, expected));
        assert!(!matches(502, 0, 0, 0o440, expected));
        assert!(!matches(501, 501, 0, 0o440, expected));
        assert!(!matches(501, 0, 20, 0o440, expected));
        assert!(!matches(501, 0, 0, 0o640, expected));
        assert!(!matches(
            501,
            0,
            0,
            0o440,
            &format!("{expected}#501 ALL=(ALL) ALL\n")
        ));
        assert!(!matches(
            501,
            0,
            0,
            0o440,
            &expected.replace("disablesleep 1", "*")
        ));
    }
}
