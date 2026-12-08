//! Asynchronous WebView2 PNG frame capture via `ICoreWebView2::CapturePreview`.
//!
//! Uses a growable in-memory COM `IStream` (`SHCreateMemStream`) so captures
//! never touch disk, never block the UI thread, and never spin nested message
//! loops. Supports both `render_service` (`snapshot`) and viewer/dev captures
//! (`capture_png`).
use std::{cell::RefCell, rc::Rc};
use webview2_com::{
    CapturePreviewCompletedHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, ICoreWebView2,
    },
};
use windows::Win32::{
    System::Com::{IStream, STREAM_SEEK_SET},
    UI::Shell::SHCreateMemStream,
};

pub(super) type CaptureCallback = Box<dyn FnOnce(Option<Vec<u8>>)>;

/// Captures `webview` asynchronously as PNG bytes, optionally cropping to
/// logical `crop` within `viewport` (preserving physical backing resolution).
/// Guarantees `done` is invoked even if `CapturePreview` fails synchronously.
pub(super) fn capture_preview_png(
    webview: &ICoreWebView2,
    crop: Option<(f32, f32, f32, f32)>,
    viewport: Option<(f32, f32)>,
    done: CaptureCallback,
) {
    let Some(stream) = (unsafe { SHCreateMemStream(None) }) else {
        done(None);
        return;
    };
    let done_rc: Rc<RefCell<Option<CaptureCallback>>> = Rc::new(RefCell::new(Some(done)));
    let done_cb = done_rc.clone();
    let read_stream = stream.clone();

    let handler = CapturePreviewCompletedHandler::create(Box::new(move |result| {
        let Some(callback) = done_cb.borrow_mut().take() else {
            return Ok(());
        };
        if result.is_err() {
            callback(None);
            return Ok(());
        }
        let mut png = match read_istream_all(&read_stream) {
            Some(bytes) if !bytes.is_empty() => bytes,
            _ => {
                callback(None);
                return Ok(());
            }
        };
        if let (Some(crop_rect), Some(vp)) = (crop, viewport)
            && let Some(cropped) = crate::web_host::crop_png_bytes(&png, crop_rect, vp)
        {
            png = cropped;
        }
        callback(Some(png));
        Ok(())
    }));

    // SAFETY: `webview` is a live COM pointer on the STA UI thread and `stream`
    // stays owned by `handler` until completion.
    let started = unsafe {
        webview.CapturePreview(
            COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
            &stream,
            &handler,
        )
    };
    if started.is_err()
        && let Some(callback) = done_rc.borrow_mut().take()
    {
        callback(None);
    }
}

fn read_istream_all(stream: &IStream) -> Option<Vec<u8>> {
    // SAFETY: `stream` is an in-memory COM stream written by `CapturePreview`.
    unsafe {
        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
        let mut out = Vec::with_capacity(64 * 1024);
        let mut chunk = [0u8; 16 * 1024];
        loop {
            let mut read: u32 = 0;
            let hr = stream.Read(
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                Some(&mut read),
            );
            if hr.is_err() {
                return None;
            }
            if read == 0 {
                break;
            }
            out.extend_from_slice(&chunk[..read as usize]);
        }
        Some(out)
    }
}
