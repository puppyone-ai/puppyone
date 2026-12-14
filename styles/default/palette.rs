// The same colours supply the built-in recovery palette and an editable
// Default. Only the checkout copy is compiled into the application.
use super::{Edges, Length, Overrides, Style};

pub fn apply<C>(t: &mut Overrides<C>, dark: bool, rgba: impl Fn(u32) -> C) {
    t.style.notification = Some(rgba(0xd56c5eff));
    t.style.notification_text = Some(rgba(0xfffaf8ff));
    t.markdown.content_font = Some("ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, \"Segoe UI\", \"PingFang SC\", \"Hiragino Sans GB\", \"Microsoft YaHei\", \"Noto Sans CJK SC\", \"Apple Color Emoji\", \"Segoe UI Emoji\", \"Noto Color Emoji\", sans-serif".into());
    t.markdown.content_weight = Some(500.0);
    t.markdown.content_letter_spacing = Some(Length::Px(0.0));
    t.markdown.content_line_height = Some(1.75);
    t.markdown.source_line_gap = Some(Length::Em(0.25));
    t.markdown.block_gap = Some(Length::Px(16.0));
    t.markdown.block_radius = Some(Length::Px(10.0));
    t.markdown.paragraph_gap_before = Some(Length::Px(0.0));
    t.markdown.paragraph_gap_after = Some(Length::Px(0.0));
    t.markdown.list_inset = Some(Length::Em(0.25));
    t.markdown.list_marker_width = Some(Length::Em(1.25));
    t.markdown.ordered_marker_suffix_width = Some(Length::Em(0.375));
    t.markdown.list_marker_gap = Some(Length::Em(0.375));
    t.markdown.list_indent_step = Some(Length::Em(1.5));
    t.markdown.list_item_gap = Some(Length::Px(0.0));
    t.markdown.heading_gap_before = Some(Length::Px(8.0));
    t.markdown.heading_gap_after = Some(Length::Px(2.0));
    t.markdown.heading_weight = Some(600.0);
    t.markdown.heading_line_height = Some(1.4);
    t.markdown.heading_border_color = Some(rgba(0x00000000));
    t.markdown.h1_weight = Some(600.0);
    t.markdown.h2_weight = Some(600.0);
    t.markdown.h3_weight = Some(600.0);
    t.markdown.strong_weight = Some(600.0);
    t.markdown.inline_code_background = Some(rgba(0x00000000));
    t.markdown.inline_code_color = Some(None);
    t.markdown.code_font = Some("ui-monospace, SFMono-Regular, \"SF Mono\", Menlo, Monaco, \"Cascadia Mono\", Consolas, \"DejaVu Sans Mono\", \"Liberation Mono\", \"PingFang SC\", \"Microsoft YaHei\", \"Noto Sans Mono CJK SC\", \"Apple Color Emoji\", \"Segoe UI Emoji\", \"Noto Color Emoji\", monospace".into());
    t.markdown.list_marker_weight = Some(400.0);
    t.markdown.list_marker_numeric_variant = Some("tabular-nums".into());
    t.markdown.ordered_marker_align = Some("end".into());
    t.markdown.blockquote_border_width = Some(Length::Px(3.0));
    t.markdown.blockquote_padding_inline = Some(Length::Px(16.0));
    t.markdown.inline_code_padding = Some(Edges([
        Length::Px(0.0),
        Length::Px(0.0),
        Length::Px(0.0),
        Length::Px(0.0),
    ]));
    t.markdown.inline_code_radius = Some(Length::Px(0.0));
    t.markdown.code_block_line_height = Some(Length::Px(20.0));
    t.markdown.code_block_font_weight = Some(500.0);
    t.markdown.code_block_padding = Some(Edges([
        Length::Px(12.0),
        Length::Px(14.0),
        Length::Px(12.0),
        Length::Px(14.0),
    ]));
    t.markdown.table_line_height = Some(1.45);
    t.markdown.table_header_weight = Some(650.0);
    t.markdown.table_background = Some(rgba(0x00000000));
    t.markdown.metadata_font = Some("ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, \"Segoe UI\", \"PingFang SC\", \"Hiragino Sans GB\", \"Microsoft YaHei\", \"Noto Sans CJK SC\", sans-serif".into());
    t.markdown.metadata_font_weight = Some(650.0);
    t.markdown.media_background = Some(rgba(0x000000ff));
    t.markdown.metadata_line_height = Some(Length::Px(14.0));
    t.markdown.code_block_gap_before = Some(Length::Px(14.0));
    t.markdown.code_block_gap_after = Some(Length::Px(16.0));
    t.markdown.table_cell_padding = Some(Edges([
        Length::Px(6.0),
        Length::Px(10.0),
        Length::Px(6.0),
        Length::Px(10.0),
    ]));
    t.markdown.content_size_small = Some(Length::Px(14.0));
    t.markdown.content_size_medium = Some(Length::Px(15.0));
    t.markdown.content_size_large = Some(Length::Px(16.0));
    t.markdown.h1_size_small = Some(Length::Px(21.0));
    t.markdown.h1_size_medium = Some(Length::Px(22.0));
    t.markdown.h1_size_large = Some(Length::Px(24.0));
    t.markdown.h2_size_small = Some(Length::Px(18.0));
    t.markdown.h2_size_medium = Some(Length::Px(19.0));
    t.markdown.h2_size_large = Some(Length::Px(20.0));
    t.markdown.h3_size_small = Some(Length::Px(16.0));
    t.markdown.h3_size_medium = Some(Length::Px(17.0));
    t.markdown.h3_size_large = Some(Length::Px(18.0));
    t.markdown.h4_size_small = Some(Length::Px(15.0));
    t.markdown.h4_size_medium = Some(Length::Px(16.0));
    t.markdown.h4_size_large = Some(Length::Px(17.0));
    t.markdown.h5_size_small = Some(Length::Px(14.0));
    t.markdown.h5_size_medium = Some(Length::Px(15.0));
    t.markdown.h5_size_large = Some(Length::Px(16.0));
    t.markdown.h6_size_small = Some(Length::Px(14.0));
    t.markdown.h6_size_medium = Some(Length::Px(15.0));
    t.markdown.h6_size_large = Some(Length::Px(16.0));
    t.markdown.inline_code_font_size_small = Some(None);
    t.markdown.inline_code_font_size_medium = Some(None);
    t.markdown.inline_code_font_size_large = Some(None);
    t.markdown.table_font_size_small = Some(Length::Px(12.0));
    t.markdown.table_font_size_medium = Some(Length::Px(13.0));
    t.markdown.table_font_size_large = Some(Length::Px(14.0));
    t.markdown.metadata_font_size_small = Some(Length::Px(11.0));
    t.markdown.metadata_font_size_medium = Some(Length::Px(12.0));
    t.markdown.metadata_font_size_large = Some(Length::Px(13.0));
    t.markdown.math_block_font_size_small = Some(Length::Px(18.0));
    t.markdown.math_block_font_size_medium = Some(Length::Px(19.0));
    t.markdown.math_block_font_size_large = Some(Length::Px(20.0));
    t.table.background = Some(rgba(0x00000000));
    t.table.cell_focus_ring = Some(rgba(0x2e87deff));
    t.table.radius = Some(Length::Px(10.0));
    t.style.pane_resizer = Some(rgba(if dark { 0x60a5faff } else { 0x3b82f6ff }));
    if dark {
        t.style.surface_canvas = Some(rgba(0x161616ff));
        t.style.surface_chrome = Some(rgba(0x202020ff));
        t.style.surface_panel = Some(rgba(0x1a1a1aff));
        t.style.surface_panel_raised = Some(rgba(0x222222ff));
        t.style.surface_overlay = Some(rgba(0x2a2a2aff));
        t.style.surface_inset = Some(rgba(0x0d0d0dff));
        t.style.surface_editor = Some(rgba(0x161616ff));
        t.style.canvas = Some(rgba(0x161616ff));
        t.style.control = Some(rgba(0xffffff0b));
        t.style.control_hover = Some(rgba(0xffffff15));
        t.style.text = Some(rgba(0xfafafaff));
        t.style.text_muted = Some(rgba(0xa1a1aaff));
        t.style.text_subtle = Some(rgba(0x71717aff));
        t.style.text_disabled = Some(rgba(0x52525bff));
        t.style.text_inverse = Some(rgba(0x0a0a0aff));
        t.style.border = Some(rgba(0xffffff13));
        t.style.border_strong = Some(rgba(0xffffff21));
        t.style.border_subtle = Some(rgba(0xffffff0d));
        t.style.divider = Some(rgba(0xffffff13));
        t.style.hover = Some(rgba(0xffffff0d));
        t.style.selected = Some(rgba(0xffffff18));
        t.style.active = Some(rgba(0xffffff15));
        t.style.accent = Some(rgba(0x60a5faff));
        t.style.accent_text = Some(rgba(0x93c5fdff));
        t.style.focus_ring = Some(rgba(0x60a5fa73));
        t.style.danger = Some(rgba(0xf87171ff));
        t.style.info = Some(rgba(0x67e8f9ff));
        t.style.success = Some(rgba(0x34d399ff));
        t.style.success_contrast = Some(rgba(0x0a0a0aff));
        t.style.warning = Some(rgba(0xfbbf24ff));
        t.style.backdrop = Some(rgba(0x000000a6));
        t.style.backdrop_strong = Some(rgba(0x000000d1));
        t.style.shadow = Some(rgba(0x00000073));
        t.style.text_fill_hover = Some(rgba(0xffffffff));
        t.style.skeleton_base = Some(rgba(0xffffff0e));
        t.style.skeleton_shimmer = Some(rgba(0xffffff14));
        t.style.skeleton_edge = Some(rgba(0xffffff06));
        t.style.switch_border_on = Some(rgba(0x34d39957));
        t.style.switch_border_off = Some(rgba(0xffffff1a));
        t.style.switch_thumb = Some(rgba(0xf8fafcff));
        t.style.switch_thumb_shadow = Some(rgba(0x0000006b));
        t.style.access_active_bg = Some(rgba(0x22d3ee33));
        t.style.access_active_hover = Some(rgba(0x22d3ee4d));
        t.style.access_active_border = Some(rgba(0x22d3ee52));
        t.style.access_active_text = Some(rgba(0x67e8f9ff));
        t.style.purple = Some(rgba(0xc084fcff));
        t.style.filetree_rail = Some(rgba(0xffffff1a));
        t.style.file_icon_body = Some(rgba(0x222225ff));
        t.style.file_icon_fold = Some(rgba(0x2a2a2dff));
        t.style.file_icon_stroke = Some(rgba(0xffffff2e));
        t.style.file_icon_shadow = Some(rgba(0x00000059));
        t.style.file_accent_default = Some(rgba(0xd4d7d6ff));
        t.style.file_accent_markdown = Some(rgba(0xa9b0baff));
        t.style.file_accent_json = Some(rgba(0xcbcb41ff));
        t.style.file_accent_html = Some(rgba(0xe37933ff));
        t.style.file_accent_pdf = Some(rgba(0xd85a62ff));
        t.style.file_accent_image = Some(rgba(0xa879c9ff));
        t.style.file_accent_audio = Some(rgba(0xa879c9ff));
        t.style.file_accent_video = Some(rgba(0x5aa2c0ff));
        t.style.file_accent_code = Some(rgba(0x5aa2c0ff));
        t.style.file_accent_word = Some(rgba(0x69a5e8ff));
        t.style.file_accent_sheet = Some(rgba(0x8dc149ff));
        t.style.file_accent_presentation = Some(rgba(0xf07a43ff));
        t.style.diff_added_bg = Some(rgba(0x22c55e21));
        t.style.diff_added_text = Some(rgba(0x86efacff));
        t.style.diff_removed_bg = Some(rgba(0xef444424));
        t.style.diff_removed_text = Some(rgba(0xfca5a5ff));
        t.style.editor_line = Some(rgba(0xffffff11));
        t.style.json_key = Some(rgba(0xcbd5e1ff));
        t.style.json_string = Some(rgba(0x7dd3fcff));
        t.style.json_number = Some(rgba(0xc084fcff));
        t.style.json_boolean = Some(rgba(0xfb7185ff));
        t.style.json_null = Some(rgba(0x94a3b8ff));
        t.style.json_icon = Some(rgba(0xcbd5e1ff));
        t.style.scrollbar_thumb = Some(rgba(0xffffff14));
        t.style.scrollbar_thumb_hover = Some(rgba(0xffffff29));
        t.style.cloud_titlebar_bg = Some(rgba(0x263a45ff));
        t.style.cloud_titlebar_text = Some(rgba(0xe4edf1ff));
        t.style.cloud_titlebar_text_muted = Some(rgba(0xafc1c9ff));
        t.style.cloud_titlebar_text_disabled = Some(rgba(0x738991ff));
        t.style.cloud_titlebar_hover = Some(rgba(0xffffff12));
        t.style.cloud_titlebar_active = Some(rgba(0xffffff1f));
        t.style.cloud_titlebar_focus = Some(rgba(0x77bad961));
        t.style.terminal_cursor = Some(rgba(0xd1cec6ff));
        t.style.terminal_black = Some(rgba(0x626059ff));
        t.style.terminal_red = Some(rgba(0xbd8581ff));
        t.style.terminal_green = Some(rgba(0x9ba67bff));
        t.style.terminal_yellow = Some(rgba(0xc2a46cff));
        t.style.terminal_blue = Some(rgba(0x92a9beff));
        t.style.terminal_magenta = Some(rgba(0xb19bbdff));
        t.style.terminal_cyan = Some(rgba(0x8fb2adff));
        t.style.terminal_white = Some(rgba(0xb9b6aeff));
        t.style.terminal_bright_black = Some(rgba(0x807d76ff));
        t.style.terminal_bright_red = Some(rgba(0xcc9692ff));
        t.style.terminal_bright_green = Some(rgba(0xaab78bff));
        t.style.terminal_bright_yellow = Some(rgba(0xd0b47dff));
        t.style.terminal_bright_blue = Some(rgba(0xa2b8caff));
        t.style.terminal_bright_magenta = Some(rgba(0xc1aacbff));
        t.style.terminal_bright_cyan = Some(rgba(0x9fc1bcff));
        t.style.terminal_bright_white = Some(rgba(0xd2cec5ff));
        t.markdown.code_block_background = Some(rgba(0x202020ff));
        t.markdown.syntax_keyword = Some(rgba(0xe5e5e5ff));
        t.markdown.syntax_string = Some(rgba(0xd4d4d4ff));
        t.markdown.syntax_comment = Some(rgba(0xa3a3a3ff));
        t.markdown.syntax_constant = Some(rgba(0xc8c8c8ff));
        t.markdown.syntax_special = Some(rgba(0xedededff));
        t.markdown.syntax_type = Some(rgba(0xbdbdbdff));
        t.markdown.syntax_function = Some(rgba(0xdededeff));
        t.markdown.syntax_property = Some(rgba(0xcfcfcfff));
        t.markdown.syntax_operator = Some(rgba(0xf0f0f0ff));
        t.markdown.syntax_meta = Some(rgba(0xb0b0b0ff));
    } else {
        t.style.surface_canvas = Some(rgba(0xf5f4f0ff));
        t.style.surface_chrome = Some(rgba(0xece9e2ff));
        t.style.surface_panel = Some(rgba(0xfafafaff));
        t.style.surface_panel_raised = Some(rgba(0xffffffff));
        t.style.surface_overlay = Some(rgba(0xfffdf9ff));
        t.style.surface_inset = Some(rgba(0xe7e3dbff));
        t.style.surface_editor = Some(rgba(0xfafafaff));
        t.style.canvas = Some(rgba(0xfafafaff));
        t.style.header = Some(rgba(0xebebebff));
        t.style.sidebar = Some(rgba(0xebebebff));
        t.style.control = Some(rgba(0x2d2b2613));
        t.style.control_hover = Some(rgba(0x2d2b261f));
        t.style.text = Some(rgba(0x292723ff));
        t.style.text_muted = Some(rgba(0x68645cff));
        t.style.text_subtle = Some(rgba(0x928c83ff));
        t.style.text_disabled = Some(rgba(0xb8b1a8ff));
        t.style.text_inverse = Some(rgba(0xfffefaff));
        t.style.border = Some(rgba(0x2d2b2624));
        t.style.border_strong = Some(rgba(0x2d2b263d));
        t.style.border_subtle = Some(rgba(0x2d2b2613));
        t.style.divider = Some(rgba(0x2d2b261b));
        t.style.hover = Some(rgba(0x2d2b2611));
        t.style.selected = Some(rgba(0x2d2b261d));
        t.style.active = Some(rgba(0x2d2b261a));
        t.style.accent = Some(rgba(0x4599dfff));
        t.style.accent_text = Some(rgba(0x226ca4ff));
        t.style.focus_ring = Some(rgba(0x4599df57));
        t.style.danger = Some(rgba(0xdc2626ff));
        t.style.info = Some(rgba(0x0277a8ff));
        t.style.success = Some(rgba(0x168145ff));
        t.style.success_contrast = Some(rgba(0xfffefaff));
        t.style.warning = Some(rgba(0xb46b08ff));
        t.style.backdrop = Some(rgba(0x29272338));
        t.style.backdrop_strong = Some(rgba(0x29272352));
        t.style.shadow = Some(rgba(0x211f1c1f));
        t.style.text_fill_hover = Some(rgba(0x22201dff));
        t.style.skeleton_base = Some(rgba(0x2d2b260e));
        t.style.skeleton_shimmer = Some(rgba(0xffffff9e));
        t.style.skeleton_edge = Some(rgba(0x2d2b2609));
        t.style.switch_border_on = Some(rgba(0x15803d47));
        t.style.switch_border_off = Some(rgba(0x2d2b261f));
        t.style.switch_thumb = Some(rgba(0xfffdf9ff));
        t.style.switch_thumb_shadow = Some(rgba(0x2d2b262e));
        t.style.access_active_bg = Some(rgba(0x0284c747));
        t.style.access_active_hover = Some(rgba(0x0284c75c));
        t.style.access_active_border = Some(rgba(0x0284c757));
        t.style.access_active_text = Some(rgba(0x075985ff));
        t.style.purple = Some(rgba(0x7457a6ff));
        t.style.filetree_rail = Some(rgba(0x2d2b2624));
        t.style.file_icon_body = Some(rgba(0xf0ede6ff));
        t.style.file_icon_fold = Some(rgba(0xe1ddd4ff));
        t.style.file_icon_stroke = Some(rgba(0x2d2b264f));
        t.style.file_icon_shadow = Some(rgba(0x2d2b2624));
        t.style.file_accent_default = Some(rgba(0x62736aff));
        t.style.file_accent_markdown = Some(rgba(0x527391ff));
        t.style.file_accent_json = Some(rgba(0x91790bff));
        t.style.file_accent_html = Some(rgba(0xb8662cff));
        t.style.file_accent_pdf = Some(rgba(0xc44b55ff));
        t.style.file_accent_image = Some(rgba(0x8465a5ff));
        t.style.file_accent_audio = Some(rgba(0x8465a5ff));
        t.style.file_accent_video = Some(rgba(0x397c8fff));
        t.style.file_accent_code = Some(rgba(0x397c8fff));
        t.style.file_accent_word = Some(rgba(0x3f70a8ff));
        t.style.file_accent_sheet = Some(rgba(0x5f844aff));
        t.style.file_accent_presentation = Some(rgba(0xbd5d34ff));
        t.style.diff_added_bg = Some(rgba(0x16a34a1a));
        t.style.diff_added_text = Some(rgba(0x166534ff));
        t.style.diff_removed_bg = Some(rgba(0xdc26261a));
        t.style.diff_removed_text = Some(rgba(0x991b1bff));
        t.style.editor_line = Some(rgba(0x2d2b2612));
        t.style.json_key = Some(rgba(0x383631ff));
        t.style.json_string = Some(rgba(0x116329ff));
        t.style.json_number = Some(rgba(0x6d56b5ff));
        t.style.json_boolean = Some(rgba(0xb42318ff));
        t.style.json_null = Some(rgba(0x6f6a60ff));
        t.style.json_icon = Some(rgba(0x68645cff));
        t.style.scrollbar_thumb = Some(rgba(0x2d2b2621));
        t.style.scrollbar_thumb_hover = Some(rgba(0x2d2b2638));
        t.style.cloud_titlebar_bg = Some(rgba(0xdbeaf1ff));
        t.style.cloud_titlebar_text = Some(rgba(0x263f4bff));
        t.style.cloud_titlebar_text_muted = Some(rgba(0x516b77ff));
        t.style.cloud_titlebar_text_disabled = Some(rgba(0x80939bff));
        t.style.cloud_titlebar_hover = Some(rgba(0xffffff6b));
        t.style.cloud_titlebar_active = Some(rgba(0x263f4b17));
        t.style.cloud_titlebar_focus = Some(rgba(0x3a7c9957));
        t.style.terminal_cursor = Some(rgba(0x80786dff));
        t.style.terminal_black = Some(rgba(0x5d574fff));
        t.style.terminal_red = Some(rgba(0xa66b65ff));
        t.style.terminal_green = Some(rgba(0x687a55ff));
        t.style.terminal_yellow = Some(rgba(0x98774bff));
        t.style.terminal_blue = Some(rgba(0x687f9fff));
        t.style.terminal_magenta = Some(rgba(0x86709aff));
        t.style.terminal_cyan = Some(rgba(0x668789ff));
        t.style.terminal_white = Some(rgba(0x8f877cff));
        t.style.terminal_bright_black = Some(rgba(0x9a9287ff));
        t.style.terminal_bright_red = Some(rgba(0xb77c75ff));
        t.style.terminal_bright_green = Some(rgba(0x778a62ff));
        t.style.terminal_bright_yellow = Some(rgba(0xa9895aff));
        t.style.terminal_bright_blue = Some(rgba(0x7890adff));
        t.style.terminal_bright_magenta = Some(rgba(0x967faaff));
        t.style.terminal_bright_cyan = Some(rgba(0x789799ff));
        t.style.terminal_bright_white = Some(rgba(0x766f65ff));
        t.markdown.code_block_background = Some(rgba(0xf2f2f2ff));
        t.markdown.syntax_keyword = Some(rgba(0x333333ff));
        t.markdown.syntax_string = Some(rgba(0x4a4a4aff));
        t.markdown.syntax_comment = Some(rgba(0x6b6b6bff));
        t.markdown.syntax_constant = Some(rgba(0x3f3f3fff));
        t.markdown.syntax_special = Some(rgba(0x2f2f2fff));
        t.markdown.syntax_type = Some(rgba(0x555555ff));
        t.markdown.syntax_function = Some(rgba(0x383838ff));
        t.markdown.syntax_property = Some(rgba(0x4c4c4cff));
        t.markdown.syntax_operator = Some(rgba(0x2b2b2bff));
        t.markdown.syntax_meta = Some(rgba(0x5f5f5fff));
    }
}

/// Fill missing roles after applying the author's base colours. A role set
/// explicitly (including transparent) always wins. The host and a copy of
/// Default run the same code, with their own native colour type.
pub fn derived<C: Copy>(
    s: &mut Style<Option<C>>,
    dark: bool,
    blend: impl Fn(C, f32, C, f32) -> C,
    transparent: C,
) {
    let mix = |a: Option<C>, wa, b: Option<C>, wb| a.zip(b).map(|(a, b)| blend(a, wa, b, wb));
    let fade = |a: Option<C>, wa, wb| mix(a, wa, Some(transparent), wb);

    s.surface_terminal = s.surface_terminal.or(s.surface_editor);
    s.chrome = s.chrome.or(s.surface_chrome);
    s.panel = s.panel.or(s.surface_panel);
    s.panel_raised = s.panel_raised.or(s.surface_panel_raised);
    s.overlay = s.overlay.or(s.surface_overlay);
    s.inset = s.inset.or(s.surface_inset);
    if dark {
        s.header = s.header.or(s.surface_chrome);
        s.sidebar = s.sidebar.or(s.surface_chrome);
        s.composer_edge = s.composer_edge.or(fade(s.text, 0.26, 0.74));
        s.agent_sidebar = s.agent_sidebar.or(s.sidebar);
        s.user_bubble = s.user_bubble.or(fade(s.text, 0.10, 0.9));
        s.project_card_tab = s
            .project_card_tab
            .or(mix(s.panel_raised, 0.84, s.canvas, 0.16));
        s.project_card_hover_bg = s.project_card_hover_bg.or(mix(s.panel, 0.94, s.text, 0.06));
        s.text_selection_bg = s.text_selection_bg.or(fade(s.accent, 0.28, 0.72));
        s.tree_guide = s.tree_guide.or(mix(s.sidebar, 0.90, s.text, 0.10));
    } else {
        s.composer_edge = s.composer_edge.or(fade(s.text, 0.42, 0.58));
        s.agent_sidebar = s.agent_sidebar.or(mix(s.sidebar, 0.4, s.canvas, 0.6));
        s.user_bubble = s.user_bubble.or(fade(s.text, 0.085, 0.915));
        s.project_card_tab = s.project_card_tab.or(mix(s.inset, 0.52, s.panel, 0.48));
        s.project_card_hover_bg = s.project_card_hover_bg.or(s.overlay);
        s.text_selection_bg = s.text_selection_bg.or(fade(s.accent, 0.22, 0.78));
        s.tree_guide = s.tree_guide.or(mix(s.sidebar, 0.94, s.text, 0.06));
    }

    s.shell_divider = s.shell_divider.or(fade(s.text, 0.10, 0.90));
    s.sidebar_divider = s.sidebar_divider.or(fade(s.text, 0.075, 0.925));
    s.header_divider = s.header_divider.or(s.shell_divider);
    s.sidebar_text = s.sidebar_text.or(mix(s.text_muted, 0.84, s.text, 0.16));
    s.sidebar_utility = s.sidebar_utility.or(mix(s.text_muted, 0.8, s.sidebar, 0.2));
    s.agent_sidebar_utility =
        s.agent_sidebar_utility
            .or(mix(s.text_muted, 0.8, s.agent_sidebar, 0.2));
    s.ink_tertiary = s.ink_tertiary.or(fade(s.text_subtle, 0.78, 0.22));
    s.ink_faint = s.ink_faint.or(fade(s.text_subtle, 0.45, 0.55));
    s.terminal_fg = s.terminal_fg.or(mix(s.text, 0.7, s.text_muted, 0.3));
    s.composer_focus = s.composer_focus.or(s.composer_edge);
    s.chat_placeholder = s.chat_placeholder.or(s.ink_faint);
    s.chat_row_hover = s.chat_row_hover.or(fade(s.hover, 0.86, 0.14));
    s.chat_control = s.chat_control.or(mix(s.header, 0.82, s.panel_raised, 0.18));
    s.chat_tool_action = s
        .chat_tool_action
        .or(mix(s.sidebar_text, 0.22, s.text_subtle, 0.78));
    s.chat_tool_active = s
        .chat_tool_active
        .or(mix(s.text, 0.65, s.sidebar_text, 0.35));
    s.chat_tool_subject = s
        .chat_tool_subject
        .or(mix(s.sidebar_text, 0.58, s.text_subtle, 0.42));
    s.chat_tool_ok = s.chat_tool_ok.or(mix(s.success, 0.78, s.text, 0.22));
    s.chat_tool_bad = s.chat_tool_bad.or(mix(s.danger, 0.78, s.text, 0.22));
    s.pane_resizer = s.pane_resizer.or(s.accent);
    s.pane_resizer_hover = s
        .pane_resizer_hover
        .or(mix(s.pane_resizer, 0.55, s.divider, 0.45));
    s.pane_resizer_active = s.pane_resizer_active.or(s.pane_resizer);
    s.text_selection_inactive_bg =
        s.text_selection_inactive_bg
            .or(fade(s.text_selection_bg, 0.55, 0.45));
    s.terminal_selection = s.terminal_selection.or(s.text_selection_bg);
    s.terminal_selection_inactive = s
        .terminal_selection_inactive
        .or(s.text_selection_inactive_bg);
}
