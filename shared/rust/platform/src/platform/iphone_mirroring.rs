//! One automatically located Apple iPhone Mirroring window. No device enumeration,
//! network access or audio. Input is limited to the displayed Apple window. The Apple adapter is linked only
//! by macOS desktop builds with desktop-video enabled.
#[cfg(any(target_os = "macos", test))]
mod aperture;
#[cfg(target_os = "macos")]
pub use aperture::Aperture;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum State {
    #[default]
    Finding,
    Permission,
    Waiting,
    Streaming,
    Interrupted,
    Unavailable,
    Opening,
    Busy,
    Ambiguous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Navigate(Navigation),
    Tap { hold_ms: u32, count: u8 },
    Wheel,
    Begin,
    Change,
    End,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Navigation {
    Home = 1,
    Switcher = 2,
    Search = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Submitted to the Mac window. There is no iOS acknowledgement.
    Sent,
    Permission,
    Stale,
    PreviewOnly,
    NavigationUnavailable,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Permissions {
    pub screen: bool,
    pub control: bool,
}

impl Permissions {
    pub fn ready(self) -> bool {
        self.screen && self.control
    }
}

pub const PERMISSION_PROBE: &str = "--puppyone-mirror-permissions";

#[cfg(target_os = "macos")]
mod mac {
    use super::{Aperture, Delivery, Gesture, Navigation, Permissions, State, aperture};
    use objc2_core_foundation::CFRetained;
    use objc2_core_video::{
        CVPixelBuffer, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
        CVPixelBufferGetHeight, CVPixelBufferGetHeightOfPlane, CVPixelBufferGetWidth,
        CVPixelBufferGetWidthOfPlane, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
        CVPixelBufferUnlockBaseAddress,
    };
    use std::{cell::Cell, ffi::c_void, ptr::NonNull, sync::OnceLock};

    #[link(name = "po_iphone_mirror", kind = "static")]
    unsafe extern "C" {
        fn po_iphone_available() -> bool;
        fn po_iphone_has_access() -> bool;
        fn po_iphone_start() -> *mut c_void;
        fn po_iphone_poll(handle: *mut c_void, state: *mut i32) -> *mut CVPixelBuffer;
        fn po_iphone_stop(handle: *mut c_void);
        fn po_iphone_open_settings();
        fn po_iphone_request_grant(control: bool);
        fn po_iphone_generation(handle: *mut c_void) -> u64;
        fn po_iphone_navigate(handle: *mut c_void, generation: u64, action: i32) -> i32;
        fn po_iphone_watch_swipes(handle: *mut c_void, generation: u64, window: u32);
        fn po_iphone_take_swipe(
            handle: *mut c_void,
            generation: u64,
            x: *mut f64,
            y: *mut f64,
        ) -> i32;
        fn po_iphone_input(
            handle: *mut c_void,
            generation: u64,
            phase: i32,
            x: f64,
            y: f64,
            dx: f64,
            dy: f64,
            milliseconds: u32,
            count: i32,
        ) -> i32;
        fn po_iphone_input_available(handle: *mut c_void) -> bool;
        fn po_iphone_show_mirror(handle: *mut c_void);
        fn po_iphone_can_send() -> bool;
        fn po_iphone_control_settings();
        fn po_iphone_resume_after_restart(scope: u64);
        fn po_iphone_take_resume() -> u64;
    }

    /// Observe the running application's actual macOS grant without a prompt.
    pub fn has_screen_access() -> bool {
        // SAFETY: the Core Graphics preflight takes no pointers or callbacks.
        unsafe { po_iphone_has_access() }
    }

    pub fn request_grant(control: bool) {
        // SAFETY: explicit wizard action, synchronous on the main queue.
        unsafe { po_iphone_request_grant(control) }
    }

    pub fn permissions() -> Permissions {
        Permissions {
            screen: has_screen_access(),
            // SAFETY: CGPreflightPostEventAccess is a non-interactive query.
            control: unsafe { po_iphone_can_send() },
        }
    }

    pub fn resume_after_restart(scope: u64) {
        // SAFETY: the app stores only an opaque integer and expiration date.
        unsafe { po_iphone_resume_after_restart(scope) }
    }

    pub fn take_resume() -> u64 {
        // SAFETY: called at normal GUI startup, no pointer arguments.
        unsafe { po_iphone_take_resume() }
    }

    pub fn available() -> bool {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        *ENABLED.get_or_init(|| {
            // Discovery is local. Nothing launches or requests authorization here.
            std::env::var_os("PUPPYONE_FIXTURE").is_none()
                && std::env::var_os("PUPPYONE_SCREENSHOT").is_none()
                && unsafe { po_iphone_available() }
        })
    }

    #[derive(Clone)]
    pub struct Frame {
        pub pixels: CFRetained<CVPixelBuffer>,
        pub aperture: Aperture,
        pub generation: u64,
    }

    // The native callback only admits complete, full-range NV12 frames.
    // Only the occasional calibration sample locks the luma plane.
    fn measure(pixels: &CVPixelBuffer, width: usize, height: usize) -> Aperture {
        let flags = CVPixelBufferLockFlags::ReadOnly;
        // SAFETY: the buffer is retained for this scope. The read-only lock is
        // paired below even when the plane is absent or has a padded stride.
        if unsafe { CVPixelBufferLockBaseAddress(pixels, flags) } != 0 {
            return Aperture::whole(width, height);
        }
        let pitch = CVPixelBufferGetBytesPerRowOfPlane(pixels, 0);
        let base = CVPixelBufferGetBaseAddressOfPlane(pixels, 0).cast::<u8>();
        let result = if !base.is_null()
            && CVPixelBufferGetWidthOfPlane(pixels, 0) == width
            && CVPixelBufferGetHeightOfPlane(pixels, 0) == height
            && pitch >= width
            && pitch
                .checked_mul(height)
                .is_some_and(|n| n <= isize::MAX as usize)
        {
            aperture::measure(width, height, |x, y| {
                debug_assert!(x < width && y < height);
                // SAFETY: plane zero is one byte per pixel. The scanner is
                // bounded by the checked dimensions and the lock above.
                unsafe { *base.add(y * pitch + x) }
            })
        } else {
            Aperture::whole(width, height)
        };
        // SAFETY: matches the successful lock above. No pixel pointers escape.
        unsafe {
            CVPixelBufferUnlockBaseAddress(pixels, flags);
        }
        result
    }

    pub struct Capture {
        handle: Option<NonNull<c_void>>,
        aperture: Cell<aperture::Tracker>,
        generation: Cell<u64>,
    }

    impl Capture {
        pub fn start() -> Self {
            let handle = if available() {
                // SAFETY: takes sole ownership of a retained POPhoneWindow.
                NonNull::new(unsafe { po_iphone_start() })
            } else {
                None
            };
            Self {
                handle,
                aperture: Cell::default(),
                generation: Cell::default(),
            }
        }

        pub fn poll(&self) -> (State, Option<Frame>) {
            let Some(handle) = self.handle else {
                return (State::Unavailable, None);
            };
            let mut raw = 0;
            // SAFETY: this borrow keeps the native object alive. A non-null frame
            // transfers exactly one +1 retain, released by GPUI's CFRetained.
            let frame = unsafe {
                NonNull::new(po_iphone_poll(handle.as_ptr(), &mut raw))
                    .map(|p| CFRetained::from_raw(p))
            };
            let state = match raw {
                0 => State::Finding,
                1 => State::Permission,
                2 => State::Waiting,
                3 => State::Streaming,
                4 => State::Interrupted,
                6 => State::Opening,
                7 => State::Busy,
                8 => State::Ambiguous,
                _ => State::Unavailable,
            };
            if state != State::Streaming {
                self.aperture.set(aperture::Tracker::default());
            }
            let frame = frame.map(|pixels| {
                let w = CVPixelBufferGetWidth(&pixels);
                let h = CVPixelBufferGetHeight(&pixels);
                // SAFETY: polling and input run serially on the main thread.
                let generation = unsafe { po_iphone_generation(handle.as_ptr()) };
                let mut tracker = self.aperture.get();
                if self.generation.replace(generation) != generation {
                    tracker = aperture::Tracker::default();
                }
                let aperture = tracker.update((w, h), || measure(&pixels, w, h));
                self.aperture.set(tracker);
                Frame {
                    pixels,
                    aperture,
                    generation,
                }
            });
            (state, frame)
        }

        pub fn watch_swipes(&self, window: &impl raw_window_handle::HasWindowHandle, active: bool) {
            if let Some(handle) = self.handle {
                let id = active
                    .then(|| crate::platform::window_capture::window_id(window))
                    .flatten();
                // SAFETY: the session owns its monitor, which holds only a weak view reference.
                unsafe {
                    po_iphone_watch_swipes(handle.as_ptr(), self.generation.get(), id.unwrap_or(0))
                }
            }
        }

        pub fn take_swipe(&self) -> Option<(Navigation, u64, f64, f64)> {
            let generation = self.generation.get();
            let (mut x, mut y) = (0., 0.);
            // SAFETY: native code writes only these two stack slots during this call.
            let action =
                unsafe { po_iphone_take_swipe(self.handle?.as_ptr(), generation, &mut x, &mut y) };
            let action = match action {
                1 => Navigation::Home,
                2 => Navigation::Switcher,
                _ => return None,
            };
            Some((action, generation, x, y))
        }

        pub fn open_settings(&self) {
            if self.handle.is_some() {
                unsafe { po_iphone_open_settings() }
            }
        }

        pub fn input_available(&self) -> bool {
            // SAFETY: only queries the borrowed main-thread session.
            self.handle
                .is_some_and(|h| unsafe { po_iphone_input_available(h.as_ptr()) })
        }

        pub fn show_mirror(&self) {
            if let Some(h) = self.handle {
                // SAFETY: explicit button action, no retained handle.
                unsafe { po_iphone_show_mirror(h.as_ptr()) }
            }
        }

        pub fn send(
            &self,
            generation: u64,
            gesture: Gesture,
            at: (f64, f64),
            delta: (f64, f64),
        ) -> Delivery {
            let Some(handle) = self.handle else {
                return Delivery::Stale;
            };
            // macOS scroll phases and the separate, timed button path.
            let (phase, hold, count) = match gesture {
                Gesture::Navigate(action) => {
                    // SAFETY: the retained session is alive and only a fixed menu action crosses the boundary.
                    return match unsafe {
                        po_iphone_navigate(handle.as_ptr(), generation, action as i32)
                    } {
                        0 => Delivery::Sent,
                        1 => Delivery::Permission,
                        3 => Delivery::PreviewOnly,
                        4 => Delivery::NavigationUnavailable,
                        _ => Delivery::Stale,
                    };
                }
                Gesture::Tap { hold_ms, count } => (0, hold_ms, i32::from(count)),
                Gesture::Wheel => (-1, 0, 0),
                Gesture::Begin => (1, 0, 0),
                Gesture::Change => (2, 0, 0),
                Gesture::End => (4, 0, 0),
                Gesture::Cancel => (8, 0, 0),
            };
            // SAFETY: the native timer retains only a weak reference to the session.
            match unsafe {
                po_iphone_input(
                    handle.as_ptr(),
                    generation,
                    phase,
                    at.0,
                    at.1,
                    delta.0,
                    delta.1,
                    hold,
                    count,
                )
            } {
                0 => Delivery::Sent,
                1 => Delivery::Permission,
                3 => Delivery::PreviewOnly,
                _ => Delivery::Stale,
            }
        }
        pub fn control_settings(&self) {
            if self.handle.is_some() {
                // SAFETY: explicit user action on the main queue.
                unsafe { po_iphone_control_settings() }
            }
        }
    }

    impl Drop for Capture {
        fn drop(&mut self) {
            if let Some(handle) = self.handle.take() {
                // SAFETY: unique handle, balanced with po_iphone_start above.
                unsafe { po_iphone_stop(handle.as_ptr()) }
            }
        }
    }

    #[cfg(feature = "test-support")]
    pub fn fixture_frame() -> Frame {
        use objc2_core_video::{
            CVPixelBufferCreate, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
        };
        let mut ptr = std::ptr::null_mut();
        // SAFETY: Core Video owns the storage and gives the caller one retain.
        unsafe {
            let status = CVPixelBufferCreate(
                None,
                32,
                64,
                kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
                None,
                NonNull::from(&mut ptr),
            );
            assert_eq!(status, 0);
            Frame {
                pixels: CFRetained::from_raw(NonNull::new(ptr).unwrap()),
                aperture: Aperture::whole(32, 64),
                generation: 0,
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub use mac::*;

#[cfg(not(target_os = "macos"))]
mod unsupported {
    use super::State;

    pub fn request_grant(_: bool) {}
    pub fn permissions() -> super::Permissions {
        super::Permissions::default()
    }
    pub fn resume_after_restart(_: u64) {}
    pub fn take_resume() -> u64 {
        0
    }
    pub fn has_screen_access() -> bool {
        false
    }
    pub fn available() -> bool {
        false
    }
    #[derive(Clone)]
    pub enum Frame {}
    pub struct Capture;
    impl Capture {
        pub fn start() -> Self {
            Self
        }
        pub fn poll(&self) -> (State, Option<Frame>) {
            (State::Unavailable, None)
        }
        pub fn open_settings(&self) {}
        pub fn watch_swipes(&self, _: &impl raw_window_handle::HasWindowHandle, _: bool) {}
        pub fn take_swipe(&self) -> Option<(super::Navigation, u64, f64, f64)> {
            None
        }
        pub fn input_available(&self) -> bool {
            false
        }
        pub fn show_mirror(&self) {}
        pub fn send(
            &self,
            _: u64,
            _: super::Gesture,
            _: (f64, f64),
            _: (f64, f64),
        ) -> super::Delivery {
            super::Delivery::Stale
        }
        pub fn control_settings(&self) {}
    }
}
#[cfg(not(target_os = "macos"))]
pub use unsupported::*;
