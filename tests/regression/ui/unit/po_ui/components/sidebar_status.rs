use super::{SidebarStatusKind, dot_path, dots};
use crate::theme;
use gpui::{Point, point, px};

#[test]
fn colour_is_kept_for_the_states_that_need_the_person() {
    for t in [theme::Theme::new(false), theme::Theme::new(true)] {
        let fill = |kind| dots(kind, &t).last().map(|d| d.color);
        assert_eq!(
            fill(SidebarStatusKind::Waiting),
            Some(theme::sidebar_status_waiting(t.dark))
        );
        assert_eq!(
            fill(SidebarStatusKind::Failed),
            Some(theme::sidebar_status_failed(t.dark))
        );
        assert_eq!(fill(SidebarStatusKind::Unread), Some(t.text));
        assert!(
            dots(SidebarStatusKind::Running, &t).is_empty(),
            "running is a ring, not a dot"
        );
    }
}

#[test]
fn every_dot_tessellates_cleanly() {
    let origin: Point<_> = point(px(0.), px(0.));
    for t in [theme::Theme::new(false), theme::Theme::new(true)] {
        for kind in SidebarStatusKind::ALL {
            for dot in dots(kind, &t) {
                assert!(dot_path(origin, 16. / 24., &dot).is_some(), "{kind:?}");
            }
        }
    }
}
