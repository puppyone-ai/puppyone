use super::*;
use core::prelude::v1::test;

#[test]
fn frames_lines_across_chunks_and_bounds_them() {
    let mut framer = JsonlFramer::new(8);
    let lines = |frames: Vec<Framed>| -> Vec<String> {
        frames
            .into_iter()
            .map(|f| match f {
                Framed::Line(l) => l,
                Framed::Overflow => "!".into(),
            })
            .collect()
    };
    assert_eq!(lines(framer.push(b"ab")), Vec::<String>::new());
    assert_eq!(lines(framer.push(b"c\r\n\n d\n")), ["abc", " d"]);
    assert_eq!(lines(framer.push(b"123456789")), ["!"]);
    assert_eq!(lines(framer.push(b"ok\n")), ["ok"]);
}
