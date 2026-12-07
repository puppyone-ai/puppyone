//! Bounded, timeout-protected Quick Look and system file icon previews (`VW-30`).
use super::FilePreviewInfo;
#[cfg(target_os = "macos")]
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
    #[cfg(not(target_os = "macos"))]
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
