//! Windows dev server & watched process discovery via `GetExtendedTcpTable` + `EnumProcesses`.

use super::{
    apps, focus,
    win_util::{
        OwnedHandle, current_user_sid_buf, is_current_user_process, sid_from_token_user_buf, wide,
    },
};
use crate::processes::Process;
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    mem::size_of,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::Path,
};
use windows::{
    Win32::{
        Foundation::{
            ERROR_INSUFFICIENT_BUFFER, FILETIME, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM,
        },
        NetworkManagement::IpHelper::{
            GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID,
            MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
        },
        Networking::WinSock::{AF_INET, AF_INET6},
        System::{
            ProcessStatus::EnumProcesses,
            Threading::{
                GetCurrentProcessId, GetProcessTimes, OpenProcess,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
                TerminateProcess, WaitForSingleObject,
            },
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetWindowThreadProcessId, IDYES, MB_DEFBUTTON2, MB_ICONWARNING,
            MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW, PostMessageW, WM_CLOSE,
        },
    },
    core::{BOOL, PCWSTR},
};

const MAX_PID_CAPACITY: usize = 65_536;
const GRACEFUL_EXIT_WAIT_MS: u32 = 1_500;

fn process_start_time_from_handle(handle: HANDLE) -> Option<u64> {
    let (mut created, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetProcessTimes(handle, &mut created, &mut exit, &mut kernel, &mut user) }.ok()?;
    Some((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

pub(crate) fn process_start_time(pid: u32) -> Option<u64> {
    let handle =
        OwnedHandle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    process_start_time_from_handle(handle.raw())
}

fn system_root_prefix() -> String {
    let root = env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let mut lower = root.trim_end_matches('\\').to_ascii_lowercase();
    lower.push('\\');
    lower
}

fn is_system_process(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let win_dir = system_root_prefix();
    lower.starts_with(&win_dir)
        || lower.contains(r"\program files\windowsapps\")
        || lower.contains(r"\program files\windows defender")
        || lower.ends_with(r"\svchost.exe")
        || lower.ends_with(r"\system")
}

fn executable_name(path: &str) -> Option<String> {
    if is_system_process(path) {
        return None;
    }
    let stem = Path::new(path).file_stem()?.to_str()?;
    if stem.is_empty() || stem.contains(char::is_control) {
        return None;
    }
    Some(stem.to_owned())
}

/// Query `GetExtendedTcpTable` into an align-4 `Vec<u32>` buffer (avoiding align-1→4 UB),
/// retrying if the kernel table grows between the size probe and fetch.
fn query_tcp_table(af: u32) -> Option<(Vec<u32>, usize)> {
    let mut size = 0u32;
    let first = unsafe {
        GetExtendedTcpTable(None, &mut size, false, af, TCP_TABLE_OWNER_PID_LISTENER, 0)
    };
    if first != ERROR_INSUFFICIENT_BUFFER.0 || size == 0 {
        return None;
    }
    for _ in 0..4 {
        let words = (size as usize).div_ceil(size_of::<u32>());
        let mut buf = vec![0u32; words];
        let mut capacity = (words * size_of::<u32>()) as u32;
        let rc = unsafe {
            GetExtendedTcpTable(
                Some(buf.as_mut_ptr().cast()),
                &mut capacity,
                false,
                af,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if rc == 0 {
            return Some((buf, capacity as usize));
        }
        if rc != ERROR_INSUFFICIENT_BUFFER.0 || capacity == 0 {
            return None;
        }
        size = capacity;
    }
    None
}

fn tcp_listeners() -> BTreeMap<u32, BTreeSet<SocketAddr>> {
    let mut map: BTreeMap<u32, BTreeSet<SocketAddr>> = BTreeMap::new();

    if let Some((buf, bytes)) = query_tcp_table(AF_INET.0 as u32)
        && bytes >= size_of::<MIB_TCPTABLE_OWNER_PID>()
    {
        // SAFETY: `buf` is align-4 (`Vec<u32>`) and at least `size_of::<MIB_TCPTABLE_OWNER_PID>()`.
        let table = unsafe { &*(buf.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>()) };
        let count = table.dwNumEntries as usize;
        let rows_ptr = table.table.as_ptr();
        let max_rows = (bytes - size_of::<u32>()) / size_of::<MIB_TCPROW_OWNER_PID>();
        for i in 0..count.min(max_rows) {
            let row = unsafe { &*rows_ptr.add(i) };
            let port = u16::from_be(row.dwLocalPort as u16);
            if port == 0 || row.dwOwningPid == 0 {
                continue;
            }
            let raw_ip = Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes());
            let ip = if raw_ip.is_unspecified() {
                IpAddr::V4(Ipv4Addr::LOCALHOST)
            } else {
                IpAddr::V4(raw_ip)
            };
            map.entry(row.dwOwningPid)
                .or_default()
                .insert(SocketAddr::new(ip, port));
        }
    }

    if let Some((buf, bytes)) = query_tcp_table(AF_INET6.0 as u32)
        && bytes >= size_of::<MIB_TCP6TABLE_OWNER_PID>()
    {
        // SAFETY: `buf` is align-4 (`Vec<u32>`) and at least `size_of::<MIB_TCP6TABLE_OWNER_PID>()`.
        let table = unsafe { &*(buf.as_ptr().cast::<MIB_TCP6TABLE_OWNER_PID>()) };
        let count = table.dwNumEntries as usize;
        let rows_ptr = table.table.as_ptr();
        let max_rows = (bytes - size_of::<u32>()) / size_of::<MIB_TCP6ROW_OWNER_PID>();
        for i in 0..count.min(max_rows) {
            let row = unsafe { &*rows_ptr.add(i) };
            let port = u16::from_be(row.dwLocalPort as u16);
            if port == 0 || row.dwOwningPid == 0 {
                continue;
            }
            let raw_ip = Ipv6Addr::from(row.ucLocalAddr);
            let ip = if raw_ip.is_unspecified() {
                IpAddr::V6(Ipv6Addr::LOCALHOST)
            } else {
                IpAddr::V6(raw_ip)
            };
            map.entry(row.dwOwningPid)
                .or_default()
                .insert(SocketAddr::new(ip, port));
        }
    }

    map
}

fn all_pids() -> Vec<u32> {
    let mut cap = 4096usize;
    loop {
        let mut pids = vec![0u32; cap];
        let mut needed = 0u32;
        if unsafe {
            EnumProcesses(
                pids.as_mut_ptr(),
                (pids.len() * size_of::<u32>()) as u32,
                &mut needed,
            )
        }
        .is_err()
        {
            return Vec::new();
        }
        let count = (needed as usize) / size_of::<u32>();
        if count < pids.len() || cap >= MAX_PID_CAPACITY {
            pids.truncate(count.min(pids.len()));
            return pids;
        }
        cap = (cap * 2).min(MAX_PID_CAPACITY);
    }
}

/// List local TCP listening dev servers and any configured watched process names owned by
/// the current Windows user SID.
pub(crate) fn list(names: &[String]) -> Result<Vec<Process>, String> {
    let current_sid_buf = current_user_sid_buf().map_err(|e| e.to_string())?;
    let current_sid = sid_from_token_user_buf(&current_sid_buf);
    let self_pid = unsafe { GetCurrentProcessId() };
    let mut ports = tcp_listeners();
    if !names.is_empty() {
        for pid in all_pids() {
            if pid != 0 && pid != self_pid {
                ports.entry(pid).or_default();
            }
        }
    }

    let mut rows = Vec::new();
    for (pid, addrs) in ports {
        if pid == 0 || !is_current_user_process(pid, current_sid) {
            continue;
        }
        let Some(path) = focus::process_image_path(pid) else {
            continue;
        };
        let Some(name) = executable_name(&path) else {
            continue;
        };
        let Some(start) = process_start_time(pid) else {
            continue;
        };
        if addrs.is_empty() {
            if names.iter().any(|wanted| wanted.eq_ignore_ascii_case(&name)) {
                rows.push(Process {
                    id: format!("{pid}:{start}"),
                    name,
                    pid: pid as i32,
                    address: None,
                });
            }
            continue;
        }
        for addr in addrs {
            rows.push(Process {
                id: format!("{pid}:{start}:{addr}"),
                name: name.clone(),
                pid: pid as i32,
                address: Some(addr),
            });
        }
    }
    Ok(rows)
}

pub(crate) fn open_server(names: &[String], id: &str) -> Result<(), String> {
    let proc = list(names)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Process no longer available".to_owned())?;
    let addr = proc
        .address
        .ok_or_else(|| "This process is not listening on a port".to_owned())?;
    apps::open_target(&format!("http://{addr}"), false)
}

fn parse_pid_start_id(id: &str) -> Option<(u32, u64)> {
    let mut parts = id.splitn(3, ':');
    let pid = parts.next()?.parse::<u32>().ok()?;
    let start = parts.next()?.parse::<u64>().ok()?;
    Some((pid, start))
}

fn confirm_stop_dialog(row: &Process, force: bool) -> bool {
    let action = if force { "Force Stop" } else { "Stop" };
    let text = wide(&format!("{action} {} (PID {})?", row.name, row.pid));
    let caption = wide("Bip");
    // `MB_DEFBUTTON2` makes "No" (Cancel) the default button.
    let res = unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(caption.as_ptr()),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND,
        )
    };
    res == IDYES
}

fn confirmed_stop_target(
    resolve: impl Fn() -> Result<Process, String>,
    ask: impl FnOnce(&Process) -> bool,
) -> Result<(u32, u64), String> {
    let target = resolve()?;
    if !ask(&target) {
        return Err("Stop cancelled".into());
    }
    let after = resolve()?;
    if after != target {
        return Err("Process changed during confirmation".into());
    }
    parse_pid_start_id(&target.id).ok_or_else(|| "Invalid process identity".into())
}

fn post_close_to_pid_windows(pid: u32) -> usize {
    struct State {
        pid: u32,
        sent: usize,
    }
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = unsafe { &mut *(lparam.0 as *mut State) };
        let mut win_pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut win_pid));
        }
        if win_pid == state.pid {
            if unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok() {
                state.sent += 1;
            }
        }
        BOOL(1)
    }
    let mut state = State { pid, sent: 0 };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM((&mut state as *mut State) as isize));
    }
    state.sent
}

pub(crate) fn stop_server(names: &[String], id: &str, force: bool) -> Result<(), String> {
    let (pid, expected_start) = confirmed_stop_target(
        || {
            list(names)?
                .into_iter()
                .find(|p| p.id == id)
                .ok_or_else(|| "Process no longer available".to_owned())
        },
        |p| confirm_stop_dialog(p, force),
    )?;

    let current_sid_buf = current_user_sid_buf().map_err(|e| e.to_string())?;
    let current_sid = sid_from_token_user_buf(&current_sid_buf);
    if !is_current_user_process(pid, current_sid) {
        return Err("Process no longer belongs to current user".into());
    }

    let handle = OwnedHandle(
        unsafe {
            OpenProcess(
                PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            )
        }
        .map_err(|e| format!("Could not open process {pid}: {e}"))?,
    );

    // Recheck creation time on the exact open handle before signaling/terminating.
    if process_start_time_from_handle(handle.raw()) != Some(expected_start) {
        return Err("Process changed before stopping".into());
    }

    if !force && post_close_to_pid_windows(pid) > 0 {
        let wait = unsafe { WaitForSingleObject(handle.raw(), GRACEFUL_EXIT_WAIT_MS) };
        if wait == WAIT_OBJECT_0 {
            return Ok(());
        }
    }

    unsafe { TerminateProcess(handle.raw(), 1) }
        .map_err(|e| format!("Could not stop process {pid}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::net::TcpListener;

    #[test]
    fn parses_pid_start_id_and_enforces_confirmation_invariants() {
        assert_eq!(parse_pid_start_id("42:123456"), Some((42, 123456)));
        assert_eq!(
            parse_pid_start_id("42:123456:127.0.0.1:3000"),
            Some((42, 123456))
        );
        assert_eq!(parse_pid_start_id("bad"), None);

        let make = |start: u64| Process {
            id: format!("42:{start}:127.0.0.1:3000"),
            pid: 42,
            name: "node".into(),
            address: Some("127.0.0.1:3000".parse().unwrap()),
        };

        assert!(confirmed_stop_target(|| Ok(make(10)), |_| false).is_err());
        let start = Cell::new(10u64);
        assert!(
            confirmed_stop_target(
                || Ok(make(start.get())),
                |_| {
                    start.set(20);
                    true
                }
            )
            .is_err()
        );
        assert_eq!(
            confirmed_stop_target(|| Ok(make(10)), |_| true),
            Ok((42, 10))
        );
    }

    #[test]
    fn filters_system_executables() {
        assert_eq!(executable_name(r"C:\Windows\System32\svchost.exe"), None);
        assert_eq!(executable_name(r"C:\tools\node.exe").as_deref(), Some("node"));
    }

    #[test]
    fn detects_local_ipv4_and_ipv6_tcp_listeners_via_get_extended_tcp_table() {
        let listener4 = TcpListener::bind("127.0.0.1:0").unwrap();
        let port4 = listener4.local_addr().unwrap().port();
        let self_pid = std::process::id() as i32;
        let rows = list(&[]).unwrap();
        assert!(
            rows.iter()
                .any(|p| p.pid == self_pid && p.address.is_some_and(|a| a.port() == port4)),
            "expected to find IPv4 test listener on port {port4} (pid {self_pid}) in {rows:?}"
        );
        drop(listener4);

        if let Ok(listener6) = TcpListener::bind("[::1]:0") {
            let port6 = listener6.local_addr().unwrap().port();
            let rows6 = list(&[]).unwrap();
            assert!(
                rows6
                    .iter()
                    .any(|p| p.pid == self_pid && p.address.is_some_and(|a| a.port() == port6)),
                "expected to find IPv6 test listener on port {port6} (pid {self_pid})"
            );
            drop(listener6);
        }
    }
}
