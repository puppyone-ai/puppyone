use super::*;
use core::prelude::v1::test;
use gpui::TestAppContext;

fn menu(cx: &mut TestAppContext) -> (Entity<TableMenu>, &mut gpui::VisualTestContext) {
    let sections = vec![
        vec![
            Item::new("a", "move-up", "Alpha").disabled(true),
            Item::new("b", "move-down", "Beta"),
        ],
        vec![
            Item::new("c", "delete", "Charlie").danger(),
            Item::new("d", "auto-fit-column", "Beryl"),
        ],
    ];
    let (view, cx) = cx.add_window_view(move |_, cx| TableMenu::new(sections, true, cx));
    (view, cx)
}

#[gpui::test]
fn keys_move_over_enabled_items_and_run_them(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = menu(cx);
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, e: &MenuEvent, _| {
            sink.borrow_mut().push(e.clone())
        })
        .detach()
    });
    view.update_in(cx, |m, w, cx| m.focus.focus(w, cx));
    // Opens on the first enabled item, not yet visibly focused.
    view.update(cx, |m, _| {
        assert_eq!((m.selected, m.keyboard), (Some(1), false))
    });
    cx.simulate_keystrokes("down");
    view.update(cx, |m, _| {
        assert_eq!((m.selected, m.keyboard), (Some(2), true))
    });
    cx.simulate_keystrokes("end up up");
    view.update(cx, |m, _| assert_eq!(m.selected, Some(1)));
    // Type-ahead from the current item: "b" finds the next B… (Beryl).
    cx.simulate_keystrokes("b");
    view.update(cx, |m, _| assert_eq!(m.selected, Some(3)));
    cx.simulate_keystrokes("enter");
    assert_eq!(
        *events.borrow(),
        vec![
            MenuEvent::Run("d"),
            MenuEvent::Dismiss {
                restore_focus: false
            }
        ]
    );
    cx.simulate_keystrokes("escape");
    assert_eq!(
        events.borrow().last(),
        Some(&MenuEvent::Dismiss {
            restore_focus: true
        })
    );
}

#[test]
fn menu_actions_round_trip_and_disable_at_dimension_caps() {
    for action in MenuAction::ALL {
        assert_eq!(MenuAction::parse(action.id()), Some(action));
        assert_eq!(
            super::super::operation::Operation::from_menu_id(action.id()),
            action.into_operation()
        );
    }
    let capped = sections(
        Target {
            scope: Scope::Cell,
            row: 5,
            column: 3,
            rows: MAX_DATA_ROWS + 1,
            columns: MAX_COLUMNS,
            first_movable: 1,
        },
        Extras {
            auto_fit: true,
            ..Default::default()
        },
    );
    // InsertRowAbove, InsertRowBelow, DuplicateRow are disabled at 10,000 data rows.
    assert!(capped[0][0].disabled && capped[0][1].disabled && capped[0][2].disabled);
    assert!(!capped[0][5].disabled, "DeleteRow stays enabled at row cap");
    // InsertColumnLeft, InsertColumnRight are disabled at 256 columns.
    assert!(capped[1][0].disabled && capped[1][1].disabled);
    assert!(
        !capped[1][4].disabled,
        "DeleteColumn stays enabled at column cap"
    );
}
