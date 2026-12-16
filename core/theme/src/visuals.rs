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
    pub spacing: Spacing,
    pub corners: Corners,
    pub labels: Labels,
    pub lines: Lines,
    pub chat: Chat,
    pub tools: Tools,
    pub attachments: Attachments,
    pub marks: MachineMarks,
    pub sidebar: Sidebar,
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
        self.sidebar.validate()?;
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
    led_outer, led_core, attention_outer, attention_dot, account_attention_dot, more_dot, swatch, swatch_fill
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
    pub veil: u32,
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
    code_header, diff_added, diff_removed, approval_border, approval_backdrop, approval_icon, disabled_text, disabled_surface, hover, placeholder, focus, lane_track, grid, now_line, code_tint, dark_sidebar, sidebar_threshold,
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
        component_defaults::components(v, dark)
    }

    pub fn validate(&self) -> Result<(), String> {
        let Self {
            header_height,
            header_mark,
            header_leading,
            header_trailing,
            header_title_gap,
            location: _,
            header_secondary: _,
            compact_account: _,
            machine_details: _,
            tile_badges: _,
            sidebar_width,
            tile_center,
            sidebar_divider,
            sidebar_customization,
            attachment_padding,
            launcher_inset,
            new_machine_gap,
            dialog_padding,
            prompt_padding,
            history_padding,
            model_menu_gap,
            code_padding,
        } = *self;
        if sidebar_width.is_some_and(|w| !(200.0..=520.).contains(&w))
            || !(32.0..=96.).contains(&header_height)
            || !(8.0..=22.).contains(&header_mark)
            || !(22.0..=64.).contains(&tile_center)
            || ![
                header_leading,
                header_trailing,
                header_title_gap,
                sidebar_divider,
                sidebar_customization,
                attachment_padding,
                launcher_inset,
                new_machine_gap,
                dialog_padding,
                prompt_padding,
                history_padding,
                model_menu_gap,
                code_padding,
            ]
            .into_iter()
            .all(|v| (0.0..=96.).contains(&v))
        {
            return Err("Invalid header, tile centre or inset in components.rs".into());
        }
        Ok(())
    }
}

/// The validated roles and their source measurements travel together.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedVisuals {
    values: std::sync::Arc<Visuals>,
    pub components: Components,
}

impl ResolvedVisuals {
    pub fn new(values: Visuals, components: Components) -> Self {
        Self {
            values: values.into(),
            components,
        }
    }
    pub fn for_mode(dark: bool) -> Self {
        let v = Visuals::for_mode(dark);
        let components = Components::for_mode(&v, dark);
        Self::new(v, components)
    }
}
impl From<Visuals> for ResolvedVisuals {
    fn from(v: Visuals) -> Self {
        let c = Components::for_mode(&v, false);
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
