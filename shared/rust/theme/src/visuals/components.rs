//! Typed component defaults for a single appearance. Only the authoring
//! boundary understands the previous flat Components struct.
use super::{DrawerReading, Location, Visuals, component_defaults};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComponentStyles {
    pub pane_header: PaneHeader,
    pub sidebar: SidebarStyle,
    pub computer_tile: ComputerTileStyle,
    pub composer: ComposerStyle,
    pub launcher: LauncherStyle,
    pub dialog: DialogStyle,
    pub history: HistoryStyle,
    pub markdown: MarkdownStyle,
    pub path_heading: PathHeading,
    pub drawer: DrawerStyle,
}

/// How the right drawer separates its header bar from the active surface when
/// `context_drawer/layout.rs` does not declare an explicit `border_b`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DrawerDivider {
    None,
    Full,
    Inset(f32),
}

/// Right-drawer header and narrow-drawer reading contract in `components.rs`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawerStyle {
    pub divider: DrawerDivider,
    pub header_secondary: bool,
    pub reading: Option<DrawerReading>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneHeader {
    pub height: f32,
    pub leading: f32,
    pub trailing: f32,
    pub mark: f32,
    pub title_gap: f32,
    pub secondary: bool,
    pub location: Location,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SidebarStyle {
    pub compact_account: bool,
    pub machine_details: bool,
    pub width: Option<f32>,
    pub divider: f32,
    pub customization: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComputerTileStyle {
    pub badges: bool,
    pub center: f32,
    pub size: f32,
    pub mark: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComposerStyle {
    pub attachment_padding: f32,
    pub prompt_padding: f32,
    pub model_menu_gap: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LauncherStyle {
    pub inset: f32,
    pub new_machine_gap: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DialogStyle {
    pub padding: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HistoryStyle {
    pub padding: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkdownStyle {
    pub code_padding: f32,
}

/// A grouped heading owns the entire row, including the space above it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathHeading {
    pub height: f32,
    pub margin_top: f32,
    pub inset: f32,
    pub padding: f32,
}

impl PathHeading {
    pub fn total_height(self) -> f32 {
        self.margin_top + self.height
    }
}

impl ComponentStyles {
    pub fn for_mode(v: &Visuals, dark: bool) -> Self {
        component_defaults::components(v, dark)
    }

    pub fn validate(&self) -> Result<(), String> {
        let h = self.path_heading;
        if !(24.0..=96.).contains(&h.height)
            || !(0.0..=96.).contains(&h.margin_top)
            || !(0.0..=64.).contains(&h.inset)
            || !(0.0..=64.).contains(&h.padding)
        {
            return Err("Invalid path_heading geometry in components.rs".into());
        }
        let tile = self.computer_tile;
        if !(28.0..=44.).contains(&tile.size) || !(14.0..=32.).contains(&tile.mark) {
            return Err("Invalid computer_tile geometry in components.rs".into());
        }
        let header = self.pane_header;
        if self
            .sidebar
            .width
            .is_some_and(|w| !(200.0..=520.).contains(&w))
            || !(32.0..=96.).contains(&header.height)
            || !(8.0..=22.).contains(&header.mark)
            || !(22.0..=64.).contains(&tile.center)
            || ![
                header.leading,
                header.trailing,
                header.title_gap,
                self.sidebar.divider,
                self.sidebar.customization,
                self.composer.attachment_padding,
                self.composer.prompt_padding,
                self.composer.model_menu_gap,
                self.launcher.inset,
                self.launcher.new_machine_gap,
                self.dialog.padding,
                self.history.padding,
                self.markdown.code_padding,
            ]
            .into_iter()
            .all(|v| (0.0..=96.).contains(&v))
        {
            return Err("Invalid header, tile centre or inset in components.rs".into());
        }
        if let DrawerDivider::Inset(inset) = self.drawer.divider
            && !(0.0..=64.).contains(&inset)
        {
            return Err("Invalid drawer.divider inset in components.rs".into());
        }
        if let Some(reading) = &self.drawer.reading {
            reading.validate()?;
        }
        Ok(())
    }
}

/// Old complete struct literals remain valid. Convert them once at registration.
/// New fields always inherit from the same mode and authored Visuals.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Components {
    pub header_height: f32,
    pub header_leading: f32,
    pub header_trailing: f32,
    pub header_mark: f32,
    pub header_title_gap: f32,
    pub location: Location,
    pub header_secondary: bool,
    pub compact_account: bool,
    pub machine_details: bool,
    pub tile_badges: bool,
    pub sidebar_width: Option<f32>,
    pub tile_center: f32,
    pub sidebar_divider: f32,
    pub sidebar_customization: f32,
    pub attachment_padding: f32,
    pub launcher_inset: f32,
    pub new_machine_gap: f32,
    pub dialog_padding: f32,
    pub prompt_padding: f32,
    pub history_padding: f32,
    pub model_menu_gap: f32,
    pub code_padding: f32,
}

impl Components {
    pub fn for_mode(v: &Visuals, dark: bool) -> Self {
        ComponentStyles::for_mode(v, dark).into()
    }

    pub fn validate(&self) -> Result<(), String> {
        self.into_styles(&Visuals::for_mode(false), false)
            .validate()
    }
}

impl From<ComponentStyles> for Components {
    fn from(c: ComponentStyles) -> Self {
        Self {
            header_height: c.pane_header.height,
            header_leading: c.pane_header.leading,
            header_trailing: c.pane_header.trailing,
            header_mark: c.pane_header.mark,
            header_title_gap: c.pane_header.title_gap,
            location: c.pane_header.location,
            header_secondary: c.pane_header.secondary,
            compact_account: c.sidebar.compact_account,
            machine_details: c.sidebar.machine_details,
            tile_badges: c.computer_tile.badges,
            sidebar_width: c.sidebar.width,
            tile_center: c.computer_tile.center,
            sidebar_divider: c.sidebar.divider,
            sidebar_customization: c.sidebar.customization,
            attachment_padding: c.composer.attachment_padding,
            launcher_inset: c.launcher.inset,
            new_machine_gap: c.launcher.new_machine_gap,
            dialog_padding: c.dialog.padding,
            prompt_padding: c.composer.prompt_padding,
            history_padding: c.history.padding,
            model_menu_gap: c.composer.model_menu_gap,
            code_padding: c.markdown.code_padding,
        }
    }
}

/// Accepted return types of the single components.rs hook.
pub trait IntoComponentStyles {
    fn into_styles(self, v: &Visuals, dark: bool) -> ComponentStyles;
}
impl IntoComponentStyles for ComponentStyles {
    fn into_styles(self, _: &Visuals, _: bool) -> ComponentStyles {
        self
    }
}
impl IntoComponentStyles for Components {
    fn into_styles(self, v: &Visuals, dark: bool) -> ComponentStyles {
        let mut c = ComponentStyles::for_mode(v, dark);
        c.pane_header.height = self.header_height;
        c.pane_header.leading = self.header_leading;
        c.pane_header.trailing = self.header_trailing;
        c.pane_header.mark = self.header_mark;
        c.pane_header.title_gap = self.header_title_gap;
        c.pane_header.location = self.location;
        c.pane_header.secondary = self.header_secondary;
        c.sidebar.compact_account = self.compact_account;
        c.sidebar.machine_details = self.machine_details;
        c.computer_tile.badges = self.tile_badges;
        c.sidebar.width = self.sidebar_width;
        c.computer_tile.center = self.tile_center;
        c.sidebar.divider = self.sidebar_divider;
        c.sidebar.customization = self.sidebar_customization;
        c.composer.attachment_padding = self.attachment_padding;
        c.launcher.inset = self.launcher_inset;
        c.launcher.new_machine_gap = self.new_machine_gap;
        c.dialog.padding = self.dialog_padding;
        c.composer.prompt_padding = self.prompt_padding;
        c.history.padding = self.history_padding;
        c.composer.model_menu_gap = self.model_menu_gap;
        c.markdown.code_padding = self.code_padding;
        c
    }
}
