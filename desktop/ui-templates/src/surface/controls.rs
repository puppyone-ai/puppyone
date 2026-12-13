//! The same checks run on authored widgets and on untrusted data-only bundles.
use super::*;
use gpui_kit::Rgba;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ButtonColors {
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
                | Self::UserMessage
                | Self::AssistantMessage
                | Self::Activity
                | Self::ChatCard
                | Self::Terminal
                | Self::Drawer
                | Self::Files
                | Self::FileCard
        )
    }
}
impl Slot {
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
        )
    }
}
impl Layout {
    pub(super) fn validate_theme(&self) -> Result<(), String> {
        let n = &self.root;
        let p = &n.paint;
        if n.slot != Slot::Column
            || !n.children.is_empty()
            || !n.value.is_empty()
            || n.gap != 0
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
            && self.root.paint == Paint::default()
            && self.root.gap == 0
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
        let wall = self.wallpaper();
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
                !wall
                    && has(FileViewport)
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
            _ => false,
        }
    }
}
impl Node {
    pub(super) fn validate_part(
        &self,
        r: Region,
        d: usize,
        count: &mut usize,
        out: &mut Vec<Slot>,
    ) -> Result<(), String> {
        use Slot::*;
        let group = matches!(self.slot, Column | Row);
        let surface = matches!(
            self.slot,
            ActiveSurface | FileViewport | TerminalGrid | Body | ActivityBody
        );
        let root = d == 0;
        let ink = self.slot.ink_part() || matches!(self.slot, Text | Identity | Indicator);
        let p = &self.paint;
        p.height(ink, 0)?;
        if d > 4
            || *count > 48
            || self.gap > 24
            || !group && (!self.children.is_empty() || self.gap != 0)
            || self.slot == Wallpaper
                && (d != 1
                    || !matches!(r, Region::Terminal | Region::Drawer)
                    || p != &Paint::default())
            || self.slot == Text
                && (self.value.chars().count() > 96 || self.value.chars().any(char::is_control))
            || self.slot != Text && !self.value.is_empty()
            || root && p.has_size() && !matches!(r, Region::ChatCard | Region::FileCard)
            || root
                && p.width_px()
                    .is_some_and(|w| r != Region::FileCard || w < 56)
            || root && p.height_px().is_some_and(|h| h < 26)
            || surface && p.has_size()
            || matches!(
                self.slot,
                Attachments
                    | Editor
                    | Leading
                    | Spacer
                    | Actions
                    | CardBody
                    | FileItemBody
                    | DrawerHeader
                    | FilesToolbar
            ) && p != &Paint::default()
            || r == Region::Composer
                && (p.horizontal_inset() > 24
                    || p.vertical_inset() > 24
                    || self.gap > 12
                    || p.width_px().is_some_and(|w| w > 64)
                    || p.height_px().is_some_and(|h| h > 64))
            || matches!(self.slot, Primary | Attach | Copy)
                && (p.width_px().is_some_and(|w| w < 22) || p.height_px().is_some_and(|h| h < 22))
            || !root
                && group
                && p.has_size()
                && self.children.iter().any(|c| {
                    [
                        ActiveSurface,
                        TerminalGrid,
                        FileViewport,
                        Body,
                        ActivityBody,
                    ]
                    .iter()
                    .any(|s| c.find(*s).is_some())
                })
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
