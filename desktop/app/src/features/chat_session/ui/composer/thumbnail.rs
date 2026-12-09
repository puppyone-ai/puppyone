//! Attachment cards' pictures (the ADE launcher's and the chat composer's
//! shelves), decoded small and kept by a bounded [`DrawnImages`].
use crate::ui::media::DrawnImages;
use gpui::{App, RenderImage};
use std::{cell::RefCell, sync::Arc};

/// The longest edge a thumbnail is decoded at: an attachment card is 40 pt,
/// so this is sharp at 2× with room to spare.
const THUMBNAIL_MAX_PX: u32 = 160;
/// The largest attachment read for a thumbnail.
const THUMBNAIL_MAX_SOURCE_BYTES: u64 = 32 * 1024 * 1024;

thread_local! {
    static THUMBNAILS: RefCell<DrawnImages<u64>> =
        RefCell::new(DrawnImages::new(64, 8 * 1024 * 1024));
}

/// An attached picture (PNG, JPEG, GIF, SVG, …) decoded small for its card,
/// once per `key` (the attachment's path or bytes). Showing the attachment
/// through `img(path)` or `Image::from_bytes` would keep the full-size picture
/// in GPUI's asset cache and atlas for the life of the app.
pub fn attachment_thumbnail(
    key: u64,
    hint: &str,
    load: impl FnOnce() -> Option<Vec<u8>>,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let (image, waiting) = THUMBNAILS.with(|drawn| {
        let mut drawn = drawn.borrow_mut();
        let image = drawn.get_or_draw(key, || {
            let decoded = crate::platform::media::decode_for_preview(
                Arc::from(load()?),
                Some(hint),
                THUMBNAIL_MAX_SOURCE_BYTES,
                THUMBNAIL_MAX_PX,
                1,
                (THUMBNAIL_MAX_PX * THUMBNAIL_MAX_PX * 4) as usize,
            )
            .ok()?;
            crate::ui::media::render_image_from_frames(
                decoded
                    .frames
                    .into_iter()
                    .take(1)
                    .map(|f| (f.width, f.height, f.bgra, f.delay_ms)),
            )
        });
        (image, drawn.waiting() > 0)
    });
    if waiting {
        // After this update, when the window being drawn is back in the list.
        cx.defer(|cx| THUMBNAILS.with(|drawn| drawn.borrow_mut().release(None, cx)));
    }
    image
}
