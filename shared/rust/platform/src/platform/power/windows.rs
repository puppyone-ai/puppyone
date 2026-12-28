//! Windows: `PowerRegisterSuspendResumeNotification` with a callback (no
//! window needed): `PBT_APMSUSPEND` before sleep, `PBT_APMRESUMEAUTOMATIC`
//! or `PBT_APMRESUMESUSPEND` after.
use super::{Event, Listener};
use std::ffi::c_void;
use windows::Win32::{
    Foundation::{ERROR_SUCCESS, FreeLibrary, HANDLE, WIN32_ERROR},
    System::{
        LibraryLoader::{GetProcAddress, LoadLibraryW},
        Power::DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS,
        SystemInformation::GetSystemDirectoryW,
    },
    UI::WindowsAndMessaging::{
        DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
        REGISTER_NOTIFICATION_FLAGS,
    },
};

unsafe extern "system" fn changed(context: *const c_void, kind: u32, _: *const c_void) -> u32 {
    // SAFETY: `context` is the leaked listener passed at registration.
    let listener = unsafe { &*(context as *const Listener) };
    match kind {
        PBT_APMSUSPEND => listener(Event::Suspend),
        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => listener(Event::Wake),
        _ => {}
    }
    ERROR_SUCCESS.0
}

// Windows 7 has powrprof.dll but lacks this optional callback API. A
// static import would prevent the entire executable from reaching main.
type Register =
    unsafe extern "system" fn(REGISTER_NOTIFICATION_FLAGS, HANDLE, *mut *mut c_void) -> WIN32_ERROR;

fn register_callback() -> Option<Register> {
    use windows::core::{PCWSTR, s};
    static REGISTER: std::sync::OnceLock<Option<Register>> = std::sync::OnceLock::new();
    *REGISTER.get_or_init(|| {
        let mut path = vec![0u16; 260];
        // SAFETY: a writable slice carries its length. Reject truncated paths.
        let n = unsafe { GetSystemDirectoryW(Some(&mut path)) } as usize;
        if n == 0 || n >= path.len() {
            return None;
        }
        path.truncate(n);
        path.extend(r"\powrprof.dll".encode_utf16().chain([0]));
        // SAFETY: load only the absolute system DLL. Keep one reference for
        // the lifetime of the cached function pointer and any registrations.
        unsafe {
            let module = LoadLibraryW(PCWSTR(path.as_ptr())).ok()?;
            let Some(symbol) = GetProcAddress(module, s!("PowerRegisterSuspendResumeNotification"))
            else {
                let _ = FreeLibrary(module);
                return None;
            };
            // The symbol has exactly the powrprof.h ABI represented by Register.
            Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                Register,
            >(symbol))
        }
    })
}

pub(super) fn watch(listener: Listener) -> bool {
    let Some(register) = register_callback() else {
        return false;
    };
    let listener = Box::new(listener);
    let mut parameters = Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(changed),
        Context: (&*listener as *const Listener).cast_mut().cast(),
    });
    let mut registration = std::ptr::null_mut();
    // SAFETY: both boxes have stable addresses. On success the subscription
    // lives for the process lifetime. A failed call retains neither pointer.
    let result = unsafe {
        register(
            DEVICE_NOTIFY_CALLBACK,
            HANDLE((&mut *parameters as *mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS).cast()),
            &mut registration,
        )
    };
    if result != ERROR_SUCCESS {
        return false;
    }
    Box::leak(listener);
    Box::leak(parameters);
    true
}
