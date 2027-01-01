//! What a device shows before anyone has opened its screen: one flat, quiet
//! plate in the computer's own colour with its system's mark in the middle,
//! and nothing else. It says which computer this is, never what is on it.
use super::{device_wall::device_plate, *};
use crate::{
    app::agent_sidebar::system_icon, features::computers::system_name,
    platform::views::screen::ScreenSurface,
};
use gpui_kit::component::Sizable as _;
use po_client::application::computers::identity::COMPUTER_COLORS;

/// The mark's size, as a part of the picture's width.
const MARK: f32 = 0.15;
/// The colours of a phone's screen around it.
const GLOW: f32 = 0.6;

/// The colour a computer has in the sidebar; slate for This Mac and for
/// whatever has none of its own.
fn plate(color: Option<u32>) -> Div {
    device_plate(theme::computer_mark_body(color.unwrap_or(COMPUTER_COLORS[0]), true))
}

fn mark(icon: &'static str, size: f32) -> Icon {
    Icon::new(icon)
        .with_size(px(size))
        .text_color(theme::screen_overlay_ink())
}

/// A computer nobody has looked at yet, its mark `below` higher than the
/// middle. One whose system is not known keeps its own mark. Without its
/// colour it is `faded`.
pub(super) fn computer(m: &Computer, width: f32, below: f32, faded: bool) -> Div {
    let system = m.system.as_deref();
    let selector = format!("device-backdrop-{}", m.key);
    let plate = plate((!faded).then_some(m.identity.color))
        .debug_selector(move || selector)
        .pb(px(below));
    if system_name(system.unwrap_or_default()).is_empty() {
        return plate.child(
            ComputerMark::from_identity(&m.identity)
                .size(width * 0.25)
                .ink(theme::screen_overlay_ink(), true)
                .still(true),
        );
    }
    plate.child(mark(system_icon(system), width * MARK))
}

/// Use the recorded form factor in every layout, independent of the host OS.
pub(super) fn attachment(
    width: f32,
    height: f32,
    card: &AttachedCard,
    last: Option<&(ScreenSurface, i64)>,
    cx: &App,
) -> Div {
    if card.kind == po_client::application::computers::attached_devices::Kind::Tablet {
        // A directory-only tablet cannot inherit the local phone's last frame.
        let w = (width * 0.52).min(height * 0.95);
        let h = w * 0.75;
        return plate(None)
            .debug_selector(|| "device-backdrop-tablet".into())
            .child(
                standing(Rect::new((width - w) / 2., (height - h) / 2., w, h), w * 0.08)
                    .border_1()
                    .border_color(theme::screen_overlay_border()),
            );
    }
    let Some((still, _)) = last else {
        return unseen_phone(width, height, card.system());
    };
    let radius = visuals::corners().dialog;
    let (w, h) = still.dims();
    let phone = (width * 0.5).min(height * 0.92);
    let tall = phone * h as f32 / w.max(1) as f32;
    let corner = phone * 0.17;
    device_plate(cx.palette().accent)
        .overflow_hidden()
        .children(still.paint_colours(radius).map(|colours| {
            div()
                .absolute()
                .inset_0()
                .opacity(GLOW)
                .child(colours.size_full())
        }))
        .child(
            standing(Rect::new((width - phone) / 2., height * 0.1, phone, tall), corner)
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

fn standing(rect: Rect, corner: f32) -> Div {
    at(rect).rounded(px(corner)).bg(theme::screen_surface())
}

/// A phone nobody has looked at yet: its outline, and the mark where a
/// computer has it.
fn unseen_phone(width: f32, height: f32, system: Option<&'static str>) -> Div {
    let phone = (width * 0.3).min(height * 0.5);
    let (top, island) = (height * 0.16, phone * 0.26);
    plate(None)
        .debug_selector(|| "device-backdrop-phone".into())
        .overflow_hidden()
        .child(
            standing(
                Rect::new((width - phone) / 2., top, phone, height),
                phone * 0.17,
            )
            .border_1()
            .border_color(theme::screen_overlay_border())
            .child(
                at(Rect::new(
                    (phone - island) / 2.,
                    phone * 0.08,
                    island,
                    island * 0.28,
                ))
                .rounded_full()
                .bg(theme::screen_overlay_border()),
            ),
        )
        .children(system.map(|icon| mark(icon, width * MARK * 0.7).mt(px(height * 0.06))))
}
