//! System tray icon and low-battery notifications through `Shell_NotifyIconW`.
//!
//! The tray owns a hidden message-only window on its own thread. Its context
//! menu lists the current devices and actions; menu clicks are forwarded to
//! the UI thread as [`TrayEvent`]s, and the egui context is asked to repaint so
//! the app drains them even while its window is hidden.

use std::{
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
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE,
                NIM_MODIFY, NOTIFY_ICON_DATA_FLAGS, NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
                DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, HWND_MESSAGE,
                IDI_APPLICATION, LoadIconW, MF_SEPARATOR, MF_STRING, MSG, PostMessageW,
                PostQuitMessage, RegisterClassW, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD,
                TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE,
                WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
            },
        },
    },
    core::PCWSTR,
};

const TRAY_ICON_ID: u32 = 1;
const TRAY_CALLBACK_MESSAGE: u32 = WM_APP + 1;
const EVENT_OPEN: usize = 1;
const EVENT_QUIT: usize = 2;
const EVENT_DEVICE_BASE: usize = 100;
const MAX_TRAY_DEVICES: usize = 40;
const TRAY_CLASS: &str = "WdmTrayMessageWindow";

/// One device line shown in the tray context menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayDevice {
    pub name: String,
    pub percent: Option<u8>,
}

impl TrayDevice {
    fn menu_label(&self) -> String {
        match self.percent {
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

struct TrayShared {
    hwnd: AtomicIsize,
    devices: std::sync::Mutex<Vec<TrayDevice>>,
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
        (value != 0).then_some(HWND(value as *mut core::ffi::c_void))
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

    /// Replaces the device list shown in the menu and tooltip.
    pub fn update_devices(&self, devices: Vec<TrayDevice>) {
        let count = devices.len();
        let mut list = devices;
        list.truncate(MAX_TRAY_DEVICES);
        if let Ok(mut guard) = self.shared.devices.lock() {
            *guard = list;
        }
        if let Some(hwnd) = self.shared.hwnd() {
            let mut nid = base_nid(hwnd);
            nid.uFlags = NIF_TIP;
            copy_wide(
                &mut nid.szTip,
                &format!("Wireless Device Monitor — устройств: {count}"),
            );
            // SAFETY: `nid` is fully initialized for this thread's own icon.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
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
        let mut nid = base_nid(hwnd);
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
    let mut nid = base_nid(hwnd);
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
        WM_CLOSE => {
            let mut nid = base_nid(hwnd);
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

fn base_nid(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        ..Default::default()
    };
    nid.Anonymous.uTimeout = 10_000;
    nid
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
