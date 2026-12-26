//! Aspect-fit screen geometry, GPUI keyboard/mouse translation to X11 keysyms
//! & button masks, and pointer-move coalescing.
use super::ScreenCommand;
use gpui::{Bounds, Keystroke, Modifiers, MouseButton, Pixels, Point};
use po_client::server_access::screen::stream::keys::{named_keysym, unicode_to_keysym};
use std::time::{Duration, Instant};

pub(super) const XK_SHIFT_L: u32 = 0xffe1;
pub(super) const XK_CONTROL_L: u32 = 0xffe3;
pub(super) const XK_ALT_L: u32 = 0xffe9;

/// Cap passive hover pointer updates to ~60Hz so high-refresh macOS trackpads
/// do not flood the upstream channel with redundant pointer messages.
const HOVER_MOVE_INTERVAL: Duration = Duration::from_millis(16);
/// Keep active drag motion crisp at ~120Hz while still avoiding bursts.
const DRAG_MOVE_INTERVAL: Duration = Duration::from_millis(8);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FitRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Computes the centered `object-fit: contain` rectangle inside `(vw, vh)`
/// for a remote framebuffer of `(fw, fh)`.
pub(super) fn fit_rect(vw: f32, vh: f32, fw: u32, fh: u32) -> Option<FitRect> {
    if vw <= 1. || vh <= 1. || fw == 0 || fh == 0 {
        return None;
    }
    let fw = fw as f32;
    let fh = fh as f32;
    let scale = (vw / fw).min(vh / fh);
    let width = (fw * scale).max(1.);
    let height = (fh * scale).max(1.);
    Some(FitRect {
        x: ((vw - width) * 0.5).max(0.),
        y: ((vh - height) * 0.5).max(0.),
        width,
        height,
    })
}

/// Maps a window pointer `position` onto remote framebuffer pixel coordinates.
pub(super) fn map_pointer(
    bounds: Bounds<Pixels>,
    position: Point<Pixels>,
    fw: u32,
    fh: u32,
) -> Option<(u16, u16)> {
    let vw = f32::from(bounds.size.width);
    let vh = f32::from(bounds.size.height);
    let fit = fit_rect(vw, vh, fw, fh)?;
    let local_x = f32::from(position.x - bounds.origin.x) - fit.x;
    let local_y = f32::from(position.y - bounds.origin.y) - fit.y;
    if !(0.0..fit.width).contains(&local_x) || !(0.0..fit.height).contains(&local_y) {
        return None;
    }
    let rx = ((local_x / fit.width) * (fw as f32))
        .floor()
        .clamp(0., (fw.saturating_sub(1)) as f32) as u16;
    let ry = ((local_y / fit.height) * (fh as f32))
        .floor()
        .clamp(0., (fh.saturating_sub(1)) as f32) as u16;
    Some((rx, ry))
}

pub(super) fn button_bit(button: MouseButton) -> Option<u8> {
    match button {
        MouseButton::Left => Some(1 << 0),
        MouseButton::Middle => Some(1 << 1),
        MouseButton::Right => Some(1 << 2),
        _ => None,
    }
}

/// Tracks depressed modifier/key state and pointer pacing so focus loss cleanly
/// releases held keys and high-DPI pointer motion stays responsive without flooding.
#[derive(Default)]
pub(super) struct InputState {
    pub buttons: u8,
    pub last_pos: (u16, u16),
    last_move_sent: Option<Instant>,
    pending_move: Option<(u16, u16)>,
    pub move_timer: Option<gpui::Task<()>>,
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub held_keys: Vec<(String, u32)>,
    pub scroll_accum_y: f32,
    pub scroll_accum_x: f32,
}

impl InputState {
    /// Keep one trailing position. A device can stop reporting motion at any
    /// time, including halfway through a pacing interval.
    pub fn queue_move(&mut self, pos: (u16, u16), now: Instant) -> Option<Duration> {
        if self.last_move_sent.is_some() && pos == self.last_pos {
            self.cancel_move();
            return None;
        }
        self.pending_move = Some(pos);
        let interval = if self.buttons == 0 {
            HOVER_MOVE_INTERVAL
        } else {
            DRAG_MOVE_INTERVAL
        };
        Some(self.last_move_sent.map_or(Duration::ZERO, |previous| {
            interval.saturating_sub(now.saturating_duration_since(previous))
        }))
    }

    pub fn cancel_move(&mut self) {
        self.pending_move = None;
        self.move_timer = None;
    }

    /// Button edges and wheel packets carry their own coordinates. Never
    /// follow them with a delayed hover or drag from before the edge.
    pub fn pointer_sent(&mut self, pos: (u16, u16), now: Instant) {
        self.cancel_move();
        self.last_pos = pos;
        self.last_move_sent = Some(now);
    }

    pub fn take_move(&mut self, now: Instant) -> Option<ScreenCommand> {
        let (x, y) = self.pending_move?;
        self.pointer_sent((x, y), now);
        Some(ScreenCommand::Pointer {
            mask: self.buttons,
            x,
            y,
        })
    }

    pub fn latest_pos(&self) -> (u16, u16) {
        self.pending_move.unwrap_or(self.last_pos)
    }

    pub fn sync_modifiers(&mut self, m: Modifiers, out: &mut Vec<ScreenCommand>) {
        for (held, next, sym) in [
            (&mut self.shift, m.shift, XK_SHIFT_L),
            (&mut self.control, m.control, XK_CONTROL_L),
            (&mut self.alt, m.alt, XK_ALT_L),
        ] {
            if *held != next {
                *held = next;
                out.push(ScreenCommand::Key {
                    down: next,
                    keysym: sym,
                });
            }
        }
    }

    pub fn key_down(&mut self, stroke: &Keystroke) -> Vec<ScreenCommand> {
        let mut out = Vec::new();
        self.sync_modifiers(stroke.modifiers, &mut out);
        if let Some(sym) = keysym_for_stroke(stroke) {
            if let Some((_, prev)) = self.held_keys.iter_mut().find(|(k, _)| *k == stroke.key) {
                *prev = sym;
            } else {
                self.held_keys.push((stroke.key.clone(), sym));
            }
            out.push(ScreenCommand::Key {
                down: true,
                keysym: sym,
            });
        }
        out
    }

    pub fn key_up(&mut self, stroke: &Keystroke) -> Vec<ScreenCommand> {
        let mut out = Vec::new();
        let sym = if let Some(idx) = self.held_keys.iter().position(|(k, _)| *k == stroke.key) {
            Some(self.held_keys.remove(idx).1)
        } else {
            keysym_for_stroke(stroke)
        };
        if let Some(sym) = sym {
            out.push(ScreenCommand::Key {
                down: false,
                keysym: sym,
            });
        }
        self.sync_modifiers(stroke.modifiers, &mut out);
        out
    }

    pub fn release_all(&mut self) -> Vec<ScreenCommand> {
        let mut out = Vec::new();
        for (_, sym) in self.held_keys.drain(..).rev() {
            out.push(ScreenCommand::Key {
                down: false,
                keysym: sym,
            });
        }
        self.sync_modifiers(Modifiers::default(), &mut out);
        if self.buttons != 0 {
            self.buttons = 0;
            let (x, y) = self.latest_pos();
            out.push(ScreenCommand::Pointer { mask: 0, x, y });
        }
        self.cancel_move();
        self.last_move_sent = None;
        out
    }
}

pub(super) fn keysym_for_stroke(stroke: &Keystroke) -> Option<u32> {
    if let Some(special) = named_keysym(stroke.key.as_str()) {
        return Some(special);
    }
    if !stroke.modifiers.control
        && !stroke.modifiers.alt
        && let Some(text) = stroke.key_char.as_deref()
        && let Some(ch) = text.chars().next()
        && text.chars().nth(1).is_none()
        && !ch.is_control()
    {
        return Some(unicode_to_keysym(ch));
    }
    let mut chars = stroke.key.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let ch = if stroke.modifiers.shift {
        shifted_ascii(ch)
    } else {
        ch
    };
    Some(unicode_to_keysym(ch))
}

fn shifted_ascii(ch: char) -> char {
    if ch.is_ascii_lowercase() {
        return ch.to_ascii_uppercase();
    }
    match ch {
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        '-' => '_',
        '=' => '+',
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        ';' => ':',
        '\'' => '"',
        ',' => '<',
        '.' => '>',
        '/' => '?',
        '`' => '~',
        other => other,
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/screen/unit/po_app/screen/input.rs"]
mod unit_tests;
