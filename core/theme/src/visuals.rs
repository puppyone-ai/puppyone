//! Pure Rust appearance values. Only the shipped Default is linked here.
//! No GPUI types, filesystem discovery or active window state.
mod defaults {
    use crate as po_ui_templates;
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../styles/default/visuals.rs"
    ));
}

pub fn product_type() -> &'static [Metrics; 3] {
    defaults::typography::PRODUCT
}
pub fn agent_type() -> &'static [Metrics; 3] {
    defaults::typography::AGENT
}

/// Reading roles for one text scale, independent of compact controls and tables.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConversationType {
    pub content: f32,
    /// Conversation title and sent messages.
    pub weight: f32,
    pub reply_weight: f32,
    pub unread: f32,
}

pub fn default_conversation_type() -> &'static [ConversationType; 3] {
    defaults::typography::CONVERSATION
}

/// Right-drawer typography and narrow-drawer reading rhythm for one text scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawerType {
    /// Header computer name (`13 / 14 / 16`), aligned with Chat Header.
    pub title: f32,
    pub title_line_height: f32,
    pub title_weight: f32,
    /// Icon grid filename (`12 / 13 / 15`).
    pub tile_name: f32,
    pub tile_line_height: f32,
    /// List, search, and tree filename (`13 / 14 / 16`).
    pub list_name: f32,
    pub list_line_height: f32,
    /// Markdown and plain-text reading body (`13 / 14 / 16`, line height `22 / 24 / 27`).
    pub body: f32,
    pub body_line_height: f32,
    /// Markdown H1–H6 sizes for narrow-drawer reading.
    pub headings: [f32; 6],
    /// Narrow-drawer prose insets.
    pub edge: f32,
    pub top: f32,
    pub bottom: f32,
    /// Markdown block spacing and insets in the narrow drawer.
    pub heading_gap_before: f32,
    pub heading_gap_after: f32,
    pub quote_padding: f32,
    pub code_padding_y: f32,
    pub code_padding_x: f32,
    pub code_gap_before: f32,
    pub code_gap_after: f32,
    /// Code, JSON, and source-mode monospace typography (`12 / 13 / 14`).
    pub code: f32,
    pub code_line_height: f32,
    pub code_top: f32,
    pub code_indent: f32,
    pub code_num_width: f32,
    pub code_fold_width: f32,
    /// Markdown table and CSV grid typography (`12 / 13 / 14`).
    pub table: f32,
    pub table_row: f32,
    pub table_cell_x: f32,
    pub table_cell_y: f32,
    pub table_header_weight: f32,
    pub table_wrap_bottom: f32,
    pub csv_inset: f32,
    /// Line numbers, record indices, and viewer readout metadata (`11 / 12 / 13`).
    pub meta: f32,
    /// Viewer control labels such as zoom buttons (`12 / 13 / 14`).
    pub control: f32,
}

impl DrawerType {
    pub fn validate(&self) -> Result<(), String> {
        let size_ok = |v: f32| (8.0..=48.).contains(&v);
        let weight_ok = |v: f32| (100.0..=900.).contains(&v);
        let inset_ok = |v: f32| (0.0..=96.).contains(&v);
        if ![
            self.title,
            self.tile_name,
            self.list_name,
            self.body,
            self.code,
            self.table,
            self.meta,
            self.control,
        ]
        .into_iter()
        .all(size_ok)
            || !self.headings.into_iter().all(|h| (8.0..=64.).contains(&h))
            || !(self.title..=96.).contains(&self.title_line_height)
            || !(self.tile_name..=96.).contains(&self.tile_line_height)
            || !(self.list_name..=96.).contains(&self.list_line_height)
            || !(self.body..=96.).contains(&self.body_line_height)
            || !(self.code..=96.).contains(&self.code_line_height)
            || !(self.table..=96.).contains(&self.table_row)
            || !weight_ok(self.title_weight)
            || !weight_ok(self.table_header_weight)
            || ![
                self.edge,
                self.top,
                self.bottom,
                self.heading_gap_before,
                self.heading_gap_after,
                self.quote_padding,
                self.code_padding_y,
                self.code_padding_x,
                self.code_gap_before,
                self.code_gap_after,
                self.code_top,
                self.code_indent,
                self.code_num_width,
                self.code_fold_width,
                self.table_cell_x,
                self.table_cell_y,
                self.table_wrap_bottom,
                self.csv_inset,
            ]
            .into_iter()
            .all(inset_ok)
            || self.code_indent < self.code_num_width + self.code_fold_width
        {
            return Err("Invalid drawer.reading typography in components.rs".into());
        }
        Ok(())
    }
}

/// Three-tier right-drawer reading preset (Small / Medium / Large).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawerReading {
    pub small: DrawerType,
    pub medium: DrawerType,
    pub large: DrawerType,
}

impl DrawerReading {
    /// The Default ADE balanced preset across Small, Medium and Large scales.
    pub const fn balanced() -> Self {
        defaults::typography::DRAWER_READING
    }

    pub const fn at(self, index: usize) -> DrawerType {
        match index {
            0 => self.small,
            2 => self.large,
            _ => self.medium,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        self.small.validate()?;
        self.medium.validate()?;
        self.large.validate()?;
        Ok(())
    }
}

// Each scalar field has exactly one definition and is checked on both modes.
macro_rules! measurements {
    ($(#[$attr:meta])* $name:ident, $bounds:expr, $($field:ident),+ $(,)?) => {
        $(#[$attr])*
        #[derive(Clone,Copy,Debug,PartialEq)]
        pub struct $name { $(pub $field: f32,)+ }
        impl $name {
            fn validate(&self) -> Result<(),String> {
                $(if !($bounds).contains(&self.$field) {
                    return Err(format!("Invalid {}.{} in visuals.rs",stringify!($name),stringify!($field)));
                })+
                Ok(())
            }
        }
    }
}

measurements! {
    /// Application-chrome roles (`--po-type-ui-*`).
    UiType, 1.0..=256.,
    glyph, micro, caption, hint, meta, label, control, body, body_large, section_title, title, heading, page_title, display, hero
}
measurements! {
    /// Left sidebar (`--po-type-left-sidebar-*`).
    SidebarType, 1.0..=256.,
    content, meta, line_height
}
measurements! {
    /// Header (`--po-type-header-*`).
    HeaderType, 1.0..=256.,
    content, line_height, meta, meta_line_height
}
/// Editor content (`--po-type-editor-*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorType {
    pub content: f32,
    pub line_height: f32,
    pub data: f32,
    pub code: f32,
    pub headings: [f32; 6],
}
measurements! {
    /// Right sidebar: Agent conversation, controls and terminal (`--po-type-right-sidebar-*`).
    RightType, 1.0..=256.,
    content, control_line_height, meta, meta_line_height, caption, caption_line_height, micro, micro_line_height, code, terminal, heading1, heading2
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// `--po-control-size`; all compact/small/large control variants derive from it.
    pub control_size: f32,
    pub ui: UiType,
    pub left: SidebarType,
    pub header: HeaderType,
    pub editor: EditorType,
    pub right: RightType,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Visuals {
    pub typography: &'static [Metrics; 3],
    /// None uses the compact type scale for prose as well as controls.
    pub conversation: Option<[ConversationType; 3]>,
    pub spacing: Spacing,
    pub corners: Corners,
    pub labels: Labels,
    pub lines: Lines,
    pub chat: Chat,
    pub tools: Tools,
    pub attachments: Attachments,
    pub marks: MachineMarks,
    pub sidebar: Sidebar,
    pub drawer: DrawerVisuals,
    pub bench: Bench,
    pub files: Files,
    pub screen: Screen,
    pub terminal: Terminal,
    pub controls: Controls,
    pub indicators: Indicators,
    pub tints: Tints,
    pub lanes: Lanes,
}

impl Default for Visuals {
    fn default() -> Self {
        Self::for_mode(false)
    }
}
impl Visuals {
    pub fn for_mode(dark: bool) -> Self {
        defaults::visuals(dark)
    }
    pub fn validate(&self) -> Result<(), String> {
        self.spacing.validate()?;
        self.corners.validate()?;
        self.labels.validate()?;
        self.lines.validate()?;
        self.chat.validate()?;
        self.tools.validate()?;
        self.attachments.validate()?;
        let a = self.attachments;
        if a.card < 1.
            || a.image_icon > a.card
            || a.remove_icon > a.remove_button
            || a.remove_button < 1.
            || a.remove_offset > a.remove_button
        {
            return Err("Invalid attachment card or remove button geometry in visuals.rs".into());
        }
        self.tints.validate()?;
        self.drawer.validate()?;
        self.sidebar.validate()?;
        if self.sidebar.overview_min_width < 1.
            || self.sidebar.overview_max_width < self.sidebar.overview_min_width
        {
            return Err("Expected 1 <= sidebar.overview_min_width <= sidebar.overview_max_width in visuals.rs".into());
        }
        if !(28.0..=44.).contains(&self.sidebar.tile_size)
            || !(14.0..=32.).contains(&self.sidebar.mark_size)
            || self.sidebar.tile_size > self.sidebar.rail_width
        {
            return Err("Invalid sidebar tile or icon dimensions in visuals.rs".into());
        }
        if self.sidebar.led_core > self.sidebar.led_outer
            || self.sidebar.attention_dot > self.sidebar.attention_outer
            || self.sidebar.swatch_fill > self.sidebar.swatch
        {
            return Err("Invalid sidebar indicator geometry in visuals.rs".into());
        }
        if self.marks.windows_rgb > 0xffffff || self.marks.linux_rgb > 0xffffff {
            return Err("Peer colours in visuals.rs must use 24-bit RGB".into());
        }
        self.bench.validate()?;
        self.files.validate()?;
        self.terminal.validate()?;
        self.controls.validate()?;
        if !(0.1..=1.).contains(&self.chat.bubble_fraction)
            || !(0.5..=4.).contains(&self.chat.body_leading)
            || !(1.0..=1000.).contains(&self.sidebar.unread_weight)
            || self.tools.row_height < self.tools.step_line
            || self.tools.nested_height < self.tools.step_line
            || self.tools.step_font < 1.
            || self.tools.detail_font < 1.
            || self.tools.step_line < 1.
            || self.tools.detail_line < 1.
            || self.tools.detail_height < self.tools.detail_line
            || self.files.row_height < 8.
            || self.files.tile_width < 8.
            || self.files.list_height < 8.
            || self.tools.lane_height < 4.
            || self.tools.track_height > self.tools.lane_height
        {
            return Err("Invalid chat, sidebar or grid metrics in visuals.rs".into());
        }
        if let Some(tiers) = self.conversation {
            for tier in tiers {
                if !(8.0..=48.).contains(&tier.content)
                    || !(8.0..=48.).contains(&tier.unread)
                    || !(100.0..=900.).contains(&tier.weight)
                    || !(100.0..=900.).contains(&tier.reply_weight)
                {
                    return Err("Invalid conversation typography in visuals.rs".into());
                }
            }
        }
        for m in self.typography {
            m.ui.validate()?;
            m.header.validate()?;
            m.left.validate()?;
            m.right.validate()?;
            let editor = &m.editor;
            if ![
                m.control_size,
                editor.content,
                editor.line_height,
                editor.data,
                editor.code,
            ]
            .iter()
            .chain(&editor.headings)
            .all(|v| (1.0..=256.).contains(v))
                || m.control_size < 12.
                || [
                    self.controls.mini,
                    self.controls.micro,
                    self.controls.compact,
                    self.controls.small,
                    self.controls.tight,
                ]
                .iter()
                .any(|d| *d >= m.control_size)
            {
                return Err("Invalid controls or typography in visuals.rs".into());
            }
        }
        Ok(())
    }
}
measurements! {
    Spacing, 0.0..=1024.,
    hairline, stroke, thin, micro, small_mark, mark, tight, compact, inline, label, control, tool, normal, field, content, block, section, body, group, panel, dialog, nested, wide, indent, outer, tree, deep, stage, rail, footer, anchor
}
measurements! {
    Corners, 0.0..=1024.,
    hairline, track, marker, small, chip, control, button, field, card, menu, panel, dialog, hero, portrait, screen
}
measurements! {
    Labels, 1.0..=256.,
    tiny, badge, micro, detail, small, note, meta, tag, body, heading, title
}
measurements! {
    Lines, 1.0..=256.,
    badge, micro, small, meta, tag, dense, compact, body, heading, title, rich
}
measurements! {
    Chat, 0.0..=1024.,
    bubble_fraction, body_leading, media_gap, media_inset_x, media_inset_y, media_radius, sender_icon, delivery_gap, content_inset, top, bottom, answer_top, footer_height, footer_gap
}
measurements! {
    Tools, 0.0..=1024.,
    icon, row_padding, outer_margin, group_indent, card_radius, row_radius, step_font, step_line, detail_font, detail_line, step_bottom, step_gap, ribbon_width, ribbon_height, ribbon_gap, lane_label, lane_height, track_height, card_inset, icon_stroke, row_height, nested_height, detail_height, group_gap, group_trailing
}
measurements! {
    /// Shared by the launcher and active chat composers.
    Attachments, 0.0..=256.,
    card, image_icon, image_stroke, remove_button, remove_offset, remove_icon, remove_stroke
}
/// Space and computer colours. Peer identity colours are RGB like ComputerIdentity.
/// All other colours are RRGGBBAA.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MachineMarks {
    pub space_tones: [u32; 6],
    pub space_letter: u32,
    pub slate: u32,
    pub windows_rgb: u32,
    pub linux_rgb: u32,
}
measurements! {
    Sidebar, 0.0..=1024.,
    row_inset, trailing_inset, mark_gap, unread_weight, two_line_gap, stride_extra, rail_width, mark_size, tile_size,
    action_stroke, detail_stroke, footer_stroke, disclosure_stroke,
    detail_icon, muted_icon, footer_icon, rail_icon, refresh_icon,
    led_outer, led_core, attention_outer, attention_dot, account_attention_dot, more_dot, swatch, swatch_fill,
    overview_min_width, overview_max_width, overview_gap, overview_inset, overview_caption, overview_name, overview_flight_ms
}
measurements! {
    Bench, 0.0..=1024.,
    machine_icon, machine_badge, choice_height, field_width, field_height, owner_radius, hero_radius
}
measurements! {
    Files, 0.0..=1024.,
    date_width, size_width, list_height, icon, grid_inset, grid_top, grid_bottom, tile_width, column_gap, row_height, tile_icon
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub flash: u32,
    pub curtain: u32,
    pub toolbar: u32,
    pub toolbar_border: u32,
    pub toolbar_text: u32,
    pub toolbar_disabled: u32,
    pub toolbar_divider: u32,
    pub toolbar_ink: u32,
    pub toolbar_button: u32,
    pub toolbar_hover: u32,
    pub hint: u32,
    pub hint_hover: u32,
    pub frame_border: u32,
    pub modal_shadow: u32,
    pub backdrop: u32,
    pub close_fill: u32,
    pub action_border: u32,
    pub close_border_hover: u32,
    pub close_ink: u32,
    pub caption: u32,
    pub action_fill: u32,
    pub action_disabled: u32,
    pub action_ink: u32,
    pub led_on: u32,
    pub led_sleep: u32,
    pub shadow: u32,
    pub pill_shadow: u32,
    pub overlay: u32,
    pub hover: u32,
    pub ink: u32,
    pub muted: u32,
    pub border: u32,
    pub surface: u32,
    pub bezel: u32,
    pub sleep: u32,
    pub thumb_start: u32,
    pub thumb_end: u32,
    pub thumb_live: u32,
    pub thumb_idle: u32,
}
measurements! {
    Terminal, 0.0..=1024.,
    icon, add_button, tab_icon, status_gap
}
measurements! {
    Controls, 0.0..=1024.,
    large, mini, micro, roomy, compact, small, tight, screen_menu, screen_button, screen_modal, screen_bar
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Indicators {
    pub unread: u32,
    pub waiting: u32,
    pub failed: u32,
    pub computer_led: u32,
    pub sidebar_machine: u32,
    pub starting: u32,
    pub running: u32,
    pub shadow: u32,
    pub history_tag: u32,
}

measurements! { Tints, 0.0..=1.,
    code_header, diff_added, diff_removed, approval_border, approval_backdrop, approval_icon, disabled_text, disabled_surface, hover, placeholder, focus, lane_track, grid, overview_stamp, overview_waiting, now_line, code_tint, dark_sidebar, sidebar_threshold,
    location_muted, computer_color, nav_selected, nav_hover, minimap_fallback,
    tree_hover, tree_gradient_start, tree_gradient_end,
    sidebar_search, filter_active, filter_idle, spinner_track, remote_badge,
    card_selected, card_selected_hover, card_hover, card_border, drop_pulse,
    led_pulse, led_waiting, mark_preview, mark_preview_surface, mark_hover, neutral_tile,
    frame_border, paper_threshold, paper_dark, paper_light, paper_opacity,
    attachment_hover, mention_selected
}
/// Timeline lane colours, in RGB order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lanes {
    pub think: u32,
    pub explore: u32,
    pub run: u32,
    pub edit: u32,
    pub waiting: u32,
    pub output: u32,
    pub critical: u32,
}

// Keep Visuals and its nested structs source-compatible with editable v1
// directories, including copies containing full Rust struct literals.
mod component_defaults {
    use crate as po_ui_templates;
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../styles/default/components.rs"
    ));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    Pane,
    DrawerButton,
}

mod drawer;
pub use drawer::*;

mod components;
pub use components::*;

/// The validated roles and their source measurements travel together.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedVisuals {
    values: std::sync::Arc<Visuals>,
    pub components: ComponentStyles,
}

impl ResolvedVisuals {
    pub fn new(values: Visuals, components: ComponentStyles) -> Self {
        Self {
            values: values.into(),
            components,
        }
    }
    pub fn for_mode(dark: bool) -> Self {
        let v = Visuals::for_mode(dark);
        let components = ComponentStyles::for_mode(&v, dark);
        Self::new(v, components)
    }
}
impl From<Visuals> for ResolvedVisuals {
    fn from(v: Visuals) -> Self {
        let c = ComponentStyles::for_mode(&v, false);
        Self::new(v, c)
    }
}
impl Default for ResolvedVisuals {
    fn default() -> Self {
        Self::for_mode(false)
    }
}
impl std::ops::Deref for ResolvedVisuals {
    type Target = Visuals;
    fn deref(&self) -> &Visuals {
        &self.values
    }
}
impl AsRef<Visuals> for ResolvedVisuals {
    fn as_ref(&self) -> &Visuals {
        self
    }
}
