//! The same checks run on authored widgets and on untrusted data-only bundles.
use super::*;
use gpui_kit::Rgba;

/// Resting ink of a native chat card. Drafts, unread and active cards keep
/// their state cues. A role follows the palette; a fixed colour is RRGGBBAA.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleColor {
    SidebarText,
    Text,
    Rgba(u32),
}

/// Appearance of the native location trigger, not of the entire banner.
/// The host keeps the menu, breadcrumbs, hit testing and livery contrast.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceFill {
    #[default]
    Transparent,
    Selected,
    Rgba(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceButton {
    pub height_px: u8,
    pub left_px: u8,
    pub right_px: u8,
    pub gap_px: u8,
    pub radius_px: u8,
    pub icon_px: u8,
    pub fill: PlaceFill,
    /// Use a chevron instead of the classic slash between path components.
    #[serde(default)]
    pub chevron_separator: bool,
}

// Compatibility for pre-button packages, independent of future Default edits.
impl Default for PlaceButton {
    fn default() -> Self {
        Self {
            height_px: 28,
            left_px: 8,
            right_px: 8,
            gap_px: 7,
            radius_px: 6,
            icon_px: 16,
            fill: PlaceFill::Transparent,
            chevron_separator: false,
        }
    }
}

impl PlaceButton {
    pub(super) fn valid(self) -> bool {
        // Only 38px of the tray are visible above the composer.
        (24..=36).contains(&self.height_px)
            && self.left_px <= 20
            && self.right_px <= 20
            && self.gap_px <= 12
            && self.radius_px <= self.height_px / 2
            && (12..=24).contains(&self.icon_px)
            && self.icon_px + 4 <= self.height_px
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ButtonColors {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<TitleColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_text: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hover: Option<u32>,
    pub running: Option<u32>,
    pub busy: Option<u32>,
    pub disabled: Option<u32>,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorShape {
    #[default]
    Block,
    Bar,
    Underline,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TerminalOptions {
    pub family: Option<String>,
    pub ansi: Option<[u32; 16]>,
    pub cursor: Option<u32>,
    pub shape: CursorShape,
    pub selection: Option<u32>,
}

fn packed(value: Rgba) -> u32 {
    u32::from_be_bytes([value.r, value.g, value.b, value.a].map(|x| (x * 255.).round() as u8))
}
impl Widget {
    pub fn place_button(mut self, button: PlaceButton) -> Self {
        self.metrics.place_button = Some(button);
        self
    }
    pub fn title_color(mut self, color: TitleColor) -> Self {
        self.states.title = Some(color);
        self
    }
    /// Override the title colour when a chat card is selected.
    pub fn selected_text_color(mut self, c: Rgba) -> Self {
        self.states.selected_text = Some(packed(c));
        self
    }
    pub fn selected_bg(mut self, c: Rgba) -> Self {
        self.states.selected = Some(packed(c));
        self
    }
    pub fn hover_bg(mut self, c: Rgba) -> Self {
        self.states.hover = Some(packed(c));
        self
    }
    pub fn running_bg(mut self, c: Rgba) -> Self {
        self.states.running = Some(packed(c));
        self
    }
    pub fn busy_bg(mut self, c: Rgba) -> Self {
        self.states.busy = Some(packed(c));
        self
    }
    pub fn disabled_bg(mut self, c: Rgba) -> Self {
        self.states.disabled = Some(packed(c));
        self
    }
    fn options(&mut self) -> &mut TerminalOptions {
        self.metrics.terminal.get_or_insert_default()
    }
    pub fn terminal_font(mut self, family: impl Into<String>) -> Self {
        self.options().family = Some(family.into());
        self
    }
    pub fn ansi_palette(mut self, palette: [Rgba; 16]) -> Self {
        self.options().ansi = Some(palette.map(packed));
        self
    }
    pub fn terminal_cursor(mut self, shape: CursorShape, color: Rgba) -> Self {
        self.options().shape = shape;
        self.options().cursor = Some(packed(color));
        self
    }
    pub fn selection_color(mut self, c: Rgba) -> Self {
        self.options().selection = Some(packed(c));
        self
    }
}
impl Region {
    pub(super) fn parts(self) -> bool {
        matches!(
            self,
            Self::Composer
                | Self::NewMachine
                | Self::SessionMenu
                | Self::SessionHistory
                | Self::UserMessage
                | Self::AssistantMessage
                | Self::Activity
                | Self::ChatCard
                | Self::ComputerTile
                | Self::Terminal
                | Self::Drawer
                | Self::Files
                | Self::FileCard
                | Self::FileTree
                | Self::FileState
                | Self::Preview
                | Self::Screen
                | Self::ScreenActivation
                | Self::Browser
                | Self::Git
                | Self::History
                | Self::Record
                | Self::ComputerSettings
                | Self::ComputerTools
        )
    }
}
impl Slot {
    pub fn fills_page(self) -> bool {
        use Slot::*;
        matches!(
            self,
            ActiveSurface
                | FileViewport
                | TerminalGrid
                | NoticeBody
                | EditorViewport
                | ScreenViewport
                | BrowserViewport
                | ChangesViewport
                | HistoryViewport
                | ToolViewport
        )
    }
    pub fn ink_part(self) -> bool {
        use Slot::*;
        matches!(
            self,
            Attach
                | Timestamp
                | AgentIcon
                | CardTitle
                | Subtitle
                | Running
                | Unread
                | More
                | TerminalTitle
                | ShellIcon
                | TerminalStatus
                | Dimensions
                | ComputerIcon
                | ComputerName
                | Online
                | FileName
                | FileIcon
                | FileInfo
                | Avatar
                | ActivityIcon
                | ActivityTitle
                | ActivitySummary
                | ActivityDuration
                | ActivityStatus
                | Primary
                | Copy
                | CodeLanguage
                | NoticeTitle
                | NoticeDetail
                | RecordTitle
                | RecordMeta
                | RecordStatus
                | SaveStatus
                | ConnectionStatus
        )
    }
}
impl Layout {
    // The document supplies its text, hierarchy and controls. Every child
    // styles one existing element type. Order never changes the document.
    pub(super) fn reading_style_valid(&self, slots: &[Slot]) -> bool {
        use Slot::*;
        self.root.gap_px() == 0
            && self.root.paint.background_only()
            && self.root.children.iter().all(|n| {
                let p = &n.paint;
                slots.iter().filter(|&&s| s == n.slot).count() == 1
                    && p.ink().is_none_or(|rgba| rgba & 0xff != 0)
                    && match n.slot {
                        Paragraph => {
                            p.paragraph_only()
                                && p.font_px().is_none_or(|size| (12..=24).contains(&size))
                                && p.line_px().is_none_or(|h| {
                                    (p.font_px().unwrap_or(16) + 2..=48).contains(&h)
                                })
                        }
                        Heading | Quote => p.colors_only() && p.background.is_none(),
                        CodeBlock | Table => p.colors_only(),
                        _ => false,
                    }
            })
    }

    pub(super) fn validate_theme(&self) -> Result<(), String> {
        let n = &self.root;
        let p = &n.paint;
        if n.slot != Slot::Column
            || !n.children.is_empty()
            || !n.value.is_empty()
            || n.gap_px() != 0
            || !p.text_only()
            || n.states != ButtonColors::default()
            || self.metrics.width.is_some()
            || self.metrics.gutter.is_some()
            || self
                .metrics
                .terminal
                .as_ref()
                .and_then(|t| t.family.as_ref())
                .is_some_and(|f| {
                    f.trim().is_empty() || f.len() > 96 || f.chars().any(char::is_control)
                })
        {
            return Err("invalid terminal palette or font".into());
        }
        p.height(true, 0)?;
        Ok(())
    }
    pub(super) fn composer_valid(&self, slots: &[Slot]) -> bool {
        use Slot::*;
        let once = |s| slots.iter().filter(|x| **x == s).count() == 1;
        let full = slots.contains(&Leading);
        let leading = if full {
            once(Leading)
                && !slots
                    .iter()
                    .any(|s| matches!(s, Attach | Visibility | Sync))
        } else {
            once(Attach) && once(Visibility) && once(Sync)
        };
        leading
            && [Attachments, Editor, Spacer, Picker, Primary]
                .into_iter()
                .all(once)
            && self.root.children.len() <= 6
            && self.root.children.iter().all(|r| match r.slot {
                Attachments | Editor => true,
                Row => {
                    !r.children.is_empty()
                        && r.children.len() <= 9
                        && r.children.iter().all(|n| {
                            matches!(
                                n.slot,
                                Editor
                                    | Spacer
                                    | Leading
                                    | Attach
                                    | Visibility
                                    | Sync
                                    | Picker
                                    | Primary
                                    | Text
                            )
                        })
                        && (r.find(Editor).is_none()
                            || r.children
                                .iter()
                                .all(|n| matches!(n.slot, Editor | Primary)))
                }
                _ => false,
            })
    }
    fn native_only(&self, slot: Slot) -> bool {
        self.root.slot == Slot::Column
            && self.root.children.len() == 1
            && self.root.children[0].slot == slot
            && (matches!(slot, Slot::CardBody | Slot::FileItemBody) && !self.root.paint.has_size()
                || self.root.paint == Paint::default()
                    && self.root.states == ButtonColors::default()
                    && self.root.gap_px() == 0)
    }
    // These controls keep their native state and actions. Reject nested or
    // duplicate parts, even for directly supplied package data.
    pub(super) fn validate_agent_controls(&self, r: Region, slots: &[Slot]) -> bool {
        use Slot::*;
        let expected: &[Slot] = match r {
            Region::NewMachine => &[MachineHeader, MachineHero, MachineBody],
            Region::SessionMenu => &[ProviderRail, ProviderButton],
            Region::SessionHistory => &[
                HistoryToolbar,
                HistoryViewport,
                HistoryFooter,
                ConversationRow,
            ],
            _ => return false,
        };
        if slots != expected
            || self
                .root
                .children
                .iter()
                .map(|n| n.slot)
                .ne(expected.iter().copied())
            || self.root.paint.vertical_inset() > 48
            || self.root.paint.horizontal_inset() > 48
        {
            return false;
        }
        for node in &self.root.children {
            let p = &node.paint;
            if p.horizontal_inset() > 48
                || p.vertical_inset() > 32
                || match node.slot {
                    ProviderRail => {
                        p.height_px().is_some()
                            || p.width_px().is_some_and(|w| !(36..=96).contains(&w))
                    }
                    ProviderButton => {
                        p.width_px() != p.height_px()
                            || p.has_padding()
                            || p.width_px().is_some_and(|w| !(24..=56).contains(&w))
                    }
                    ConversationRow => {
                        p.width_px().is_some()
                            || p.height_px().is_some_and(|h| {
                                !(28..=80).contains(&h) || u16::from(h) < p.vertical_inset() + 22
                            })
                    }
                    _ => p.has_size(),
                }
            {
                return false;
            }
        }
        if r == Region::SessionMenu {
            let rail = &self.root.children[0].paint;
            let button = &self.root.children[1].paint;
            if let (Some(w), Some(b)) = (rail.width_px(), button.width_px()) {
                return u16::from(w) >= rail.horizontal_inset() + u16::from(b);
            }
        }
        true
    }

    pub(super) fn parts_valid(&self, r: Region, s: &[Slot]) -> bool {
        use Slot::*;
        // A native instance mounts at most once. Spacers and labels hold no state.
        if s.iter()
            .enumerate()
            .any(|(i, v)| *v != Spacer && s[..i].contains(v))
        {
            return false;
        }
        let has = |v| s.contains(&v);
        let only = |allowed: &[Slot]| s.iter().all(|n| *n == Spacer || allowed.contains(n));
        match r {
            Region::UserMessage | Region::AssistantMessage => {
                has(Body)
                    && (has(Actions) && !has(Timestamp) && !has(Copy) || !has(Actions) && has(Copy))
                    && (!has(Indicator) || r == Region::AssistantMessage)
                    && only(&[Body, Actions, Timestamp, Copy, Indicator, Identity, Avatar])
            }
            Region::Activity => {
                has(ActivityBody)
                    && only(&[
                        ActivityBody,
                        ActivityIcon,
                        ActivityTitle,
                        ActivitySummary,
                        ActivityDuration,
                        ActivityStatus,
                        Expand,
                    ])
                    && ((s == [ActivityBody]
                        && self.root.children.len() == 1
                        && self.root.children[0].slot == ActivityBody
                        && self.root.children[0].paint == Paint::default())
                        || has(ActivityTitle)
                            && has(Expand)
                            && [self.root.children.first(), self.root.children.last()]
                                .into_iter()
                                .flatten()
                                .any(|n| n.slot == ActivityBody))
            }
            Region::ChatCard => {
                self.native_only(CardBody)
                    || has(CardTitle)
                        && only(&[
                            AgentIcon, CardTitle, Subtitle, Timestamp, Running, Unread, More,
                        ])
            }
            // A tile holds its computer's mark; the status light and every
            // click stay with the host.
            Region::ComputerTile => s == [ComputerIcon],
            Region::Terminal => {
                has(TerminalGrid)
                    && only(&[
                        TerminalGrid,
                        TerminalTitle,
                        TerminalStatus,
                        ShellIcon,
                        Dimensions,
                        NewTerminal,
                    ])
            }
            Region::Drawer => {
                has(ActiveSurface)
                    && (if has(DrawerHeader) {
                        only(&[DrawerHeader, ActiveSurface])
                    } else {
                        has(FilesButton)
                            && has(Collapse)
                            && has(More)
                            && only(&[
                                ComputerIcon,
                                ComputerName,
                                Online,
                                FilesButton,
                                ScreenButton,
                                HistoryButton,
                                SettingsButton,
                                More,
                                Collapse,
                                ActiveSurface,
                            ])
                    })
            }
            Region::Files => {
                has(FileViewport)
                    && (if has(FilesToolbar) {
                        only(&[FilesToolbar, FileViewport])
                    } else {
                        has(Breadcrumb)
                            && has(Search)
                            && only(&[
                                Back,
                                Forward,
                                Breadcrumb,
                                Search,
                                ViewSwitcher,
                                FileViewport,
                            ])
                    })
            }
            Region::FileCard => {
                self.native_only(FileItemBody)
                    || has(FileName) && only(&[FileIcon, FileName, FileInfo])
            }
            Region::FileTree => {
                self.native_only(NativeBody)
                    || (has(FileName)
                        && has(Expand)
                        && only(&[TreeIndent, Expand, FileIcon, FileName, FileInfo]))
            }
            Region::FileState => {
                self.native_only(NativeBody)
                    || (has(NoticeBody) && has(NoticeAction) && only(&[NoticeBody, NoticeAction]))
            }
            Region::Preview => {
                self.native_only(NativeBody)
                    || (has(EditorViewport)
                        && has(Back)
                        && only(&[
                            Back,
                            Forward,
                            Breadcrumb,
                            FileName,
                            SaveStatus,
                            EditorViewport,
                        ]))
            }
            Region::Screen => {
                self.native_only(NativeBody)
                    || (has(ScreenViewport)
                        && has(ControlButton)
                        && has(DisplayOptions)
                        && only(&[
                            ScreenViewport,
                            ConnectionStatus,
                            ControlButton,
                            Screenshot,
                            DisplayOptions,
                            PowerButton,
                            StatusLed,
                            ScreenExpand,
                            Reconnect,
                        ]))
            }
            Region::ScreenActivation => {
                self.native_only(NativeBody)
                    || (has(NoticeTitle)
                        && has(NoticeDetail)
                        && has(NoticeAction)
                        && has(NoticeError)
                        && only(&[
                            NoticeIcon,
                            NoticeTitle,
                            NoticeDetail,
                            NoticeAction,
                            NoticeError,
                        ]))
            }
            Region::Browser => {
                self.native_only(NativeBody)
                    || (has(Back)
                        && has(UrlLabel)
                        && has(BrowserViewport)
                        && only(&[Back, UrlLabel, Reload, OpenExternal, BrowserViewport]))
            }
            Region::Git => {
                self.native_only(NativeBody)
                    || (has(GitToolbar)
                        && has(ChangesViewport)
                        && only(&[GitToolbar, ChangesViewport]))
            }
            Region::History => {
                self.native_only(NativeBody)
                    || (has(HistoryToolbar)
                        && has(HistoryViewport)
                        && has(HistoryFooter)
                        && only(&[HistoryToolbar, HistoryViewport, HistoryFooter]))
            }
            Region::Record => {
                self.native_only(NativeBody)
                    || (has(RecordTitle)
                        && has(RecordStatus)
                        && only(&[RecordTitle, RecordMeta, RecordStatus]))
            }
            Region::ComputerSettings => {
                self.native_only(NativeBody)
                    || (has(ComputerDetails)
                        && has(AppearanceSettings)
                        && has(FilePreferences)
                        && has(ComputerActions)
                        && has(DeleteComputer)
                        && only(&[
                            ComputerDetails,
                            AppearanceSettings,
                            FilePreferences,
                            ComputerActions,
                            DeleteComputer,
                        ]))
            }
            Region::ComputerTools => {
                self.native_only(NativeBody)
                    || (has(ToolTabs)
                        && has(ToolLauncher)
                        && has(ToolViewport)
                        && only(&[ComputerName, ToolTabs, ToolLauncher, ToolViewport]))
            }
            _ => false,
        }
    }
}
impl Node {
    /// A viewport and its ancestors must follow the available space.
    pub fn contains_viewport(&self) -> bool {
        self.slot.fills_page() || self.children.iter().any(Node::contains_viewport)
    }

    pub(super) fn validate_part(
        &self,
        r: Region,
        d: usize,
        count: &mut usize,
        out: &mut Vec<Slot>,
    ) -> Result<(), String> {
        use Slot::*;
        let group = matches!(self.slot, Column | Row);
        let surface = self.slot.fills_page() || matches!(self.slot, Body | ActivityBody);
        let root = d == 0;
        let ink = self.slot == ConversationRow
            || self.slot.ink_part()
            || matches!(self.slot, Text | Identity | Indicator | Body);
        let p = &self.paint;
        p.height(ink, 0)?;
        let toolbar = matches!(self.slot, DrawerHeader | FilesToolbar);
        if r == Region::ComputerTile {
            if root && self.gap_px() != 0 {
                return Err("ComputerTile contains one icon and has no gap".into());
            }
            if self.slot == ComputerIcon && !p.size_only() {
                return Err(
                    "ComputerIcon supports square size only, decorate computer_tile()".into(),
                );
            }
        }
        if self.slot == TreeIndent && (!p.size_only() || p.height_px().is_some()) {
            return Err("TreeIndent only consumes width".into());
        }
        if r == Region::ChatCard && root && p.height_px().is_some_and(|v| v < 28) {
            return Err("ChatCard requires a row height of at least 28px".into());
        }
        if d > 4
            || *count > 48
            || self.gap_px() > 24
            || !group && (!self.children.is_empty() || !toolbar && self.gap_px() != 0)
            || toolbar && (p.has_size() || p.vertical_inset() > 8 || p.horizontal_inset() > 40 || self.gap_px() > 12)
            || self.slot == Wallpaper
                && (d != 1
                    || !matches!(
                        r,
                        Region::Terminal
                            | Region::Drawer
                            | Region::Files
                            | Region::Preview
                            | Region::Screen
                            | Region::ScreenActivation
                            | Region::Browser
                            | Region::Git
                            | Region::History
                            | Region::ComputerSettings
                            | Region::ComputerTools
                    )
                    || p != &Paint::default())
            || self.slot == Text
                && (self.value.chars().count() > 96 || self.value.chars().any(char::is_control))
            || self.slot != Text && !self.value.is_empty()
            || root
                && p.has_size()
                && !matches!(
                    r,
                    Region::ChatCard | Region::FileCard | Region::FileTree | Region::ComputerTile
                )
            || root
                && p.width_px().is_some_and(|w| match r {
                    Region::FileCard => w < 56,
                    Region::ComputerTile => !(28..=44).contains(&w),
                    _ => true,
                })
            || root && p.height_px().is_some_and(|h| h < 26)
            // A computer tile is a square that fits the 48px rail and the grid.
            || root
                && r == Region::ComputerTile
                && (p.width_px() != p.height_px() || p.height_px().is_some_and(|h| h > 44))
            || r == Region::ComputerTile
                && self.slot == ComputerIcon
                && (p.width_px() != p.height_px()
                    || p.width_px().is_some_and(|w| !(14..=32).contains(&w)))
            || root && r == Region::FileTree && p.height_px().is_some_and(|h| h > 80)
            || self.slot == TreeIndent && p.width_px().is_some_and(|w| !(4..=40).contains(&w))
            || surface && p.has_size()
            || matches!(
                self.slot,
                Attachments
                    | Leading
                    | Spacer
                    | Actions
                    | CardBody
                    | FileItemBody
                    | NativeBody
            ) && p != &Paint::default()
            || self.slot == Editor && !p.padding_only()
            || r == Region::Composer
                && (p.horizontal_inset() > 24
                    || p.vertical_inset() > 24
                    || self.gap_px() > 12
                    || p.width_px().is_some_and(|w| w > 64)
                    || p.height_px().is_some_and(|h| h > 64))
            || matches!(self.slot, Primary | Attach | Copy)
                && (p.width_px().is_some_and(|w| w < 22) || p.height_px().is_some_and(|h| h < 22))
            || !root
                && group
                && p.has_size()
                && (self.contains_viewport()
                    || self.find(Body).is_some()
                    || self.find(ActivityBody).is_some())
        {
            return Err(format!("invalid element or size in {r:?}: {:?}", self.slot));
        }
        if group {
            for c in &self.children {
                c.validate(r, d + 1, count, out)?;
            }
        } else {
            out.push(self.slot)
        }
        Ok(())
    }
}
