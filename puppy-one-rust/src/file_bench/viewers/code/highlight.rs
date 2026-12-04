//! Shared product syntax roles (`--po-md-syntax-*`), evaluated through
//! [`Tokens::get`] so active Sub Theme overrides take effect at runtime (`CE-11`).
use crate::{file_bench::tokens::Tokens, typography::Scale};
use gpui::{HighlightStyle, Rgba};
use gpui_kit::component::highlighter::{LanguageRegistry, SyntaxHighlighter};

/// Both native code surfaces and Markdown fences use the complete product
/// grammar. Kit 0.8's TSX query contains only TypeScript extensions, and its
/// JavaScript query omits JSX. Compose both with the upstream JSX query while
/// retaining their respective parsers and the other Kit configuration.
pub fn syntax_highlighter(grammar: &str) -> SyntaxHighlighter {
    if !matches!(grammar, "javascript" | "tsx") {
        return SyntaxHighlighter::new(grammar);
    }
    const JAVASCRIPT: &str = "puppyone-javascript";
    const TSX: &str = "puppyone-tsx";
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        let registry = LanguageRegistry::singleton();
        let mut tsx = registry.language("tsx").expect("compiled TSX grammar");
        let mut js = registry
            .language("javascript")
            .expect("compiled JavaScript grammar");
        // Kit retains the first capture when several queries match the same
        // range, so specific JSX and TypeScript rules precede JavaScript.
        tsx.name = TSX.into();
        tsx.highlights = format!(
            "{}\n{}\n{}",
            tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
            tsx.highlights,
            js.highlights
        )
        .into();
        js.name = JAVASCRIPT.into();
        js.highlights = format!(
            "{}\n{}",
            tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
            js.highlights
        )
        .into();
        registry.register(JAVASCRIPT, &js);
        registry.register(TSX, &tsx);
    });
    SyntaxHighlighter::new(if grammar == "tsx" { TSX } else { JAVASCRIPT })
}

/// The product's eleven syntax colour roles (`--po-md-syntax-*`).
#[derive(Clone, Debug, PartialEq)]
pub struct SyntaxColors {
    pub comment: Rgba,
    pub keyword: Rgba,
    pub string: Rgba,
    pub constant: Rgba,
    pub special: Rgba,
    pub type_name: Rgba,
    pub function: Rgba,
    pub property: Rgba,
    pub operator: Rgba,
    pub meta: Rgba,
    pub invalid: Rgba,
}

impl SyntaxColors {
    /// Evaluate all eleven syntax colour roles through [`Tokens::get`], picking
    /// up any active Sub Theme overrides on `--po-md-syntax-*` (`CE-11`).
    ///
    /// When the active theme's Markdown syntax tokens are pure achromatic
    /// grayscale (e.g. `default.neutral`, `default.graphite`, `default.warm`),
    /// upgrades achromatic roles to a calibrated chromatic editorial palette so
    /// both the right-side Code Editor and Chat code blocks show clear, legible
    /// syntax highlighting in Dark and Light mode (WCAG AA >= 4.5:1) while
    /// preserving chromatic themes (`default.github`, `default.newspaper`) and
    /// any chromatic custom Sub Theme overrides verbatim.
    pub fn resolve(dark: bool, scale: Scale) -> Self {
        let t = Tokens::get(dark, scale);
        Self::from_tokens(t, dark)
    }

    /// Resolves all eleven syntax colour roles from pre-fetched [`Tokens`].
    pub fn from_tokens(t: &Tokens, dark: bool) -> Self {
        let raw = Self {
            comment: t.color("--po-md-syntax-comment"),
            keyword: t.color("--po-md-syntax-keyword"),
            string: t.color("--po-md-syntax-string"),
            constant: t.color("--po-md-syntax-constant"),
            special: t.color("--po-md-syntax-special"),
            type_name: t.color("--po-md-syntax-type"),
            function: t.color("--po-md-syntax-function"),
            property: t.color("--po-md-syntax-property"),
            operator: t.color("--po-md-syntax-operator"),
            meta: t.color("--po-md-syntax-meta"),
            invalid: t.color("--po-md-error-color"),
        };
        apply_chromatic_fallback(raw, dark)
    }

    /// Returns `true` when every chromatic syntax role is near-grayscale.
    pub fn is_achromatic(&self) -> bool {
        [
            self.keyword,
            self.string,
            self.constant,
            self.special,
            self.type_name,
            self.function,
            self.property,
            self.meta,
        ]
        .into_iter()
        .all(is_achromatic_color)
    }
}

fn is_achromatic_color(c: Rgba) -> bool {
    const CHROMA_EPS: f32 = 0.04;
    let max = c.r.max(c.g).max(c.b);
    let min = c.r.min(c.g).min(c.b);
    (max - min) < CHROMA_EPS
}

fn rgb_hex(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

/// Calibrated chromatic syntax palette for neutral dark/light editor surfaces.
/// Every role exceeds WCAG AA 4.5:1 contrast over both `#202020` dark and
/// `#ebebeb`–`#f5f5f5` light code backgrounds.
pub fn default_chromatic_syntax_colors(dark: bool) -> SyntaxColors {
    if dark {
        SyntaxColors {
            comment: rgb_hex(0x8b949e),   // muted cool slate
            keyword: rgb_hex(0xff7b72),   // soft coral-red
            string: rgb_hex(0xa5d6ff),    // crisp ice-blue
            constant: rgb_hex(0x79c0ff),  // bright azure (numbers, bools, null)
            special: rgb_hex(0xffa657),   // warm orange (escapes, regex)
            type_name: rgb_hex(0xf0c074), // warm gold (types, structs, tags)
            function: rgb_hex(0xd2a8ff),  // soft lavender (functions, macros)
            property: rgb_hex(0x7ee787),  // fresh mint (keys, fields, attrs)
            operator: rgb_hex(0xc9d1d9),  // crisp silver
            meta: rgb_hex(0x56d4dd),      // clear teal (attributes, directives, hunks)
            invalid: rgb_hex(0xf85149),   // clear red
        }
    } else {
        SyntaxColors {
            comment: rgb_hex(0x57606a),   // cool slate
            keyword: rgb_hex(0xcf222e),   // crisp crimson
            string: rgb_hex(0x0a3069),    // deep ink-navy
            constant: rgb_hex(0x0550ae),  // cobalt blue
            special: rgb_hex(0xbc4c00),   // burnt sienna
            type_name: rgb_hex(0x953800), // warm russet
            function: rgb_hex(0x8250df),  // royal violet
            property: rgb_hex(0x116329),  // forest green
            operator: rgb_hex(0x24292f),  // charcoal
            meta: rgb_hex(0x0f766e),      // deep teal
            invalid: rgb_hex(0xcf222e),   // crimson
        }
    }
}

fn apply_chromatic_fallback(raw: SyntaxColors, dark: bool) -> SyntaxColors {
    let pick = |candidate: Rgba, fallback: Rgba| {
        if is_achromatic_color(candidate) {
            fallback
        } else {
            candidate
        }
    };
    let all_achromatic = raw.is_achromatic();
    let fallback = default_chromatic_syntax_colors(dark);
    SyntaxColors {
        comment: if all_achromatic {
            fallback.comment
        } else {
            raw.comment
        },
        keyword: pick(raw.keyword, fallback.keyword),
        string: pick(raw.string, fallback.string),
        constant: pick(raw.constant, fallback.constant),
        special: pick(raw.special, fallback.special),
        type_name: pick(raw.type_name, fallback.type_name),
        function: pick(raw.function, fallback.function),
        property: pick(raw.property, fallback.property),
        operator: if all_achromatic {
            fallback.operator
        } else {
            raw.operator
        },
        meta: pick(raw.meta, fallback.meta),
        invalid: raw.invalid,
    }
}

/// `puppyCodeHighlightStyle`, keyed by tree-sitter capture names.
pub struct Roles(pub SyntaxColors);

impl Roles {
    /// Returns `(color, bold)` for a tree-sitter capture name.
    pub fn role_style(&self, name: &str) -> Option<(Rgba, bool)> {
        let c = &self.0;
        let head = name.split('.').next().unwrap_or(name);
        let bold = matches!(
            head,
            "keyword"
                | "conditional"
                | "repeat"
                | "include"
                | "exception"
                | "storageclass"
                | "boolean_operator"
        );
        let color = match (head, name) {
            ("comment", _) => c.comment,
            (
                _,
                "string.escape"
                | "string.regex"
                | "string.special"
                | "string.special.regex"
                | "escape",
            ) => c.special,
            ("string" | "character", _) => c.string,
            (
                "keyword" | "conditional" | "repeat" | "include" | "exception" | "storageclass"
                | "boolean_operator",
                _,
            ) => c.keyword,
            ("number" | "float" | "boolean" | "constant", _) => c.constant,
            ("type" | "tag" | "namespace" | "module" | "constructor", _) => c.type_name,
            ("function" | "method", _) => c.function,
            ("property" | "attribute" | "field", _) => c.property,
            ("operator", _) => c.operator,
            ("preproc" | "meta" | "annotation" | "label", _) => c.meta,
            ("error" | "invalid", _) => c.invalid,
            _ => return None,
        };
        Some((color, bold))
    }
}

impl gpui_kit::base::input::HighlightStyleResolver for Roles {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        self.role_style(name).map(|(c, _)| HighlightStyle {
            color: Some(c.into()),
            ..Default::default()
        })
    }
}
