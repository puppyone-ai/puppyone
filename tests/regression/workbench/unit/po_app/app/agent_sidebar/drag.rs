use super::*;
use crate::app::agent_sidebar::layout::{CardRowStyle, LayoutBuilder, ListMode, SidebarRowKind};
use core::prelude::v1::test;

fn sample_layout() -> SidebarLayout {
    let mut b = LayoutBuilder::new(ListMode::TREE, 30., 28.);
    let loose = Place::loose(Machine::Local);
    for (idx, id) in ["c0", "c1", "c2", "c3"].iter().enumerate() {
        b.push_row(
            format!("card:{id}"),
            30.,
            SidebarRowKind::Card {
                card_id: (*id).into(),
                place: loose.clone(),
                display_index: idx,
                style: CardRowStyle::Standard,
                indent: 0.,
                subtitle: None,
            },
        );
    }
    b.push_row("bottom-pad".into(), 12., SidebarRowKind::BottomPad);
    b.finish()
}

#[test]
fn card_reorder_slides_siblings_without_shifting_sections_below() {
    let layout = sample_layout();
    // Drag `c0` (index 0) down onto slot 2 (`c2`, y=75).
    let target = resolve_card_drag(&layout, "c0", &Machine::Local, 75.).unwrap();
    let DragTarget::Slot(slot) = &target else {
        panic!("expected Slot");
    };
    assert_eq!(slot.placement, CardPlacement::After("c2".into()));
    assert_eq!(slot.gap_row_ix, 3);

    let state = SidebarDragState {
        active: Some(ActiveDragKind::Card {
            card_id: "c0".into(),
            machine: Machine::Local,
            vacate_row_ix: Some(0),
        }),
        target: Some(target),
        spring: None,
        slides: RowSlideMotion::default(),
    };
    let offsets: HashMap<String, f32> = state.compute_row_targets(&layout).into_iter().collect();
    // `c1` and `c2` slide UP by -30px; `c3` and `bottom-pad` do not move at all!
    assert_eq!(offsets.get("card:c1").copied(), Some(-30.));
    assert_eq!(offsets.get("card:c2").copied(), Some(-30.));
    assert_eq!(offsets.get("card:c3").copied(), None);
    assert_eq!(offsets.get("bottom-pad").copied(), None);
}

#[test]
fn pane_drag_distinguishes_spring_load_center_from_slide_apart_edges_with_hysteresis() {
    let layout = sample_layout();
    let shared_source = PaneDragSource {
        session_id: "s0".into(),
        card_id: "c0".into(),
        machine: Machine::Local,
        shared: true,
    };

    // 1. Center of `c1` (y=45, rel=0.5) -> SpringCard (zero row slides!).
    let center = resolve_pane_drag(&layout, &shared_source, None, None, |_| true, 45.).unwrap();
    assert!(matches!(center, DragTarget::SpringCard { ref card_id, .. } if card_id == "c1"));

    // 2. Top edge of `c2` (y=62, rel=0.067) -> opens additive gap before `c2` (gap_y=60).
    let edge = resolve_pane_drag(&layout, &shared_source, None, None, |_| true, 62.).unwrap();
    let DragTarget::Slot(slot) = &edge else {
        panic!("expected gap slot");
    };
    assert_eq!(slot.placement, CardPlacement::Before("c2".into()));
    assert_eq!(slot.gap_row_ix, 2);
    assert_eq!(slot.gap_y, 60.);

    // 3. Moving right into the middle of the newly opened 30px slot (y=75)
    //    stays locked on that slot instead of oscillating into `c2`!
    let locked = resolve_pane_drag(
        &layout,
        &shared_source,
        Some(&edge),
        Some((60., 30.)),
        |_| true,
        75.,
    )
    .unwrap();
    assert_eq!(locked, edge);

    // 4. Moving further down into shifted `c2`'s center (visual y=105 ->
    //    effective_y=75) smoothly transitions to SpringCard(`c2`)!
    let next_card = resolve_pane_drag(
        &layout,
        &shared_source,
        Some(&edge),
        Some((60., 30.)),
        |_| true,
        105.,
    )
    .unwrap();
    assert!(matches!(next_card, DragTarget::SpringCard { ref card_id, .. } if card_id == "c2"));

    // 5. Center of own multi-pane card `c0` (y=15) is a safe cancel zone,
    //    while its top edge (y=2) extracts above `c0`.
    assert!(resolve_pane_drag(&layout, &shared_source, None, None, |_| true, 15.).is_none());
    let above_self = resolve_pane_drag(&layout, &shared_source, None, None, |_| true, 2.).unwrap();
    assert!(matches!(
        above_self,
        DragTarget::Slot(InsertSlot {
            placement: CardPlacement::Before(ref id),
            ..
        }) if id == "c0"
    ));
}

#[test]
fn row_slide_motion_animates_smoothly_and_reverses_mid_flight() {
    let mut motion = RowSlideMotion::default();
    assert!(motion.sync_with(&[("card:c1".into(), -30.)], true, Timeline::controlled));
    assert!(motion.offset("card:c1").abs() < 0.1);
    motion
        .anims
        .get_mut("card:c1")
        .unwrap()
        .timeline
        .advance(SLIDE_DURATION / 2);
    assert!((motion.offset("card:c1") - (-15.)).abs() < 0.2);

    // Releasing without dropping glides cleanly back toward 0 from -15.
    assert!(motion.sync_with(&[], true, Timeline::controlled));
    assert!((motion.offset("card:c1") - (-15.)).abs() < 0.2);
    motion
        .anims
        .get_mut("card:c1")
        .unwrap()
        .timeline
        .advance(SLIDE_DURATION);
    assert!(!motion.sync_with(&[], true, Timeline::controlled));
    assert_eq!(motion.offset("card:c1"), 0.);
}

#[test]
fn both_drag_kinds_use_the_final_saved_heading_height_and_margin() {
    use crate::app::agent_sidebar::motion::DisclosureFrame;
    use po_theme::visuals::PathHeading;
    let source = PaneDragSource {
        session_id: "s0".into(),
        card_id: "c0".into(),
        machine: Machine::Local,
        shared: true,
    };
    let mut previous = None;
    for (height, margin_top) in [
        (32., 8.),
        (32., 8.03125), // Must invalidate measurements even below one tenth of a pixel.
        (32., 16.),
        (56., 0.),
        (96., 96.),
    ] {
        let mode = ListMode {
            source: po_ui_templates::sidebar::Source::SelectedMachine,
            group_heading: Some(PathHeading {
                height,
                margin_top,
                inset: 8.,
                padding: 8.,
            }),
            ..ListMode::TREE
        };
        let mut b = LayoutBuilder::new(mode, 30., 28.);
        b.push_row(
            "space".into(),
            b.group_heading_height(),
            SidebarRowKind::SpaceHeading {
                space_id: "work".into(),
                machine: Machine::Local,
                name: "Work".into(),
                folded: false,
                summary: Default::default(),
                indent: 0.,
                frame: DisclosureFrame {
                    openness: 1.,
                    animating: false,
                    closing_ghost: false,
                },
            },
        );
        b.push_row(
            "empty".into(),
            28.,
            SidebarRowKind::EmptySpace {
                place: Place {
                    machine: Machine::Local,
                    space: Some("work".into()),
                },
                space_id: "work".into(),
                indent: 0.,
            },
        );
        let list = b.finish();
        let y = height + margin_top;
        assert_eq!(list.rows[1].top, y);
        assert_ne!(previous.as_ref(), Some(&list.row_keys));
        let card = resolve_card_drag(&list, "elsewhere", &Machine::Local, y - 1.);
        let pane = resolve_pane_drag(&list, &source, None, None, |_| true, y - 1.);
        for target in [card, pane] {
            let Some(DragTarget::Slot(slot)) = target else {
                panic!("missing drop slot")
            };
            assert_eq!(slot.gap_y, y);
            assert_eq!(slot.gap_row_ix, 1);
        }
        previous = Some(list.row_keys);
    }
}
