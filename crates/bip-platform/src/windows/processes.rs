//! Windows dev server & watched process discovery via `GetExtendedTcpTable` + `EnumProcesses`.

use super::{apps, focus};
use crate::processes::Process;
use std::{
    collections::{BTreeMap, BTreeSet},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::Path,
};
use windows::Win32::{
    Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, FILETIME},
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
        MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    },
    Networking::WinSock::{AF_INET, AF_INET6},
    System::{
        ProcessStatus::EnumProcesses,
        Threading::{
            GetCurrentProcessId, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_TERMINATE, TerminateProcess,
        },
    },
};

pub(crate) fn process_start_time(pid: u32) -> Option<u64> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let (mut created, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    let ok = unsafe { GetProcessTimes(handle, &mut created, &mut exit, &mut kernel, &mut user) };
    let _ = unsafe { CloseHandle(handle) };
    ok.ok()?;
    Some(((created.dwHighDateTime as u64) << 32) | (created.dwLowDateTime as u64))
}

fn is_system_process(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.starts_with(r"c:\windows\")
        || lower.starts_with(r"c:\program files\windowsapps\")
        || lower.starts_with(r"c:\program files\windows defender")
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

fn tcp_listeners() -> BTreeMap<u32, BTreeSet<SocketAddr>> {
    let mut map: BTreeMap<u32, BTreeSet<SocketAddr>> = BTreeMap::new();

    // IPv4 listeners
    let mut size = 0u32;
    let first = unsafe {
        GetExtendedTcpTable(
            None,
            &mut size,
            false,
            AF_INET.0 as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if first == ERROR_INSUFFICIENT_BUFFER.0 && size > 0 {
        let mut buf = vec![0u8; size as usize];
        let ok = unsafe {
            GetExtendedTcpTable(
                Some(buf.as_mut_ptr().cast()),
                &mut size,
                false,
                AF_INET.0 as u32,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if ok == 0 && buf.len() >= size_of::<MIB_TCPTABLE_OWNER_PID>() {
            let table = unsafe { &*(buf.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>()) };
            let count = table.dwNumEntries as usize;
            let rows_ptr = table.table.as_ptr();
            let max_rows = (buf.len() - size_of::<u32>()) / size_of::<MIB_TCPROW_OWNER_PID>();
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
    }

    // IPv6 listeners
    let mut size6 = 0u32;
    let first6 = unsafe {
        GetExtendedTcpTable(
            None,
            &mut size6,
            false,
            AF_INET6.0 as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if first6 == ERROR_INSUFFICIENT_BUFFER.0 && size6 > 0 {
        let mut buf = vec![0u8; size6 as usize];
        let ok = unsafe {
            GetExtendedTcpTable(
                Some(buf.as_mut_ptr().cast()),
                &mut size6,
                false,
                AF_INET6.0 as u32,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if ok == 0 && buf.len() >= size_of::<MIB_TCP6TABLE_OWNER_PID>() {
            let table = unsafe { &*(buf.as_ptr().cast::<MIB_TCP6TABLE_OWNER_PID>()) };
            let count = table.dwNumEntries as usize;
            let rows_ptr = table.table.as_ptr();
            let max_rows = (buf.len() - size_of::<u32>()) / size_of::<MIB_TCP6ROW_OWNER_PID>();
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
    }

    map
}

fn all_pids() -> Vec<u32> {
    let mut pids = vec![0u32; 2048];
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
    pids.truncate(count);
    pids
}

/// List local TCP listening dev servers and any configured watched process names.
pub(crate) fn list(names: &[String]) -> Result<Vec<Process>, String> {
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
        if pid == 0 {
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

pub(crate) fn stop_server(names: &[String], id: &str, _force: bool) -> Result<(), String> {
    let proc = list(names)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Process no longer available".to_owned())?;
    let pid = u32::try_from(proc.pid).map_err(|_| "Invalid process ID")?;
    let handle = unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) }
        .map_err(|e| format!("Could not open process {pid}: {e}"))?;
    let res = unsafe { TerminateProcess(handle, 1) };
    let _ = unsafe { CloseHandle(handle) };
    res.map_err(|e| format!("Could not stop process {pid}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn detects_local_tcp_listener_via_get_extended_tcp_table() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let self_pid = std::process::id() as i32;
        let rows = list(&[]).unwrap();
        assert!(
            rows.iter()
                .any(|p| p.pid == self_pid && p.address.is_some_and(|a| a.port() == port)),
            "expected to find test listener on port {port} (pid {self_pid}) in {rows:?}"
        );
        drop(listener);
    }
}
