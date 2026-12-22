//! In-process render entries. A borrowed frame is valid only during the call;
//! the author moves real GPUI elements into the returned tree, never handles to
//! the application model. `None` means unavailable or already taken.
use crate::ui::{ActivityKind, ActivityStatus};
use gpui_kit::{AnyElement, Div, IntoElement, Rgba, SharedString, Stateful};

pub type RenderRegion<T> = fn(&mut T) -> AnyElement;

#[derive(Clone, Copy)]
pub struct Inks {
    pub dark: bool,
    pub primary: Rgba,
    pub secondary: Rgba,
    pub muted: Rgba,
}

/// Only presentation goes into the author callback. The native grip retains
/// its hover, hit target, tooltip and drag handler even when the mark changes.
pub struct PaneHeaderUi {
    pub inks: Inks,
    pub ink: Rgba,
    pub active: bool,
    pub terminal: bool,
    pub compact: bool,
    pub width: f32,
    pub height: f32,
    pub gap: f32,
    pub control_gap: f32,
    pub mark_inset: f32,
    pub title: SharedString,
    pub title_view: Option<Div>,
    pub location: Option<Stateful<Div>>,
    pub actions: Option<AnyElement>,
    #[doc(hidden)]
    pub grip: Option<Box<dyn FnOnce(Option<Rgba>) -> AnyElement>>,
    #[doc(hidden)]
    pub caption: Option<Stateful<Div>>,
}
impl PaneHeaderUi {
    /// Use the standard navigation ink for brands and the pane ink for shell marks.
    pub fn mark(&mut self) -> Option<AnyElement> {
        self.grip.take().map(|make| make(None))
    }
    /// Tint the same draggable control, including monochrome provider assets.
    pub fn mark_with(&mut self, color: Rgba) -> Option<AnyElement> {
        self.grip.take().map(|make| make(Some(color)))
    }
    /// Wrap the title area, not the grip or buttons, in the OS drag region.
    pub fn caption(&mut self, content: impl IntoElement) -> Option<AnyElement> {
        use gpui_kit::ParentElement;
        self.caption
            .take()
            .map(|d| d.child(content).into_any_element())
    }
}

pub struct LauncherUi {
    pub inks: Inks,
    pub width: f32,
    pub cloud: bool,
    pub remote: bool,
    pub heading: Option<AnyElement>,
    pub location: Option<AnyElement>,
    pub composer: Option<AnyElement>,
    pub recent: Option<AnyElement>,
}

pub struct ComposerUi {
    pub inks: Inks,
    pub launcher: bool,
    pub focused: bool,
    pub can_send: bool,
    pub running: bool,
    pub attachments: Option<AnyElement>,
    pub editor: Option<AnyElement>,
    pub attach: Option<AnyElement>,
    pub visibility: Option<AnyElement>,
    pub sync: Option<AnyElement>,
    pub picker: Option<AnyElement>,
    pub primary: Option<AnyElement>,
}

pub struct ComputerTileUi {
    pub inks: Inks,
    pub name: SharedString,
    pub selected: bool,
    pub creating: bool,
    pub connecting: bool,
    pub offline: bool,
    pub running: bool,
    pub edge: f32,
    pub mark: Option<AnyElement>,
}

pub struct MachineHeaderUi {
    pub inks: Inks,
    pub name: SharedString,
    pub offline: bool,
    pub running: bool,
    pub identity: Option<AnyElement>,
    pub new_chat: Option<AnyElement>,
    pub more: Option<AnyElement>,
    pub search: Option<AnyElement>,
}

pub struct SidebarUi {
    pub inks: Inks,
    pub rail: bool,
    pub computers: Option<AnyElement>,
    pub heading: Option<AnyElement>,
    pub search: Option<AnyElement>,
    pub list: Option<AnyElement>,
    pub account: Option<AnyElement>,
}

pub struct MessageUi {
    pub streaming: bool,
    pub identity: SharedString,
    pub body: Option<AnyElement>,
    pub actions: Option<AnyElement>,
    pub copy: Option<AnyElement>,
    pub timestamp: Option<AnyElement>,
}

pub struct ActivityUi {
    pub inks: Inks,
    pub kind: ActivityKind,
    pub status: ActivityStatus,
    pub expanded: bool,
    pub expandable: bool,
    pub duration_ms: Option<f64>,
    pub icon: Option<AnyElement>,
    pub title: Option<AnyElement>,
    pub subject: Option<AnyElement>,
    pub metadata: Option<AnyElement>,
}

pub struct DrawerHeaderUi {
    pub inks: Inks,
    pub running: bool,
    pub files_selected: bool,
    pub screen_selected: bool,
    pub computer: Option<AnyElement>,
    pub files: Option<AnyElement>,
    pub screen: Option<AnyElement>,
    pub drag_area: Option<AnyElement>,
    pub more: Option<AnyElement>,
}

pub struct TerminalUi {
    pub inks: Inks,
    pub title: SharedString,
    pub status: SharedString,
    pub rows: u16,
    pub columns: u16,
    pub grid: Option<AnyElement>,
    pub new_terminal: Option<AnyElement>,
}

pub struct ChatCardUi {
    pub inks: Inks,
    pub selected: bool,
    pub unread: bool,
    pub running: bool,
    pub waiting: bool,
    pub draft: bool,
    pub ghost: bool,
    pub height: f32,
    pub title: Option<AnyElement>,
    pub mark: Option<AnyElement>,
    pub status: Option<AnyElement>,
    pub more: Option<AnyElement>,
    pub updated: Option<String>,
}

pub struct NewMachineUi {
    pub inks: Inks,
    pub booting: bool,
    pub header: Option<AnyElement>,
    pub hero: Option<AnyElement>,
    pub body: Option<AnyElement>,
}

pub type NewPanelChat = std::rc::Rc<dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App)>;

pub struct PanelUi {
    pub inks: Inks,
    pub id: SharedString,
    pub running: usize,
    pub waiting: usize,
    pub details: bool,
    pub content: Option<AnyElement>,
    pub new_chat: Option<NewPanelChat>,
}

pub struct FilesToolbarUi {
    pub inks: Inks,
    pub can_back: bool,
    pub can_forward: bool,
    pub back: Option<AnyElement>,
    pub forward: Option<AnyElement>,
    pub breadcrumb: Option<AnyElement>,
    pub search: Option<AnyElement>,
    pub switcher: Option<AnyElement>,
}

pub struct ModelRowUi {
    pub inks: Inks,
    pub label: SharedString,
    pub provider: Option<SharedString>,
    pub selected: bool,
    pub disabled: bool,
}

/// Page elements are the same bound controls and viewports used by the
/// declarative layout. No second list, terminal, editor or webview is created.
pub struct PageUi {
    pub region: crate::surface::Region,
    pub dark: bool,
    elements: Vec<(crate::surface::Slot, AnyElement)>,
}
impl PageUi {
    #[doc(hidden)]
    pub fn new(
        region: crate::surface::Region,
        dark: bool,
        elements: impl IntoIterator<Item = (crate::surface::Slot, AnyElement)>,
    ) -> Self {
        Self {
            region,
            dark,
            elements: elements.into_iter().collect(),
        }
    }
    pub fn take(&mut self, slot: crate::surface::Slot) -> Option<AnyElement> {
        let index = self.elements.iter().position(|(key, _)| *key == slot)?;
        Some(self.elements.remove(index).1)
    }
    pub fn remaining(self) -> impl Iterator<Item = AnyElement> {
        self.elements.into_iter().map(|(_, el)| el)
    }
}

/// Keep registrations independent of the top-level `Style` literal. A region
/// override must not install a dynamic root, or switch the sidebar strategy.
#[derive(Clone, Debug, Default)]
pub struct Regions {
    pub pane_header: Option<RenderRegion<PaneHeaderUi>>,
    pub launcher: Option<RenderRegion<LauncherUi>>,
    pub composer: Option<RenderRegion<ComposerUi>>,
    pub computer_tile: Option<RenderRegion<ComputerTileUi>>,
    pub machine_header: Option<RenderRegion<MachineHeaderUi>>,
    pub sidebar: Option<RenderRegion<SidebarUi>>,
    pub user_message: Option<RenderRegion<MessageUi>>,
    pub assistant_message: Option<RenderRegion<MessageUi>>,
    pub activity: Option<RenderRegion<ActivityUi>>,
    pub drawer_header: Option<RenderRegion<DrawerHeaderUi>>,
    pub terminal: Option<RenderRegion<TerminalUi>>,
    pub chat_card: Option<RenderRegion<ChatCardUi>>,
    pub new_machine: Option<RenderRegion<NewMachineUi>>,
    pub panel: Option<RenderRegion<PanelUi>>,
    pub files_toolbar: Option<RenderRegion<FilesToolbarUi>>,
    pub model_row: Option<RenderRegion<ModelRowUi>>,
    pub git: Option<RenderRegion<PageUi>>,
    pub history: Option<RenderRegion<PageUi>>,
    pub session_history: Option<RenderRegion<PageUi>>,
    pub host_tools: Option<RenderRegion<PageUi>>,
    pub browser: Option<RenderRegion<PageUi>>,
    pub preview: Option<RenderRegion<PageUi>>,
    pub screen: Option<RenderRegion<PageUi>>,
}
