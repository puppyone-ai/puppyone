use super::*;
#[test]
fn layout_changes_animate_from_where_elements_are_drawn() {
    use std::time::{Duration, Instant};
    let span = |x: f32, width: f32| Span { x, width };
    let t0 = Instant::now();
    let mut motion = Motion::default();
    let one = [
        (Part::Tab(1), span(0., 144.)),
        (Part::Create, span(147., 28.)),
    ];
    // The first layout never animates.
    assert_eq!(motion.frame(&one, true, t0), (one.to_vec(), false));
    // A new tab grows from its neighbour's edge; the others move.
    let two = [
        (Part::Tab(1), span(0., 104.)),
        (Part::Tab(2), span(107., 144.)),
        (Part::Create, span(254., 28.)),
    ];
    let (start, moving) = motion.frame(&two, true, t0);
    assert!(moving);
    assert_eq!(start[1].1, span(147., 0.));
    assert_eq!(start[2].1, span(147., 28.));
    let (mid, _) = motion.frame(&two, true, t0 + Duration::from_millis(100));
    assert!(mid[1].1.width > 72. && mid[1].1.width < 144.);
    let (end, moving) = motion.frame(&two, true, t0 + LAYOUT_MOTION);
    assert_eq!((end, moving), (two.to_vec(), false));
    // Disabled (a drag): the layout snaps.
    let (snapped, moving) = motion.frame(&one, false, t0 + LAYOUT_MOTION);
    assert_eq!((snapped, moving), (one.to_vec(), false));
    assert!((ease(0.5) - 0.5).abs() > 0.1 && ease(1.) > 0.999 && ease(0.) < 0.001);
}
/// `fits a resized container immediately and re-enables motion only
/// after measurement`, `retargets interrupted pixels together`: a
/// resize snaps the tabs to their new widths, even mid-motion, and the
/// next change animates again from where they are drawn.
#[test]
fn a_resized_rail_fits_at_once_and_moves_again_after() {
    use std::time::{Duration, Instant};
    let span = |x: f32, width: f32| Span { x, width };
    let t0 = Instant::now();
    let mut motion = Motion::default();
    let wide = [
        (Part::Tab(1), span(0., 144.)),
        (Part::Create, span(147., 28.)),
    ];
    assert!(!motion.resized(420.));
    motion.frame(&wide, true, t0);
    // A new tab starts to grow, then the rail is resized mid-motion.
    let two = [
        (Part::Tab(1), span(0., 104.)),
        (Part::Tab(2), span(107., 144.)),
        (Part::Create, span(254., 28.)),
    ];
    assert!(motion.frame(&two, true, t0).1);
    let narrow = [
        (Part::Tab(1), span(0., 80.)),
        (Part::Tab(2), span(83., 80.)),
        (Part::Create, span(166., 28.)),
    ];
    let later = t0 + Duration::from_millis(50);
    assert!(motion.resized(300.));
    assert_eq!(
        motion.frame(&narrow, false, later),
        (narrow.to_vec(), false)
    );
    // The width holds: nothing moves until the layout changes again.
    assert!(!motion.resized(300.));
    assert_eq!(motion.frame(&narrow, true, later), (narrow.to_vec(), false));
    let one = [
        (Part::Tab(1), span(0., 144.)),
        (Part::Create, span(147., 28.)),
    ];
    let (start, moving) = motion.frame(&one, true, later);
    assert!(moving);
    assert_eq!(start[0].1, span(0., 80.), "from where it is drawn");
}
fn widths(layout: &HeaderLayout) -> Vec<f32> {
    layout.tabs.iter().map(|t| t.width).collect()
}
#[test]
fn full_tabs_share_the_rail_up_to_their_maximum() {
    // 420px group (artifacts/workbench-reference/chat-transcript-*.json): 3 × 123px.
    let layout = resolve(&[1, 2, 3], Some(1), available_width(420.), &[]);
    assert_eq!(layout.mode, Mode::Full);
    assert_eq!(widths(&layout), vec![123., 123., 123.]);
    assert_eq!(layout.tabs[2].inline_start, 252.);
    assert_eq!(layout.tabs_width, 375.);
    let single = resolve(&[1], Some(1), available_width(420.), &[]);
    assert_eq!(widths(&single), vec![144.]);
}
#[test]
fn narrow_rails_compact_inactive_tabs_then_overflow() {
    // 300px group with five tabs (tabs-narrow-*): active 133px, four compact.
    let layout = resolve(&[1, 2, 3, 4, 5], Some(1), available_width(300.), &[]);
    assert_eq!(layout.mode, Mode::Compact);
    assert_eq!(widths(&layout), vec![133., 28., 28., 28., 28.]);
    assert_eq!(layout.tabs_width, 257.);
    let overflow = resolve(&[1, 2, 3, 4, 5, 6, 7], Some(4), available_width(240.), &[]);
    assert_eq!(overflow.mode, Mode::Overflow);
    assert!(overflow.visible.contains(&4));
    assert_eq!(overflow.visible.len() + overflow.hidden.len(), 7);
    // The nearest siblings of the active tab stay visible, in order.
    assert_eq!(overflow.visible, vec![3, 4, 5]);
    // An already rendered window survives activating a visible sibling.
    let kept = resolve(
        &[1, 2, 3, 4, 5, 6, 7],
        Some(5),
        available_width(240.),
        &overflow.visible,
    );
    assert_eq!(kept.visible, overflow.visible);
}
