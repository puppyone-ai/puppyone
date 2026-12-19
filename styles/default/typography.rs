// Small, medium and large. The Agent table inherits all other roles.
use super::{ConversationType, EditorType, HeaderType, Metrics, RightType, SidebarType, UiType};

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

/// Compact ADE controls, table cells and the shared base for sparse styles.
/// Default's reading roles are selected separately below.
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

pub const PRODUCT: &[Metrics; 3] = &[SMALL, MEDIUM, LARGE];
pub const AGENT: &[Metrics; 3] = &[SMALL_AGENT, MEDIUM_AGENT, LARGE_AGENT];

const fn conversation(m: Metrics) -> ConversationType {
    ConversationType {
        content: m.ui.body,
        weight: 430.,
        reply_weight: 500.,
        unread: m.left.content,
    }
}

pub const CONVERSATION: &[ConversationType; 3] = &[
    conversation(SMALL_AGENT),
    conversation(MEDIUM_AGENT),
    conversation(LARGE_AGENT),
];
