//! What a device shows before anyone has opened its screen: a drawing with
//! its system's mark large in the middle, in the manner of the wallpaper that
//! system is known for. It says which kind of device this is, never what is
//! on it. The drawings are our own (`assets/README.md`).
use super::{device_wall::device_plate, *};
use crate::{
    platform::views::screen::ScreenSurface,
    ui::media::pictures::{self, PictureKey},
};

const MAC: &[&str] = &["devices/mac-1.svg", "devices/mac-2.svg"];
const WINDOWS: &[&str] = &["devices/windows.svg"];
const LINUX: &[&str] = &[
    "devices/linux-1.svg",
    "devices/linux-2.svg",
    "devices/linux-3.svg",
    "devices/linux-4.svg",
    "devices/linux-5.svg",
];
/// A phone standing where [`phone`] puts one with a picture of its own.
const PHONE: &str = "devices/iphone.svg";
/// What a drawing measures when it is rasterised at a scale of one.
const NATURAL_PX: f32 = 1280.;
/// Drawings are rasterised in steps of this many device pixels, so that a
/// resize does not draw them again at every width. Shrinking one to less than
/// half would make its edges jagged.
const STEP_PX: f32 = 160.;
/// Words on a picture make it taller than the drawing, which then has to be
/// larger to cover it.
const ROOM: f32 = 1.2;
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

/// A drawing for each computer, given its system and its key; none when the
/// system is not known. Its key picks the drawing, so a computer keeps it
/// wherever it stands in the list. Two of one system get the same one only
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
                .child(drawing(path, width, visuals::corners().dialog, faded))
        }
        None => plate.pb(px(below)).child(
            ComputerMark::from_identity(&m.identity)
                .size(width * 0.25)
                .ink(theme::screen_overlay_ink(), true)
                .still(true),
        ),
    }
}

/// The step that covers an element `width` wide, in device pixels.
fn raster_px(width: f32, scale: f32) -> u32 {
    ((width * scale * ROOM / STEP_PX).ceil().max(1.) * STEP_PX) as u32
}

/// Fills its element, which is `width` wide. Until it is rasterised, what
/// lies under it is seen; at a new size the one before stays meanwhile.
fn drawing(path: &'static str, width: f32, radius: f32, faded: bool) -> Img {
    img(move |window: &mut Window, cx: &mut App| {
        let px = raster_px(width, window.scale_factor());
        let place = PictureKey::new("device-backdrop", path);
        let key = PictureKey::new("device-backdrop", (path, px));
        let svg = cx.svg_renderer();
        let picture = pictures::picture_at(place, key, window, cx, || {
            move || {
                svg.render_single_frame(crate::assets::embedded(path)?, px as f32 / NATURAL_PX)
                    .ok()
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
    let plate = device_plate(cx.palette().accent).overflow_hidden();
    let Some((still, _)) = last else {
        return plate
            .debug_selector(|| "device-backdrop-phone".into())
            .child(drawing(PHONE, width, radius, false));
    };
    let (w, h) = still.dims();
    let phone = (width * 0.5).min(height * 0.92);
    let tall = phone * h as f32 / w.max(1) as f32;
    let corner = phone * 0.17;
    plate
        .children(still.paint_colours(radius).map(|colours| {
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
                .child(still.paint_filling(corner, false).size_full())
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
