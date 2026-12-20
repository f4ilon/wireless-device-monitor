use std::ffi::c_void;

use windows::Win32::{
    Foundation::ERROR_SUCCESS,
    System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        WindowsAndMessaging::{
            SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
        },
    },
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

/// Returns true when the Windows taskbar uses the light theme.
///
/// Tray glyphs should use a dark foreground on a light taskbar and a light
/// foreground on a dark taskbar, like the system battery indicator.
#[must_use]
pub fn taskbar_uses_light_theme() -> bool {
    let Some(value) = read_personalize_dword(windows::core::w!("SystemUsesLightTheme")) else {
        return system_theme() == ThemeMode::Light;
    };
    value != 0
}

/// Reads a DWORD from `HKCU\...\Themes\Personalize`.
fn read_personalize_dword(name: windows::core::PCWSTR) -> Option<u32> {
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            windows::core::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            name,
            RRF_RT_REG_DWORD,
            None,
            Some(std::ptr::from_mut(&mut value).cast::<c_void>()),
            Some(std::ptr::from_mut(&mut size)),
        )
    };
    (status == ERROR_SUCCESS).then_some(value)
}

/// Reads the Windows accent color used by the taskbar and Start.
///
/// `ColorizationColor` is stored as `0xAARRGGBB`. Returns `None` when the value
/// is missing or fully black, so the caller can use its own fallback.
#[must_use]
pub fn system_accent() -> Option<[u8; 3]> {
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;

    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            windows::core::w!("Software\\Microsoft\\Windows\\DWM"),
            windows::core::w!("ColorizationColor"),
            RRF_RT_REG_DWORD,
            None,
            Some(std::ptr::from_mut(&mut value).cast::<c_void>()),
            Some(std::ptr::from_mut(&mut size)),
        )
    };

    if status != ERROR_SUCCESS {
        return None;
    }
    argb_to_rgb(value)
}

/// Extracts opaque RGB from an `0xAARRGGBB` value.
#[must_use]
pub const fn argb_to_rgb(value: u32) -> Option<[u8; 3]> {
    let red = ((value >> 16) & 0xFF) as u8;
    let green = ((value >> 8) & 0xFF) as u8;
    let blue = (value & 0xFF) as u8;
    if red == 0 && green == 0 && blue == 0 {
        None
    } else {
        Some([red, green, blue])
    }
}

/// Returns true when Windows high contrast mode is enabled.
#[must_use]
pub fn high_contrast() -> bool {
    let mut settings = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let result = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            settings.cbSize,
            Some(std::ptr::from_mut(&mut settings).cast::<c_void>()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    result.is_ok() && settings.dwFlags.contains(HCF_HIGHCONTRASTON)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_argb_accent() {
        assert_eq!(argb_to_rgb(0xC4_00_78_D4), Some([0x00, 0x78, 0xD4]));
        assert_eq!(argb_to_rgb(0xFF_FF_FF_FF), Some([0xFF, 0xFF, 0xFF]));
    }

    #[test]
    fn rejects_black_accent() {
        assert_eq!(argb_to_rgb(0x00_00_00_00), None);
        assert_eq!(argb_to_rgb(0xC4_00_00_00), None);
    }
}
