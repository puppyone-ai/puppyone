//! What a device shows before anyone has opened its screen: a photograph in
//! the manner of the wallpapers its system is known for. It says which kind
//! of device this is, never what is on it. The photographs are free to use
//! and listed in `assets/README.md`; no system's own wallpaper is shipped.
use super::{device_wall::device_plate, *};
use crate::{
    platform::views::screen::ScreenSurface,
    ui::media::{
        pictures::{self, PictureKey},
        render_image_from_bgra,
    },
};
use std::sync::Arc;

const MAC: &[&str] = &["devices/mac-1.jpg", "devices/mac-2.jpg"];
const WINDOWS: &[&str] = &["devices/windows.jpg"];
const LINUX: &[&str] = &[
    "devices/linux-1.jpg",
    "devices/linux-2.jpg",
    "devices/linux-3.jpg",
    "devices/linux-4.jpg",
    "devices/linux-5.jpg",
];
const PHONE: &str = "devices/iphone.jpg";
/// The size of the phone's photograph, which is a whole screen.
const PHONE_SCREEN: (u32, u32) = (600, 1300);
/// Larger than any photograph; they are cut to size before they are shipped.
const MAX_PX: u32 = 1300;
const MAX_BYTES: u64 = 1024 * 1024;
/// The colours of a phone's screen around it.
const GLOW: f32 = 0.6;

fn choices(system: &str) -> &'static [&'static str] {
    match system {
        "darwin" | "macos" => MAC,
        "win32" | "windows" => WINDOWS,
        "linux" => LINUX,
        _ => &[],
    }
}

/// A photograph for each computer, given its system and its key; none when
/// the system is not known. Its key picks the photograph, so a computer keeps
/// it wherever it stands in the list. Two of one system get the same one only
/// after every other has been used.
pub(in crate::app) fn assign(computers: &[(Option<&str>, &str)]) -> Vec<Option<&'static str>> {
    let mut given = vec![None; computers.len()];
    let mut used = HashMap::<&'static str, usize>::new();
    let mut order: Vec<_> = (0..computers.len()).collect();
    order.sort_by_key(|&i| computers[i].1);
    for i in order {
        let (system, key) = computers[i];
        let choices = choices(system.unwrap_or_default());
        let sum = key.bytes().fold(0usize, |n, b| n.wrapping_mul(31).wrapping_add(b.into()));
        given[i] = (0..choices.len())
            .map(|step| choices[(sum % choices.len() + step) % choices.len()])
            .min_by_key(|path| used.get(path).copied().unwrap_or_default());
        if let Some(path) = given[i] {
            *used.entry(path).or_default() += 1;
        }
    }
    given
}

/// A computer nobody has looked at yet. One whose system is not known keeps
/// its mark, `below` higher than the middle.
pub(super) fn computer(m: &Computer, width: f32, below: f32, faded: bool) -> Div {
    let plate = device_plate(theme::computer_mark_body(m.identity.color, true));
    match m.backdrop {
        Some(path) => {
            let selector = format!("device-backdrop-{}", m.key);
            plate
                .debug_selector(move || selector)
                .child(photograph(path, visuals::corners().dialog, faded))
        }
        None => plate.pb(px(below)).child(
            ComputerMark::from_identity(&m.identity)
                .size(width * 0.25)
                .ink(theme::screen_overlay_ink(), true)
                .still(true),
        ),
    }
}

/// Fills its element. Until it is decoded, what lies under it is seen.
pub(super) fn photograph(path: &'static str, radius: f32, faded: bool) -> Img {
    img(move |window: &mut Window, cx: &mut App| {
        let key = PictureKey::new("device-backdrop", path);
        let picture = pictures::picture(key, window, cx, || {
            move || {
                let decoded = crate::platform::media::decode_for_preview(
                    Arc::from(crate::assets::embedded(path)?),
                    Some(path),
                    MAX_BYTES,
                    MAX_PX,
                    1,
                    (MAX_PX * MAX_PX * 4) as usize,
                )
                .ok()?;
                let frame = decoded.frames.into_iter().next()?;
                render_image_from_bgra(frame.width, frame.height, frame.bgra, 0)
            }
        });
        picture.ready().cloned().map(Ok)
    })
    .size_full()
    .rounded(px(radius))
    .object_fit(ObjectFit::Cover)
    .grayscale(faded)
}

/// The phone, with what it last showed. It stands in the picture and is cut
/// below, so that what it shows can be read.
pub(super) fn phone(
    width: f32,
    height: f32,
    last: Option<&(ScreenSurface, i64)>,
    cx: &App,
) -> Div {
    let radius = visuals::corners().dialog;
    let (w, h) = last.map_or(PHONE_SCREEN, |(still, _)| still.dims());
    let phone = (width * 0.5).min(height * 0.92);
    let tall = phone * h as f32 / w.max(1) as f32;
    let corner = phone * 0.17;
    let screen = match last {
        Some((still, _)) => still.paint_filling(corner, false).size_full().into_any_element(),
        None => photograph(PHONE, corner, false).into_any_element(),
    };
    device_plate(cx.palette().accent)
        .overflow_hidden()
        .when(last.is_none(), |d| {
            d.debug_selector(|| "device-backdrop-phone".into())
        })
        .children(last.and_then(|(still, _)| still.paint_colours(radius)).map(|colours| {
            div()
                .absolute()
                .inset_0()
                .opacity(GLOW)
                .child(colours.size_full())
        }))
        .child(
            at(Rect::new((width - phone) / 2., height * 0.1, phone, tall))
                .rounded(px(corner))
                .bg(theme::screen_surface())
                .child(screen)
                .child(
                    div()
                        .absolute()
                        .inset(px(-1.))
                        .rounded(px(corner + 1.))
                        .border_1()
                        .border_color(theme::screen_overlay_border()),
                ),
        )
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/overview_backdrop.rs"]
mod unit_tests;
