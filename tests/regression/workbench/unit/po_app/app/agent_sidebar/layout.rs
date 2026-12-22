use super::*;
use core::prelude::v1::test;

fn sample_layout() -> SidebarLayout {
    const TEST_HEADING_HEIGHT: f32 = 28.;
    let mut b = LayoutBuilder::new(ListMode::TREE, 30., TEST_HEADING_HEIGHT);
    let m0 = b.push_machine(MachineMeta::Local {
        identity: ComputerIdentity::local_default(),
        folded: None,
        frame: motion::DisclosureFrame {
            openness: 1.,
            animating: false,
            closing_ghost: false,
        },
    });
    // First machine: top_pad = 8, heading = 28 -> heading_top = 8, body 36..156
    b.push_row(
        "m:local".into(),
        TOP_PAD + TEST_HEADING_HEIGHT,
        SidebarRowKind::MachineHeading {
            machine_idx: m0,
            top_pad: TOP_PAD,
            first_cloud_section: false,
        },
    );
    for i in 0..4 {
        b.push_row(
            format!("c:{i}"),
            30.,
            SidebarRowKind::Card {
                card_id: format!("card-{i}"),
                place: Place::loose(Machine::Local),
                display_index: i,
                style: CardRowStyle::Standard,
                indent: BODY_INSET,
                subtitle: None,
            },
        );
    }
    b.push_block(MachineBlockSpan {
        machine_idx: m0,
        heading_top: TOP_PAD,
        bottom: b.cursor_y(),
        open: true,
    });

    let m1 = b.push_machine(MachineMeta::Local {
        identity: ComputerIdentity::local_default(),
        folded: None,
        frame: motion::DisclosureFrame {
            openness: 1.,
            animating: false,
            closing_ghost: false,
        },
    });
    let m1_heading_top = b.cursor_y() + MACHINE_GAP;
    b.push_row(
        "m:cloud".into(),
        MACHINE_GAP + TEST_HEADING_HEIGHT,
        SidebarRowKind::MachineHeading {
            machine_idx: m1,
            top_pad: MACHINE_GAP,
            first_cloud_section: true,
        },
    );
    for i in 0..4 {
        b.push_row(
            format!("c2:{i}"),
            30.,
            SidebarRowKind::Card {
                card_id: format!("card2-{i}"),
                place: Place::loose(Machine::Local),
                display_index: 4 + i,
                style: CardRowStyle::Standard,
                indent: BODY_INSET,
                subtitle: None,
            },
        );
    }
    b.push_block(MachineBlockSpan {
        machine_idx: m1,
        heading_top: m1_heading_top,
        bottom: b.cursor_y(),
        open: true,
    });
    b.finish()
}

#[test]
fn sticky_header_never_flickers_at_top_and_pushes_out_cleanly() {
    let layout = sample_layout();
    // At rest (0px) and while gliding through the 8px top padding: never pinned.
    assert_eq!(layout.pinned_at_scroll_y(0.), None);
    assert_eq!(layout.pinned_at_scroll_y(4.), None);
    assert_eq!(layout.pinned_at_scroll_y(8.), None);
    assert_eq!(layout.pinned_at_scroll_y(8.4), None);

    // Once heading crosses y = 0: pinned flush at push = 0.
    assert_eq!(layout.pinned_at_scroll_y(9.), Some((0, 0.)));
    assert_eq!(layout.pinned_at_scroll_y(128.), Some((0, 0.)));

    // Approaching block 0 bottom (156): smoothly pushes upward from 0 -> -28.
    assert_eq!(layout.pinned_at_scroll_y(138.), Some((0, -10.)));
    assert_eq!(layout.pinned_at_scroll_y(155.), Some((0, -27.)));

    // Past block 0 bottom, inside 14px gap before block 1 heading (170): unpinned.
    assert_eq!(layout.pinned_at_scroll_y(156.), None);
    assert_eq!(layout.pinned_at_scroll_y(170.), None);

    // Once block 1 heading crosses y = 0: block 1 pins cleanly at push = 0.
    assert_eq!(layout.pinned_at_scroll_y(171.), Some((1, 0.)));
}

#[test]
fn all_sidebar_layouts_use_the_same_explicit_organization() {
    let computers = [Some("one"), Some("two"), None].map(|org| CloudEntry {
        name: "identical name".to_owned(),
        org: org.map(str::to_owned),
        ..Default::default()
    });
    use crate::features::cloud::projects_in;
    assert_eq!(projects_in(&computers, "one"), computers[..1]);
    assert_eq!(projects_in(&computers, "two"), computers[1..2]);
    assert!(projects_in(&computers, "empty organization").is_empty());
    assert!(projects_in(&computers, "").is_empty());
}
