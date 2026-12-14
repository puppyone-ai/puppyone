use super::*;
use core::prelude::v1::test;
const LIGHT: DefaultColors = DefaultColors {
    foreground: [109, 102, 93],
    background: [251, 250, 247],
};
#[test]
fn every_query_encoding_survives_each_chunk_boundary_and_color_updates() {
    for (sequence, slot) in QUERIES {
        for split in 0..=sequence.len() {
            let mut responder = Responder::new(LIGHT);
            let mut first = b"before".to_vec();
            first.extend_from_slice(&sequence[..split]);
            let mut second = sequence[split..].to_vec();
            second.extend_from_slice(b"after");
            let a = responder.process(&first);
            let b = responder.process(&second);
            assert_eq!([a.output, b.output].concat(), b"beforeafter");
            let expected = if slot == 10 {
                b"\x1b]10;rgb:6d6d/6666/5d5d\x1b\\".to_vec()
            } else {
                b"\x1b]11;rgb:fbfb/fafa/f7f7\x1b\\".to_vec()
            };
            assert_eq!([a.replies, b.replies].concat(), vec![expected]);
            assert!(responder.flush().is_empty());
        }
    }
    let mut responder = Responder::new(LIGHT);
    assert!(responder.process(b"\x1b]10;").replies.is_empty());
    responder.update(DefaultColors {
        foreground: [209, 206, 198],
        background: [22, 20, 19],
    });
    assert_eq!(
        responder.process(b"?\x1b\\\x1b]11;?\x1b\\").replies,
        [
            b"\x1b]10;rgb:d1d1/cece/c6c6\x1b\\".to_vec(),
            b"\x1b]11;rgb:1616/1414/1313\x1b\\".to_vec()
        ]
    );
}
#[test]
fn partial_queries_flush_once_and_unrelated_output_is_preserved_byte_for_byte() {
    let mut responder = Responder::new(LIGHT);
    let bytes = b"\xff\x1b]52;c;?\x07\x1b]110;?\x07\x1b[?1049h\xe4\xb8\xad";
    let result = responder.process(bytes);
    assert_eq!(result.output, bytes);
    assert!(result.replies.is_empty());
    assert_eq!(responder.process(b"tail\x1b]11;").output, b"tail");
    assert_eq!(responder.flush(), b"\x1b]11;");
    assert!(responder.flush().is_empty());
    assert_eq!(responder.process(b"x").output, b"x");
}
