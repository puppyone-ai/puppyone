//! Wire budgets for displays sharing a single admitted viewer and uplink.
//! The parent knows group membership. The encoder knows about the path.
//! Neither can change an access grant through these messages.
use puppyone_stream::supervisor::{Limit, Report};
use std::collections::HashMap;
use std::time::Duration;
use tokio::time::Instant;

const PRIMARY_FLOOR: u32 = 600;
const PREVIEW_MAX: u32 = 600;
const START: u32 = 4000;
const FRESH: Duration = Duration::from_secs(2);

pub(super) struct Participant {
    preview: bool,
    latest: Option<(Instant, Report)>,
}

impl Participant {
    pub fn new(preview: bool) -> Self {
        Self {
            preview,
            latest: None,
        }
    }

    pub fn update(&mut self, report: Report, now: Instant) {
        self.latest = Some((now, report));
    }

    fn fresh(&self, now: Instant) -> Option<Report> {
        self.latest
            .filter(|(t, _)| now.saturating_duration_since(*t) < FRESH)
            .map(|(_, r)| r)
    }
}

pub(super) fn allocate(
    displays: &HashMap<String, Participant>,
    preview: bool,
    now: Instant,
) -> Limit {
    let Some(primary) = displays.values().find(|m| !m.preview) else {
        return Limit { video_kbps: 0 };
    };
    let count = displays.len() as u32 - 1;
    if count == 0 {
        return Limit::UNLIMITED;
    }
    // Never sum per-peer capacity estimates. A thumbnail observes only
    // part of the same path, and cannot claim a second uplink.
    let report = primary.fresh(now);
    let estimate = match report {
        Some(r) => r
            .path_kbps
            .map(|kbps| kbps.min(16000) * 85 / 100)
            .unwrap_or(r.video_demand_kbps.min(START)),
        None if primary.latest.is_none() => START,
        None => PRIMARY_FLOOR,
    };
    // Loss can invalidate an old path estimate before a complete
    // transport-cc window arrives. Trust a fresh primary backoff first.
    let estimate = match report {
        Some(r) if r.congested => estimate.min(r.video_demand_kbps),
        _ => estimate,
    };
    let total = estimate.clamp(PRIMARY_FLOOR, 8000 + count * PREVIEW_MAX);
    let congested = displays.values().any(|member| {
        member.fresh(now).is_some_and(|r| r.congested)
            || member.latest.is_some() && member.fresh(now).is_none()
    });
    // Reserve at least four fifths for interaction unless the primary
    // cannot use it. A congestion signal makes every preview yield first.
    let spare = total.saturating_sub(report.map_or(START, |r| r.video_demand_kbps));
    let per_preview = if congested {
        Limit::MIN_PREVIEW
    } else {
        ((total / 5).max(spare) / count).clamp(Limit::MIN_PREVIEW, PREVIEW_MAX)
    };
    // The preview floor must not consume most of a weak link.
    let per_preview =
        if total < PRIMARY_FLOOR + per_preview * count || total / 4 < Limit::MIN_PREVIEW * count {
            0
        } else {
            per_preview
        };
    Limit {
        video_kbps: if preview {
            per_preview
        } else {
            total - per_preview * count
        },
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/screen/unit/po_server_screen/budget.rs"]
mod unit_tests;
