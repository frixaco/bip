use super::{Host, LidControl, LidSession, Marker, Restore, journal::Journal};
use crate::{Mac, island::IslandDisplay, power::Power, processes::LocalSocket};
use std::{
    env,
    ffi::OsStr,
    io::{self, BufRead, BufReader, Read, Write},
    os::fd::AsRawFd,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    time::{Duration, Instant},
};

pub(super) fn default_profile() -> bool {
    !cfg!(test)
        && env::var_os("BIP_DATA_DIR").is_none()
        && env::var_os("BIP_CONFIG_DIR").is_none()
        && unsafe { libc::getuid() != 0 && libc::geteuid() == libc::getuid() }
}

fn sibling(exe: &Path) -> Option<PathBuf> {
    let bin = exe.parent()?;
    let contents = bin.parent()?;
    (bin.ends_with("Contents/MacOS") && contents.parent()?.extension()? == "app")
        .then(|| contents.join("Helpers/bip"))
}

pub(super) fn helper() -> Result<PathBuf, String> {
    if default_profile()
        && Mac.interactive()
        && let Ok(exe) = env::current_exe()
        && let Some(path) = sibling(&exe)
        && path.symlink_metadata().is_ok_and(|m| m.is_file())
    {
        return Ok(path);
    }
    Err("Closed-lid mode requires Bip’s packaged helper".into())
}

fn parent_is_app() -> bool {
    let mut buf = [0; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: proc_pidpath gets the capacity of this writable buffer. Do not
    // accept arguments, a path on stdin or a caller-supplied parent PID.
    let n =
        unsafe { libc::proc_pidpath(libc::getppid(), buf.as_mut_ptr().cast(), buf.len() as u32) };
    n > 0
        && sibling(Path::new(OsStr::from_bytes(&buf[..n as usize])))
            .is_some_and(|path| env::current_exe().is_ok_and(|exe| exe == path))
}

/// Internal mode of Contents/Helpers/bip only. No other CLI or socket logic
/// should run first, and stdout belongs exclusively to this protocol.
pub fn run_guard() -> Result<(), String> {
    // SAFETY: setsid affects only this helper. Never acknowledge readiness in
    // the app's launchd process group or without the exclusive journal lock.
    if !default_profile() || !parent_is_app() || unsafe { libc::setsid() } < 0 {
        return Err("Could not start an independent Bip lid guard".into());
    }
    let mut out = io::stdout().lock();
    let result = (|| {
        let mut host = Journal::lock(&Mac.data_dir()?, false)?;
        if Mac.observe(&[])?.competing {
            return Err("Quit Vorssaint before using Bip’s closed-lid mode".into());
        }
        let mut lease = Lease {
            pipe: io::stdin().lock(),
            timeout_ms: 10_000,
        };
        serve(&mut host, &mut lease, &mut out)
    })();
    if let Err(e) = &result {
        let _ = writeln!(out, "{e}");
    }
    result
}

// A stalled kernel can't monitor heat or battery. Treat missing one-second
// updates like a crash, even if the parent still has the pipe open.
struct Lease<R> {
    pipe: R,
    timeout_ms: i32,
}

impl<R: Read + AsRawFd> Read for Lease<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let deadline = Instant::now() + Duration::from_millis(self.timeout_ms.max(0) as u64);
        loop {
            let remaining = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(i32::MAX as u128) as i32;
            let mut fd = libc::pollfd {
                fd: self.pipe.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one valid descriptor, borrowed for the duration of poll.
            match unsafe { libc::poll(&mut fd, 1, remaining) } {
                0 => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "Bip stopped checking the lid",
                    ));
                }
                -1 => {
                    let err = io::Error::last_os_error();
                    if err.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    return Err(err);
                }
                _ => match self.pipe.read(buf) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    other => return other,
                },
            }
        }
    }
}

fn ack(out: &mut impl Write) -> Result<(), String> {
    out.write_all(b"OK\n")
        .and_then(|_| out.flush())
        .map_err(|e| e.to_string())
}

// Ready -> '+' -> armed -> [three-bit update]* -> '-' -> restored.
// EOF, broken acknowledgements and malformed requests all act as crashes.
pub(super) fn serve(
    host: &mut impl Host,
    input: &mut impl Read,
    out: &mut impl Write,
) -> Result<(), String> {
    if host.load()?.is_some() || host.disabled()? {
        return Err("Lid sleep is already disabled or needs recovery".into());
    }
    ack(out)?;
    let mut byte = [0];
    input.read_exact(&mut byte).map_err(|e| e.to_string())?;
    if byte[0] != b'+' {
        return Err("Invalid lid guard start".into());
    }
    let mut marker = Marker {
        sleep: true,
        brightness: None,
    };
    host.save(Some(marker))?;
    let session = (|| {
        host.set_disabled(true)?;
        if !host.disabled()? {
            return Err("Could not verify closed-lid mode".to_string());
        }
        loop {
            ack(out)?;
            let n = loop {
                match input.read(&mut byte) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    other => break other.map_err(|e| e.to_string())?,
                }
            };
            if n == 0 {
                return Ok(Restore::Crash);
            }
            match byte[0] {
                b'-' => return Ok(Restore::Shutdown),
                b @ 0..=7 => marker.update(host, b & 1 != 0, b & 2 != 0, b & 4 != 0)?,
                _ => return Err("Invalid lid guard request".into()),
            }
        }
    })();
    match session {
        Ok(Restore::Shutdown) => {
            marker.restore(host, Restore::Shutdown)?;
            ack(out)
        }
        result => {
            marker.restore(host, Restore::Crash)?;
            result.map(|_| ())
        }
    }
}

pub(super) fn start(data: &Path) -> Result<Box<dyn LidSession>, String> {
    let mut child = Command::new(helper()?)
        .arg("--lid-guard")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or("Bip’s lid guard has no stdout pipe")?;
    let mut session = Session {
        child,
        stdout: BufReader::new(Lease {
            pipe: stdout,
            timeout_ms: 15_000,
        }),
        data: data.into(),
        armed: false,
    };
    session.reply()?;
    // From this point a lost reply might mean the change already happened.
    session.armed = true;
    session.send(b'+')?;
    Ok(Box::new(session))
}

struct Session {
    child: Child,
    stdout: BufReader<Lease<ChildStdout>>,
    data: PathBuf,
    armed: bool,
}

impl Session {
    fn reply(&mut self) -> Result<(), String> {
        let mut line = String::new();
        self.stdout
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        match line.as_str() {
            "OK\n" => Ok(()),
            "" => Err("Bip’s lid guard exited unexpectedly".into()),
            _ => Err(line.trim_end().to_owned()),
        }
    }

    fn send(&mut self, byte: u8) -> Result<(), String> {
        let result = self
            .child
            .stdin
            .as_mut()
            .ok_or("Lid guard stopped")?
            .write_all(&[byte])
            .map_err(|e| e.to_string())
            .and_then(|_| self.reply());
        if result.is_err() {
            self.reap()?;
        }
        result
    }

    fn reap(&mut self) -> Result<(), String> {
        self.child.stdin.take();
        let status = self.child.wait();
        if self.armed {
            // The guard itself may have died. Never race its last write.
            Mac.recover_lid(&self.data)?;
            self.armed = false;
        }
        status.map(|_| ()).map_err(|e| e.to_string())
    }
}

impl LidSession for Session {
    fn update(&mut self, closed: bool, external: bool, darken: bool) -> Result<(), String> {
        self.send(closed as u8 | (external as u8) << 1 | (darken as u8) << 2)
    }

    fn restore(&mut self) -> Result<(), String> {
        if self.armed && self.child.stdin.is_some() {
            self.send(b'-')?;
            self.armed = false;
        }
        self.reap()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_live_but_silent_parent_cannot_keep_its_lease() {
        use std::os::unix::net::UnixStream;
        let (pipe, mut parent) = UnixStream::pair().unwrap();
        let mut input = Lease {
            pipe,
            timeout_ms: 50,
        };
        parent.write_all(b"+").unwrap();
        let mut byte = [0];
        input.read_exact(&mut byte).unwrap();
        assert_eq!(byte, *b"+");
        assert_eq!(
            input.read(&mut byte).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
        drop(parent);
        assert_eq!(input.read(&mut byte).unwrap(), 0);
    }
}
