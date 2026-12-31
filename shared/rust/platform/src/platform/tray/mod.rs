//! One native status item for the desktop process. The OS callbacks only
//! enqueue commands. They must never re-enter the application's UI context.
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::Tray;
#[cfg(any(target_os = "macos", windows))]
mod mark;
#[cfg(windows)]
mod win32;
#[cfg(windows)]
pub use win32::Tray;
use std::sync::Arc;

// Keep the application in its ordinary window lifecycle on platforms
// without a native tray. Never claim installation succeeded on these hosts.
#[cfg(not(any(target_os = "macos", windows)))]
pub struct Tray;

#[cfg(not(any(target_os = "macos", windows)))]
impl Tray {
    pub fn install(_: &Menu, _: async_channel::Sender<Action>) -> Option<Self> {
        None
    }

    pub fn update(&mut self, _: &Menu) {}
}

/// What a row asks for. Chats and devices are named by their own keys, never
/// by a position in the menu: the list may change while the menu is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Open,
    NewChat,
    Settings,
    Pause(bool),
    Chat(String),
    Device(String, DeviceAction),
    Phone,
    Quit,
    StopAndQuit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceAction {
    NewChat,
    Screen,
    Files,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Glyph {
    /// An SF Symbol. Windows menus have no pictures.
    Symbol(&'static str),
    /// Square artwork. `ink`: it has one colour, so it takes the menu's own.
    Picture { png: Arc<[u8]>, ink: bool },
}

/// What choosing a row does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Then {
    /// The row is dimmed.
    Nothing,
    Do(Action),
    Open(Vec<Row>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub title: String,
    /// A second, quieter line.
    pub detail: Option<String>,
    pub glyph: Option<Glyph>,
    /// The key that chooses it with ⌘ while the menu is open.
    pub key: Option<&'static str>,
    /// Takes the place of the row above while ⌥ is held. Both have one `key`.
    /// Windows shows it as a row of its own.
    pub alternate: bool,
    pub then: Then,
}

impl Item {
    pub fn new(title: impl Into<String>, then: Then) -> Self {
        Self {
            title: title.into(),
            detail: None,
            glyph: None,
            key: None,
            alternate: false,
            then,
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn symbol(mut self, name: &'static str) -> Self {
        self.glyph = Some(Glyph::Symbol(name));
        self
    }

    pub fn glyph(mut self, glyph: Option<Glyph>) -> Self {
        self.glyph = glyph;
        self
    }

    pub fn key(mut self, key: &'static str) -> Self {
        self.key = Some(key);
        self
    }

    pub fn alternate(mut self) -> Self {
        self.alternate = true;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Separator,
    /// Starts a group. Where the system has no headings a line stands above it.
    Heading(String),
    Item(Item),
}

impl From<Item> for Row {
    fn from(item: Item) -> Self {
        Self::Item(item)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Menu {
    pub tooltip: String,
    /// How many chats want the user. The number stands beside the icon.
    pub count: usize,
    /// Paused or disconnected: the icon is dimmed.
    pub away: bool,
    pub rows: Vec<Row>,
}

/// The number beside the icon. Nothing new shows nothing.
pub fn count_label(count: usize) -> String {
    match count {
        0 => String::new(),
        1..=99 => count.to_string(),
        _ => "99+".into(),
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/unit/po_platform/tray.rs"]
mod unit_tests;
