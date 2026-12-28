//! One automatically located Apple iPhone Mirroring window. No device enumeration,
//! touch injection, network access or audio. The Apple adapter is linked only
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

#[cfg(target_os = "macos")]
mod mac {
    use super::{Aperture, State, aperture};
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
        fn po_iphone_activate();
    }

    /// Observe the running application's actual macOS grant without a prompt.
    pub fn has_screen_access() -> bool {
        // SAFETY: the Core Graphics preflight takes no pointers or callbacks.
        unsafe { po_iphone_has_access() }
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
    }

    // The native callback only admits complete, full-range NV12 frames.
    // Lock the luma plane at the first frame and after geometry changes only.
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
        aperture: Cell<Option<Aperture>>,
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
                self.aperture.set(None);
            }
            let frame = frame.map(|pixels| {
                let w = CVPixelBufferGetWidth(&pixels);
                let h = CVPixelBufferGetHeight(&pixels);
                let aperture = self
                    .aperture
                    .get()
                    .filter(|a| a.source == (w, h))
                    .unwrap_or_else(|| measure(&pixels, w, h));
                self.aperture.set(Some(aperture));
                Frame { pixels, aperture }
            });
            (state, frame)
        }

        pub fn open_settings(&self) {
            if self.handle.is_some() {
                unsafe { po_iphone_open_settings() }
            }
        }
    }

    pub fn activate() {
        if available() {
            // SAFETY: invoked on the main queue in response to a user gesture.
            unsafe { po_iphone_activate() }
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
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub use mac::*;

#[cfg(not(target_os = "macos"))]
mod unsupported {
    use super::State;

    pub fn has_screen_access() -> bool {
        false
    }
    pub fn available() -> bool {
        false
    }
    pub fn activate() {}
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
    }
}
#[cfg(not(target_os = "macos"))]
pub use unsupported::*;
