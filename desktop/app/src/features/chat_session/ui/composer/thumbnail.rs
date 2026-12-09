//! Attachment cards' pictures (the ADE launcher's and the chat composer's
//! shelves): decoded small, in the background, and kept by the app's picture
//! store (`ui::media::pictures`). A 40 pt card never holds the full picture.
use crate::ui::media::{
    pictures::{self, Picture, PictureKey},
    render_image_from_bgra,
};
use gpui::{App, Window};
use std::{hash::Hash, sync::Arc};

/// The longest edge a thumbnail is decoded at: an attachment card is 40 pt,
/// so this is sharp at 2× with room to spare.
const THUMBNAIL_MAX_PX: u32 = 160;
/// The largest attachment read for a thumbnail.
const THUMBNAIL_MAX_SOURCE_BYTES: u64 = 32 * 1024 * 1024;

/// The card picture of the attachment `identity` names (its id and what
/// tells its content apart, e.g. a path or a length). `load` is asked for the
/// work that reads the attachment's bytes only when the picture is missing;
/// that work and the decoding run off the foreground thread.
pub fn attachment_thumbnail<L>(
    identity: impl Hash,
    hint: &str,
    window: &mut Window,
    cx: &mut App,
    load: impl FnOnce() -> L,
) -> Picture
where
    L: FnOnce() -> Option<Vec<u8>> + Send + 'static,
{
    let key = PictureKey::new("attachment-thumbnail", identity);
    pictures::picture(key, window, cx, || {
        let read = load();
        let hint = hint.to_owned();
        move || {
            let decoded = crate::platform::media::decode_for_preview(
                Arc::from(read()?),
                Some(&hint),
                THUMBNAIL_MAX_SOURCE_BYTES,
                THUMBNAIL_MAX_PX,
                1,
                (THUMBNAIL_MAX_PX * THUMBNAIL_MAX_PX * 4) as usize,
            )
            .ok()?;
            let frame = decoded.frames.into_iter().next()?;
            render_image_from_bgra(frame.width, frame.height, frame.bgra, 0)
        }
    })
}
