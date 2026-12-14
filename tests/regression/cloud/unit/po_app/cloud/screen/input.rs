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
