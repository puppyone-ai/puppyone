use super::*;
use gpui::{Size, px};

#[test]
fn fit_rect_and_pointer_mapping_letterbox_accurately() {
    let bounds = Bounds {
        origin: Point {
            x: px(100.),
            y: px(50.),
        },
        size: Size {
            width: px(1000.),
            height: px(1000.),
        },
    };
    let fit = fit_rect(1000., 1000., 1920, 1080).unwrap();
    assert!((fit.width - 1000.).abs() < 0.01);
    assert!((fit.height - 562.5).abs() < 0.01);
    assert!((fit.y - 218.75).abs() < 0.01);
    // The margins around a wide or portrait display are not remote pixels.
    let corner = Point {
        x: px(110.),
        y: px(60.),
    };
    assert_eq!(map_pointer(bounds, corner, 1920, 1080), None);
    assert_eq!(map_pointer(bounds, corner, 1080, 1920), None);

    assert_eq!(
        map_pointer(
            bounds,
            Point {
                x: px(600.),
                y: px(550.)
            },
            1920,
            1080
        ),
        Some((960, 540))
    );
}

#[test]
fn keysyms_and_focus_loss_release_modifiers_and_held_keys() {
    let mut input = InputState::default();
    let down = Keystroke {
        modifiers: Modifiers {
            shift: true,
            ..Default::default()
        },
        key: "a".into(),
        key_char: Some("A".into()),
    };
    let cmds = input.key_down(&down);
    assert_eq!(
        cmds,
        vec![
            ScreenCommand::Key {
                down: true,
                keysym: XK_SHIFT_L
            },
            ScreenCommand::Key {
                down: true,
                keysym: u32::from(b'A')
            },
        ]
    );
    input.buttons = 1;
    input.last_pos = (10, 20);
    let released = input.release_all();
    assert_eq!(
        released,
        vec![
            ScreenCommand::Key {
                down: false,
                keysym: u32::from(b'A')
            },
            ScreenCommand::Key {
                down: false,
                keysym: XK_SHIFT_L
            },
            ScreenCommand::Pointer {
                mask: 0,
                x: 10,
                y: 20
            },
        ]
    );
}

#[test]
fn hover_sends_the_last_position_even_when_the_pointer_stops() {
    let mut input = InputState::default();
    let t = Instant::now();
    assert_eq!(input.queue_move((0, 0), t), Some(Duration::ZERO));
    assert_eq!(
        input.take_move(t),
        Some(ScreenCommand::Pointer {
            mask: 0,
            x: 0,
            y: 0
        })
    );
    for n in 1..16 {
        assert_eq!(
            input.queue_move((n, 50), t + Duration::from_millis(n.into())),
            Some(Duration::from_millis(16 - u64::from(n)))
        );
    }
    let due = t + HOVER_MOVE_INTERVAL;
    assert_eq!(
        input.take_move(due),
        Some(ScreenCommand::Pointer {
            mask: 0,
            x: 15,
            y: 50
        })
    );
    assert_eq!(input.take_move(due), None);
    input.queue_move((20, 20), due);
    assert_eq!(input.queue_move((15, 50), due), None);
    assert_eq!(input.take_move(due + HOVER_MOVE_INTERVAL), None);
}

#[test]
fn edges_and_focus_loss_clear_trailing_moves() {
    let mut input = InputState::default();
    let t = Instant::now();
    input.pointer_sent((1, 2), t);
    input.queue_move((5, 6), t);
    input.buttons = 1;
    input.pointer_sent((7, 8), t);
    assert_eq!(input.take_move(t), None);
    assert_eq!(input.queue_move((9, 10), t), Some(DRAG_MOVE_INTERVAL));
    assert_eq!(
        input.take_move(t + DRAG_MOVE_INTERVAL),
        Some(ScreenCommand::Pointer {
            mask: 1,
            x: 9,
            y: 10
        })
    );
    input.queue_move((12, 13), t + DRAG_MOVE_INTERVAL);
    assert_eq!(
        input.release_all(),
        vec![ScreenCommand::Pointer {
            mask: 0,
            x: 12,
            y: 13
        }]
    );
    assert_eq!(input.take_move(t + HOVER_MOVE_INTERVAL), None);
    assert_eq!(input.queue_move((12, 13), t), Some(Duration::ZERO));
}
