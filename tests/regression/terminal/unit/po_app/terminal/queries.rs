use super::*;
#[test]
fn split_queries_and_clipboard_are_handled_safely() {
    let mut q = Queries::default();
    let mut screen = vt100::Parser::new(24, 80, 100);
    screen.process(b"hello");
    assert!(q.process(b"\x1b[", screen.screen()).is_empty());
    assert_eq!(
        q.process(b"6n", screen.screen()),
        vec![b"\x1b[1;6R".to_vec()]
    );
    assert_eq!(
        q.process(b"\x1b[18t", screen.screen()),
        vec![b"\x1b[8;24;80t".to_vec()]
    );
    assert!(q.process(b"\x1b]52;c;?\x07", screen.screen()).is_empty());
}
