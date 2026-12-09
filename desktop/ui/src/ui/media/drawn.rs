//! Pictures the app draws itself, kept for reuse and released when dropped.
//!
//! GPUI keeps every [`RenderImage`] it paints in the window's sprite atlas
//! until someone calls `drop_image`; dropping the `Arc` frees only the CPU
//! copy. Whoever makes a `RenderImage` therefore owns its release. This cache
//! is that owner for small drawn pictures (liveries, SVG thumbnails): it keeps
//! a bounded set for reuse and hands every picture it lets go of back to GPUI.
use super::cache::ByteBudgetLru;
use gpui::{App, RenderImage, Window};
use std::{hash::Hash, sync::Arc};

pub struct DrawnImages<K> {
    kept: ByteBudgetLru<K, Arc<RenderImage>>,
    released: Vec<Arc<RenderImage>>,
}

impl<K: Eq + Hash + Clone> DrawnImages<K> {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            kept: ByteBudgetLru::new(max_entries, max_bytes),
            released: Vec::new(),
        }
    }

    /// The picture kept for `key`, drawn now if there is none. Pictures it
    /// pushes out wait for [`Self::release`].
    pub fn get_or_draw(
        &mut self,
        key: K,
        draw: impl FnOnce() -> Option<Arc<RenderImage>>,
    ) -> Option<Arc<RenderImage>> {
        if let Some(image) = self.kept.get(&key) {
            return Some(image.clone());
        }
        let image = draw()?;
        let bytes = image_bytes(&image);
        self.released
            .extend(self.kept.insert(key, image.clone(), bytes));
        Some(image)
    }

    /// Hands the pictures this cache let go of back to GPUI, in every window
    /// (`window` is the one being drawn, which GPUI keeps out of its list).
    pub fn release(&mut self, window: Option<&mut Window>, cx: &mut App) {
        if self.released.is_empty() {
            return;
        }
        let released = std::mem::take(&mut self.released);
        match window {
            Some(window) => {
                for image in released {
                    cx.drop_image(image, Some(&mut *window));
                }
            }
            None => {
                for image in released {
                    cx.drop_image(image, None);
                }
            }
        }
    }

    pub fn len(&self) -> usize {
        self.kept.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// Pictures let go of and not yet handed back.
    pub fn waiting(&self) -> usize {
        self.released.len()
    }

    pub fn kept_bytes(&self) -> usize {
        self.kept.total_bytes()
    }
}

fn image_bytes(image: &RenderImage) -> usize {
    (0..image.frame_count())
        .filter_map(|frame| image.as_bytes(frame).map(<[u8]>::len))
        .sum::<usize>()
        .max(1)
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    fn picture(side: u32) -> Arc<RenderImage> {
        let buf = image::RgbaImage::from_raw(side, side, vec![0; (side * side * 4) as usize]);
        Arc::new(RenderImage::new(vec![image::Frame::new(buf.unwrap())]))
    }

    #[test]
    fn a_kept_picture_is_drawn_once() {
        let mut drawn = DrawnImages::new(4, 1 << 20);
        let mut draws = 0;
        for _ in 0..3 {
            drawn.get_or_draw("a", || {
                draws += 1;
                Some(picture(2))
            });
        }
        assert_eq!(draws, 1);
        assert_eq!(drawn.len(), 1);
    }

    #[test]
    fn every_picture_pushed_out_waits_to_be_released() {
        let mut drawn = DrawnImages::new(2, 1 << 20);
        for key in 0..5 {
            drawn.get_or_draw(key, || Some(picture(2)));
        }
        assert_eq!(drawn.len(), 2);
        assert_eq!(drawn.waiting(), 3);
    }

    #[test]
    fn the_byte_budget_bounds_what_is_kept() {
        // 16×16 BGRA = 1 KiB each; a 3 KiB budget keeps at most three.
        let mut drawn = DrawnImages::new(100, 3 * 1024);
        for key in 0..10 {
            drawn.get_or_draw(key, || Some(picture(16)));
        }
        assert!(drawn.kept_bytes() <= 3 * 1024);
        assert_eq!(drawn.len() + drawn.waiting(), 10);
    }
}
