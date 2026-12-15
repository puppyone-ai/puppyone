//! Pure preference contracts shared between `po-client` (`settings::preference_types`)
//! and `po-ui` (theme & typography): default theme pack id, sidebar pane bounds,
//! text scale preset, and font selection models. Zero UI framework dependency.
use serde::{Deserialize, Serialize};

/// The built-in Sub Theme used until preferences load (`default.neutral`).
pub const DEFAULT_PACK: &str = "default.neutral";

#[path = "../../../styles/default/panes.rs"]
mod default_panes;

/// Pane width defaults & minimums shared between persisted preferences and layout.
pub mod pane {
    pub use super::default_panes::{
        DEFAULT_AGENT_WIDTH, DEFAULT_EXPLORER_WIDTH, DEFAULT_RIGHT_SIDEBAR_WIDTH,
    };
    pub const MIN_EXPLORER_WIDTH: f32 = 220.;
    pub const MIN_RIGHT_SIDEBAR_WIDTH: f32 = 320.;
}

/// Three product text presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scale {
    Small,
    #[default]
    Medium,
    Large,
}

/// `BUILTIN_FONT_IDS`.
pub mod font_ids {
    pub const SYSTEM_SANS: &str = "builtin:system-sans";
    pub const SYSTEM_SERIF: &str = "builtin:system-serif";
    pub const SYSTEM_MONO: &str = "builtin:system-mono";
    pub const TERMINAL_SYSTEM_MONO: &str = "builtin:terminal-system-mono";
    /// Retired with the bundled Geist faces: a stored preference naming one
    /// reads as the system face of its role.
    pub const GEIST_SANS: &str = "builtin:geist-sans";
    pub const GEIST_MONO: &str = "builtin:geist-mono";
}

/// Validates `<scheme>:<name>` font identifiers stored in preferences.
pub fn valid_font_id(id: &str) -> bool {
    let Some((scheme, name)) = id.split_once(':') else {
        return false;
    };
    let mut s = scheme.chars();
    let mut n = name.chars();
    s.next().is_some_and(|c| c.is_ascii_lowercase())
        && scheme.len() <= 32
        && s.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && n.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && name.len() <= 128
        && n.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Retired built-in font IDs replaced by their role's system font.
pub fn retired_font_id(id: &str) -> bool {
    id == font_ids::GEIST_SANS || id == font_ids::GEIST_MONO
}

/// `ContentFontPreference`: the editor content follows the Sub Theme unless
/// the user picked a catalog font.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "kebab-case")]
pub enum ContentFont {
    #[default]
    FollowTheme,
    Explicit {
        #[serde(rename = "fontId")]
        font_id: String,
    },
}

/// The font half of `TypographyPreferences` (the scale is `text_scale`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Selection {
    pub content_font: ContentFont,
    pub code_font_id: String,
    pub terminal_font_id: String,
}

impl Selection {
    /// `normalizeFontId` on a stored selection: a syntactically invalid id
    /// is the role's default; a valid unknown id is kept (resolution falls
    /// back, so an imported font that returns is honoured again).
    pub fn normalized(&self) -> Self {
        let id = |value: &str, default: &str| {
            let value = value.trim();
            if valid_font_id(value) && !retired_font_id(value) {
                value.to_owned()
            } else {
                default.to_owned()
            }
        };
        let defaults = Self::default();
        Self {
            content_font: match &self.content_font {
                ContentFont::Explicit { font_id }
                    if valid_font_id(font_id.trim()) && !retired_font_id(font_id.trim()) =>
                {
                    ContentFont::Explicit {
                        font_id: font_id.trim().to_owned(),
                    }
                }
                _ => ContentFont::FollowTheme,
            },
            code_font_id: id(&self.code_font_id, &defaults.code_font_id),
            terminal_font_id: id(&self.terminal_font_id, &defaults.terminal_font_id),
        }
    }
}

impl Default for Selection {
    fn default() -> Self {
        Self {
            content_font: ContentFont::FollowTheme,
            code_font_id: font_ids::SYSTEM_MONO.into(),
            terminal_font_id: font_ids::TERMINAL_SYSTEM_MONO.into(),
        }
    }
}

/// Application-chrome roles (`--po-type-ui-*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiType {
    pub glyph: f32,
    pub micro: f32,
    pub caption: f32,
    pub hint: f32,
    pub meta: f32,
    pub label: f32,
    pub control: f32,
    pub body: f32,
    pub body_large: f32,
    pub section_title: f32,
    pub title: f32,
    pub heading: f32,
    pub page_title: f32,
    pub display: f32,
    pub hero: f32,
}
/// Left sidebar (`--po-type-left-sidebar-*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SidebarType {
    pub content: f32,
    pub meta: f32,
    pub line_height: f32,
}
/// Header (`--po-type-header-*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeaderType {
    pub content: f32,
    pub line_height: f32,
    pub meta: f32,
    pub meta_line_height: f32,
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
/// Right sidebar: Agent conversation, controls and terminal (`--po-type-right-sidebar-*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RightType {
    pub content: f32,
    pub control_line_height: f32,
    pub meta: f32,
    pub meta_line_height: f32,
    pub caption: f32,
    pub caption_line_height: f32,
    pub micro: f32,
    pub micro_line_height: f32,
    pub code: f32,
    pub terminal: f32,
    pub heading1: f32,
    pub heading2: f32,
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

const SMALL: Metrics = Metrics {
    control_size: 30.,
    ui: UiType {
        glyph: 8.,
        micro: 10.,
        caption: 11.,
        hint: 12.,
        meta: 12.,
        label: 13.,
        control: 13.,
        body: 13.,
        body_large: 14.,
        section_title: 15.,
        title: 16.,
        heading: 18.,
        page_title: 20.,
        display: 24.,
        hero: 28.,
    },
    left: SidebarType {
        content: 13.,
        meta: 11.,
        line_height: 18.,
    },
    header: HeaderType {
        content: 13.,
        line_height: 18.,
        meta: 12.,
        meta_line_height: 17.,
    },
    editor: EditorType {
        content: 14.,
        line_height: 28.,
        data: 12.,
        code: 12.,
        headings: [21., 18., 16., 15., 14., 14.],
    },
    right: RightType {
        content: 13.,
        control_line_height: 18.,
        meta: 12.,
        meta_line_height: 18.,
        caption: 11.,
        caption_line_height: 16.,
        micro: 10.,
        micro_line_height: 14.,
        code: 12.,
        terminal: 12.,
        heading1: 19.,
        heading2: 15.,
    },
};
const MEDIUM: Metrics = Metrics {
    control_size: 32.,
    ui: UiType {
        glyph: 8.,
        micro: 11.,
        caption: 12.,
        hint: 13.,
        meta: 13.,
        label: 14.,
        control: 14.,
        body: 14.,
        body_large: 15.,
        section_title: 16.,
        title: 17.,
        heading: 19.,
        page_title: 21.,
        display: 25.,
        hero: 29.,
    },
    left: SidebarType {
        content: 14.,
        meta: 12.,
        line_height: 19.,
    },
    header: HeaderType {
        content: 14.,
        line_height: 19.,
        meta: 13.,
        meta_line_height: 18.,
    },
    editor: EditorType {
        content: 15.,
        line_height: 30.,
        data: 13.,
        code: 13.,
        headings: [22., 19., 17., 16., 15., 15.],
    },
    right: RightType {
        content: 14.,
        control_line_height: 19.,
        meta: 13.,
        meta_line_height: 19.,
        caption: 12.,
        caption_line_height: 17.,
        micro: 11.,
        micro_line_height: 15.,
        code: 13.,
        terminal: 13.,
        heading1: 20.,
        heading2: 16.,
    },
};
const LARGE: Metrics = Metrics {
    control_size: 34.,
    ui: UiType {
        glyph: 8.,
        micro: 12.,
        caption: 13.,
        hint: 14.,
        meta: 14.,
        label: 16.,
        control: 16.,
        body: 16.,
        body_large: 16.,
        section_title: 18.,
        title: 19.,
        heading: 21.,
        page_title: 23.,
        display: 27.,
        hero: 31.,
    },
    left: SidebarType {
        content: 16.,
        meta: 14.,
        line_height: 21.,
    },
    header: HeaderType {
        content: 16.,
        line_height: 21.,
        meta: 14.,
        meta_line_height: 19.,
    },
    editor: EditorType {
        content: 16.,
        line_height: 32.,
        data: 14.,
        code: 14.,
        headings: [24., 20., 18., 17., 16., 16.],
    },
    right: RightType {
        content: 16.,
        control_line_height: 21.,
        meta: 14.,
        meta_line_height: 20.,
        caption: 13.,
        caption_line_height: 18.,
        micro: 12.,
        micro_line_height: 16.,
        code: 14.,
        terminal: 14.,
        heading1: 23.,
        heading2: 18.,
    },
};

impl Scale {
    pub fn delta(self) -> f32 {
        match self {
            Self::Small => -1.,
            Self::Medium => 0.,
            Self::Large => 1.,
        }
    }
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Small => "settings.typography.textSize.scale.small",
            Self::Medium => "settings.typography.textSize.scale.medium",
            Self::Large => "settings.typography.textSize.scale.large",
        }
    }
    pub fn metrics(self) -> &'static Metrics {
        match self {
            Self::Small => &SMALL,
            Self::Medium => &MEDIUM,
            Self::Large => &LARGE,
        }
    }
    /// The preset's table in the ADE View (see [`MEDIUM_AGENT`]).
    pub fn agent_metrics(self) -> &'static Metrics {
        match self {
            Self::Small => &SMALL_AGENT,
            Self::Medium => &MEDIUM_AGENT,
            Self::Large => &LARGE_AGENT,
        }
    }
    /// Re-scale a size authored against the Medium preset. Sizes that name a
    /// Medium UI/editor role follow that role's table entry; any other literal
    /// keeps the preset's step so ad hoc sizes still move with the user scale.
    pub fn scale_medium(self, medium: f32) -> f32 {
        if self == Self::Medium {
            return medium;
        }
        let from = MEDIUM;
        let to = self.metrics();
        let pairs = [
            (from.ui.micro, to.ui.micro),
            (from.ui.caption, to.ui.caption),
            (from.ui.meta, to.ui.meta),
            (from.ui.label, to.ui.label),
            (from.ui.body_large, to.ui.body_large),
            (from.ui.section_title, to.ui.section_title),
            (from.ui.title, to.ui.title),
            (from.ui.heading, to.ui.heading),
            (from.ui.page_title, to.ui.page_title),
            (from.ui.display, to.ui.display),
            (from.ui.hero, to.ui.hero),
            (from.editor.headings[1], to.editor.headings[1]),
            (from.editor.headings[0], to.editor.headings[0]),
        ];
        pairs
            .iter()
            .find(|(m, _)| (*m - medium).abs() < 0.01)
            .map(|(_, v)| *v)
            .unwrap_or(medium + self.delta())
    }
}

/// The ADE View (`WorkspaceView::Agent`) sets its sidebar and conversation,
/// which share the left role, a step under the product's table, as Codex's
/// sidebar does: 13px text and 12px meta at Medium instead of 14 and 12.
/// Every other role keeps the preset.
const SMALL_AGENT: Metrics = Metrics {
    left: SidebarType {
        content: 12.,
        meta: 11.,
        line_height: 17.,
    },
    ..SMALL
};
const MEDIUM_AGENT: Metrics = Metrics {
    left: SidebarType {
        content: 13.,
        meta: 12.,
        line_height: 18.,
    },
    ..MEDIUM
};
const LARGE_AGENT: Metrics = Metrics {
    left: SidebarType {
        content: 15.,
        meta: 13.,
        line_height: 20.,
    },
    ..LARGE
};

#[cfg(test)]
#[path = "../../../tests/regression/ui/unit/po_contracts/ui_preferences.rs"]
mod unit_tests;
