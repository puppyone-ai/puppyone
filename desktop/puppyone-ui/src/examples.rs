use crate::Root;
#[path = "../../../styles/board/main.rs"]
mod board;
#[path = "../../../styles/headline/main.rs"]
mod headline;
#[path = "../../../styles/metro/main.rs"]
mod metro;
#[path = "../../../styles/receipt/main.rs"]
mod receipt;
#[path = "../../../styles/wall/main.rs"]
mod wall;
pub fn roots() -> Vec<(&'static str, Root)> {
    vec![
        ("official", crate::official::root),
        ("wall", wall::view),
        ("board", board::view),
        ("metro", metro::view),
        ("receipt", receipt::view),
        ("headline", headline::view),
    ]
}
