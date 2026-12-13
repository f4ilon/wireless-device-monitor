//! System power and device-change notifications.
//!
//! Uses CfgMgr32 notifications and `PowerRegisterSuspendResumeNotification`
//! instead of WinRT `DeviceWatcher`: both are available without a message
//! window and deliver events to a callback thread.

use std::{
    ffi::c_void,
    sync::{
        Mutex,
        mpsc::{self, Receiver, Sender},
    },
};

use tracing::{info, warn};
use windows::Win32::{
    Devices::DeviceAndDriverInstallation::{
        CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL, CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL,
        CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER, CM_NOTIFY_FILTER_FLAG_ALL_INTERFACE_CLASSES,
        CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CM_Register_Notification,
        CM_Unregister_Notification, CR_SUCCESS, HCMNOTIFICATION,
    },
    Foundation::{HANDLE, WIN32_ERROR},
    System::Power::{
        DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, HPOWERNOTIFY, PowerRegisterSuspendResumeNotification,
        PowerUnregisterSuspendResumeNotification,
    },
    UI::WindowsAndMessaging::{
        DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
    },
};

/// Event delivered by the system notification callbacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemEvent {
    Suspended,
    Resumed,
    DevicesChanged,
}

/// Keeps OS notification registrations alive for the process lifetime.
pub struct SystemEventMonitor {
    power: Option<HPOWERNOTIFY>,
    device: Option<HCMNOTIFICATION>,
    _context: Box<Mutex<Sender<SystemEvent>>>,
    _parameters: Option<Box<DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS>>,
}

// SAFETY: the monitor owns process-wide registration handles plus boxed
// callback state. Moving it to another thread does not change either address,
// and unregistering is allowed from a different thread.
unsafe impl Send for SystemEventMonitor {}

impl SystemEventMonitor {
    /// Registers for suspend/resume and device-interface changes.
    ///
    /// Registration failures are logged but do not prevent the application
    /// from running without live system events.
    #[must_use]
    pub fn subscribe() -> (Self, Receiver<SystemEvent>) {
        let (sender, receiver) = mpsc::channel();
        let context = Box::new(Mutex::new(sender));
        let context_ptr = (&*context as *const Mutex<Sender<SystemEvent>>).cast::<c_void>();

        let mut power = None;
        let mut parameters = None;
        let mut device = None;

        unsafe {
            let subscribe = Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
                Callback: Some(power_callback),
                Context: context_ptr.cast_mut(),
            });
            let mut raw_handle: *mut c_void = std::ptr::null_mut();
            let result = PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                HANDLE(
                    subscribe.as_ref() as *const DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS as *mut c_void,
                ),
                &mut raw_handle,
            );
            if result == WIN32_ERROR(0) {
                power = Some(HPOWERNOTIFY(raw_handle as isize));
                parameters = Some(subscribe);
                info!("suspend/resume notifications registered");
            } else {
                warn!(
                    code = result.0,
                    "failed to register suspend/resume notifications"
                );
            }
        }

        let filter = CM_NOTIFY_FILTER {
            cbSize: u32::try_from(std::mem::size_of::<CM_NOTIFY_FILTER>()).unwrap_or(0),
            Flags: CM_NOTIFY_FILTER_FLAG_ALL_INTERFACE_CLASSES,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
            ..CM_NOTIFY_FILTER::default()
        };

        unsafe {
            let mut handle = HCMNOTIFICATION(std::ptr::null_mut());
            let result = CM_Register_Notification(
                &filter,
                Some(context_ptr),
                Some(device_callback),
                &mut handle,
            );
            if result == CR_SUCCESS {
                device = Some(handle);
                info!("device-change notifications registered");
            } else {
                warn!(
                    code = result.0,
                    "failed to register device-change notifications"
                );
            }
        }

        (
            Self {
                power,
                device,
                _context: context,
                _parameters: parameters,
            },
            receiver,
        )
    }
}

impl Drop for SystemEventMonitor {
    fn drop(&mut self) {
        unsafe {
            if let Some(handle) = self.power.take() {
                let _ = PowerUnregisterSuspendResumeNotification(handle);
            }
            if let Some(handle) = self.device.take() {
                let _ = CM_Unregister_Notification(handle);
            }
        }
    }
}

unsafe extern "system" fn power_callback(
    context: *const c_void,
    event_type: u32,
    _setting: *const c_void,
) -> u32 {
    let event = match event_type {
        PBT_APMSUSPEND => Some(SystemEvent::Suspended),
        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => Some(SystemEvent::Resumed),
        _ => None,
    };
    if let Some(event) = event {
        // SAFETY: the context is a pointer to a Box-owned Mutex that outlives
        // the registration and is only read through a shared reference.
        unsafe {
            send_event(context, event);
        }
    }
    0
}

unsafe extern "system" fn device_callback(
    _notification: HCMNOTIFICATION,
    context: *const c_void,
    action: windows::Win32::Devices::DeviceAndDriverInstallation::CM_NOTIFY_ACTION,
    _event_data: *const CM_NOTIFY_EVENT_DATA,
    _event_size: u32,
) -> u32 {
    if action == CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL
        || action == CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL
    {
        // SAFETY: same contract as `power_callback`.
        unsafe {
            send_event(context, SystemEvent::DevicesChanged);
        }
    }
    0
}

unsafe fn send_event(context: *const c_void, event: SystemEvent) {
    if context.is_null() {
        return;
    }
    // SAFETY: the pointer was created from `Box<Mutex<Sender<SystemEvent>>>`
    // and the box is kept alive by `SystemEventMonitor`.
    let sender = unsafe { &*context.cast::<Mutex<Sender<SystemEvent>>>() };
    if let Ok(sender) = sender.lock() {
        let _ = sender.send(event);
    }
}
