#[path = "chat/composer.rs"]
mod dock;
#[path = "chat/layout.rs"]
mod layout;
#[path = "../../../../styles/default/main.rs"]
mod root_view;
mod theme;
#[path = "../../../../styles/default/chat/turn.rs"]
mod turn_view;
pub use dock::view as composer;
pub use layout::view as chat;
pub use root_view::{panes, view as root};
pub use theme::theme;
pub use turn_view::view as turn;
