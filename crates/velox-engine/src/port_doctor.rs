use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::net::TcpListener;
use std::path::PathBuf;
use std::ptr;

use serde::{Deserialize, Serialize};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_INSUFFICIENT_BUFFER, NO_ERROR,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_TCPTABLE_OWNER_PID, MIB_TCP_STATE_LISTEN, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Threading::{
    OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

use crate::error::PortError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortOwner {
    pub port: u16,
    pub pid: u32,
    pub process_name: String,
    pub exe_path: Option<PathBuf>,
    pub is_velox_managed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortStatus {
    pub port: u16,
    pub label: String,
    pub owner: Option<PortOwner>,
    pub conflict: bool,
}

pub struct PortDoctor;

impl PortDoctor {
    pub fn scan_watched_ports(
        watched: &[(u16, &str)],
        managed_pids: &HashSet<u32>,
    ) -> Result<Vec<PortStatus>, PortError> {
        let listeners = query_all_listening_tcp_ports()?;
        let nsi_restricted = listeners.is_empty();
        Ok(Self::enrich_watched_ports(
            watched,
            managed_pids,
            &listeners,
            nsi_restricted,
        ))
    }

    fn enrich_watched_ports(
        watched: &[(u16, &str)],
        managed_pids: &HashSet<u32>,
        listeners: &HashMap<u16, u32>,
        probe_bind_when_unlisted: bool,
    ) -> Vec<PortStatus> {
        let unique_pids: Vec<Pid> = listeners
            .values()
            .copied()
            .filter(|&pid| pid != 0)
            .collect::<HashSet<u32>>()
            .into_iter()
            .map(Pid::from_u32)
            .collect();

        let mut sys = System::new();
        if !unique_pids.is_empty() {
            sys.refresh_processes_specifics(
                ProcessesToUpdate::Some(&unique_pids),
                true,
                ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
            );
        }

        let mut results = Vec::with_capacity(watched.len());
        for &(port, label) in watched {
            let owner = if let Some(&pid) = listeners.get(&port) {
                let proc_info = sys.process(Pid::from_u32(pid));
                let process_name = proc_info
                    .map(|p| p.name().to_string_lossy().into_owned())
                    .unwrap_or_else(|| format!("PID {pid}"));
                let exe_path = proc_info.and_then(|p| p.exe().map(PathBuf::from));
                let is_velox_managed = managed_pids.contains(&pid);

                Some(PortOwner {
                    port,
                    pid,
                    process_name,
                    exe_path,
                    is_velox_managed,
                })
            } else if probe_bind_when_unlisted && is_local_port_in_use(port) {
                Some(PortOwner {
                    port,
                    pid: 0,
                    process_name: "Unknown (restricted)".to_string(),
                    exe_path: None,
                    is_velox_managed: false,
                })
            } else {
                None
            };

            let conflict = owner.as_ref().is_some_and(|o| !o.is_velox_managed);
            results.push(PortStatus {
                port,
                label: label.to_string(),
                owner,
                conflict,
            });
        }

        results
    }

    pub fn kill_process(pid: u32, self_pid: u32) -> Result<(), PortError> {
        if pid == 0 || pid == 4 || pid == self_pid {
            return Err(PortError::ProtectedProcess(pid));
        }

        unsafe {
            let handle = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid);
            if handle.is_null() {
                let err = GetLastError();
                if err == 5 {
                    return Err(PortError::OsError(format!(
                        "Akses ditolak Windows (PID {pid} berjalan sebagai Service Administrator). Klik Shift Port untuk pindah port otomatis, atau matikan service tersebut lewat Windows Services."
                    )));
                }
                return Err(PortError::OsError(format!(
                    "Tidak dapat membuka proses PID {pid} (kode sistem {err}). Gunakan tombol Shift Port."
                )));
            }
            let ok = TerminateProcess(handle, 1);
            let err = GetLastError();
            if ok != 0 {
                let _ = WaitForSingleObject(handle, 1500);
            }
            CloseHandle(handle);
            if ok == 0 {
                return Err(PortError::OsError(format!(
                    "Gagal menghentikan proses PID {pid} (kode sistem {err}). Gunakan tombol Shift Port."
                )));
            }
            Ok(())
        }
    }

    pub fn find_next_free_port(start_port: u16) -> Result<u16, PortError> {
        let active = query_all_listening_tcp_ports().unwrap_or_default();
        let begin = start_port.max(1024);
        for candidate in begin..=65530 {
            if active.contains_key(&candidate) {
                continue;
            }
            if TcpListener::bind(("127.0.0.1", candidate)).is_ok() {
                return Ok(candidate);
            }
        }
        Err(PortError::NoFreePortFound(start_port))
    }
}

fn is_local_port_in_use(port: u16) -> bool {
    match TcpListener::bind(("127.0.0.1", port)) {
        Ok(sock) => {
            drop(sock);
            false
        }
        Err(e) => e.kind() == ErrorKind::AddrInUse,
    }
}

fn decode_win32_port(raw_network_port: u32) -> u16 {
    u16::from_be((raw_network_port & 0xFFFF) as u16)
}

fn query_all_listening_tcp_ports() -> Result<HashMap<u16, u32>, PortError> {
    let mut map = HashMap::new();
    query_ipv4_listeners(&mut map)?;
    let _ = query_ipv6_listeners(&mut map);
    Ok(map)
}

fn query_ipv4_listeners(out: &mut HashMap<u16, u32>) -> Result<(), PortError> {
    let buf = fetch_tcp_table_buffer(AF_INET as u32)?;
    if buf.is_empty() {
        return Ok(());
    }

    unsafe {
        let table = buf.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>();
        let count = (*table).dwNumEntries as usize;
        let header_bytes = std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table);
        let max_rows = (buf.len() * std::mem::size_of::<u64>())
            .saturating_sub(header_bytes)
            / std::mem::size_of::<MIB_TCPROW_OWNER_PID>();
        let safe_count = count.min(max_rows);

        let rows_ptr = ptr::addr_of!((*table).table).cast::<MIB_TCPROW_OWNER_PID>();
        let rows = std::slice::from_raw_parts(rows_ptr, safe_count);
        for row in rows {
            if row.dwState == MIB_TCP_STATE_LISTEN as u32 {
                let port = decode_win32_port(row.dwLocalPort);
                out.entry(port).or_insert(row.dwOwningPid);
            }
        }
    }
    Ok(())
}

fn query_ipv6_listeners(out: &mut HashMap<u16, u32>) -> Result<(), PortError> {
    let buf = fetch_tcp_table_buffer(AF_INET6 as u32)?;
    if buf.is_empty() {
        return Ok(());
    }

    unsafe {
        let table = buf.as_ptr().cast::<MIB_TCP6TABLE_OWNER_PID>();
        let count = (*table).dwNumEntries as usize;
        let header_bytes = std::mem::offset_of!(MIB_TCP6TABLE_OWNER_PID, table);
        let max_rows = (buf.len() * std::mem::size_of::<u64>())
            .saturating_sub(header_bytes)
            / std::mem::size_of::<MIB_TCP6ROW_OWNER_PID>();
        let safe_count = count.min(max_rows);

        let rows_ptr = ptr::addr_of!((*table).table).cast::<MIB_TCP6ROW_OWNER_PID>();
        let rows = std::slice::from_raw_parts(rows_ptr, safe_count);
        for row in rows {
            if row.dwState == MIB_TCP_STATE_LISTEN as u32 {
                let port = decode_win32_port(row.dwLocalPort);
                out.entry(port).or_insert(row.dwOwningPid);
            }
        }
    }
    Ok(())
}

fn fetch_tcp_table_buffer(af: u32) -> Result<Vec<u64>, PortError> {
    unsafe {
        let mut size: u32 = 0;
        let rc = GetExtendedTcpTable(
            ptr::null_mut(),
            &mut size,
            0,
            af,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        );
        if rc == NO_ERROR || size == 0 {
            return Ok(Vec::new());
        }
        if rc != ERROR_INSUFFICIENT_BUFFER {
            return Err(PortError::OsError(format!(
                "GetExtendedTcpTable sizing failed with code {rc}"
            )));
        }

        for _ in 0..5 {
            let words = (size as usize + 1024).div_ceil(std::mem::size_of::<u64>());
            let mut buf = vec![0u64; words];
            let mut cap = (buf.len() * std::mem::size_of::<u64>()) as u32;
            let rc2 = GetExtendedTcpTable(
                buf.as_mut_ptr().cast(),
                &mut cap,
                0,
                af,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            );
            if rc2 == NO_ERROR {
                return Ok(buf);
            }
            if rc2 == ERROR_INSUFFICIENT_BUFFER {
                size = cap;
                continue;
            }
            return Err(PortError::OsError(format!(
                "GetExtendedTcpTable failed with code {rc2}"
            )));
        }

        Err(PortError::OsError(
            "GetExtendedTcpTable buffer sizing did not converge".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_bound_local_tcp_listener_and_marks_unmanaged_conflict() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let bound_port = listener.local_addr().unwrap().port();
        let nsi_visible = !query_all_listening_tcp_ports().unwrap().is_empty();

        let statuses =
            PortDoctor::scan_watched_ports(&[(bound_port, "TestPort")], &HashSet::new()).unwrap();
        assert_eq!(statuses.len(), 1);
        let st = &statuses[0];
        assert!(st.conflict);

        if nsi_visible {
            assert_eq!(st.owner.as_ref().unwrap().pid, std::process::id());
            let mut managed = HashSet::new();
            managed.insert(std::process::id());
            let statuses_managed =
                PortDoctor::scan_watched_ports(&[(bound_port, "TestPort")], &managed).unwrap();
            assert!(!statuses_managed[0].conflict);
        } else {
            // Inside NSI-isolated Windows sandboxes, verify PID enrichment and managed suppression directly.
            let mut fake_table = HashMap::new();
            fake_table.insert(bound_port, std::process::id());
            let enriched = PortDoctor::enrich_watched_ports(
                &[(bound_port, "TestPort")],
                &HashSet::new(),
                &fake_table,
                false,
            );
            assert!(enriched[0].conflict);
            assert_eq!(enriched[0].owner.as_ref().unwrap().pid, std::process::id());

            let mut managed = HashSet::new();
            managed.insert(std::process::id());
            let enriched_managed = PortDoctor::enrich_watched_ports(
                &[(bound_port, "TestPort")],
                &managed,
                &fake_table,
                false,
            );
            assert!(!enriched_managed[0].conflict);
        }
    }

    #[test]
    fn refuses_to_kill_system_or_self_pids() {
        let me = std::process::id();
        assert!(matches!(
            PortDoctor::kill_process(0, me),
            Err(PortError::ProtectedProcess(0))
        ));
        assert!(matches!(
            PortDoctor::kill_process(4, me),
            Err(PortError::ProtectedProcess(4))
        ));
        assert!(matches!(
            PortDoctor::kill_process(me, me),
            Err(PortError::ProtectedProcess(p)) if p == me
        ));
    }

    #[test]
    fn finds_next_free_port_skipping_occupied_one() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let occupied = listener.local_addr().unwrap().port();
        let next = PortDoctor::find_next_free_port(occupied).unwrap();
        assert_ne!(next, occupied);
        assert!(next > occupied);
    }

    #[test]
    fn kill_process_terminates_and_waits_for_spawned_child_exit() {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
        use windows_sys::Win32::System::Threading::{
            CREATE_NO_WINDOW, PROCESS_QUERY_LIMITED_INFORMATION, WaitForSingleObject,
        };

        let mut child = std::process::Command::new("ping.exe")
            .args(["-n", "30", "127.0.0.1"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();

        PortDoctor::kill_process(pid, std::process::id()).unwrap();

        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | 0x0010_0000, 0, pid);
            if !h.is_null() {
                let wait_rc = WaitForSingleObject(h, 0);
                CloseHandle(h);
                assert_ne!(
                    wait_rc, WAIT_TIMEOUT,
                    "kill_process must wait for target PID teardown before returning"
                );
            }
        }
        let _ = child.wait();
    }
}
