//! Native GPUI authoring, with a bounded data-only representation at the app boundary.
use crate::{
    author::{DESIGN_REM, pixels},
    package::{WALLPAPER, valid_id},
    paint::Paint,
};
use gpui_kit::{DefiniteLength, FlexDirection, Pixels, StyleRefinement, Styled};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Region {
    Workbench,
    Pane,
    PaneHeader,
    Launcher,
    NewMachine,
    SessionMenu,
    SessionHistory,
    Layout,
    Composer,
    UserMessage,
    AssistantMessage,
    Activity,
    Markdown,
    Panel,
    ChatCard,
    /// One computer in the sidebar's top row (grid or rail).
    ComputerTile,
    Terminal,
    TerminalTheme,
    Drawer,
    Files,
    FileCard,
    FileTree,
    FileState,
    FileMarkdown,
    Preview,
    Screen,
    ScreenActivation,
    Browser,
    Git,
    History,
    Record,
    ComputerSettings,
    // The native template ABI predates the product role rename.
    #[serde(rename = "host_tools", alias = "computer_tools")]
    ComputerTools,
}

impl Region {
    pub fn area(self) -> &'static str {
        match self {
            Self::Workbench | Self::Pane | Self::PaneHeader | Self::Launcher | Self::NewMachine => {
                "agent_bench"
            }
            Self::Panel => "panels",
            Self::ChatCard | Self::ComputerTile => "agent_sidebar",
            Self::Terminal | Self::TerminalTheme => "terminal",
            Self::Drawer => "context_drawer",
            Self::Files
            | Self::FileCard
            | Self::FileTree
            | Self::FileState
            | Self::FileMarkdown
            | Self::Preview => "context_drawer/files",
            Self::Screen | Self::ScreenActivation => "context_drawer/screen",
            Self::Browser => "context_drawer/browser",
            Self::Git | Self::History | Self::Record => "context_drawer/history",
            Self::ComputerSettings => "context_drawer/settings",
            Self::ComputerTools => "context_drawer/host_tools",
            _ => "chat",
        }
    }
    pub fn from_source(area: &str, id: &str) -> Result<Self, String> {
        use Region::*;
        let region = match (area, id) {
            ("agent_sidebar/components", "chat_card") => ChatCard,
            ("agent_sidebar/components", "computer_tile") => ComputerTile,
            ("terminal", "layout") => Terminal,
            ("terminal", "theme") => TerminalTheme,
            ("context_drawer", "layout") => Drawer,
            // Flat v2 author paths remain valid. The manifest keys never changed.
            ("context_drawer", "files") | ("context_drawer/files", "layout") => Files,
            ("context_drawer", "file_card") | ("context_drawer/files", "card") => FileCard,
            ("context_drawer/files", "tree") => FileTree,
            ("context_drawer/files", "state") => FileState,
            ("context_drawer/files", "preview") => Preview,
            ("context_drawer/files", "markdown") => FileMarkdown,
            ("context_drawer/screen", "layout") => Screen,
            ("context_drawer/screen", "activation") => ScreenActivation,
            ("context_drawer/browser", "layout") => Browser,
            ("context_drawer/history", "git") => Git,
            ("context_drawer/history", "layout") => History,
            ("context_drawer/history", "record") => Record,
            ("context_drawer/settings", "layout") => ComputerSettings,
            ("context_drawer/host_tools", "layout") => ComputerTools,
            ("panels", name) if valid_id(name) => Panel,
            ("agent_bench", "workbench") => Workbench,
            ("agent_bench", "pane") => Pane,
            ("agent_bench", "pane_header") => PaneHeader,
            ("agent_bench", "launcher") => Launcher,
            ("agent_bench", "new_machine") => NewMachine,
            ("chat", "session_menu") => SessionMenu,
            ("chat", "history") => SessionHistory,
            ("chat", "layout") => Layout,
            ("chat", "composer") => Composer,
            ("chat", "user_message") => UserMessage,
            ("chat", "assistant_message") => AssistantMessage,
            ("chat", "activity") => Activity,
            ("chat", "markdown") => Markdown,
            _ => return Err(format!("unknown template: {area}/{id}")),
        };
        Ok(region)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    Column,
    Row,
    Text,
    Portrait,
    Greeting,
    Wallpaper,
    WebView,
    Clock,
    RunningCount,
    WaitingCount,
    ToggleDetails,
    Details,
    NewChat,
    PaneTree,
    PaneHeader,
    PaneContent,
    SplitRight,
    SplitDown,
    Close,
    LauncherBody,
    TaskBar,
    StatusRegion,
    Transcript,
    Dock,
    EmptyState,
    Editor,
    Attachments,
    Leading,
    Picker,
    Primary,
    Spacer,
    Identity,
    Body,
    Indicator,
    Actions,
    ActivityBody,
    CodeBlock,
    CodeLanguage,
    Table,
    Quote,
    Heading,
    Paragraph,
    Attach,
    Visibility,
    Sync,
    AgentIcon,
    CardTitle,
    Subtitle,
    Running,
    Unread,
    Timestamp,
    More,
    CardBody,
    TerminalGrid,
    TerminalTitle,
    ShellIcon,
    TerminalStatus,
    NewTerminal,
    Dimensions,
    ComputerIcon,
    ComputerName,
    Online,
    FilesButton,
    ScreenButton,
    HistoryButton,
    SettingsButton,
    Collapse,
    ActiveSurface,
    DrawerHeader,
    FileViewport,
    FilesToolbar,
    Back,
    Forward,
    Breadcrumb,
    Search,
    ViewSwitcher,
    FileIcon,
    FileName,
    FileInfo,
    FileItemBody,
    Avatar,
    Copy,
    ActivityIcon,
    ActivityTitle,
    ActivitySummary,
    ActivityDuration,
    Expand,
    ActivityStatus,
    TreeIndent,
    NoticeBody,
    NoticeAction,
    NoticeIcon,
    NoticeTitle,
    NoticeDetail,
    NoticeError,
    SaveStatus,
    EditorViewport,
    ScreenViewport,
    ConnectionStatus,
    ControlButton,
    Screenshot,
    DisplayOptions,
    PowerButton,
    StatusLed,
    ScreenExpand,
    Reconnect,
    UrlLabel,
    Reload,
    OpenExternal,
    BrowserViewport,
    GitToolbar,
    ChangesViewport,
    HistoryToolbar,
    HistoryViewport,
    HistoryFooter,
    RecordTitle,
    RecordMeta,
    RecordStatus,
    MachineHeader,
    MachineHero,
    MachineBody,
    ProviderRail,
    ProviderButton,
    ConversationRow,
    ComputerDetails,
    AppearanceSettings,
    FilePreferences,
    ComputerActions,
    DeleteComputer,
    ToolTabs,
    ToolLauncher,
    ToolViewport,
    NativeBody,
}

mod controls;
pub use crate::paint::drop_shadow;
pub use controls::{
    ButtonColors, CursorShape, PlaceButton, PlaceFill, TerminalOptions, TitleColor,
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metrics {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_button: Option<PlaceButton>,
    /// Keep each host-provided activity step visible in the summary.
    #[serde(default, skip_serializing_if = "crate::paint::is_default")]
    pub show_steps: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu_height: Option<u16>,
    pub width: Option<u16>,
    pub gutter: Option<u8>,
    /// Zero means the available width. None follows the transcript.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composer_width: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_left: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<TerminalOptions>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub slot: Slot,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
    #[serde(default, skip_serializing_if = "crate::paint::is_default")]
    pub paint: Paint,
    #[serde(default, skip_serializing_if = "crate::paint::is_default")]
    pub gap: Option<u8>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
    #[serde(default, skip_serializing_if = "crate::paint::is_default")]
    pub states: ButtonColors,
}
impl Slot {
    fn accepts_text(self, region: Region) -> bool {
        use Slot::*;
        matches!(
            self,
            ConversationRow
                | Text
                | Greeting
                | Clock
                | RunningCount
                | WaitingCount
                | Identity
                | Indicator
                | Quote
                | Heading
                | Paragraph
        ) || (region == Region::FileMarkdown && matches!(self, CodeBlock | Table))
    }
}

impl Node {
    pub fn gap_px(&self) -> u8 {
        self.gap.unwrap_or_default()
    }
    pub fn find(&self, slot: Slot) -> Option<&Self> {
        if self.slot == slot {
            Some(self)
        } else {
            self.children.iter().find_map(|n| n.find(slot))
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub root: Node,
    #[serde(default, skip_serializing_if = "crate::paint::is_default")]
    pub metrics: Metrics,
}
impl Layout {
    /// Resolve only matching semantic slots. Never merge children by position:
    /// a user can move the toolbar or replace a native card with a custom tree.
    /// Validate the composite too, before sizing a native control from it.
    pub fn inherit(&mut self, base: &Layout, region: Region) -> Result<(), String> {
        use Slot::*;
        fn merge(node: &mut Node, base: &Node) {
            node.paint.inherit_frame(&base.paint);
            node.gap = node.gap.or(base.gap);
        }
        if region == Region::Launcher && self.metrics.place_button.is_none() {
            self.metrics.place_button = base.metrics.place_button;
        }
        if region == Region::SessionMenu {
            self.metrics.menu_height = self.metrics.menu_height.or(base.metrics.menu_height);
        }
        if matches!(
            region,
            Region::Layout | Region::NewMachine | Region::SessionMenu
        ) {
            self.metrics.width = self.metrics.width.or(base.metrics.width);
            self.metrics.gutter = self.metrics.gutter.or(base.metrics.gutter);
        }
        let root = &base.root;
        let same_card = match region {
            Region::ChatCard => self.root.find(CardBody).is_some(),
            Region::FileCard => self.root.find(FileItemBody).is_some(),
            _ => true,
        };
        if same_card {
            merge(&mut self.root, root);
            if region == Region::ChatCard {
                self.root.states.title = self.root.states.title.or(root.states.title);
            }
        }
        fn inherit_children(node: &mut Node, root: &Node, region: Region) {
            for child in &mut node.children {
                let reference = match child.slot {
                    Row if region == Region::Composer && child.find(Picker).is_some() => root
                        .children
                        .iter()
                        .find(|n| n.slot == Row && n.find(Picker).is_some()),
                    Row | Column | Text | Spacer => None,
                    _ => root.find(child.slot),
                };
                if let Some(base) = reference {
                    merge(child, base);
                    if matches!(region, Region::SessionHistory | Region::SessionMenu) {
                        child.paint.inherit_size(&base.paint);
                    }
                }
                inherit_children(child, root, region);
            }
        }
        inherit_children(&mut self.root, root, region);
        self.validate(region)
    }

    pub fn wallpaper(&self) -> bool {
        self.root.find(Slot::Wallpaper).is_some()
    }
    pub fn validate(&self, region: Region) -> Result<(), String> {
        use Slot::*;
        if let Some(button) = self.metrics.place_button
            && (region != Region::Launcher || !button.valid())
        {
            return Err("invalid launcher place button".into());
        }
        if self.metrics.show_steps && region != Region::Activity {
            return Err("show_steps is only supported on activity".into());
        }
        if region == Region::TerminalTheme {
            return self.validate_theme();
        }
        if self.metrics.menu_height.is_some() && region != Region::SessionMenu {
            return Err("menu_height belongs to the session menu".into());
        }
        if self.metrics.terminal.is_some()
            || self.root.slot != Column
                && !(self.root.slot == Row
                    && matches!(
                        region,
                        Region::FileCard
                            | Region::FileTree
                            | Region::FileState
                            | Region::Preview
                            | Region::Screen
                            | Region::ScreenActivation
                            | Region::Browser
                            | Region::Git
                            | Region::History
                            | Region::Record
                            | Region::ComputerSettings
                            | Region::ComputerTools
                            | Region::ChatCard
                            | Region::Drawer
                            | Region::Files
                            | Region::Terminal
                    ))
            || self.metrics.width.is_some_and(|w| match region {
                Region::NewMachine => !(360..=720).contains(&w),
                Region::SessionMenu => !(260..=560).contains(&w),
                _ => !(400..=1440).contains(&w),
            })
            || (region != Region::Layout
                && (self.metrics.composer_width.is_some() || self.metrics.user_left.is_some()))
            || self
                .metrics
                .composer_width
                .is_some_and(|w| w != 0 && !(200..=4096).contains(&w))
            || match region {
                Region::Launcher => self.metrics.width.is_some() || self.metrics.gutter.is_some(),
                Region::NewMachine => self.metrics.gutter.is_some(),
                Region::SessionMenu => {
                    self.metrics.gutter.is_some()
                        || self
                            .metrics
                            .menu_height
                            .is_some_and(|h| !(260..=640).contains(&h))
                }
                Region::Layout => self.metrics.gutter.is_some_and(|g| g > 40),
                // Leave room for the block drag handle and editable table controls.
                Region::FileMarkdown => {
                    self.metrics.gutter.is_some_and(|g| !(24..=64).contains(&g))
                }
                Region::Activity => {
                    self.metrics
                        != Metrics {
                            show_steps: self.metrics.show_steps,
                            ..Default::default()
                        }
                }
                _ => self.metrics != Metrics::default(),
            }
        {
            return Err("invalid template root or column metrics".into());
        }
        let mut count = 0;
        let mut leaves = Vec::new();
        self.root.validate(region, 0, &mut count, &mut leaves)?;
        let has = |s| leaves.contains(&s);
        let once = |s| leaves.iter().filter(|&&v| v == s).count() == 1;
        let exact =
            |required: &[Slot]| leaves.len() == required.len() && required.iter().all(|&s| once(s));
        if has(Wallpaper) && !once(Wallpaper) {
            return Err("one background per surface".into());
        }
        let slots: Vec<_> = leaves
            .iter()
            .copied()
            .filter(|s| !matches!(s, Wallpaper | Text))
            .collect();
        let valid = match region {
            Region::Panel => {
                count <= 96
                    && leaves.iter().all(|s| {
                        matches!(
                            s,
                            Text | Wallpaper
                                | WebView
                                | Clock
                                | RunningCount
                                | WaitingCount
                                | NewChat
                                | ToggleDetails
                        )
                    })
                    && (!has(WebView) || once(WebView))
                    && (!has(ToggleDetails) || once(ToggleDetails))
                    && (self.root.find(Details).is_some() == has(ToggleDetails))
                    && (!has(NewChat) || once(NewChat))
            }
            Region::Workbench => slots == [PaneTree],
            Region::Pane => slots == [PaneHeader, PaneContent],
            Region::PaneHeader => exact(&[SplitRight, SplitDown, Close]),
            Region::Launcher => matches!(
                leaves.as_slice(),
                [LauncherBody]
                    | [Text, LauncherBody]
                    | [LauncherBody, Text]
                    | [Greeting, LauncherBody]
                    | [Portrait, Greeting, LauncherBody]
            ),
            Region::Layout => {
                [TaskBar, StatusRegion, Transcript, Dock]
                    .into_iter()
                    .all(once)
                    && (!has(EmptyState) || once(EmptyState))
                    && slots.iter().all(|s| {
                        matches!(s, TaskBar | StatusRegion | Transcript | EmptyState | Dock)
                    })
            }
            Region::NewMachine | Region::SessionMenu | Region::SessionHistory => {
                self.validate_agent_controls(region, &slots)
            }
            Region::Composer => self.composer_valid(&slots),
            Region::UserMessage
            | Region::AssistantMessage
            | Region::Activity
            | Region::ChatCard
            | Region::ComputerTile
            | Region::Terminal
            | Region::Drawer
            | Region::Files
            | Region::FileCard
            | Region::FileTree
            | Region::FileState
            | Region::Preview
            | Region::Screen
            | Region::ScreenActivation
            | Region::Browser
            | Region::Git
            | Region::History
            | Region::Record
            | Region::ComputerSettings
            | Region::ComputerTools => self.parts_valid(region, &slots),
            Region::TerminalTheme => false,
            Region::FileMarkdown => self.reading_style_valid(&leaves),
            Region::Markdown => {
                !slots.is_empty()
                    && slots.iter().all(|s| {
                        matches!(s, CodeBlock | Table | Heading | Paragraph | Quote) && once(*s)
                    })
            }
        };
        if !valid {
            return Err(format!(
                "{region:?}: missing, duplicated or misplaced native slot"
            ));
        }
        Ok(())
    }
}
impl Node {
    fn validate(
        &self,
        r: Region,
        d: usize,
        count: &mut usize,
        out: &mut Vec<Slot>,
    ) -> Result<(), String> {
        use Slot::*;
        *count += 1;
        let panel = r == Region::Panel;
        let group = matches!(self.slot, Column | Row | Details);
        if self.slot == WebView && (!panel || self.webview_url().is_none()) {
            return Err("webview requires an HTTPS website in a community panel".into());
        }
        let states = self.states;
        // A native file body owns its highlights in grid, list and column
        // presentations. Only the custom row passes them to GPUI.
        if d == 0
            && r == Region::FileCard
            && self.find(FileItemBody).is_some()
            && (states.selected.is_some() || states.hover.is_some())
        {
            return Err(
                "FileCard: use file_name() in a custom row for hover_bg or selected_bg".into(),
            );
        }
        if ((states.running.is_some() || states.busy.is_some() || states.disabled.is_some())
            && self.slot != Primary)
            || states.title.is_some_and(|color| {
                r != Region::ChatCard
                    || d != 0
                    || self.find(CardBody).is_none()
                    || matches!(color, TitleColor::Rgba(value) if value & 0xff == 0)
            })
            || (states.selected_text.is_some() && !(r == Region::ChatCard && d == 0))
            || ((states.hover.is_some() || states.selected.is_some())
                && !(d == 0
                    && matches!(
                        r,
                        Region::FileTree
                            | Region::FileCard
                            | Region::ComputerTile
                            | Region::ChatCard
                    )))
        {
            return Err(format!(
                "unsupported state colours for this element in {r:?} on {:?}",
                self.slot
            ));
        }
        // Only the task bar may share a row with the transcript. Approval
        // prompts and the input dock always keep the whole available width.
        if r == Region::Layout && d == 1 && self.slot == Row {
            let slots = self.children.iter().map(|n| n.slot).collect::<Vec<_>>();
            if !matches!(
                slots.as_slice(),
                [TaskBar, Transcript] | [Transcript, TaskBar]
            ) || self.gap_px() > 24
                || !self.value.is_empty()
                || self.paint != Paint::default()
            {
                return Err("a chat row pairs the task bar with the transcript".into());
            }
            for child in &self.children {
                child.validate(r, d + 1, count, out)?;
            }
            return Ok(());
        }
        if r == Region::Markdown && self.slot == CodeBlock && !self.children.is_empty() {
            let [header] = self.children.as_slice() else {
                return Err("one code header".into());
            };
            let mut parts = Vec::new();
            header.validate(Region::Activity, d + 1, count, &mut parts)?;
            if d != 1
                || !matches!(header.slot, Row | Column)
                || self.gap_px() != 0
                || self.paint.has_size()
                || !self.value.is_empty()
                || parts
                    .iter()
                    .any(|s| !matches!(s, Text | Spacer | CodeLanguage | Copy))
                || parts.iter().filter(|&&s| s == Copy).count() != 1
                || parts.iter().filter(|&&s| s == CodeLanguage).count() > 1
            {
                return Err("invalid code header".into());
            }
            self.paint.height(false, 0)?;
            out.push(CodeBlock);
            return Ok(());
        }
        if r.parts() {
            return self.validate_part(r, d, count, out);
        }
        if self.slot == Portrait {
            let filename = self
                .value
                .strip_prefix("assets/images/")
                .and_then(|v| v.strip_suffix(".png"));
            if r != Region::Launcher || !filename.is_some_and(valid_id) {
                return Err("portrait must be a local assets/images/<id>.png".into());
            }
        }
        if self.slot == Greeting
            && (r != Region::Launcher
                || self.value.trim().is_empty()
                || self.value.chars().count() > 96
                || self.value.chars().any(char::is_control))
        {
            return Err("invalid launcher greeting".into());
        }
        let label = matches!(
            self.slot,
            Text | Greeting | Clock | RunningCount | WaitingCount
        );
        let ink = self.slot.accepts_text(r);
        let bound = match r {
            Region::Panel => 7,
            Region::Layout => 2,
            _ => 1,
        };
        if d > bound
            || *count > 96
            || self.gap_px() > 24
            || (self.slot == Wallpaper
                && (d != 1 || !matches!(r, Region::Workbench | Region::Layout | Region::Panel)))
            || (self.slot == Text
                && (!matches!(
                    r,
                    Region::Panel
                        | Region::AssistantMessage
                        | Region::UserMessage
                        | Region::Launcher
                ) || self.value.chars().count() > 96
                    || self.value.chars().any(char::is_control)))
            || (!matches!(self.slot, Text | Portrait | Greeting | WebView)
                && !self.value.is_empty())
            || (d > 0 && group && !panel)
            || (!group && (!self.children.is_empty() || self.gap_px() != 0))
            || (self.slot == Details
                && (d != 1
                    || self
                        .children
                        .iter()
                        .any(|c| c.find(ToggleDetails).is_some())))
        {
            return Err(format!("illegal node in {r:?}: {:?}", self.slot));
        }
        self.paint.height(ink, 0)?;
        if !panel {
            let root = d == 0;
            if root && r == Region::Markdown && self.paint != Paint::default()
                || self.slot == Quote
                    && (self.paint.font_px().is_some()
                        || self.paint.line_px().is_some()
                        || self.paint.weight().is_some())
                || root && (self.paint.has_size() || self.paint.has_alignment())
                || root
                    && matches!(
                        r,
                        Region::Pane
                            | Region::Workbench
                            | Region::Layout
                            | Region::PaneHeader
                            | Region::Markdown
                    )
                    && (!(self.paint.frame_only()
                        // The workbench may inset its panes from the window edge.
                        || r == Region::Workbench
                            && !self.paint.has_size()
                            && !self.paint.has_alignment())
                        || (self.gap_px() != 0 && r != Region::PaneHeader))
                || !root
                    && !ink
                    && !matches!(self.slot, Row | CodeBlock | Table | EmptyState)
                    && self.paint != Paint::default()
                    && !(r == Region::Layout
                        && matches!(self.slot, StatusRegion | Dock)
                        && self.paint.padding_only()
                        && self.paint.vertical_inset() <= 48
                        && self.paint.horizontal_inset() <= 80)
                || !root && !label && self.paint.has_size()
                || r == Region::Launcher && out.len() > 3
            {
                return Err(format!("unsupported control style: {:?}", self.slot));
            }
        } else if matches!(self.slot, Wallpaper | NewChat | ToggleDetails)
            && self.paint != Paint::default()
        {
            return Err("host owns the action and wallpaper style".into());
        }
        if group {
            for child in &self.children {
                child.validate(r, d + 1, count, out)?;
            }
            if self.slot == Details
                && self
                    .children
                    .iter()
                    .any(|n| n.find(NewChat).is_some() || n.find(WebView).is_some())
            {
                return Err("actions and webviews must stay visible".into());
            }
        } else {
            out.push(self.slot)
        }
        Ok(())
    }
}

pub struct Widget {
    slot: Slot,
    style: StyleRefinement,
    states: ButtonColors,
    children: Vec<Widget>,
    value: String,
    metrics: Metrics,
}
impl Styled for Widget {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
pub type Pane = Widget;
pub type Workbench = Widget;
pub type Panel = Widget;
pub type ChatPage = Widget;
pub type AssistantMessage = Widget;
pub type ChatNode = Widget;
fn widget(slot: Slot) -> Widget {
    Widget {
        slot,
        style: Default::default(),
        states: Default::default(),
        children: Vec::new(),
        value: String::new(),
        metrics: Metrics::default(),
    }
}
pub fn stack() -> Widget {
    widget(Slot::Column)
}
pub fn text(value: impl Into<String>) -> Widget {
    Widget {
        value: value.into(),
        ..widget(Slot::Text)
    }
}
/// A single host-owned HTTPS viewport in a community panel. Opening it
/// requires a local user gesture. The URL grants no access to the host.
pub fn webview(url: impl Into<String>) -> Widget {
    Widget {
        value: url.into(),
        ..widget(Slot::WebView)
    }
}

impl Node {
    /// Used both when decoding a package and when binding a native viewport.
    #[doc(hidden)]
    pub fn webview_url(&self) -> Option<url::Url> {
        let raw = &self.value;
        if self.slot != Slot::WebView
            || raw.len() > 2048
            || raw
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
        {
            return None;
        }
        let authority = raw
            .strip_prefix("https://")?
            .split(['/', '?', '#'])
            .next()?;
        if authority.is_empty() || authority.contains('@') {
            return None;
        }
        let url = url::Url::parse(raw).ok()?;
        // Use the URL parser's ASCII domain. IP literals (including abbreviated
        // IPv4) and common local names are not community website destinations.
        let host = url.domain()?;
        let host = host.strip_suffix('.').unwrap_or(host);
        if !host.contains('.')
            || host.len() > 253
            || url.as_str().len() > 2048
            || host.ends_with(".localhost")
            || host.ends_with(".local")
            || host.ends_with(".internal")
            || host == "home.arpa"
            || host.ends_with(".home.arpa")
            || host.split('.').any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return None;
        }
        Some(url)
    }
}
/// A transparent, opt-in launcher image. The host owns the native input.
pub fn portrait(path: impl Into<String>) -> Widget {
    Widget {
        value: path.into(),
        ..widget(Slot::Portrait)
    }
}
/// Replaces the system greeting. Pair with portrait() to add a speech tail.
pub fn speech_bubble(value: impl Into<String>) -> Widget {
    Widget {
        value: value.into(),
        ..widget(Slot::Greeting)
    }
}
pub fn wallpaper(file: &str) -> Widget {
    Widget {
        value: file.into(),
        ..widget(Slot::Wallpaper)
    }
}
pub fn panel() -> Widget {
    stack().flex_col()
}
pub use panel as chat_card;
pub use panel as computer_tile;
pub use panel as terminal_page;
pub use panel as terminal_theme;
pub use panel as context_drawer;
pub use panel as files_page;
pub use panel as file_tree_row;
pub use panel as files_state;
pub use panel as preview_page;
pub use panel as screen_page;
pub use panel as screen_activation;
pub use panel as browser_page;
pub use panel as git_page;
pub use panel as history_page;
pub use panel as history_record;
pub use panel as settings_page;
pub use panel as host_tools_page;

pub use panel as file_card;
pub use panel as workbench;
pub use panel as pane;
pub use panel as chat_page;
pub use panel as composer;
pub use panel as assistant_message;
pub use panel as user_message;
pub use panel as launcher;
pub use panel as new_machine;
pub use panel as session_menu;
pub use panel as session_history;
pub use panel as activity;
pub use panel as markdown;
pub use panel as header_actions;
macro_rules! slots {
    ($($name:ident => $kind:ident),* $(,)?) => {$(
        pub fn $name()->Widget{widget(Slot::$kind)}
    )*};
}
slots! {
    tree_indent => TreeIndent,
    notice_body => NoticeBody,
    notice_action => NoticeAction,
    notice_icon => NoticeIcon,
    notice_title => NoticeTitle,
    notice_detail => NoticeDetail,
    notice_error => NoticeError,
    save_status => SaveStatus,
    editor_viewport => EditorViewport,
    screen_viewport => ScreenViewport,
    connection_status => ConnectionStatus,
    control_button => ControlButton,
    screenshot_button => Screenshot,
    display_options => DisplayOptions,
    power_button => PowerButton,
    status_led => StatusLed,
    screen_expand_button => ScreenExpand,
    reconnect_button => Reconnect,
    url_label => UrlLabel,
    reload_button => Reload,
    open_external_button => OpenExternal,
    browser_viewport => BrowserViewport,
    git_toolbar => GitToolbar,
    changes_viewport => ChangesViewport,
    history_toolbar => HistoryToolbar,
    history_viewport => HistoryViewport,
    history_footer => HistoryFooter,
    machine_header => MachineHeader,
    machine_hero => MachineHero,
    machine_body => MachineBody,
    provider_rail => ProviderRail,
    provider_button => ProviderButton,
    conversation_row => ConversationRow,
    record_title => RecordTitle,
    record_meta => RecordMeta,
    record_status => RecordStatus,
    computer_details => ComputerDetails,
    appearance_settings => AppearanceSettings,
    file_preferences => FilePreferences,
    computer_actions => ComputerActions,
    delete_computer => DeleteComputer,
    tool_tabs => ToolTabs,
    tool_launcher => ToolLauncher,
    tool_viewport => ToolViewport,
    native_body => NativeBody,
    attach_button => Attach, visibility_toggle => Visibility, sync_toggle => Sync,
    agent_icon => AgentIcon, chat_title => CardTitle, chat_subtitle => Subtitle,
    running_indicator => Running, unread_indicator => Unread, timestamp => Timestamp,
    more_button => More, card_body => CardBody, terminal_grid => TerminalGrid,
    terminal_title => TerminalTitle, shell_icon => ShellIcon, terminal_status => TerminalStatus,
    new_terminal_button => NewTerminal, terminal_dimensions => Dimensions, computer_icon => ComputerIcon,
    computer_name => ComputerName, online_indicator => Online, files_button => FilesButton,
    screen_button => ScreenButton, history_button => HistoryButton, settings_button => SettingsButton,
    collapse_button => Collapse, active_surface => ActiveSurface, drawer_header => DrawerHeader,
    file_viewport => FileViewport, files_toolbar => FilesToolbar, back_button => Back,
    forward_button => Forward, breadcrumb => Breadcrumb, search_button => Search,
    view_switcher => ViewSwitcher, file_icon => FileIcon, file_name => FileName,
    file_info => FileInfo, file_item_body => FileItemBody, message_avatar => Avatar,
    copy_button => Copy, activity_icon => ActivityIcon, activity_title => ActivityTitle,
    activity_summary => ActivitySummary, activity_duration => ActivityDuration, expand_button => Expand,
    activity_status => ActivityStatus, local_time => Clock, running_count => RunningCount,
    waiting_count => WaitingCount, toggle_details => ToggleDetails, details => Details,
    new_chat_button => NewChat, pane_tree => PaneTree, pane_header => PaneHeader,
    pane_content => PaneContent, split_right => SplitRight, split_down => SplitDown,
    close_pane => Close, launcher_body => LauncherBody, task_bar => TaskBar,
    status_region => StatusRegion, transcript_region => Transcript, dock => Dock,
    empty_state => EmptyState, text_editor => Editor, attachments => Attachments,
    leading_actions => Leading, model_picker => Picker, primary_action => Primary,
    spacer => Spacer, agent_identity => Identity, message_body => Body,
    streaming_indicator => Indicator, message_actions => Actions, activity_body => ActivityBody,
    code_language => CodeLanguage, code_block => CodeBlock, table => Table,
    quote => Quote, heading => Heading, paragraph => Paragraph,
}
impl Widget {
    pub fn child(mut self, child: Self) -> Self {
        self.children.push(child);
        self
    }
    pub fn composer_width(mut self, w: Pixels) -> Self {
        let v = f32::from(w);
        self.metrics.composer_width = Some(if v.fract() == 0. && v > 0. {
            v as u16
        } else {
            u16::MAX
        });
        self
    }
    /// Display one row per tool step. Details and actions stay in the host.
    pub fn show_steps(mut self) -> Self {
        self.metrics.show_steps = true;
        self
    }
    pub fn composer_full_width(mut self) -> Self {
        self.metrics.composer_width = Some(0);
        self
    }
    pub fn user_messages_left(mut self) -> Self {
        self.metrics.user_left = Some(true);
        self
    }
    pub fn column_width(mut self, w: Pixels) -> Self {
        let v = f32::from(w);
        self.metrics.width = Some(if v.fract() == 0. { v as u16 } else { 0 });
        self
    }
    pub fn menu_height(mut self, h: Pixels) -> Self {
        let v = f32::from(h);
        self.metrics.menu_height = Some(if v.fract() == 0. { v as u16 } else { 0 });
        self
    }
    pub fn gutter(mut self, g: Pixels) -> Self {
        self.metrics.gutter = Some(pixels(g).unwrap_or(u8::MAX));
        self
    }
    pub fn export(mut self, region: Region) -> Result<Layout, String> {
        let metrics = std::mem::take(&mut self.metrics);
        let view = Layout {
            root: self.compile(region)?,
            metrics,
        };
        view.validate(region)?;
        Ok(view)
    }
    fn compile(mut self, region: Region) -> Result<Node, String> {
        use Slot::*;
        let mut allowed = StyleRefinement::default();
        if self.metrics != Metrics::default() {
            return Err("metrics belong on the corresponding template root".into());
        }
        if matches!(self.slot, Column | Details) {
            if self.style.display.is_some() {
                allowed = allowed.flex();
            }
            match self.style.flex_direction {
                Some(FlexDirection::Row) if self.slot == Column => {
                    self.slot = Row;
                    allowed = allowed.flex_row();
                }
                Some(FlexDirection::Column) => allowed = allowed.flex_col(),
                None if self.slot == Details => {}
                _ => return Err("use flex_row or flex_col on each stack".into()),
            }
        }
        if region == Region::Panel
            && matches!(self.slot, Column | WebView)
            && self.style.size == StyleRefinement::default().size_full().size
        {
            self.style.size = Default::default();
        }
        if self.slot == Wallpaper {
            if self.value != WALLPAPER {
                return Err("expected wallpaper.jpg".into());
            }
            self.value.clear();
            if self.style.size == StyleRefinement::default().size_full().size {
                self.style.size = Default::default();
            }
        }
        if self.style.flex_grow.is_some()
            && (self.slot.fills_page()
                || matches!(
                    self.slot,
                    PaneTree | PaneContent | Transcript | Editor | Spacer | WebView
                ))
        {
            allowed = allowed.flex_1();
        }
        let gap = if let Some(DefiniteLength::Absolute(p)) = self.style.gap.width {
            allowed = allowed.gap(p);
            Some(pixels(p.to_pixels(DESIGN_REM))?)
        } else {
            None
        };
        let mut paint = Paint::default();
        if self.style != allowed {
            paint = Paint::capture(
                &mut self.style,
                true,
                self.slot.accepts_text(region)
                    || self.slot.ink_part()
                    || self.slot == Body
                    || region == Region::TerminalTheme,
            )?;
        }
        if self.style != allowed {
            return Err(format!("{:?}: unsupported GPUI style", self.slot));
        }
        Ok(Node {
            slot: self.slot,
            states: self.states,
            paint,
            gap,
            value: self.value,
            children: self
                .children
                .into_iter()
                .map(|child| child.compile(region))
                .collect::<Result<_, _>>()?,
        })
    }
}
