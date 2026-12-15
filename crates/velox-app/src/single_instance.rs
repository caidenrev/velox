use std::ptr;

use velox_engine::error::EngineError;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject,
};

pub enum AcquireOutcome {
    Primary(SingleInstanceGuard),
    SecondaryNotified,
}

pub struct SingleInstanceGuard {
    mutex_handle: HANDLE,
    event_handle: HANDLE,
}

impl SingleInstanceGuard {
    pub fn try_acquire(mutex_name: &str, event_name: &str) -> Result<AcquireOutcome, EngineError> {
        let mutex_wide = to_wide_null(mutex_name);
        let event_wide = to_wide_null(event_name);

        unsafe {
            let event_handle = CreateEventW(ptr::null(), 0, 0, event_wide.as_ptr());
            if event_handle.is_null() {
                return Err(EngineError::Supervisor(format!(
                    "CreateEventW({event_name}) failed with Win32 error {}",
                    GetLastError()
                )));
            }

            let mutex_handle = CreateMutexW(ptr::null(), 0, mutex_wide.as_ptr());
            let last_err = GetLastError();
            if mutex_handle.is_null() {
                CloseHandle(event_handle);
                return Err(EngineError::Supervisor(format!(
                    "CreateMutexW({mutex_name}) failed with Win32 error {last_err}"
                )));
            }

            if last_err == ERROR_ALREADY_EXISTS {
                let _ = SetEvent(event_handle);
                CloseHandle(mutex_handle);
                CloseHandle(event_handle);
                return Ok(AcquireOutcome::SecondaryNotified);
            }

            Ok(AcquireOutcome::Primary(Self {
                mutex_handle,
                event_handle,
            }))
        }
    }

    pub fn poll_open_requested(&self) -> bool {
        unsafe { WaitForSingleObject(self.event_handle, 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.mutex_handle.is_null() {
                CloseHandle(self.mutex_handle);
            }
            if !self.event_handle.is_null() {
                CloseHandle(self.event_handle);
            }
        }
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_acquire_signals_wakeup_event_and_returns_secondary() {
        let mutex = "Local\\VeloxTestMutex_M1";
        let event = "Local\\VeloxTestEvent_M1";

        let first = SingleInstanceGuard::try_acquire(mutex, event).unwrap();
        let guard = match first {
            AcquireOutcome::Primary(g) => g,
            AcquireOutcome::SecondaryNotified => panic!("expected primary"),
        };
        assert!(!guard.poll_open_requested());

        let second = SingleInstanceGuard::try_acquire(mutex, event).unwrap();
        assert!(matches!(second, AcquireOutcome::SecondaryNotified));
        assert!(guard.poll_open_requested());
        assert!(!guard.poll_open_requested(), "auto-reset event clears after poll");
    }
}
