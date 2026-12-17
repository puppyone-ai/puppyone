use super::*;
use crate::{platform::conventions::Conventions, theme::set_scale, typography::Scale};
use core::prelude::v1::test;
#[test]
fn panes_tile_without_overlapping() {
    for w in [640., 875., 1280., 1920.] {
        for rail in [0., 56.] {
            let l = Layout::new(w, 800., 320., 560., rail);
            assert_eq!(l.explorer.right(), l.editor.x);
            assert_eq!(l.editor.right(), l.auxiliary.x);
            assert!(l.editor.w >= pane::MIN_MAIN_PANE_WIDTH);
            assert_eq!(l.header.h, 40.);
            assert_eq!(l.footer.h, footer());
            assert_eq!(l.footer.bottom(), 800.);
        }
    }
}
#[test]
fn pane_widths_follow_the_product_policy() {
    // Defaults at 1280: Explorer 320, right sidebar 560, main 400.
    let l = Layout::new(1280., 800., 320., 560., 0.);
    assert_eq!(
        (l.explorer.w, l.editor.w, l.auxiliary.w),
        (320., 400., 560.)
    );
    assert_eq!(l.auxiliary.x, 720.);
    // Narrowing the window takes the main pane down to its 320 floor
    // (plus the 8px Explorer gutter), then the auxiliary pane yields.
    assert_eq!(resolve_pane_widths(1208., 320., 560.).1, 560.);
    assert_eq!(resolve_pane_widths(1000., 320., 560.).1, 352.);
    // Only once the auxiliary pane is at its minimum does the Explorer.
    assert_eq!(resolve_pane_widths(900., 320., 560.), (252., 320., 900.));
    // Below every minimum the layout keeps its minimum width.
    assert_eq!(resolve_pane_widths(700., 320., 560.), (220., 320., 868.));
    // Preferences are clamped to each pane's range.
    assert_eq!(resolve_pane_widths(1600., 100., 0.), (220., 0., 1600.));
    assert_eq!(resolve_pane_widths(1600., 900., 0.), (520., 0., 1600.));
    assert_eq!(right_sidebar_max_width(1280., 320.), 632.);
    // The Explorer keeps the main floor and an open right sidebar's minimum.
    assert_eq!(explorer_max_width(1280., false), 520.);
    assert_eq!(explorer_max_width(1000., true), 352.);
    assert_eq!(explorer_max_width(700., true), 220.);
}
/// `desktop three-pane layout`: spare width goes to the main pane, then
/// the right sidebar up to the live workbench (never past the Explorer's
/// cap); passive narrowing takes the main pane to its floor, then the
/// right sidebar, then the Explorer; below every minimum the layout keeps
/// its minimum; a closed pane takes nothing at any width; saved widths
/// come back as soon as the window allows; every pane stays within its
/// range at every width.
#[test]
fn the_three_panes_share_the_width_as_the_product_policy_says() {
    use pane::*;
    assert_eq!(MIN_EXPLORER_WIDTH, 220.);
    let resolve = |w: f32| resolve_pane_widths(w, 320., 560.);
    // The main pane: what the open panes and the Explorer's gutter leave.
    let main = |(e, r, l): (f32, f32, f32)| {
        l - e
            - r
            - if e > 0. {
                EXPLORER_RESIZE_GUTTER_WIDTH
            } else {
                0.
            }
    };
    assert_eq!(resolve(1440.), (320., 560., 1440.));
    assert_eq!(main(resolve(1440.)), 552.);
    let wide = resolve_pane_widths(2200., 1200., 1600.);
    assert_eq!(wide, (MAX_EXPLORER_WIDTH, 1352., 2200.));
    assert_eq!(main(wide), MIN_MAIN_PANE_WIDTH);
    assert_eq!(right_sidebar_max_width(2200., MAX_EXPLORER_WIDTH), 1352.);
    assert_eq!(right_sidebar_max_width(1440., 320.), 792.);
    assert_eq!(right_sidebar_max_width(2200., 320.), 1552.);
    assert_eq!(main(resolve(1240.)), 352.);
    assert_eq!(resolve(1100.), (320., 452., 1100.));
    assert_eq!(resolve(900.), (252., MIN_RIGHT_SIDEBAR_WIDTH, 900.));
    assert_eq!(
        resolve(640.),
        (MIN_EXPLORER_WIDTH, MIN_RIGHT_SIDEBAR_WIDTH, 868.)
    );
    for w in [640., 900., 1440.] {
        assert_eq!(
            resolve_pane_widths(w, 0., 0.).0 + resolve_pane_widths(w, 0., 0.).1,
            0.
        );
    }
    assert_eq!(resolve_pane_widths(640., 0., 560.), (0., 320., 640.));
    assert_eq!(
        resolve_pane_widths(900., 380., 560.).1,
        MIN_RIGHT_SIDEBAR_WIDTH
    );
    assert_eq!(resolve_pane_widths(1600., 380., 560.), (380., 560., 1600.));
    for w in [640., 888., 900., 968., 1100., 1208., 1440., 1920.] {
        let (e, r, l) = resolve(w);
        assert!(
            (MIN_EXPLORER_WIDTH..=MAX_EXPLORER_WIDTH).contains(&e),
            "{w}"
        );
        assert!(
            r >= MIN_RIGHT_SIDEBAR_WIDTH && r <= right_sidebar_max_width(l, e),
            "{w}"
        );
        assert!(main((e, r, l)) >= MIN_MAIN_PANE_WIDTH, "{w}");
    }
}
#[test]
fn the_window_minimum_follows_the_open_panes() {
    assert_eq!(window_minimum_width(true, true, 0.), 868.);
    assert_eq!(window_minimum_width(true, true, 56.), 924.);
    assert_eq!(window_minimum_width(true, false, 0.), 720.);
    assert_eq!(window_minimum_width(false, true, 0.), 720.);
    assert_eq!(window_minimum_width(false, false, 0.), 720.);
}
#[test]
fn sidebar_footer_follows_the_navigation_height_formula() {
    // control + outer 12 + inner 4, per text-size preset.
    for (preset, height) in [
        (Scale::Small, 46.),
        (Scale::Medium, 48.),
        (Scale::Large, 50.),
    ] {
        set_scale(preset);
        // An OS whose app menu holds Settings and Feedback reserves none.
        let visible = Conventions::current().sidebar_footer_visible;
        let height = if visible { height } else { 0. };
        assert_eq!(footer(), height);
        let l = Layout::new(1280., 800., 320., 0., 0.);
        assert_eq!(l.footer.h, height);
        assert_eq!(l.explorer.bottom(), l.footer.y);
    }
    set_scale(Scale::Medium);
}
#[test]
fn collapsed_panels_consume_no_space() {
    assert_eq!(Layout::new(875., 701., 0., 0., 0.).editor.w, 875.);
}
#[test]
fn headerless_panes_span_from_the_window_top() {
    let l = Layout::with_header(1280., 800., 320., 400., 0., 0.);
    assert_eq!(l.header.h, 0.);
    assert_eq!(l.explorer.y, 0.);
    assert_eq!(l.editor.y, 0.);
    assert_eq!(l.auxiliary.y, 0.);
    assert_eq!(l.explorer_plane().y, 0.);
    assert_eq!(l.explorer_plane().h, 800.);
    assert_eq!(l.editor.h, 800.);
    assert_eq!(l.auxiliary.h, 800.);
}
