use crate::Root;
#[path = "../compositions/board/main.rs"]
mod board;
#[path = "../compositions/headline/main.rs"]
mod headline;
#[path = "../compositions/metro/main.rs"]
mod metro;
#[path = "../compositions/receipt/main.rs"]
mod receipt;
#[path = "../compositions/wall/main.rs"]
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
