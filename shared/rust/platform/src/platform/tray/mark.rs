//! The status item's own picture, drawn from the brand artwork at exact pixels.
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg,
};

/// `svg` on a transparent `width` × `height` canvas, its own height filled.
pub(super) fn draw(svg: &[u8], width: u32, height: u32) -> Option<Pixmap> {
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
    let mut pixmap = Pixmap::new(width, height)?;
    let scale = height as f32 / tree.size().height();
    resvg::render(
        &tree,
        Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some(pixmap)
}

/// macOS: a one-colour tile with the 1 cut out, in points. The system gives it
/// the colour of the menu bar's other icons.
#[cfg(any(target_os = "macos", test))]
pub(super) const TEMPLATE: &[u8] =
    include_bytes!("../../../../../../assets/brand/puppy-menu-bar.svg");

/// Windows: the notification area shows colour icons and no text beside them,
/// so something new is a dot on the product mark. Away is the mark in grey.
#[cfg(any(windows, test))]
pub(super) fn notification(new: bool, away: bool) -> Option<Vec<u8>> {
    const SIZE: i32 = 48;
    let mut pixmap = draw(
        include_bytes!("../../../../../../assets/brand/puppy-dark.svg"),
        SIZE as u32,
        SIZE as u32,
    )?;
    for (i, p) in pixmap.data_mut().chunks_exact_mut(4).enumerate() {
        if away {
            let luma = (u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29) >> 8;
            p[..3].fill(luma as u8);
        }
        if new {
            let (x, y) = (i as i32 % SIZE, i as i32 / SIZE);
            match (x - 39).pow(2) + (y - 9).pow(2) {
                0..=49 => p.copy_from_slice(&[35, 155, 255, 255]),
                50..=100 => p.fill(0),
                _ => {}
            }
        }
    }
    pixmap.encode_png().ok()
}
