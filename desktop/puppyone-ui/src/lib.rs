//! Public, portable Rust view functions. No GPUI entities or host handles cross this boundary.
extern crate self as puppyone_ui;
use serde::{Deserialize, Serialize};
mod colors;
pub use colors::Colors;
mod activity;
pub use activity::*;
mod validate;
mod view;
pub use view::*;
pub mod examples;
pub mod official;
pub mod prelude {
    pub use crate::{
        Action, Activity, ActivityKind, ActivityStatus, Appearance, Colors, LaneColors, SessionId,
        State, Theme, Turn, Ui, View, column, div, drop_shadow, official, polyline, px, rgb, rgba,
        row, text,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub struct SessionId(pub u64);
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum State {
    Running,
    Waiting,
    Unread,
    Idle,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    id: SessionId,
    title: String,
    group: String,
    state: State,
}
impl Session {
    pub fn new(id: u64, title: &str, group: &str, state: State) -> Self {
        Self {
            id: SessionId(id),
            title: title.chars().take(128).collect(),
            group: group.chars().take(64).collect(),
            state,
        }
    }
    pub fn id(&self) -> SessionId {
        self.id
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn project(&self) -> &str {
        &self.group
    }
    pub fn state(&self) -> State {
        self.state
    }
    pub fn is_running(&self) -> bool {
        self.state == State::Running
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    #[serde(default)]
    pub local: u64,
    /// Window-local presentation state, independent of the current machine.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub window_local: u64,
    pub sessions: Vec<Session>,
    pub active: Option<SessionId>,
    pub dark: bool,
    pub width: u16,
    pub height: u16,
    pub sidebar: bool,
    pub drawer: bool,
    #[serde(default)]
    pub colors: Colors,
    pub canvas: u32,
    pub accent: u32,
}
fn is_zero(bits: &u64) -> bool {
    *bits == 0
}
impl Default for Input {
    fn default() -> Self {
        Self {
            local: 0,
            window_local: 0,
            sessions: vec![],
            active: None,
            dark: false,
            width: 1280,
            height: 800,
            sidebar: true,
            drawer: false,
            colors: Colors::default(),
            canvas: 0xf7f7f7ff,
            accent: 0x4565eeff,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Action {
    OpenChat(SessionId),
    Toggle(u8),
    WindowToggle(u8),
}
pub struct Actions;
impl Actions {
    pub fn toggle(&self, index: u8) -> Action {
        Action::Toggle(index)
    }
    /// Toggle a bit for this window and appearance, across machine changes.
    pub fn window_toggle(&self, index: u8) -> Action {
        Action::WindowToggle(index)
    }
    pub fn open_chat(&self, id: SessionId) -> Action {
        Action::OpenChat(id)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub canvas: u32,
    pub accent: u32,
    pub user_bubble: Option<u32>,
}
pub struct Appearance {
    pub dark: bool,
    pub canvas: u32,
    pub accent: u32,
}
impl Appearance {
    pub fn is_dark(&self) -> bool {
        self.dark
    }
}
/// Per-turn layout prototype. The native list supplies a fresh row identity at mount.
#[derive(Clone, Copy)]
pub struct Turn(());
impl Turn {
    pub fn id(&self) -> Self {
        *self
    }
}
pub type Root = fn(&Ui) -> View;
#[derive(Clone, Copy)]
pub struct Overrides {
    pub root: Root,
    pub chat: fn(&Ui, SessionId) -> View,
    pub composer: fn(&Ui, SessionId) -> View,
    pub turn: fn(&Ui, Turn) -> View,
    pub theme: fn(&Appearance) -> Theme,
}
impl Default for Overrides {
    fn default() -> Self {
        Self {
            root: official::root,
            chat: official::chat,
            composer: official::composer,
            turn: official::turn,
            theme: official::theme,
        }
    }
}
pub struct Ui<'a> {
    input: &'a Input,
    overrides: Overrides,
    theme: Theme,
}
impl Ui<'_> {
    pub fn toggled(&self, n: u8) -> bool {
        n < 64 && (self.input.local & (1u64 << n)) != 0
    }
    pub fn window_toggled(&self, n: u8) -> bool {
        n < 64 && (self.input.window_local & (1u64 << n)) != 0
    }
    pub fn sessions(&self) -> impl Iterator<Item = &Session> {
        self.input.sessions.iter()
    }
    pub fn active_chat_id(&self) -> Option<SessionId> {
        self.input.active
    }
    pub fn actions(&self) -> Actions {
        Actions
    }
    /// The active theme.rs after inheritance and light/dark resolution.
    pub fn colors(&self) -> &Colors {
        &self.input.colors
    }
    pub fn theme(&self) -> Theme {
        self.theme
    }
    pub fn is_dark(&self) -> bool {
        self.input.dark
    }
    pub fn width(&self) -> f32 {
        self.input.width as f32
    }
    pub fn height(&self) -> f32 {
        self.input.height as f32
    }
    pub fn sidebar_open(&self) -> bool {
        self.input.sidebar
    }
    pub fn drawer_open(&self) -> bool {
        self.input.drawer
    }
    pub fn session_icon(&self, id: SessionId) -> View {
        Kind::SessionIcon(id).view()
    }
    pub fn session_agent(&self, id: SessionId) -> View {
        Kind::SessionAgent(id).view()
    }
    pub fn session_age(&self, id: SessionId) -> View {
        Kind::SessionAge(id).view()
    }
    pub fn computer_name(&self) -> View {
        Kind::ComputerName.view()
    }
    pub fn sidebar(&self) -> View {
        Kind::Sidebar.view()
    }
    pub fn workbench(&self) -> View {
        Kind::Workbench.view()
    }
    /// Mount a panel declared by this appearance anywhere in the root.
    /// Each name can occur once. Removing the mount releases its contents.
    pub fn panel(&self, name: impl Into<String>) -> View {
        Kind::Panel(name.into()).view()
    }
    pub fn context_drawer(&self) -> View {
        Kind::Drawer.view()
    }
    pub fn chat(&self, id: SessionId) -> View {
        Kind::Chat(id).view()
    }
    pub fn chat_stream(&self, _: SessionId) -> View {
        Kind::Stream.view()
    }
    pub fn task_bar(&self, _: SessionId) -> View {
        Kind::TaskBar.view()
    }
    pub fn status_region(&self, _: SessionId) -> View {
        Kind::Status.view()
    }
    pub fn composer(&self, id: SessionId) -> View {
        (self.overrides.composer)(self, id)
    }
    pub fn user_message(&self, _: Turn) -> View {
        Kind::User.view()
    }
    pub fn assistant_message(&self, _: Turn) -> View {
        Kind::Assistant.view()
    }
    pub fn activity(&self, _: Turn) -> View {
        Kind::Activity.view()
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    pub root: View,
    pub chat: View,
    pub turn: View,
    pub theme: Theme,
}
impl Scene {
    pub fn render(input: &Input, overrides: Overrides) -> Self {
        let theme = (overrides.theme)(&Appearance {
            dark: input.dark,
            canvas: input.canvas,
            accent: input.accent,
        });
        let cx = Ui {
            input,
            overrides,
            theme,
        };
        Self {
            root: (overrides.root)(&cx),
            chat: (overrides.chat)(&cx, input.active.unwrap_or(SessionId(0))),
            turn: (overrides.turn)(&cx, Turn(())),
            theme,
        }
    }
}
// The worker creates a new bounded instance per evaluation. Linear memory dies
// with the instance. No imports, clock, filesystem or callbacks are needed.
#[cfg(target_arch = "wasm32")]
#[macro_export]
macro_rules! export_views {
    ($overrides:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn puppyone_colors_v1() {}
        #[unsafe(no_mangle)]
        pub extern "C" fn alloc(n: u32) -> u32 {
            vec![0u8; n as usize].leak().as_mut_ptr() as u32
        }
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn render(ptr: u32, n: u32) -> u64 {
            let buf = unsafe { std::slice::from_raw_parts(ptr as *const u8, n as usize) };
            let output = $crate::render_bytes(buf, $overrides).leak();
            (output.as_ptr() as u64) << 32 | output.len() as u64
        }
    };
}
#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub fn render_bytes(input: &[u8], f: Overrides) -> Vec<u8> {
    let scene = Scene::render(&serde_json::from_slice(input).unwrap(), f);
    serde_json::to_vec(&scene).unwrap()
}

/// Portable identifier shared by appearance packages and panel mounts.
pub fn valid_id(id: &str) -> bool {
    (1..=48).contains(&id.len())
        && id.as_bytes()[0].is_ascii_lowercase()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}
