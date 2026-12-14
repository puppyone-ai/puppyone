use super::*;
use core::prelude::v1::test;

fn contribution() -> Contribution {
    Contribution {
        segmented: Some(Segmented {
            label: "Mode".into(),
            options: vec![
                Segment {
                    id: "live",
                    icon: "editor-mode-edit",
                    label: "Live".into(),
                },
                Segment {
                    id: "source",
                    icon: "editor-mode-source",
                    label: "Source".into(),
                },
            ],
            value: "live",
        }),
        toggles: vec![],
        items: vec![
            Item {
                id: "toggle",
                label: "Toggle".into(),
                kind: ItemKind::Toggle(true),
            },
            Item {
                id: "off",
                label: "Off".into(),
                kind: ItemKind::Command { disabled: true },
            },
            Item {
                id: "run",
                label: "Run".into(),
                kind: ItemKind::Command { disabled: false },
            },
        ],
        find: true,
        open_external: true,
    }
}

#[test]
fn entries_follow_the_menu_order_and_skip_disabled_commands() {
    let c = contribution();
    assert_eq!(
        c.entries(),
        vec![
            Action::Segment("live"),
            Action::Segment("source"),
            Action::Find,
            Action::OpenExternal,
            Action::Close,
            Action::Item("toggle"),
            Action::Item("run")
        ]
    );
    assert!(
        !c.closes(&Action::Item("toggle"))
            && c.closes(&Action::Item("run"))
            && !c.closes(&Action::Segment("source"))
            && c.closes(&Action::Find)
    );
}

/// `titlebarMenuOverlayArchitecture`: a pane menu stays below its
/// handle and, near the window's bottom, scrolls within the space left.
#[test]
fn the_menu_scrolls_within_the_space_below_its_handle() {
    assert_eq!(menu_max_height(0., MENU_TOP, 800.), MENU_MAX_HEIGHT);
    // A pane starting 426px down a 600px window: 600 - 426 - 24 - 8.
    assert_eq!(menu_max_height(426., MENU_TOP, 600.), 142.);
    assert_eq!(menu_max_height(590., MENU_TOP, 600.), 1.);
}

#[test]
fn keys_cycle_and_activate() {
    assert_eq!(menu_key(0, "up", 7), (6, true, None));
    assert_eq!(menu_key(6, "down", 7), (0, true, None));
    assert_eq!(menu_key(2, "end", 7), (6, true, None));
    assert_eq!(menu_key(4, "enter", 7), (4, false, Some(4)));
    assert_eq!(menu_key(9, "x", 7), (6, false, None));
}
