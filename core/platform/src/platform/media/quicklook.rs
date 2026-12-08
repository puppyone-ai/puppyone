//! Bounded, timeout-protected Quick Look and system file icon previews (`VW-30`).
use super::FilePreviewInfo;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use super::{FileThumbnail, ThumbnailKind};
use std::{path::Path, time::Duration};

const HARD_MAX_THUMB_TIMEOUT: Duration = Duration::from_millis(400);

/// Bounded, timeout-protected Quick Look / system thumbnail preview (`VW-30`).
/// Never blocks longer than `<= 400ms`.
pub fn quick_look_preview(path: &Path, max_px: u32, timeout: Duration) -> FilePreviewInfo {
    let meta = match std::fs::metadata(path) {
        Ok(m) if m.is_file() => m,
        _ => {
            return FilePreviewInfo {
                byte_size: None,
                thumbnail: None,
            };
        }
    };
    let byte_size = Some(meta.len());
    let budget = timeout.min(HARD_MAX_THUMB_TIMEOUT);
    let max_px = max_px.clamp(64, 1024);

    #[cfg(target_os = "macos")]
    {
        let thumbnail = mac::quick_look_or_icon(path, max_px, budget);
        FilePreviewInfo {
            byte_size,
            thumbnail,
        }
    }
    #[cfg(target_os = "windows")]
    {
        let thumbnail = win::quick_look_or_icon(path, max_px, budget);
        FilePreviewInfo {
            byte_size,
            thumbnail,
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (max_px, budget);
        FilePreviewInfo {
            byte_size,
            thumbnail: None,
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use crate::platform::media::{
        DecodedFrame, ImageInput,
        imageio_mac::{
            CGImageRef, CfOwned, CgSize, cf_url_from_path, decode_imageio, rasterize_cgimage,
        },
    };
    use core_foundation_sys::{
        base::{CFTypeRef, kCFAllocatorDefault},
        dictionary::CFDictionaryRef,
        url::CFURLRef,
    };
    use std::{ptr, sync::mpsc, time::Instant};

    #[link(name = "QuickLook", kind = "framework")]
    unsafe extern "C" {
        fn QLThumbnailImageCreate(
            allocator: CFTypeRef,
            url: CFURLRef,
            max_thumbnail_size: CgSize,
            options: CFDictionaryRef,
        ) -> CGImageRef;
    }

    pub(super) fn quick_look_or_icon(
        path: &Path,
        max_px: u32,
        timeout: Duration,
    ) -> Option<FileThumbnail> {
        let started = Instant::now();

        // 1. In-process ImageIO check first: fast (< 5 ms), works inside strict sandboxes
        //    for PSD, ICNS, HEIC, TIFF, EXR, RAW, PDF thumbnails, etc.
        if let Ok(decoded) = decode_imageio(ImageInput::File(path), max_px)
            && let Some(frame) = decoded.frames.into_iter().next()
        {
            return Some(FileThumbnail {
                frame,
                kind: ThumbnailKind::QuickLook,
            });
        }

        // 2. QuickLookThumbnailing (`QLThumbnailImageCreate`) with strict timeout.
        let remaining = timeout.saturating_sub(started.elapsed());
        if remaining >= Duration::from_millis(20)
            && let Some(frame) = ql_thumbnail_with_timeout(path, max_px, remaining)
        {
            return Some(FileThumbnail {
                frame,
                kind: ThumbnailKind::QuickLook,
            });
        }

        // 3. System file icon fallback (`NSWorkspace::iconForFile:`) within remaining budget.
        let remaining = timeout.saturating_sub(started.elapsed());
        if remaining >= Duration::from_millis(15)
            && let Some(frame) = workspace_icon_with_timeout(path, remaining)
        {
            return Some(FileThumbnail {
                frame,
                kind: ThumbnailKind::SystemIcon,
            });
        }

        None
    }

    fn ql_thumbnail_with_timeout(
        path: &Path,
        max_px: u32,
        timeout: Duration,
    ) -> Option<DecodedFrame> {
        let path_buf = path.to_path_buf();
        let (tx, rx) = mpsc::sync_channel::<Option<DecodedFrame>>(1);
        std::thread::spawn(move || {
            let frame = cf_url_from_path(&path_buf).and_then(|url| {
                // SAFETY: `url` is a valid CFURLRef; `QLThumbnailImageCreate` returns +1 CGImageRef or null.
                let cg = unsafe {
                    QLThumbnailImageCreate(
                        kCFAllocatorDefault,
                        url.0.cast(),
                        CgSize {
                            width: max_px as f64,
                            height: max_px as f64,
                        },
                        ptr::null(),
                    )
                };
                if cg.is_null() {
                    return None;
                }
                let guard = CfOwned(cg.cast());
                rasterize_cgimage(guard.0.cast(), 100)
            });
            let _ = tx.send(frame);
        });
        rx.recv_timeout(timeout).ok().flatten()
    }

    fn workspace_icon_with_timeout(path: &Path, timeout: Duration) -> Option<DecodedFrame> {
        let path_buf = path.to_path_buf();
        let (tx, rx) = mpsc::sync_channel::<Option<DecodedFrame>>(1);
        std::thread::spawn(move || {
            let res = render_workspace_icon(&path_buf, 128);
            let _ = tx.send(res);
        });
        rx.recv_timeout(timeout).ok().flatten()
    }

    fn render_workspace_icon(path: &Path, px_size: u32) -> Option<DecodedFrame> {
        use objc2::{msg_send, runtime::AnyObject};
        use objc2_app_kit::NSWorkspace;
        use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

        let path_str = path.to_str()?;
        let ns_path = NSString::from_str(path_str);
        let workspace = NSWorkspace::sharedWorkspace();
        let icon = workspace.iconForFile(&ns_path);
        let mut proposed = NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(px_size as f64, px_size as f64),
        );
        // SAFETY: `icon` is a live retained `NSImage`; `CGImageForProposedRect:context:hints:`
        // returns an autoreleased/unowned `CGImageRef` valid while `icon` is alive.
        unsafe {
            let icon_ptr: *const AnyObject = objc2::rc::Retained::as_ptr(&icon).cast();
            let cg: CGImageRef = msg_send![
                icon_ptr,
                CGImageForProposedRect: &mut proposed,
                context: ptr::null::<AnyObject>(),
                hints: ptr::null::<AnyObject>()
            ];
            rasterize_cgimage(cg, 100)
        }
    }
}

#[cfg(target_os = "windows")]
mod win {
    use super::*;
    use crate::platform::media::{DecodedFrame, ImageInput, unpremultiply_bgra, wic_win};
    use std::{
        os::windows::ffi::OsStrExt,
        sync::mpsc,
        time::Instant,
    };
    use windows::{
        Win32::{
            Foundation::SIZE,
            Graphics::Gdi::{
                BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
                GetDIBits, GetObjectW, HBITMAP, ReleaseDC,
            },
            System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            UI::Shell::{
                IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK,
                SIIGBF_ICONONLY, SIIGBF_THUMBNAILONLY,
            },
        },
        core::PCWSTR,
    };

    struct ComGuard(bool);
    impl ComGuard {
        fn init_sta() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            Self(hr.is_ok())
        }
    }
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    pub(super) fn quick_look_or_icon(
        path: &Path,
        max_px: u32,
        timeout: Duration,
    ) -> Option<FileThumbnail> {
        let started = Instant::now();

        // 1. In-process WIC check first (< 5 ms for images without spinning up Shell handlers).
        if let Ok(decoded) = wic_win::decode_wic(ImageInput::File(path), max_px)
            && let Some(frame) = decoded.frames.into_iter().next()
        {
            return Some(FileThumbnail {
                frame,
                kind: ThumbnailKind::QuickLook,
            });
        }

        // 2. Shell thumbnail / system icon via `IShellItemImageFactory` under strict timeout.
        let remaining = timeout.saturating_sub(started.elapsed());
        if remaining < Duration::from_millis(20) {
            return None;
        }
        let path_buf = crate::platform::paths::canonical_user_path_or_self(path);
        let (tx, rx) = mpsc::sync_channel::<Option<FileThumbnail>>(1);
        std::thread::spawn(move || {
            let result = shell_image_factory(&path_buf, max_px);
            let _ = tx.send(result);
        });
        rx.recv_timeout(remaining).ok().flatten()
    }

    fn shell_image_factory(path: &Path, max_px: u32) -> Option<FileThumbnail> {
        let _com = ComGuard::init_sta();
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is NUL-terminated UTF-16; COM apartment is initialized above.
        let factory: IShellItemImageFactory =
            unsafe { SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()? };
        let requested = SIZE {
            cx: max_px as i32,
            cy: max_px as i32,
        };
        if let Ok(hbmp) =
            unsafe { factory.GetImage(requested, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK) }
            && let Some(frame) = hbitmap_to_straight_bgra(hbmp)
        {
            return Some(FileThumbnail {
                frame,
                kind: ThumbnailKind::QuickLook,
            });
        }
        let icon_px = max_px.min(256) as i32;
        let icon_size = SIZE {
            cx: icon_px,
            cy: icon_px,
        };
        let hbmp = unsafe {
            factory
                .GetImage(icon_size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
                .ok()?
        };
        hbitmap_to_straight_bgra(hbmp).map(|frame| FileThumbnail {
            frame,
            kind: ThumbnailKind::SystemIcon,
        })
    }

    fn hbitmap_to_straight_bgra(hbmp: HBITMAP) -> Option<DecodedFrame> {
        struct HbitmapGuard(HBITMAP);
        impl Drop for HbitmapGuard {
            fn drop(&mut self) {
                // SAFETY: `self.0` is an owned GDI HBITMAP returned by `GetImage`.
                unsafe {
                    let _ = DeleteObject(self.0.into());
                }
            }
        }
        let _guard = HbitmapGuard(hbmp);

        let mut bm = BITMAP::default();
        // SAFETY: queries dimensions of the live HBITMAP into a zeroed `BITMAP`.
        let copied = unsafe {
            GetObjectW(
                hbmp.into(),
                std::mem::size_of::<BITMAP>() as i32,
                Some((&raw mut bm).cast()),
            )
        };
        if copied == 0 || bm.bmWidth <= 0 || bm.bmHeight == 0 {
            return None;
        }
        let width = bm.bmWidth as u32;
        let height = bm.bmHeight.unsigned_abs();
        let total = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        if total == 0 || total > crate::platform::media::MAX_DECODE_BYTES {
            return None;
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                // Negative height requests top-down scanline order matching GPUI.
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bgra = vec![0u8; total];
        // SAFETY: acquires screen DC, reads top-down 32bpp BGRA into `bgra`, and releases DC.
        let scanlines = unsafe {
            let hdc = GetDC(None);
            if hdc.is_invalid() {
                return None;
            }
            let lines = GetDIBits(
                hdc,
                hbmp,
                0,
                height,
                Some(bgra.as_mut_ptr().cast()),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            let _ = ReleaseDC(None, hdc);
            lines
        };
        if scanlines == 0 {
            return None;
        }

        // Legacy opaque GDI bitmaps leave alpha = 0 on every pixel; 32-bit ARGB
        // Shell thumbnails/icons provide premultiplied alpha.
        let has_alpha = bgra.chunks_exact(4).any(|px| px[3] != 0);
        if has_alpha {
            unpremultiply_bgra(&mut bgra);
        } else {
            for px in bgra.chunks_exact_mut(4) {
                px[3] = 255;
            }
        }

        Some(DecodedFrame {
            width,
            height,
            bgra,
            delay_ms: 100,
        })
    }

    #[cfg(test)]
    mod integration_tests {
        use super::*;

        #[test]
        fn windows_quick_look_preview_returns_thumbnail_for_image_and_icon_for_text() {
            let dir = tempfile::tempdir().unwrap();

            // 1. Image file -> QuickLook thumbnail via WIC fast path.
            let img_path = dir.path().join("sample.png");
            let mut img = image::RgbaImage::new(64, 32);
            for p in img.pixels_mut() {
                *p = image::Rgba([20, 120, 220, 255]);
            }
            img.save(&img_path).unwrap();
            let img_info = quick_look_preview(&img_path, 128, Duration::from_millis(400));
            assert!(img_info.byte_size.unwrap_or(0) > 0);
            let img_thumb = img_info.thumbnail.expect("image thumbnail");
            assert_eq!(img_thumb.kind, ThumbnailKind::QuickLook);
            assert_eq!((img_thumb.frame.width, img_thumb.frame.height), (64, 32));
            assert_eq!(img_thumb.frame.bgra.len(), 64 * 32 * 4);

            // 2. Plain text file -> Shell thumbnail or system icon via IShellItemImageFactory.
            let txt_path = dir.path().join("notes.txt");
            std::fs::write(&txt_path, "hello windows shell preview").unwrap();
            let txt_info = quick_look_preview(&txt_path, 128, Duration::from_millis(400));
            assert_eq!(txt_info.byte_size, Some(27));
            let txt_thumb = txt_info.thumbnail.expect("shell preview for .txt");
            assert!(txt_thumb.frame.width > 0 && txt_thumb.frame.height > 0);
            assert_eq!(
                txt_thumb.frame.bgra.len(),
                (txt_thumb.frame.width * txt_thumb.frame.height * 4) as usize
            );
            assert!(
                txt_thumb.frame.bgra.chunks_exact(4).any(|px| px[3] > 0),
                "shell thumbnail/icon must have visible non-transparent pixels"
            );
        }
    }
}
