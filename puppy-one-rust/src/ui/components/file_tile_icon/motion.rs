//! Pure animation state machine and pose evaluation for v1.2.3 tactile file
//! tiles (`hover`, `press`, `open`, and hover-only `spin` for `audio`/`video`).
//!
//! Timing and easing match `ade-file-icons/v1.2.3.html`:
//! - Lift / hover enter: `180ms`, `cubic-bezier(0.2, 0.8, 0.2, 1)`
//! - Settle / hover leave: `140ms`, `cubic-bezier(0.2, 0.8, 0.2, 1)`
//! - Press down / release: `80ms`, `cubic-bezier(0.2, 0.8, 0.2, 1)`
//! - Open crack: `150ms`, `cubic-bezier(0.2, 0.8, 0.2, 1)`
//! - Media spin: `1.6s` (`audio`) / `3.0s` (`video`) per revolution, strictly
//!   while hovered or opening; stops immediately on pointer leave.
use crate::ui::motion::cubic_bezier;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const HOVER_IN_DURATION: Duration = Duration::from_millis(180);
pub const HOVER_OUT_DURATION: Duration = Duration::from_millis(140);
pub const PRESS_DURATION: Duration = Duration::from_millis(80);
pub const OPEN_DURATION: Duration = Duration::from_millis(150);

fn ease(t: f32) -> f32 {
    cubic_bezier(0.2, 0.8, 0.2, 1.0, t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Evaluated visual pose for one v1.2.3 file tile at a single instant.
/// All linear displacements are in canonical `48×48` SVG units; rotations are
/// in degrees matching CSS/SVG clockwise sign conventions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TilePose {
    /// Whole-object vertical lift (`0` rest, `-2` hover, `0` press, `-3` open).
    pub obj_dy: f32,
    /// Whole-object scale around `(24, 44)` (`1` rest/hover, `0.96` press, `1.06` open).
    pub obj_scale: f32,
    /// Contact shadow horizontal scale (`1` rest, `1.15` hover, `0.95` press, `1.25` open).
    pub sh_sx: f32,
    /// Contact shadow vertical scale (`1` rest, `1.30` hover, `0.95` press, `1.50` open).
    pub sh_sy: f32,
    /// Contact shadow opacity multiplier (`1` rest/press, `0.60` hover, `0.45` open).
    pub sh_opacity: f32,
    /// Folder front flap vertical scale around bottom edge `y=44` (`1` rest, `0.88` hover, `0.70` open).
    pub flap_sy: f32,
    /// Folder peeking papers vertical shift (`0` rest, `-1.5` hover, `-4` open).
    pub papers_dy: f32,
    /// Paper bottom-right corner curl scale (`0` rest, `1` hover, `1.7` open).
    pub curl_scale: f32,
    /// Straightening blend for tilted `image` (`-5° -> 0°`) and `presentation` (`-4° -> 0°`).
    pub straight_t: f32,
    /// Archive box lid vertical shift (`0` rest, `-1.5` hover, `-4` open).
    pub lid_dy: f32,
    /// Archive box lid rotation around left hinge `(6, 19.5)` (`0°` rest, `-8°` hover, `-22°` open).
    pub lid_deg: f32,
    /// Database cylinder cap vertical lift (`0` rest, `-3` hover, `-7` open).
    pub cap_dy: f32,
    /// App puppy head tilt around `(24, 30)` (`0°` rest, `-12°` hover/open).
    pub pup_deg: f32,
    /// App puppy head scale around `(24, 30)` (`1` rest/hover, `1.08` open).
    pub pup_scale: f32,
    /// Continuous spin angle in revolutions (`0.0..1.0`) for `audio`/`video`.
    pub spin_turns: f32,
    /// Eased hover factor (`0..=1`), also drives Grid filename opacity (`0.78..1.0`).
    pub hover: f32,
    /// Eased open factor (`0..=1`).
    pub open: f32,
}

impl TilePose {
    pub const REST: Self = Self {
        obj_dy: 0.0,
        obj_scale: 1.0,
        sh_sx: 1.0,
        sh_sy: 1.0,
        sh_opacity: 1.0,
        flap_sy: 1.0,
        papers_dy: 0.0,
        curl_scale: 0.0,
        straight_t: 0.0,
        lid_dy: 0.0,
        lid_deg: 0.0,
        cap_dy: 0.0,
        pup_deg: 0.0,
        pup_scale: 1.0,
        spin_turns: 0.0,
        hover: 0.0,
        open: 0.0,
    };

    /// Computes a smooth pose from eased `(hover, press, open)` weights in `0..=1`
    /// plus `spin_turns` (`0.0..1.0`).
    pub fn from_weights(hover: f32, press: f32, open: f32, spin_turns: f32) -> Self {
        let h = hover.clamp(0.0, 1.0);
        let p = press.clamp(0.0, 1.0);
        let o = open.clamp(0.0, 1.0);

        let mut obj_dy = lerp(0.0, -2.0, h);
        let mut obj_scale = 1.0;
        let mut sh_sx = lerp(1.0, 1.15, h);
        let mut sh_sy = lerp(1.0, 1.30, h);
        let mut sh_opacity = lerp(1.0, 0.60, h);

        let mut flap_sy = lerp(1.0, 0.88, h);
        let mut papers_dy = lerp(0.0, -1.5, h);
        let mut curl_scale = lerp(0.0, 1.0, h);
        let mut straight_t = h;
        let mut lid_dy = lerp(0.0, -1.5, h);
        let mut lid_deg = lerp(0.0, -8.0, h);
        let mut cap_dy = lerp(0.0, -3.0, h);
        let mut pup_deg = lerp(0.0, -12.0, h);
        let mut pup_scale = 1.0;

        // Press pushes the object back to the desk and tightens its shadow.
        if p > 0.0 {
            obj_dy = lerp(obj_dy, 0.0, p);
            obj_scale = lerp(obj_scale, 0.96, p);
            sh_sx = lerp(sh_sx, 0.95, p);
            sh_sy = lerp(sh_sy, 0.95, p);
            sh_opacity = lerp(sh_opacity, 1.0, p);
        }

        // Open drives every crack all the way open.
        if o > 0.0 {
            obj_dy = lerp(obj_dy, -3.0, o);
            obj_scale = lerp(obj_scale, 1.06, o);
            sh_sx = lerp(sh_sx, 1.25, o);
            sh_sy = lerp(sh_sy, 1.50, o);
            sh_opacity = lerp(sh_opacity, 0.45, o);

            flap_sy = lerp(flap_sy, 0.70, o);
            papers_dy = lerp(papers_dy, -4.0, o);
            curl_scale = lerp(curl_scale, 1.7, o);
            straight_t = lerp(straight_t, 1.0, o);
            lid_dy = lerp(lid_dy, -4.0, o);
            lid_deg = lerp(lid_deg, -22.0, o);
            cap_dy = lerp(cap_dy, -7.0, o);
            pup_deg = lerp(pup_deg, -12.0, o);
            pup_scale = lerp(pup_scale, 1.08, o);
        }

        Self {
            obj_dy,
            obj_scale,
            sh_sx,
            sh_sy,
            sh_opacity,
            flap_sy,
            papers_dy,
            curl_scale,
            straight_t,
            lid_dy,
            lid_deg,
            cap_dy,
            pup_deg,
            pup_scale,
            spin_turns: spin_turns.rem_euclid(1.0),
            hover: h,
            open: o,
        }
    }

    pub fn is_rest(&self) -> bool {
        self.hover <= 1e-4
            && self.open <= 1e-4
            && (self.obj_scale - 1.0).abs() <= 1e-4
            && self.obj_dy.abs() <= 1e-4
            && self.spin_turns.abs() <= 1e-4
    }

    /// Grid filename opacity matching `.tile .nm { opacity:.78 } .tile:hover .nm { opacity:1 }`.
    pub fn label_opacity(&self) -> f32 {
        0.78 + 0.22 * self.hover.max(self.open)
    }
}

impl Default for TilePose {
    fn default() -> Self {
        Self::REST
    }
}

#[derive(Clone, Copy, Debug)]
struct ScalarTrack {
    from: f32,
    to: f32,
    started: Instant,
    duration: Duration,
}

impl ScalarTrack {
    fn settled(value: f32, now: Instant) -> Self {
        Self {
            from: value,
            to: value,
            started: now,
            duration: Duration::ZERO,
        }
    }

    fn value(&self, now: Instant) -> f32 {
        if self.duration.is_zero() || (self.to - self.from).abs() <= 1e-5 {
            return self.to;
        }
        let elapsed = now.saturating_duration_since(self.started);
        let t = (elapsed.as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0);
        lerp(self.from, self.to, ease(t))
    }

    fn retarget(&mut self, target: f32, duration: Duration, now: Instant) {
        if (self.to - target).abs() <= 1e-5 {
            return;
        }
        let current = self.value(now);
        self.from = current;
        self.to = target;
        self.started = now;
        self.duration = duration;
    }

    fn is_running(&self, now: Instant) -> bool {
        !self.duration.is_zero()
            && (self.to - self.from).abs() > 1e-5
            && now.saturating_duration_since(self.started) < self.duration
    }
}

#[derive(Clone, Debug)]
struct TileMotionEntry {
    hover: ScalarTrack,
    press: ScalarTrack,
    open: ScalarTrack,
    spin_period_secs: Option<f32>,
    spin_started: Option<Instant>,
}

impl TileMotionEntry {
    fn new(now: Instant, spin_period_secs: Option<f32>) -> Self {
        Self {
            hover: ScalarTrack::settled(0.0, now),
            press: ScalarTrack::settled(0.0, now),
            open: ScalarTrack::settled(0.0, now),
            spin_period_secs,
            spin_started: None,
        }
    }

    fn pose(&self, now: Instant) -> TilePose {
        let spin_turns = match (self.spin_started, self.spin_period_secs) {
            (Some(started), Some(period)) if period > 0.0 => {
                (now.saturating_duration_since(started).as_secs_f32() / period).rem_euclid(1.0)
            }
            _ => 0.0,
        };
        TilePose::from_weights(
            self.hover.value(now),
            self.press.value(now),
            self.open.value(now),
            spin_turns,
        )
    }

    fn is_animating(&self, now: Instant) -> bool {
        self.hover.is_running(now)
            || self.press.is_running(now)
            || self.open.is_running(now)
            || (self.spin_started.is_some() && self.spin_period_secs.is_some())
    }

    fn is_settled_at_rest(&self, now: Instant) -> bool {
        !self.is_animating(now)
            && self.hover.to <= 1e-5
            && self.press.to <= 1e-5
            && self.open.to <= 1e-5
            && self.spin_started.is_none()
    }
}

/// Sparse per-tile motion table owned by `FilesBrowser`. Only tiles that are
/// actively hovered, pressed, opening, or settling back to rest occupy an entry,
/// keeping multi-thousand-entry folders at O(1) memory and 0 idle frame cost.
#[derive(Clone, Debug, Default)]
pub struct TileMotionMap {
    entries: HashMap<PathBuf, TileMotionEntry>,
}

impl TileMotionMap {
    pub fn set_hover(
        &mut self,
        path: &Path,
        hovered: bool,
        spin_period_secs: Option<f32>,
        now: Instant,
    ) {
        if hovered {
            let entry = self
                .entries
                .entry(path.to_path_buf())
                .or_insert_with(|| TileMotionEntry::new(now, spin_period_secs));
            entry.spin_period_secs = spin_period_secs;
            entry.hover.retarget(1.0, HOVER_IN_DURATION, now);
            if spin_period_secs.is_some() && entry.spin_started.is_none() {
                entry.spin_started = Some(now);
            }
        } else if let Some(entry) = self.entries.get_mut(path) {
            entry.hover.retarget(0.0, HOVER_OUT_DURATION, now);
            entry.press.retarget(0.0, PRESS_DURATION, now);
            // Media reels stop immediately when the pointer leaves.
            if entry.open.to <= 1e-5 {
                entry.spin_started = None;
            }
        }
    }

    pub fn set_press(&mut self, path: &Path, pressed: bool, now: Instant) {
        if pressed {
            let entry = self
                .entries
                .entry(path.to_path_buf())
                .or_insert_with(|| TileMotionEntry::new(now, None));
            entry.press.retarget(1.0, PRESS_DURATION, now);
        } else if let Some(entry) = self.entries.get_mut(path) {
            entry.press.retarget(0.0, PRESS_DURATION, now);
        }
    }

    pub fn trigger_open(&mut self, path: &Path, spin_period_secs: Option<f32>, now: Instant) {
        let entry = self
            .entries
            .entry(path.to_path_buf())
            .or_insert_with(|| TileMotionEntry::new(now, spin_period_secs));
        entry.spin_period_secs = spin_period_secs;
        entry.press.retarget(0.0, PRESS_DURATION, now);
        entry.hover.retarget(1.0, HOVER_IN_DURATION, now);
        entry.open.retarget(1.0, OPEN_DURATION, now);
        if spin_period_secs.is_some() && entry.spin_started.is_none() {
            entry.spin_started = Some(now);
        }
    }

    pub fn pose(&self, path: &Path, now: Instant) -> TilePose {
        self.entries
            .get(path)
            .map(|e| e.pose(now))
            .unwrap_or(TilePose::REST)
    }

    pub fn prune(&mut self, now: Instant) {
        self.entries.retain(|_, entry| !entry.is_settled_at_rest(now));
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.entries.values().any(|entry| entry.is_animating(now))
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn keyframe_poses_match_v1_2_3_specification() {
        let rest = TilePose::from_weights(0.0, 0.0, 0.0, 0.0);
        assert_eq!(rest, TilePose::REST);
        assert!((rest.label_opacity() - 0.78).abs() < 1e-5);

        let hover = TilePose::from_weights(1.0, 0.0, 0.0, 0.0);
        assert_eq!(hover.obj_dy, -2.0);
        assert_eq!(hover.obj_scale, 1.0);
        assert_eq!(hover.sh_sx, 1.15);
        assert_eq!(hover.sh_sy, 1.30);
        assert_eq!(hover.sh_opacity, 0.60);
        assert_eq!(hover.flap_sy, 0.88);
        assert_eq!(hover.papers_dy, -1.5);
        assert_eq!(hover.curl_scale, 1.0);
        assert_eq!(hover.straight_t, 1.0);
        assert_eq!(hover.lid_dy, -1.5);
        assert_eq!(hover.lid_deg, -8.0);
        assert_eq!(hover.cap_dy, -3.0);
        assert_eq!(hover.pup_deg, -12.0);
        assert_eq!(hover.pup_scale, 1.0);
        assert!((hover.label_opacity() - 1.0).abs() < 1e-5);

        let press = TilePose::from_weights(1.0, 1.0, 0.0, 0.0);
        assert_eq!(press.obj_dy, 0.0);
        assert_eq!(press.obj_scale, 0.96);
        assert_eq!(press.sh_sx, 0.95);
        assert_eq!(press.sh_sy, 0.95);
        assert_eq!(press.sh_opacity, 1.0);
        // Crack stays open while pressed.
        assert_eq!(press.flap_sy, 0.88);
        assert_eq!(press.curl_scale, 1.0);

        let open = TilePose::from_weights(1.0, 0.0, 1.0, 0.0);
        assert_eq!(open.obj_dy, -3.0);
        assert_eq!(open.obj_scale, 1.06);
        assert_eq!(open.sh_sx, 1.25);
        assert_eq!(open.sh_sy, 1.50);
        assert_eq!(open.sh_opacity, 0.45);
        assert_eq!(open.flap_sy, 0.70);
        assert_eq!(open.papers_dy, -4.0);
        assert_eq!(open.curl_scale, 1.7);
        assert_eq!(open.lid_dy, -4.0);
        assert_eq!(open.lid_deg, -22.0);
        assert_eq!(open.cap_dy, -7.0);
        assert_eq!(open.pup_deg, -12.0);
        assert_eq!(open.pup_scale, 1.08);
    }

    #[test]
    fn motion_map_animates_on_hover_settles_to_zero_cost_and_stops_media_spin_on_leave() {
        let mut map = TileMotionMap::default();
        let t0 = Instant::now();
        let md = Path::new("notes.md");
        let mp3 = Path::new("interview.mp3");

        map.set_hover(md, true, None, t0);
        assert!(map.is_animating(t0 + Duration::from_millis(60)));
        let mid = map.pose(md, t0 + Duration::from_millis(90));
        assert!(mid.obj_dy < -1.0 && mid.curl_scale > 0.5);

        // Non-spinning tile stops requesting frames once 180ms hover completes.
        let t_settled = t0 + Duration::from_millis(200);
        assert!(!map.is_animating(t_settled));
        assert_eq!(map.pose(md, t_settled).obj_dy, -2.0);

        // Hovering an audio cassette keeps spinning until pointer leaves.
        map.set_hover(mp3, true, Some(1.6), t_settled);
        let t_spin = t_settled + Duration::from_millis(800);
        assert!(map.is_animating(t_spin));
        assert!((map.pose(mp3, t_spin).spin_turns - 0.5).abs() < 1e-3);

        // Leaving stops spin immediately and prunes both entries after 140ms.
        map.set_hover(md, false, None, t_spin);
        map.set_hover(mp3, false, Some(1.6), t_spin);
        assert_eq!(map.pose(mp3, t_spin).spin_turns, 0.0);
        let t_done = t_spin + Duration::from_millis(200);
        map.prune(t_done);
        assert!(!map.is_animating(t_done));
        assert_eq!(map.len(), 0);
    }
}
