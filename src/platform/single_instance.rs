use std::{thread, time::Duration};

use anyhow::Context as _;
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE},
        System::Threading::CreateMutexW,
        UI::WindowsAndMessaging::{FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow},
    },
    core::PCWSTR,
};

/// Owns the process-wide named mutex that marks this process as the primary
/// instance. The mutex is released when the guard is dropped.
#[derive(Debug)]
pub struct SingleInstance {
    handle: HANDLE,
}

/// Tries to become the primary instance for `name`.
///
/// Returns `Ok(None)` when another process already owns the named mutex.
///
/// # Errors
///
/// Returns an error when the mutex cannot be created.
pub fn acquire(name: &str) -> anyhow::Result<Option<SingleInstance>> {
    let name = to_wide(name);
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }
        .context("CreateMutexW failed")?;

    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // The mutex already exists; this process is a secondary instance.
        unsafe {
            let _ = CloseHandle(handle);
        }
        return Ok(None);
    }

    Ok(Some(SingleInstance { handle }))
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

/// Brings the existing application window to the foreground.
///
/// Retries briefly because the primary instance may still be creating its
/// window when the secondary instance starts.
#[must_use]
pub fn focus_existing_window(title: &str) -> bool {
    let title = to_wide(title);

    for _ in 0..20 {
        if let Ok(window) = unsafe { FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) } {
            unsafe {
                let _ = ShowWindow(window, SW_RESTORE);
                let _ = SetForegroundWindow(window);
            }
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }

    false
}

fn to_wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}
