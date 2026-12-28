//! Consume startup OSC 10/11 queries before publishing terminal output. Carry
//! only a possible query prefix, so split chunks do not become visible text.
use super::environment::DefaultColors;
const QUERIES: [(&[u8], u8); 8] = [
    (b"\x1b]10;?\x1b\\", 10),
    (b"\x1b]10;?\x07", 10),
    (b"\x1b]11;?\x1b\\", 11),
    (b"\x1b]11;?\x07", 11),
    (b"\xc2\x9d10;?\xc2\x9c", 10),
    (b"\xc2\x9d11;?\xc2\x9c", 11),
    (b"\x9d10;?\x9c", 10),
    (b"\x9d11;?\x9c", 11),
];
pub struct Handled {
    pub output: Vec<u8>,
    pub replies: Vec<Vec<u8>>,
}
pub struct Responder {
    colors: DefaultColors,
    carry: Vec<u8>,
}
impl Responder {
    pub fn new(colors: DefaultColors) -> Self {
        Self {
            colors,
            carry: vec![],
        }
    }
    pub fn update(&mut self, colors: DefaultColors) {
        self.colors = colors;
    }
    pub fn process(&mut self, bytes: &[u8]) -> Handled {
        let mut source = std::mem::take(&mut self.carry);
        source.extend_from_slice(bytes);
        let mut result = Handled {
            output: Vec::with_capacity(source.len()),
            replies: vec![],
        };
        let mut cursor = 0;
        while cursor < source.len() {
            let remaining = &source[cursor..];
            if let Some((sequence, slot)) = QUERIES
                .iter()
                .find(|(sequence, _)| remaining.starts_with(sequence))
            {
                let channels = if *slot == 10 {
                    self.colors.foreground
                } else {
                    self.colors.background
                };
                let value = channels.map(|c| format!("{c:02x}{c:02x}")).join("/");
                result
                    .replies
                    .push(format!("\x1b]{slot};rgb:{value}\x1b\\").into_bytes());
                cursor += sequence.len();
            } else if QUERIES
                .iter()
                .any(|(sequence, _)| sequence.starts_with(remaining))
            {
                self.carry.extend_from_slice(remaining);
                break;
            } else {
                result.output.push(source[cursor]);
                cursor += 1;
            }
        }
        result
    }
    pub fn flush(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.carry)
    }
}
#[cfg(test)]
#[path = "../../../../../../tests/regression/terminal/unit/po_platform/terminal/colors.rs"]
mod unit_tests;
