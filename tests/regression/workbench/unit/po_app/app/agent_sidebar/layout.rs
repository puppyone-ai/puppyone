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
fn default_grid_keeps_own_devices_out_of_team_tiles_and_surfaces_unread_groups() {
    use crate::workspace::cloud::machines::OrganizationMembership;
    let machine = |machine: Machine, org: Option<&str>| MachineDescriptor {
        key: String::new(),
        entry: org.map(|id| CloudEntry {
            org: Some(id.into()),
            ..Default::default()
        }),
        machine,
        display_name: "computer".into(),
        identity: ComputerIdentity::local_default(),
        connecting: false,
        creating: false,
        summary: Summary::default(),
        remote_online: None,
        remote_muted: false,
        remote_can_chat: false,
    };
    let all = vec![
        machine(Machine::Local, None),
        machine(Machine::remote("CNM"), None),
        machine(Machine::Cloud("personal".into()), Some("one")),
        machine(Machine::Cloud("team".into()), Some("two")),
        machine(Machine::Cloud("other".into()), Some("three")),
    ];
    let spaces = ["one", "two", "three"].map(|id| OrganizationMembership {
        id: id.into(),
        name: "same name".into(),
        is_default: id == "one",
        ..Default::default()
    });
    let mut personal = SidebarLayout {
        rail_machines: all.clone(),
        ..Default::default()
    };
    personal.rail_machines[3].summary.unread = 1;
    personal.group_computers(&Machine::Local, &spaces);
    assert_eq!(personal.rail_machines.len(), 3);
    assert_eq!(personal.computer_groups.len(), 3);
    assert!(personal.computer_groups[1].attention);
    let mut team = SidebarLayout {
        rail_machines: all,
        ..Default::default()
    };
    let active = Machine::Cloud("team".into());
    team.group_computers(&active, &spaces);
    assert_eq!(team.rail_machines.len(), 1);
    assert_eq!(team.rail_machines[0].machine, active);
    assert!(team.computer_groups[0].target.is_local());
}
