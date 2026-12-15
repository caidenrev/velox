use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::process::Stdio;
use std::ptr;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::Notify;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, CREATE_NO_WINDOW, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
};

use crate::error::EngineError;
use crate::log_hub::{LogEntry, LogHub, ServiceId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServiceState {
    Stopped,
    Starting,
    Running { pid: u32 },
    Stopping,
    Failed(String),
}

struct JobHandle(HANDLE);

unsafe impl Send for JobHandle {}
unsafe impl Sync for JobHandle {}

impl JobHandle {
    fn create_kill_on_close() -> Result<Self, EngineError> {
        unsafe {
            let handle = CreateJobObjectW(ptr::null(), ptr::null());
            if handle.is_null() {
                return Err(EngineError::Supervisor(format!(
                    "CreateJobObjectW failed with Win32 error {}",
                    GetLastError()
                )));
            }

            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

            let ok = SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                let err = GetLastError();
                CloseHandle(handle);
                return Err(EngineError::Supervisor(format!(
                    "SetInformationJobObject failed with Win32 error {err}"
                )));
            }

            Ok(Self(handle))
        }
    }

    fn assign_pid(&self, pid: u32) -> Result<(), EngineError> {
        unsafe {
            let proc_handle = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
            if proc_handle.is_null() {
                return Err(EngineError::Supervisor(format!(
                    "OpenProcess({pid}) failed with Win32 error {}",
                    GetLastError()
                )));
            }
            let ok = AssignProcessToJobObject(self.0, proc_handle);
            let err = GetLastError();
            CloseHandle(proc_handle);
            if ok == 0 {
                return Err(EngineError::Supervisor(format!(
                    "AssignProcessToJobObject({pid}) failed with Win32 error {err}"
                )));
            }
            Ok(())
        }
    }

    fn terminate(&self) -> Result<(), EngineError> {
        unsafe {
            let ok = TerminateJobObject(self.0, 0);
            if ok == 0 {
                return Err(EngineError::Supervisor(format!(
                    "TerminateJobObject failed with Win32 error {}",
                    GetLastError()
                )));
            }
            Ok(())
        }
    }
}

impl Drop for JobHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct ManagedService {
    pid: u32,
    job: Arc<JobHandle>,
    exited: Arc<Notify>,
}

struct SupervisorInner {
    states: HashMap<ServiceId, ServiceState>,
    active: HashMap<ServiceId, ManagedService>,
}

pub struct JobSupervisor {
    log_hub: Arc<LogHub>,
    /// Master lifetime guard ensuring the supervisor can create kill-on-close jobs on this host.
    _root_probe: JobHandle,
    inner: Arc<RwLock<SupervisorInner>>,
}

impl JobSupervisor {
    pub fn new(log_hub: Arc<LogHub>) -> Result<Self, EngineError> {
        let probe = JobHandle::create_kill_on_close()?;
        Ok(Self {
            log_hub,
            _root_probe: probe,
            inner: Arc::new(RwLock::new(SupervisorInner {
                states: HashMap::new(),
                active: HashMap::new(),
            })),
        })
    }

    pub async fn spawn_managed(&self, id: ServiceId, mut cmd: Command) -> Result<u32, EngineError> {
        // Stop any existing instance for this ServiceId first.
        if self.inner.read().map(|g| g.active.contains_key(&id)).unwrap_or(false) {
            self.stop_service(&id, Duration::from_secs(3)).await?;
        }

        if let Ok(mut guard) = self.inner.write() {
            guard.states.insert(id.clone(), ServiceState::Starting);
        }

        let job = Arc::new(JobHandle::create_kill_on_close()?);

        cmd.creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd.spawn().map_err(|e| {
            if let Ok(mut guard) = self.inner.write() {
                guard
                    .states
                    .insert(id.clone(), ServiceState::Failed(e.to_string()));
            }
            EngineError::Io(e)
        })?;

        let pid = child.id().ok_or_else(|| {
            EngineError::Supervisor("spawned child exited before PID could be read".into())
        })?;

        if let Err(err) = job.assign_pid(pid) {
            let _ = child.start_kill();
            if let Ok(mut guard) = self.inner.write() {
                guard
                    .states
                    .insert(id.clone(), ServiceState::Failed(err.to_string()));
            }
            return Err(err);
        }

        if let Some(stdout) = child.stdout.take() {
            let hub = self.log_hub.clone();
            let src = id.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    hub.push(LogEntry::now(src.clone(), false, line));
                }
            });
        }

        if let Some(stderr) = child.stderr.take() {
            let hub = self.log_hub.clone();
            let src = id.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    hub.push(LogEntry::now(src.clone(), true, line));
                }
            });
        }

        let exited = Arc::new(Notify::new());
        if let Ok(mut guard) = self.inner.write() {
            guard
                .states
                .insert(id.clone(), ServiceState::Running { pid });
            guard.active.insert(
                id.clone(),
                ManagedService {
                    pid,
                    job: job.clone(),
                    exited: exited.clone(),
                },
            );
        }

        let inner_ref = self.inner.clone();
        let exit_id = id.clone();
        let exit_notify = exited.clone();
        tokio::spawn(async move {
            let status = child.wait().await;
            if let Ok(mut guard) = inner_ref.write() {
                let only_if_same_pid = guard.active.get(&exit_id).map(|m| m.pid == pid).unwrap_or(false);
                if only_if_same_pid {
                    guard.active.remove(&exit_id);
                    let was_stopping = matches!(guard.states.get(&exit_id), Some(ServiceState::Stopping));
                    let next_state = match (was_stopping, status) {
                        (true, _) => ServiceState::Stopped,
                        (false, Ok(s)) if s.success() => ServiceState::Stopped,
                        (false, Ok(s)) => ServiceState::Failed(format!("process exited with {s}")),
                        (false, Err(e)) => ServiceState::Failed(e.to_string()),
                    };
                    guard.states.insert(exit_id, next_state);
                }
            }
            exit_notify.notify_waiters();
        });

        Ok(pid)
    }

    pub async fn stop_service(&self, id: &ServiceId, timeout: Duration) -> Result<(), EngineError> {
        let entry = {
            let Ok(mut guard) = self.inner.write() else {
                return Err(EngineError::Supervisor("supervisor state lock poisoned".into()));
            };
            let Some(active) = guard.active.get(id) else {
                guard.states.insert(id.clone(), ServiceState::Stopped);
                return Ok(());
            };
            let snapshot = (active.pid, active.job.clone(), active.exited.clone());
            guard.states.insert(id.clone(), ServiceState::Stopping);
            snapshot
        };

        let (pid, job, exited) = entry;
        let notified = exited.notified();
        // Wait briefly in case external graceful shutdown (e.g. mysqladmin shutdown) was just triggered,
        // otherwise terminate the entire Job Object process tree cleanly.
        let grace = timeout.min(Duration::from_millis(150));
        if tokio::time::timeout(grace, notified).await.is_err() {
            let wait_after_kill = exited.notified();
            let _ = job.terminate();
            let _ = tokio::time::timeout(timeout, wait_after_kill).await;
        }

        if let Ok(mut guard) = self.inner.write() {
            if guard.active.get(id).map(|m| m.pid == pid).unwrap_or(false) {
                guard.active.remove(id);
            }
            guard.states.insert(id.clone(), ServiceState::Stopped);
        }
        Ok(())
    }

    pub fn state(&self, id: &ServiceId) -> ServiceState {
        self.inner
            .read()
            .ok()
            .and_then(|g| g.states.get(id).cloned())
            .unwrap_or(ServiceState::Stopped)
    }

    pub fn managed_pids(&self) -> HashSet<u32> {
        self.inner
            .read()
            .map(|g| g.active.values().map(|m| m.pid).collect())
            .unwrap_or_default()
    }

    pub fn push_log(&self, entry: LogEntry) {
        self.log_hub.push(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn spawns_captures_stdout_and_stops_windows_child_process() {
        let hub = Arc::new(LogHub::new(100));
        let sup = JobSupervisor::new(hub.clone()).unwrap();

        let mut cmd = tokio::process::Command::new("cmd.exe");
        cmd.args(["/C", "echo velox-hello && ping -n 30 127.0.0.1 >NUL"]);

        let pid = sup
            .spawn_managed(ServiceId::PhpFastCgi, cmd)
            .await
            .unwrap();
        assert!(sup.managed_pids().contains(&pid));
        assert_eq!(sup.state(&ServiceId::PhpFastCgi), ServiceState::Running { pid });

        tokio::time::sleep(Duration::from_millis(250)).await;
        let logs = hub.recent(Some(&ServiceId::PhpFastCgi));
        assert!(logs.iter().any(|l| l.line.contains("velox-hello")));

        sup.stop_service(&ServiceId::PhpFastCgi, Duration::from_secs(2))
            .await
            .unwrap();
        assert_eq!(sup.state(&ServiceId::PhpFastCgi), ServiceState::Stopped);
        assert!(!sup.managed_pids().contains(&pid));
    }
}
