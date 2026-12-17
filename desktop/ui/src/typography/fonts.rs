//! The product font catalog and its locale fallbacks; no window dependency.
//!
//! Ports `src/features/typography/fontCatalog.ts` (catalog, role resolution,
//! stored preference parsing with every legacy version) and
//! `src/styles/typography/locales.css` (script fallbacks per `lang`). The
//! GPUI projection — which of these families are installed, and the cascade
//! list built from the rest — lives in `ui::fonts`.
use super::Scale;
pub use po_contracts::ui_preferences::{
    ContentFont, Selection, font_ids as ids, retired_font_id as retired, valid_font_id,
};
use serde_json::Value;

/// `TYPOGRAPHY_PREFERENCE_VERSION`.
pub const PREFERENCE_VERSION: u64 = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Ui,
    Content,
    Code,
    Terminal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Sans,
    Serif,
    Monospace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Bundled,
    System,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    /// The trusted primary family list; locale and Emoji fallbacks are
    /// product-owned (`stack`).
    pub family: &'static [&'static str],
    pub category: Category,
    pub source: Source,
    pub roles: &'static [Role],
}
impl Entry {
    pub fn serves(&self, role: Role) -> bool {
        self.roles.contains(&role)
    }
}

/// The built-in catalog, in catalog order. The families are the faces of
/// `assets/typography/fonts.json` (`platform::fonts`).
pub fn catalog() -> &'static [Entry; 4] {
    static CATALOG: std::sync::LazyLock<[Entry; 4]> = std::sync::LazyLock::new(|| {
        let faces = crate::platform::fonts::faces();
        let source = |face: &crate::platform::fonts::Face| {
            if face.files.is_empty() {
                Source::System
            } else {
                Source::Bundled
            }
        };
        [
            Entry {
                id: ids::SYSTEM_SANS,
                label: "System",
                description: "Use the native sans-serif font from this device.",
                family: &faces.sans.stack,
                category: Category::Sans,
                source: source(&faces.sans),
                roles: &[Role::Ui, Role::Content],
            },
            Entry {
                id: ids::SYSTEM_SERIF,
                label: "Serif",
                description: "A quiet system serif stack for long-form reading.",
                family: &faces.serif.stack,
                category: Category::Serif,
                source: source(&faces.serif),
                roles: &[Role::Content],
            },
            Entry {
                id: ids::SYSTEM_MONO,
                label: "System Mono",
                description: "Use the native monospaced font from this device.",
                family: &faces.mono.stack,
                category: Category::Monospace,
                source: source(&faces.mono),
                roles: &[Role::Code],
            },
            Entry {
                id: ids::TERMINAL_SYSTEM_MONO,
                label: "Terminal Mono",
                description: "The metric-stable native terminal stack.",
                family: &faces.terminal.stack,
                category: Category::Monospace,
                source: source(&faces.terminal),
                roles: &[Role::Terminal],
            },
        ]
    });
    &CATALOG
}

/// `PRODUCT_FONT_ID_BY_ROLE`.
fn product_font(role: Role) -> &'static str {
    match role {
        Role::Ui | Role::Content => ids::SYSTEM_SANS,
        Role::Code => ids::SYSTEM_MONO,
        Role::Terminal => ids::TERMINAL_SYSTEM_MONO,
    }
}

/// Where the editor content font came from (`ResolvedContentFontDecision`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentSource {
    Theme,
    User,
    Fallback,
}

/// `ResolvedTypography` without the scale.
#[derive(Debug, PartialEq, Eq)]
pub struct Resolved {
    pub ui: &'static Entry,
    pub content: &'static Entry,
    pub editor_content_override: Option<&'static Entry>,
    pub editor_content_source: ContentSource,
    pub code: &'static Entry,
    pub terminal: &'static Entry,
}

/// `resolveTypography` against the built-in catalog.
pub fn resolve(selection: &Selection) -> Resolved {
    let (editor_content_override, editor_content_source) = match &selection.content_font {
        ContentFont::FollowTheme => (None, ContentSource::Theme),
        ContentFont::Explicit { font_id } => match find(font_id, Role::Content) {
            Some(entry) => (Some(entry), ContentSource::User),
            None => (
                Some(for_role(product_font(Role::Content), Role::Content)),
                ContentSource::Fallback,
            ),
        },
    };
    Resolved {
        ui: for_role(product_font(Role::Ui), Role::Ui),
        content: for_role(product_font(Role::Content), Role::Content),
        editor_content_override,
        editor_content_source,
        code: for_role(&selection.code_font_id, Role::Code),
        terminal: for_role(&selection.terminal_font_id, Role::Terminal),
    }
}

/// `getFontCatalogEntries`.
pub fn entries(role: Role) -> impl Iterator<Item = &'static Entry> {
    catalog().iter().filter(move |e| e.serves(role))
}

fn find(id: &str, role: Role) -> Option<&'static Entry> {
    catalog().iter().find(|e| e.id == id && e.serves(role))
}

/// `resolveFontForRole`: the request, else the product font, else the first
/// compatible entry.
fn for_role(requested: &str, role: Role) -> &'static Entry {
    find(requested, role)
        .or_else(|| find(product_font(role), role))
        .or_else(|| entries(role).next())
        .expect("the built-in catalog serves every role")
}

/// `FONT_ID_PATTERN`: `/^[a-z][a-z0-9-]{0,31}:[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/`.
/// `parseTypographyPreferences`: the stored `puppyone.desktop.typography`
/// value, with every legacy shape migrated. Anything unreadable is the
/// default.
pub fn parse_preferences(value: Option<&str>) -> (Selection, Scale) {
    let Some(parsed) = value
        .and_then(|v| serde_json::from_str::<Value>(v).ok())
        .filter(Value::is_object)
    else {
        return (Selection::default(), Scale::Medium);
    };
    let selection = Selection {
        content_font: parse_content_font(&parsed),
        code_font_id: normalize_font_id(parsed.get("codeFontId"), Role::Code),
        terminal_font_id: normalize_font_id(parsed.get("terminalFontId"), Role::Terminal),
    };
    (selection, parse_scale(&parsed))
}

fn version(parsed: &Value) -> Option<f64> {
    parsed.get("version").and_then(Value::as_f64)
}
fn version_in(parsed: &Value, versions: &[u64]) -> bool {
    version(parsed).is_some_and(|v| versions.iter().any(|&w| v == w as f64))
}

fn parse_content_font(parsed: &Value) -> ContentFont {
    if version_in(parsed, &[PREFERENCE_VERSION, 10, 9, 8, 7, 6, 5, 4]) {
        let Some(content) = parsed.get("contentFont").filter(|v| v.is_object()) else {
            return ContentFont::FollowTheme;
        };
        return match content.get("mode").and_then(Value::as_str) {
            Some("follow-theme") => ContentFont::FollowTheme,
            Some("explicit") => {
                let font_id = content
                    .get("fontId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim();
                if valid_font_id(font_id) && !retired(font_id) {
                    ContentFont::Explicit {
                        font_id: font_id.into(),
                    }
                } else {
                    ContentFont::FollowTheme
                }
            }
            _ => ContentFont::FollowTheme,
        };
    }
    let legacy = parsed
        .get("contentFontId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    if legacy.is_empty() || legacy == "theme" {
        return ContentFont::FollowTheme;
    }
    // Geist meant "the theme" before v3 and is retired since: both read as
    // the theme's font.
    if retired(legacy) {
        return ContentFont::FollowTheme;
    }
    let font_id = normalize_font_id(Some(&Value::from(legacy)), Role::Content);
    ContentFont::Explicit { font_id }
}

/// `DEFAULT_FONT_ID_BY_ROLE`.
fn default_font(role: Role) -> &'static str {
    product_font(role)
}

/// `normalizeFontId`: a syntactically valid id is kept even when the catalog
/// does not know it (resolution falls back later, so an imported font that
/// returns is honoured again); a retired built-in id is the role's default.
fn normalize_font_id(value: Option<&Value>, role: Role) -> String {
    match value.and_then(Value::as_str).map(str::trim) {
        Some(id) if valid_font_id(id) && !retired(id) => id.into(),
        _ => default_font(role).into(),
    }
}

/// The built-in ids of the bundled faces the app no longer ships.
fn parse_scale(parsed: &Value) -> Scale {
    let normalize = |v: Option<&Value>| match v.and_then(Value::as_str) {
        Some("small") => Scale::Small,
        Some("large") => Scale::Large,
        _ => Scale::Medium,
    };
    if version_in(parsed, &[PREFERENCE_VERSION]) {
        return normalize(parsed.get("scale"));
    }
    // Versions 6–10 stored independent surface scales; the editor was the
    // primary reading-size choice, so it is the migration source.
    if version_in(parsed, &[10, 9, 8, 7, 6])
        && let Some(scales) = parsed.get("scales").filter(|v| v.is_object())
    {
        return normalize(scales.get("editor"));
    }
    let content = parsed
        .get("sizes")
        .filter(|v| v.is_object())
        .and_then(|sizes| sizes.get("content"))
        .filter(|v| v.is_object());
    let Some(size) = content
        .filter(|c| c.get("mode").and_then(Value::as_str) == Some("explicit"))
        .and_then(|c| c.get("sizePx"))
        .and_then(Value::as_f64)
    else {
        return Scale::Medium;
    };
    // `inferLegacyScale`: the nearest preset, the smaller one on a tie.
    [
        (14., Scale::Small),
        (15., Scale::Medium),
        (16., Scale::Large),
    ]
    .into_iter()
    .fold((f64::INFINITY, Scale::Medium), |best, (preset, scale)| {
        let distance = (preset - size).abs();
        if distance < best.0 {
            (distance, scale)
        } else {
            best
        }
    })
    .1
}

/// `--po-font-emoji`.
pub const EMOJI: [&str; 3] = ["Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji"];

/// CSS `:lang(range)`: the tag itself or any subtag extension of it.
fn lang_matches(locale: &str, range: &str) -> bool {
    let Some((prefix, rest)) = locale.split_at_checked(range.len()) else {
        return false;
    };
    prefix.eq_ignore_ascii_case(range) && (rest.is_empty() || rest.starts_with('-'))
}

/// `--po-font-locale-{sans,serif,mono}` for the content language.
pub fn locale_stack(locale: &str, category: Category) -> &'static [&'static str] {
    type Faces = &'static [&'static str];
    let pick = |sans: Faces, serif: Faces, mono: Faces| match category {
        Category::Sans => sans,
        Category::Serif => serif,
        Category::Monospace => mono,
    };
    if lang_matches(locale, "zh-Hans") {
        return pick(
            &[
                "PingFang SC",
                "Hiragino Sans GB",
                "Microsoft YaHei",
                "Noto Sans CJK SC",
            ],
            &["Songti SC", "STSong", "Noto Serif CJK SC"],
            &["PingFang SC", "Microsoft YaHei", "Noto Sans Mono CJK SC"],
        );
    }
    if lang_matches(locale, "zh-Hant") {
        return pick(
            &["PingFang TC", "Microsoft JhengHei", "Noto Sans CJK TC"],
            &["Songti TC", "Noto Serif CJK TC"],
            &["PingFang TC", "Microsoft JhengHei", "Noto Sans Mono CJK TC"],
        );
    }
    if lang_matches(locale, "ja") {
        return pick(
            &["Hiragino Sans", "Yu Gothic", "Meiryo", "Noto Sans CJK JP"],
            &["Hiragino Mincho ProN", "Yu Mincho", "Noto Serif CJK JP"],
            &["Hiragino Sans", "Yu Gothic", "Noto Sans Mono CJK JP"],
        );
    }
    if lang_matches(locale, "ko") {
        return pick(
            &["Apple SD Gothic Neo", "Malgun Gothic", "Noto Sans CJK KR"],
            &["AppleMyungjo", "Batang", "Noto Serif CJK KR"],
            &[
                "Apple SD Gothic Neo",
                "Malgun Gothic",
                "Noto Sans Mono CJK KR",
            ],
        );
    }
    pick(
        &[
            "ui-sans-serif",
            "system-ui",
            "-apple-system",
            "BlinkMacSystemFont",
            "Segoe UI",
        ],
        &[
            "ui-serif",
            "New York",
            "Iowan Old Style",
            "Palatino",
            "Georgia",
        ],
        &[
            "ui-monospace",
            "SFMono-Regular",
            "SF Mono",
            "Menlo",
            "Monaco",
            "Consolas",
            "Liberation Mono",
        ],
    )
}

/// `createCatalogFontFamily` / `--po-font-<role>`: the entry's family, then
/// the locale's script fallbacks, then Emoji. The CSS generic at the end is
/// the platform cascade, which GPUI appends itself.
pub fn stack(entry: &Entry, locale: &str) -> Vec<&'static str> {
    entry
        .family
        .iter()
        .chain(locale_stack(locale, entry.category))
        .chain(EMOJI.iter())
        .copied()
        .collect()
}

#[cfg(test)]
#[path = "../../../../tests/regression/ui/unit/po_ui/typography/fonts.rs"]
mod unit_tests;
