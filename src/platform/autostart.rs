//! Per-user autostart through `HKCU\...\Run`.

use anyhow::{Context as _, anyhow};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
            RegOpenKeyExW, RegSetValueExW,
        },
    },
    core::PCWSTR,
};

/// Value name under the `Run` key.
pub const VALUE_NAME: &str = "WirelessDeviceMonitor";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Adds or removes the current executable from the user's `Run` key.
///
/// # Errors
///
/// Returns an error when the registry key cannot be opened or written.
pub fn set_enabled(enabled: bool) -> anyhow::Result<()> {
    let subkey = wide(RUN_KEY);
    let mut key = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            KEY_SET_VALUE,
            &mut key,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(anyhow!("RegOpenKeyExW failed with code {}", status.0));
    }

    let name = wide(VALUE_NAME);
    let result = if enabled {
        let command = autostart_command().context("failed to read the executable path")?;
        let data = wide(&format!("\"{command}\""));
        let bytes = unsafe {
            std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), std::mem::size_of_val(&data[..]))
        };
        let status =
            unsafe { RegSetValueExW(key, PCWSTR(name.as_ptr()), None, REG_SZ, Some(bytes)) };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(anyhow!("RegSetValueExW failed with code {}", status.0))
        }
    } else {
        let status = unsafe { RegDeleteValueW(key, PCWSTR(name.as_ptr())) };
        if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(anyhow!("RegDeleteValueW failed with code {}", status.0))
        }
    };

    unsafe {
        let _ = RegCloseKey(key);
    }
    result
}

/// Command line that Windows should start at sign-in.
///
/// # Errors
///
/// Returns an error when the current executable path cannot be resolved.
pub fn autostart_command() -> anyhow::Result<String> {
    let path = std::env::current_exe().context("current_exe failed")?;
    Ok(path.to_string_lossy().into_owned())
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}
