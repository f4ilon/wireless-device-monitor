use std::ffi::c_void;

use windows::Win32::{
    Foundation::ERROR_SUCCESS,
    System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
};

/// Application color theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    Dark,
}

/// Reads the Windows personalization preference for applications.
///
/// Falls back to the dark theme when the registry value is missing or cannot
/// be read.
#[must_use]
pub fn system_theme() -> ThemeMode {
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;

    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            windows::core::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            windows::core::w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(std::ptr::from_mut(&mut value).cast::<c_void>()),
            Some(std::ptr::from_mut(&mut size)),
        )
    };

    if status == ERROR_SUCCESS && value != 0 {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    }
}
