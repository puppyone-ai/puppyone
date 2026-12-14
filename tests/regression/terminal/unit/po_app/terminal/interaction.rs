use super::*;
#[test]
fn terminal_keys_preserve_navigation_modifiers_and_control_bytes() {
    let plain = MouseModifiers::default();
    let control = MouseModifiers {
        control: true,
        ..plain
    };
    let alt = MouseModifiers { alt: true, ..plain };
    assert_eq!(key_bytes("up", plain, true).unwrap(), b"\x1bOA");
    assert_eq!(key_bytes("left", control, true).unwrap(), b"\x1b[1;5D");
    assert_eq!(key_bytes("f5", alt, false).unwrap(), b"\x1b[15;3~");
    assert_eq!(key_bytes("f1", plain, false).unwrap(), b"\x1bOP");
    assert_eq!(key_bytes("space", control, false).unwrap(), vec![0]);
    assert_eq!(key_bytes("c", control, false).unwrap(), vec![3]);
    assert_eq!(key_bytes("?", control, false).unwrap(), vec![127]);
    assert_eq!(key_bytes("b", alt, false).unwrap(), b"\x1bb");
    assert!(key_bytes("你", plain, false).is_none());
}
#[test]
fn selection_preserves_wide_characters_reverse_drag_and_soft_wrap() {
    let mut parser = vt100::Parser::new(4, 8, 10);
    parser.process("abc你好XYZ\r\nnext".as_bytes());
    let selection = Selection::at(
        parser.screen(),
        CellPoint { row: 1, col: 2 },
        CellPoint { row: 0, col: 4 },
    );
    assert_eq!(selection.text(&mut parser), "你好XYZ");
    assert!(selection.contains(parser.screen(), 0, 3));
    let word = Selection::word(parser.screen(), CellPoint { row: 0, col: 4 });
    assert_eq!(word.text(&mut parser), "abc你好X");
}
#[test]
fn a_selection_keeps_its_text_as_output_and_the_view_scroll() {
    let mut parser = vt100::Parser::new(3, 10, 100);
    parser.process(b"one\r\ntwo\r\nthree");
    // "two" to "three"; three more lines push them into the scrollback.
    let selection = Selection::at(
        parser.screen(),
        CellPoint { row: 1, col: 0 },
        CellPoint { row: 2, col: 5 },
    );
    parser.process(b"\r\nfour\r\nfive\r\nsix");
    assert_eq!(selection.text(&mut parser), "two\nthree");
    assert_eq!(parser.screen().scrollback(), 0, "the view stays live");
    assert!(!selection.contains(parser.screen(), 0, 0));
    // Scrolled back, the view shows it where it now is.
    parser.set_scrollback(3);
    assert!(selection.contains(parser.screen(), 1, 0));
    assert!(selection.contains(parser.screen(), 2, 4));
    assert!(!selection.contains(parser.screen(), 0, 0));
    // Begun in the scrollback, a selection runs on into the live screen.
    let anchor = Place::of(parser.screen(), CellPoint { row: 2, col: 0 });
    parser.set_scrollback(0);
    let head = Place::of(parser.screen(), CellPoint { row: 2, col: 3 });
    let across = Selection { anchor, head };
    assert_eq!(across.text(&mut parser), "three\nfour\nfive\nsix");
    assert!(across.alive(parser.screen(), 3));
    // Once its rows leave the scrollback, nothing of it is left.
    let mut small = vt100::Parser::new(2, 10, 1);
    small.process(b"a\r\nb");
    let gone = Selection::at(
        small.screen(),
        CellPoint { row: 0, col: 0 },
        CellPoint { row: 0, col: 1 },
    );
    small.process(b"\r\nc\r\nd\r\ne");
    assert!(!gone.alive(small.screen(), 1));
    assert_eq!(gone.text(&mut small), "");
}
#[test]
fn negotiated_mouse_modes_encode_release_modifiers_and_large_coordinates() {
    let mut parser = vt100::Parser::new(24, 300, 10);
    let point = CellPoint { row: 2, col: 250 };
    assert!(
        mouse_report(
            parser.screen(),
            MouseAction::Press(0),
            point,
            MouseModifiers::default()
        )
        .is_none()
    );
    parser.process(b"\x1b[?1002h\x1b[?1006h");
    let ctrl = MouseModifiers {
        control: true,
        ..Default::default()
    };
    assert_eq!(
        mouse_report(parser.screen(), MouseAction::Press(0), point, ctrl).unwrap(),
        b"\x1b[<16;251;3M"
    );
    assert_eq!(
        mouse_report(parser.screen(), MouseAction::Release(0), point, ctrl).unwrap(),
        b"\x1b[<16;251;3m"
    );
    assert_eq!(
        mouse_report(parser.screen(), MouseAction::Move(Some(0)), point, ctrl).unwrap(),
        b"\x1b[<48;251;3M"
    );
    assert!(mouse_report(parser.screen(), MouseAction::Move(None), point, ctrl).is_none());
    parser.process(b"\x1b[?1003h");
    assert_eq!(
        mouse_report(
            parser.screen(),
            MouseAction::Move(None),
            point,
            MouseModifiers::default()
        )
        .unwrap(),
        b"\x1b[<35;251;3M"
    );
    parser.process(b"\x1b[?1006l");
    assert!(mouse_report(parser.screen(), MouseAction::Press(0), point, ctrl).is_none());
    assert_eq!(
        mouse_report(
            parser.screen(),
            MouseAction::Wheel(true),
            CellPoint::default(),
            ctrl
        )
        .unwrap(),
        vec![27, b'[', b'M', 112, 33, 33]
    );
    parser.process(b"\x1b[?1005h");
    assert!(
        std::str::from_utf8(
            &mouse_report(parser.screen(), MouseAction::Press(0), point, ctrl).unwrap()
        )
        .is_ok()
    );
}
#[test]
fn osc8_hyperlinks_open_their_web_targets_only() {
    let mut parser = vt100::Parser::new(4, 20, 0);
    parser.process(
        b"go \x1b]8;id=1;https://example.com/a;b\x1b\\\x1b[1mhere\x1b[0m\x1b]8;;\x1b\\ x\r\n\
              \x1b]8;;file:///etc/passwd\x07local\x1b]8;;\x07",
    );
    let screen = parser.screen();
    let link = link_at(screen, CellPoint { row: 0, col: 4 }).unwrap();
    assert_eq!(link.url, "https://example.com/a;b");
    assert_eq!(
        (link.start, link.end),
        (CellPoint { row: 0, col: 3 }, CellPoint { row: 0, col: 6 })
    );
    // The SGR reset inside the link kept it open; the space after it
    // is plain text.
    assert!(link_at(screen, CellPoint { row: 0, col: 7 }).is_none());
    assert!(link_at(screen, CellPoint { row: 1, col: 1 }).is_none());
}

#[test]
fn only_explicit_web_urls_are_detected_across_wrapped_rows() {
    let mut parser = vt100::Parser::new(6, 20, 0);
    parser.process(b"see (https://example.com/a).\r\nfile:///etc/passwd\r\njavascript:alert(1)");
    let link = link_at(parser.screen(), CellPoint { row: 1, col: 3 }).unwrap();
    assert_eq!(link.url, "https://example.com/a");
    // The span skips the bracket and the trailing `).`, across the wrap.
    assert_eq!(
        (link.start, link.end),
        (CellPoint { row: 0, col: 5 }, CellPoint { row: 1, col: 5 })
    );
    assert!(link.contains(0, 19) && link.contains(1, 0));
    assert!(!link.contains(0, 4) && !link.contains(1, 6));
    assert!(link_at(parser.screen(), CellPoint { row: 2, col: 5 }).is_none());
    assert!(link_at(parser.screen(), CellPoint { row: 3, col: 5 }).is_none());
}

#[test]
fn dropped_paths_are_quoted_for_the_shell_or_refused() {
    use std::path::PathBuf;
    let paths = [
        PathBuf::from("/tmp/plain-file.md"),
        PathBuf::from("/tmp/it's here.md"),
    ];
    assert_eq!(
        super::quote_paths(&paths, "/bin/zsh").unwrap(),
        "/tmp/plain-file.md '/tmp/it'\\''s here.md'"
    );
    assert_eq!(
        super::quote_paths(&paths[1..], "/opt/homebrew/bin/fish").unwrap(),
        "'/tmp/it\\'s here.md'"
    );
    assert_eq!(
        super::quote_paths(&paths[1..], "pwsh").unwrap(),
        "'/tmp/it''s here.md'"
    );
    assert_eq!(
        super::quote_paths(&[PathBuf::from("C:\\a b")], "cmd.exe").unwrap(),
        "\"C:\\a b\""
    );
    assert!(super::quote_paths(&[PathBuf::from("C:\\100%")], "cmd").is_err());
    assert!(super::quote_paths(&[PathBuf::from("/tmp/a\nb")], "bash").is_err());
    assert!(super::quote_paths(&paths, "claude").is_err());
}
