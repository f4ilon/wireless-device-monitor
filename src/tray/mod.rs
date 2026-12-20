//! System tray icon and low-battery notifications through `Shell_NotifyIconW`.
//!
//! The tray owns a hidden message-only window on its own thread. Its context
//! menu lists the current devices and actions; menu clicks are forwarded to
//! the UI thread as [`TrayEvent`]s, and the egui context is asked to repaint so
//! the app drains them even while its window is hidden. Pinned devices get
//! their own tray icon drawn as a colored battery indicator.

use std::{
    collections::HashMap,
    ffi::c_void,
    mem::size_of,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicIsize, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread::{self, JoinHandle},
};

use eframe::egui;
use tracing::{debug, warn};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
            DeleteObject, HGDIOBJ,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE,
                NIM_MODIFY, NOTIFY_ICON_DATA_FLAGS, NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
                DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos,
                GetMessageW, HICON, HWND_MESSAGE, ICONINFO, IDI_APPLICATION, LoadIconW,
                MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
                SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
                TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_CONTEXTMENU,
                WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
            },
        },
    },
    core::{BOOL, PCWSTR},
};

const TRAY_ICON_ID: u32 = 1;
const TRAY_CALLBACK_MESSAGE: u32 = WM_APP + 1;
const TRAY_SYNC_MESSAGE: u32 = WM_APP + 2;
const EVENT_OPEN: usize = 1;
const EVENT_QUIT: usize = 2;
const EVENT_DEVICE_BASE: usize = 100;
const MAX_TRAY_DEVICES: usize = 40;
const MAX_TRAY_ICONS: usize = 6;
const FIRST_PINNED_ICON_ID: u32 = 100;
const TRAY_CLASS: &str = "WdmTrayMessageWindow";

/// One device line shown in the tray context menu; pinned devices also get
/// their own battery icon in the tray.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayDevice {
    pub id: String,
    pub name: String,
    pub percent: Option<u8>,
    pub charging: Option<bool>,
    pub pinned: bool,
}

impl TrayDevice {
    fn menu_label(&self) -> String {
        match self.percent {
            Some(percent) if self.charging == Some(true) => {
                format!("{} — {percent}% (зарядка)", self.name)
            }
            Some(percent) => format!("{} — {percent}%", self.name),
            None => format!("{} — нет данных", self.name),
        }
    }

    fn tooltip(&self) -> String {
        match self.percent {
            Some(percent) if self.charging == Some(true) => {
                format!("{} — {percent}% (зарядка)", self.name)
            }
            Some(percent) => format!("{} — {percent}%", self.name),
            None => format!("{} — нет данных", self.name),
        }
    }
}

/// Actions requested from the tray.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    Show,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct IconKey {
    percent: Option<u8>,
    charging: Option<bool>,
    light_taskbar: bool,
    tooltip: String,
}

struct IconSlot {
    uid: u32,
    /// Raw `HICON` handle; stored as an integer so the shared state stays
    /// `Send + Sync`.
    icon: isize,
    key: IconKey,
}

impl IconSlot {
    fn hicon(&self) -> HICON {
        HICON(self.icon as *mut c_void)
    }
}

#[derive(Default)]
struct IconState {
    slots: HashMap<String, IconSlot>,
    next_uid: u32,
}

struct TrayShared {
    hwnd: AtomicIsize,
    devices: std::sync::Mutex<Vec<TrayDevice>>,
    icons: std::sync::Mutex<IconState>,
    events: std::sync::Mutex<Sender<TrayEvent>>,
    repaint: egui::Context,
}

impl TrayShared {
    fn send(&self, event: TrayEvent) {
        if let Ok(sender) = self.events.lock() {
            let _ = sender.send(event);
        }
        self.repaint.request_repaint();
    }

    fn hwnd(&self) -> Option<HWND> {
        let value = self.hwnd.load(Ordering::Relaxed);
        (value != 0).then_some(HWND(value as *mut c_void))
    }
}

static TRAY_STATE: OnceLock<Arc<TrayShared>> = OnceLock::new();

/// Handle to the running tray icon thread.
pub struct Tray {
    shared: Arc<TrayShared>,
    events: Receiver<TrayEvent>,
    thread: Option<JoinHandle<()>>,
}

impl Tray {
    /// Starts the tray icon thread; returns `None` when the icon cannot be
    /// created.
    #[must_use]
    pub fn start(repaint: egui::Context) -> Option<Self> {
        let (event_tx, event_rx) = channel();
        let (ready_tx, ready_rx) = channel();
        let shared = Arc::new(TrayShared {
            hwnd: AtomicIsize::new(0),
            devices: std::sync::Mutex::new(Vec::new()),
            icons: std::sync::Mutex::new(IconState {
                slots: HashMap::new(),
                next_uid: FIRST_PINNED_ICON_ID,
            }),
            events: std::sync::Mutex::new(event_tx),
            repaint,
        });
        let thread_shared = Arc::clone(&shared);

        let thread = thread::Builder::new()
            .name("wdm-tray".to_owned())
            .spawn(move || tray_thread(&thread_shared, ready_tx))
            .ok()?;

        match ready_rx.recv() {
            Ok(true) => {
                let _ = TRAY_STATE.set(Arc::clone(&shared));
                Some(Self {
                    shared,
                    events: event_rx,
                    thread: Some(thread),
                })
            }
            _ => {
                let _ = thread.join();
                None
            }
        }
    }

    /// Replaces the device list shown in the menu, tooltip and pinned icons.
    pub fn update_devices(&self, devices: Vec<TrayDevice>) {
        let mut list = devices;
        list.truncate(MAX_TRAY_DEVICES);
        if let Ok(mut guard) = self.shared.devices.lock() {
            *guard = list;
        }
        if let Some(hwnd) = self.shared.hwnd() {
            // SAFETY: posting to our own message-only window; the tray thread
            // performs all Shell_NotifyIcon updates.
            unsafe {
                let _ = PostMessageW(Some(hwnd), TRAY_SYNC_MESSAGE, WPARAM(0), LPARAM(0));
            }
        }
    }

    /// Polls the next tray event without blocking.
    #[must_use]
    pub fn try_recv(&self) -> Option<TrayEvent> {
        self.events.try_recv().ok()
    }

    /// Shows a system notification through the tray icon.
    pub fn notify(&self, title: &str, body: &str) {
        let Some(hwnd) = self.shared.hwnd() else {
            return;
        };
        let mut nid = base_nid(hwnd, TRAY_ICON_ID);
        nid.uFlags = NIF_INFO;
        copy_wide(&mut nid.szInfoTitle, title);
        copy_wide(&mut nid.szInfo, body);
        nid.dwInfoFlags = NIIF_WARNING;
        // SAFETY: the icon exists for this process and `nid` is initialized.
        let shown = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
        if !shown.as_bool() {
            warn!("Shell_NotifyIconW failed to show a notification");
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        if let Some(hwnd) = self.shared.hwnd() {
            // SAFETY: posting a message to our own message-only window.
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn tray_thread(shared: &Arc<TrayShared>, ready: Sender<bool>) {
    let class_name = wide(TRAY_CLASS);
    // SAFETY: null requests the module handle of the current executable.
    let Ok(module) = (unsafe { GetModuleHandleW(None) }) else {
        let _ = ready.send(false);
        return;
    };
    let hinstance = HINSTANCE(module.0);
    let class = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance,
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    // SAFETY: the class name and procedure stay valid for the process lifetime.
    let atom = unsafe { RegisterClassW(&class) };
    if atom == 0 {
        let _ = ready.send(false);
        return;
    }

    // SAFETY: creates a message-only window owned by this thread.
    let hwnd = match unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(class_name.as_ptr()),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinstance),
            None,
        )
    } {
        Ok(hwnd) => hwnd,
        Err(error) => {
            warn!(%error, "failed to create tray message window");
            let _ = ready.send(false);
            return;
        }
    };
    shared.hwnd.store(hwnd.0 as isize, Ordering::Relaxed);

    // SAFETY: LoadIconW with IDI_APPLICATION returns a shared system icon.
    let icon = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default();
    let mut nid = base_nid(hwnd, TRAY_ICON_ID);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = TRAY_CALLBACK_MESSAGE;
    nid.hIcon = icon;
    copy_wide(&mut nid.szTip, "Wireless Device Monitor");
    // SAFETY: `nid` describes our own message-only window.
    let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
    if !added.as_bool() {
        warn!("Shell_NotifyIconW failed to add the tray icon");
        // SAFETY: destroying the window created above on this thread.
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        let _ = ready.send(false);
        return;
    }
    debug!("tray icon added");
    sync_icons(shared, hwnd);
    let _ = ready.send(true);

    let mut message = MSG::default();
    // SAFETY: standard message loop for this thread's window.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
        // SAFETY: message pump calls are safe for messages fetched above.
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        TRAY_CALLBACK_MESSAGE => {
            let event = lparam.0 as u32 & 0xFFFF;
            match event {
                WM_LBUTTONUP | 1029 => {
                    if let Some(shared) = TRAY_STATE.get() {
                        shared.send(TrayEvent::Show);
                    }
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        TRAY_SYNC_MESSAGE => {
            if let Some(shared) = TRAY_STATE.get() {
                sync_icons(shared, hwnd);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            if let Some(shared) = TRAY_STATE.get() {
                remove_all_icons(shared, hwnd);
            }
            let mut nid = base_nid(hwnd, TRAY_ICON_ID);
            nid.uFlags = NOTIFY_ICON_DATA_FLAGS(0);
            // SAFETY: removes only the icon owned by this window.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                let _ = DestroyWindow(hwnd);
            }
            // SAFETY: ends the message loop on this thread.
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => {
            // SAFETY: default handling for unprocessed messages.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
    }
}

fn remove_all_icons(shared: &TrayShared, hwnd: HWND) {
    let Ok(mut state) = shared.icons.lock() else {
        return;
    };
    for (_, slot) in state.slots.drain() {
        let mut nid = base_nid(hwnd, slot.uid);
        nid.uFlags = NOTIFY_ICON_DATA_FLAGS(0);
        // SAFETY: removing icons previously added by this tray thread.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            let _ = DestroyIcon(slot.hicon());
        }
    }
}

/// Reconciles per-device battery icons with the pinned devices. Runs on the
/// tray thread, which owns the `Shell_NotifyIcon` icon ids.
fn sync_icons(shared: &TrayShared, hwnd: HWND) {
    let devices: Vec<TrayDevice> = shared
        .devices
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default();
    let Ok(mut state) = shared.icons.lock() else {
        return;
    };

    let desired: Vec<&TrayDevice> = devices
        .iter()
        .filter(|device| device.pinned)
        .take(MAX_TRAY_ICONS)
        .collect();

    let stale: Vec<String> = state
        .slots
        .keys()
        .filter(|id| !desired.iter().any(|device| &device.id == *id))
        .cloned()
        .collect();
    for id in stale {
        if let Some(slot) = state.slots.remove(&id) {
            debug!(device_id = %id, uid = slot.uid, "pinned tray icon removed");
            let mut nid = base_nid(hwnd, slot.uid);
            nid.uFlags = NOTIFY_ICON_DATA_FLAGS(0);
            // SAFETY: removing icons previously added by this tray thread.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                let _ = DestroyIcon(slot.hicon());
            }
        }
    }

    let light_taskbar = crate::platform::taskbar_uses_light_theme();
    for device in desired {
        let key = IconKey {
            percent: device.percent,
            charging: device.charging,
            light_taskbar,
            tooltip: device.tooltip(),
        };
        if state
            .slots
            .get(&device.id)
            .is_some_and(|slot| slot.key == key)
        {
            continue;
        }
        let Some(icon) = battery_icon(device.percent, device.charging == Some(true), light_taskbar)
        else {
            continue;
        };
        if let Some(slot) = state.slots.get_mut(&device.id) {
            let mut nid = base_nid(hwnd, slot.uid);
            nid.uFlags = NIF_ICON | NIF_TIP;
            nid.hIcon = icon;
            copy_wide(&mut nid.szTip, &key.tooltip);
            // SAFETY: modifying an icon previously added by this tray thread.
            let changed = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
            if changed.as_bool() {
                // SAFETY: the old icon handle is owned by us and replaced.
                unsafe {
                    let _ = DestroyIcon(slot.hicon());
                }
                slot.icon = icon.0 as isize;
                slot.key = key;
            } else {
                // SAFETY: the new icon was not installed.
                unsafe {
                    let _ = DestroyIcon(icon);
                }
            }
        } else {
            let uid = state.next_uid;
            state.next_uid = state.next_uid.saturating_add(1);
            let mut nid = base_nid(hwnd, uid);
            nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            nid.uCallbackMessage = TRAY_CALLBACK_MESSAGE;
            nid.hIcon = icon;
            copy_wide(&mut nid.szTip, &key.tooltip);
            // SAFETY: adding a new icon for this tray window.
            let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
            if added.as_bool() {
                debug!(device = %device.name, uid, "pinned tray icon added");
                state.slots.insert(
                    device.id.clone(),
                    IconSlot {
                        uid,
                        icon: icon.0 as isize,
                        key,
                    },
                );
            } else {
                // SAFETY: icon was not installed.
                unsafe {
                    let _ = DestroyIcon(icon);
                }
            }
        }
    }

    let mut main = base_nid(hwnd, TRAY_ICON_ID);
    main.uFlags = NIF_TIP;
    copy_wide(
        &mut main.szTip,
        &format!("Wireless Device Monitor — устройств: {}", devices.len()),
    );
    // SAFETY: updating the tooltip of our main tray icon.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &main);
    }
}

fn show_menu(hwnd: HWND) {
    let Some(shared) = TRAY_STATE.get() else {
        return;
    };
    // SAFETY: creates an empty popup menu owned by this thread.
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };

    if let Ok(devices) = shared.devices.lock() {
        for (index, device) in devices.iter().enumerate() {
            let id = EVENT_DEVICE_BASE + index;
            let label = wide(&device.menu_label());
            // SAFETY: `label` lives for the duration of the call.
            let _ = unsafe { AppendMenuW(menu, MF_STRING, id, PCWSTR(label.as_ptr())) };
        }
        if !devices.is_empty() {
            // SAFETY: appends a separator item.
            let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
        }
    }
    let open = wide("Открыть");
    let quit = wide("Выход");
    // SAFETY: strings live for the duration of the calls.
    let _ = unsafe { AppendMenuW(menu, MF_STRING, EVENT_OPEN, PCWSTR(open.as_ptr())) };
    let _ = unsafe { AppendMenuW(menu, MF_STRING, EVENT_QUIT, PCWSTR(quit.as_ptr())) };

    let mut point = POINT::default();
    // SAFETY: writes the current cursor position into `point`.
    let _ = unsafe { GetCursorPos(&mut point) };
    // SAFETY: showing the popup menu owned by this window.
    unsafe {
        let _ = SetForegroundWindow(hwnd);
    }
    // SAFETY: returns the selected command because TPM_RETURNCMD is set.
    let selected = unsafe {
        TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        )
    };
    // SAFETY: standard workaround so the menu closes when clicking elsewhere.
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
    }

    let command = selected.0 as usize;
    if command == EVENT_OPEN
        || (EVENT_DEVICE_BASE..EVENT_DEVICE_BASE + MAX_TRAY_DEVICES).contains(&command)
    {
        shared.send(TrayEvent::Show);
    } else if command == EVENT_QUIT {
        shared.send(TrayEvent::Quit);
    }
}

fn base_nid(hwnd: HWND, uid: u32) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: uid,
        ..Default::default()
    };
    nid.Anonymous.uTimeout = 10_000;
    nid
}

const LOGICAL_SIZE: i32 = 16;
const ICON_SCALE: i32 = 2;
const ICON_SIZE: i32 = LOGICAL_SIZE * ICON_SCALE;
const ICON_PIXELS: usize = (ICON_SIZE * ICON_SIZE) as usize;

/// Draws a tray battery icon in the style of the Windows 11 system battery:
/// a rounded outline with a terminal nub, a proportional fill, and a
/// lightning bolt when charging. Levels up to 40 % use the amber warning fill,
/// charging uses green, and other levels are monochrome in the taskbar's
/// foreground color.
fn battery_icon(percent: Option<u8>, charging: bool, light_taskbar: bool) -> Option<HICON> {
    let pixels = battery_pixels(percent, charging, light_taskbar);
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: ICON_SIZE,
            biHeight: -ICON_SIZE,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: creates a top-down 32bpp DIB section and returns its pointer.
    let color_bitmap =
        unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    if bits.is_null() {
        // SAFETY: releasing the bitmap created above.
        unsafe {
            let _ = DeleteObject(HGDIOBJ(color_bitmap.0));
        }
        return None;
    }
    // SAFETY: `bits` points to ICON_PIXELS u32 values in the DIB section.
    unsafe {
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), ICON_PIXELS);
    }
    // SAFETY: creates an empty monochrome mask; alpha comes from the color DIB.
    let mask_bitmap = unsafe { CreateBitmap(ICON_SIZE, ICON_SIZE, 1, 1, None) };
    let info = ICONINFO {
        fIcon: BOOL(1),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_bitmap,
        hbmColor: color_bitmap,
    };
    // SAFETY: both bitmaps are valid and owned by this call.
    let icon = unsafe { CreateIconIndirect(&info) }.ok();
    // SAFETY: CreateIconIndirect copies the bitmaps, so they can be released.
    unsafe {
        let _ = DeleteObject(HGDIOBJ(color_bitmap.0));
        let _ = DeleteObject(HGDIOBJ(mask_bitmap.0));
    }
    icon
}

fn battery_pixels(percent: Option<u8>, charging: bool, light_taskbar: bool) -> Vec<u32> {
    let mut pixels = vec![0u32; ICON_PIXELS];
    let foreground = if light_taskbar {
        0xFF1A_1A1A
    } else {
        0xFFFF_FFFF
    };

    let mut set = |x: i32, y: i32, color: u32| {
        for dy in 0..ICON_SCALE {
            for dx in 0..ICON_SCALE {
                let px = x * ICON_SCALE + dx;
                let py = y * ICON_SCALE + dy;
                if (0..ICON_SIZE).contains(&px) && (0..ICON_SIZE).contains(&py) {
                    pixels[(py * ICON_SIZE + px) as usize] = color;
                }
            }
        }
    };

    // Wide rounded battery body: 14×10 logical pixels at (0, 3)..(13, 12).
    for x in 2..=11 {
        set(x, 3, foreground);
        set(x, 12, foreground);
    }
    for &(x, y) in &[(1, 4), (12, 4), (1, 11), (12, 11)] {
        set(x, y, foreground);
    }
    for y in 5..=10 {
        set(0, y, foreground);
        set(13, y, foreground);
    }
    // Tiny terminal nub on the right (1×2 logical pixels).
    for y in 7..=8 {
        set(14, y, foreground);
    }

    if let Some(level) = percent {
        let fill_color = if charging {
            0xFF3D_CB5A
        } else if level <= 40 {
            0xFFF0_A21C
        } else {
            foreground
        };
        let level = i32::from(level.min(100));
        let width = if level == 0 {
            0
        } else {
            ((10 * level + 50) / 100).clamp(1, 10)
        };
        for y in 5..=10 {
            for dx in 0..width {
                set(2 + dx, y, fill_color);
            }
        }
    }

    if charging {
        const BOLT: &[(i32, i32)] = &[
            (9, 1),
            (10, 1),
            (8, 2),
            (9, 2),
            (7, 3),
            (8, 3),
            (6, 4),
            (7, 4),
            (4, 5),
            (5, 5),
            (6, 5),
            (7, 5),
            (8, 5),
            (9, 5),
            (10, 5),
            (7, 6),
            (8, 6),
            (9, 6),
            (7, 7),
            (8, 7),
            (6, 8),
            (7, 8),
            (5, 9),
            (6, 9),
            (4, 10),
            (5, 10),
        ];
        for &(x, y) in BOLT {
            set(x, y, foreground);
        }
    }

    pixels
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_wide(destination: &mut [u16], value: &str) {
    let mut length = 0;
    for unit in value.encode_utf16() {
        if length + 1 >= destination.len() {
            break;
        }
        destination[length] = unit;
        length += 1;
    }
    destination[length] = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_show_level_and_charging() {
        let device = TrayDevice {
            id: "d1".into(),
            name: "Mouse".into(),
            percent: Some(15),
            charging: Some(false),
            pinned: true,
        };
        assert_eq!(device.menu_label(), "Mouse — 15%");
        let charging = TrayDevice {
            charging: Some(true),
            ..device.clone()
        };
        assert_eq!(charging.tooltip(), "Mouse — 15% (зарядка)");
        let unknown = TrayDevice {
            percent: None,
            ..device
        };
        assert_eq!(unknown.menu_label(), "Mouse — нет данных");
    }

    #[test]
    fn creates_battery_icons_for_levels_and_charging() {
        for light in [false, true] {
            for percent in [None, Some(0), Some(15), Some(30), Some(80), Some(100)] {
                let icon = battery_icon(percent, false, light).expect("battery icon");
                // SAFETY: destroys the icon created by battery_icon.
                unsafe {
                    let _ = DestroyIcon(icon);
                }
            }
            let charging = battery_icon(Some(50), true, light).expect("charging icon");
            // SAFETY: destroys the icon created by battery_icon.
            unsafe {
                let _ = DestroyIcon(charging);
            }
        }
    }

    fn pixel(pixels: &[u32], x: i32, y: i32) -> u32 {
        pixels[(y * ICON_SIZE + x) as usize]
    }

    #[test]
    fn battery_shape_matches_system_style() {
        let normal = battery_pixels(Some(86), false, true);
        // Transparent outside the battery.
        assert_eq!(pixel(&normal, 0, 0), 0);
        // Rounded outline in the taskbar foreground color.
        assert_eq!(pixel(&normal, 6 * ICON_SCALE, 3 * ICON_SCALE), 0xFF1A_1A1A);
        // Tiny terminal nub (1×2 logical pixels).
        assert_eq!(pixel(&normal, 14 * ICON_SCALE, 7 * ICON_SCALE), 0xFF1A_1A1A);
        assert_eq!(pixel(&normal, 14 * ICON_SCALE, 6 * ICON_SCALE), 0);
        assert_eq!(pixel(&normal, 15 * ICON_SCALE, 7 * ICON_SCALE), 0);
        // Monochrome fill at 86 % (9 of 10 logical pixels) leaves the last column empty.
        assert_eq!(pixel(&normal, 4 * ICON_SCALE, 6 * ICON_SCALE), 0xFF1A_1A1A);
        assert_eq!(pixel(&normal, 11 * ICON_SCALE, 6 * ICON_SCALE), 0);
    }

    #[test]
    fn low_and_charging_levels_use_system_colors() {
        let low = battery_pixels(Some(35), false, false);
        assert_eq!(pixel(&low, 4 * ICON_SCALE, 6 * ICON_SCALE), 0xFFF0_A21C);
        // Dark taskbar outline is white.
        assert_eq!(pixel(&low, 6 * ICON_SCALE, 3 * ICON_SCALE), 0xFFFF_FFFF);

        let charging = battery_pixels(Some(50), true, true);
        // Green fill around the bolt.
        assert_eq!(
            pixel(&charging, 4 * ICON_SCALE, 6 * ICON_SCALE),
            0xFF3D_CB5A
        );
        // Foreground bolt pixel inside the battery.
        assert_eq!(
            pixel(&charging, 7 * ICON_SCALE, 5 * ICON_SCALE),
            0xFF1A_1A1A
        );
    }

    #[test]
    fn unknown_level_is_an_empty_outline() {
        let unknown = battery_pixels(None, false, true);
        assert_eq!(pixel(&unknown, 4 * ICON_SCALE, 6 * ICON_SCALE), 0);
        assert_eq!(pixel(&unknown, 6 * ICON_SCALE, 3 * ICON_SCALE), 0xFF1A_1A1A);
    }
}
