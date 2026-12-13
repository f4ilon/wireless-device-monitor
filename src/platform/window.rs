//! Window-level Win32 helpers used by the UI.

use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
        UI::WindowsAndMessaging::FindWindowW,
    },
    core::PCWSTR,
};

/// Finds the application window by its title.
#[must_use]
pub fn find_window(title: &str) -> Option<HWND> {
    let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { FindWindowW(PCWSTR::null(), PCWSTR(wide.as_ptr())) }.ok()
}

/// Switches the native title bar between dark and light.
///
/// Returns false when DWM refuses the attribute, for example on older builds.
#[must_use]
pub fn set_dark_title_bar(window: HWND, dark: bool) -> bool {
    let value: i32 = if dark { 1 } else { 0 };
    let result = unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::from_ref(&value).cast(),
            std::mem::size_of_val(&value) as u32,
        )
    };
    result.is_ok()
}
