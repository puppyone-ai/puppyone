//! Fast zero-dependency single-pass lexical syntax highlighter shared between
//! the native Code Editor (`CodeExtension`) and Agent Chat fenced code blocks.
//!
//! Covers major developer languages whose tree-sitter grammars are not bundled
//! in `gpui-component` (`rust`, `go`, `c`/`cpp`/`objc`/`zig`,
//! `java`/`kotlin`/`swift`/`csharp`/`dart`/`scala`/`proto`/`graphql`,
//! `ruby`/`php`/`perl`/`r`/`elixir`, `lua`, `markdown`,
//! `dockerfile`/`makefile`/`ini`/`env`/`conf`/`properties`).
//!
//! Panic-free and streaming-safe on partial/unterminated tokens and arbitrary
//! multi-byte UTF-8 input.
use super::highlight::SyntaxColors;
use gpui::{Hsla, Rgba};
use std::ops::Range;

/// A highlighted byte range emitted by [`highlight_with_lexer`].
#[derive(Clone, Debug, PartialEq)]
pub struct LexSpan {
    pub range: Range<usize>,
    pub color: Hsla,
    pub bold: bool,
}

impl LexSpan {
    #[inline]
    pub fn new(range: Range<usize>, color: impl Into<Hsla>, bold: bool) -> Self {
        Self {
            range,
            color: color.into(),
            bold,
        }
    }

    #[inline]
    pub fn rgba(&self) -> Rgba {
        self.color.into()
    }
}

/// Language families supported by the zero-dependency lexical scanner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LexLang {
    Rust,
    Go,
    CFamily,
    JavaLike,
    Swift,
    RubyLike,
    Lua,
    Markdown,
    Config,
}

impl LexLang {
    /// The family's comment syntax; Markdown has none `Mod-/` should use.
    pub fn comment_tokens(self) -> Option<super::comments::CommentTokens> {
        use super::comments::CommentTokens as T;
        Some(match self {
            Self::Rust | Self::Go | Self::CFamily | Self::JavaLike | Self::Swift => T::C,
            Self::RubyLike | Self::Config => T::HASH,
            Self::Lua => T::LUA,
            Self::Markdown => return None,
        })
    }
}

/// Maps a lowercase language tag or file extension onto a [`LexLang`].
pub fn resolve_lexical_language(tag: &str) -> Option<LexLang> {
    let lower = tag.trim().to_ascii_lowercase();
    Some(match lower.as_str() {
        "rust" | "rs" => LexLang::Rust,
        "go" | "golang" => LexLang::Go,
        "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hxx" | "c++" | "objc" | "objective-c" | "m"
        | "mm" | "zig" | "hlsl" | "shaderlab" => LexLang::CFamily,
        "java" | "kotlin" | "kt" | "kts" | "csharp" | "cs" | "c#" | "dart" | "scala" | "proto"
        | "protobuf" | "graphql" | "gql" | "groovy" | "sol" | "solidity" => LexLang::JavaLike,
        "swift" => LexLang::Swift,
        "ruby" | "rb" | "php" | "perl" | "pl" | "r" | "elixir" | "ex" | "exs" => LexLang::RubyLike,
        "lua" => LexLang::Lua,
        "md" | "markdown" | "mdx" => LexLang::Markdown,
        "dockerfile" | "docker" | "makefile" | "make" | "ini" | "env" | "dotenv" | "conf"
        | "cfg" | "properties" | "hcl" => LexLang::Config,
        _ => return None,
    })
}

/// Resolves a fallback [`LexLang`] for a code editor surface given its explicit
/// language hint (e.g. `format.monaco_language`) and file name.
///
/// Honors explicit `"plaintext"` / `"text"` / `"txt"` hints by returning `None`
/// so large-file fallbacks and explicit plain-text format contracts stay plain.
pub fn resolve_lexical_language_for_file(explicit: Option<&str>, name: &str) -> Option<LexLang> {
    if let Some(raw) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        let lower = raw.to_ascii_lowercase();
        if matches!(lower.as_str(), "plaintext" | "text" | "txt") {
            return None;
        }
        if let Some(lang) = resolve_lexical_language(&lower) {
            return Some(lang);
        }
    }
    let basename = name.trim().rsplit(['/', '\\']).next().unwrap_or("");
    let lower_name = basename.to_ascii_lowercase();
    if lower_name == "dockerfile"
        || lower_name.starts_with("dockerfile.")
        || lower_name == "containerfile"
    {
        return Some(LexLang::Config);
    }
    if lower_name == "makefile" || lower_name == "gnumakefile" {
        return Some(LexLang::Config);
    }
    let (_, ext) = basename.rsplit_once('.')?;
    resolve_lexical_language(ext)
}

/// Clamps `idx` down to the nearest valid UTF-8 char boundary in `s`.
pub fn clamp_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

/// Highlights `source` using the single-pass lexical scanner for `lang`.
pub fn highlight_with_lexer(source: &str, lang: LexLang, colors: &SyntaxColors) -> Vec<LexSpan> {
    match lang {
        LexLang::Markdown => highlight_markdown_source(source, colors),
        LexLang::Config => highlight_config_source(source, colors),
        _ => highlight_code_lexer(source, lang, colors),
    }
}

fn highlight_code_lexer(source: &str, lang: LexLang, c: &SyntaxColors) -> Vec<LexSpan> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut out = Vec::new();
    let mut prev_dot = false;

    while i < len {
        let b = bytes[i];

        // 1. Whitespace.
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }

        // 2. Line comments (`//`, `#` for Ruby/PHP/Elixir/Perl/R, `--` for Lua).
        if (b == b'/'
            && i + 1 < len
            && bytes[i + 1] == b'/'
            && !matches!(lang, LexLang::RubyLike | LexLang::Lua))
            || (b == b'#' && lang == LexLang::RubyLike)
            || (b == b'-' && i + 1 < len && bytes[i + 1] == b'-' && lang == LexLang::Lua)
        {
            let start = i;
            i = find_line_end(bytes, i);
            out.push(LexSpan::new(start..i, c.comment, false));
            prev_dot = false;
            continue;
        }

        // 3. Block comments (`/* ... */`, nested for Rust/Swift).
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            let start = i;
            i += 2;
            let mut depth = 1usize;
            let nested = matches!(lang, LexLang::Rust | LexLang::Swift);
            while i < len && depth > 0 {
                if nested && bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            out.push(LexSpan::new(start..i, c.comment, false));
            prev_dot = false;
            continue;
        }

        // 4. Rust attributes (`#[...]` / `#![...]`) and C/C++ preprocessor (`#include`, `#define`).
        if b == b'#' && lang == LexLang::Rust {
            if let Some(end) = scan_rust_attribute(bytes, i) {
                out.push(LexSpan::new(i..end, c.meta, false));
                i = end;
                prev_dot = false;
                continue;
            }
        } else if b == b'#' && lang == LexLang::CFamily {
            let start = i;
            i += 1;
            while i < len && bytes[i].is_ascii_whitespace() && bytes[i] != b'\n' {
                i += 1;
            }
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.push(LexSpan::new(start..i, c.meta, false));
            prev_dot = false;
            continue;
        }

        // 5. Annotations (`@Override`, `@MainActor`, `@objc`).
        if b == b'@'
            && matches!(lang, LexLang::JavaLike | LexLang::Swift | LexLang::CFamily)
            && i + 1 < len
            && is_ident_start(bytes[i + 1])
        {
            let start = i;
            i += 1;
            while i < len && is_ident_continue(bytes[i]) {
                i += 1;
            }
            out.push(LexSpan::new(start..i, c.meta, false));
            prev_dot = false;
            continue;
        }

        // 6. Rust raw strings (`r"..."`, `r#"..."#`, `br#"..."#`).
        if lang == LexLang::Rust
            && (b == b'r' || (b == b'b' && i + 1 < len && bytes[i + 1] == b'r'))
            && let Some(end) = scan_rust_raw_string(bytes, i) {
                out.push(LexSpan::new(i..end, c.string, false));
                i = end;
                prev_dot = false;
                continue;
            }

        // 7. Double-quoted or backtick strings (highlighting escape sequences).
        if b == b'"' || (b == b'`' && matches!(lang, LexLang::Go | LexLang::RubyLike)) {
            let quote = b;
            let start = i;
            i += 1;
            let mut escapes: Vec<Range<usize>> = Vec::new();
            while i < len {
                if bytes[i] == b'\\' && quote != b'`' && i + 1 < len {
                    escapes.push(i..i + 2);
                    i += 2;
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            out.push(LexSpan::new(start..i, c.string, false));
            for esc in escapes {
                out.push(LexSpan::new(esc, c.special, false));
            }
            prev_dot = false;
            continue;
        }

        // 8. Single quotes: Rust lifetimes (`'a`, `'static`) vs char/string literals.
        if b == b'\'' {
            if lang == LexLang::Rust {
                if let Some(end) = scan_rust_char_literal(bytes, i) {
                    out.push(LexSpan::new(i..end, c.string, false));
                    i = end;
                    prev_dot = false;
                    continue;
                }
                if i + 1 < len && is_ident_start(bytes[i + 1]) {
                    let start = i;
                    i += 1;
                    while i < len && is_ident_continue(bytes[i]) {
                        i += 1;
                    }
                    out.push(LexSpan::new(start..i, c.type_name, false));
                    prev_dot = false;
                    continue;
                }
            } else {
                let start = i;
                i += 1;
                while i < len && bytes[i] != b'\n' {
                    if bytes[i] == b'\\' && i + 1 < len {
                        i += 2;
                    } else if bytes[i] == b'\'' {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
                out.push(LexSpan::new(start..i, c.string, false));
                prev_dot = false;
                continue;
            }
        }

        // 9. Numeric literals (`0xFF`, `0b1010`, `1_000.5f32`, `3.14e-2`).
        if b.is_ascii_digit() {
            let start = i;
            i = scan_number(bytes, i);
            out.push(LexSpan::new(start..i, c.constant, false));
            prev_dot = false;
            continue;
        }

        // 10. Identifiers, keywords, types, macros, functions, constants, properties.
        if is_ident_start(b) {
            let start = i;
            i += 1;
            while i < len && is_ident_continue(bytes[i]) {
                i += 1;
            }
            let word = &source[start..i];

            // Rust macro invocation (`println!`, `vec!`).
            if lang == LexLang::Rust && i < len && bytes[i] == b'!' {
                let end = i + 1;
                out.push(LexSpan::new(start..end, c.function, false));
                i = end;
                prev_dot = false;
                continue;
            }

            let next_non_ws = next_non_whitespace(bytes, i);
            if is_keyword(lang, word) {
                out.push(LexSpan::new(start..i, c.keyword, true));
            } else if is_constant_literal(lang, word) || is_screaming_const(word) {
                out.push(LexSpan::new(start..i, c.constant, false));
            } else if is_primitive_type(lang, word) || is_pascal_type(word) {
                out.push(LexSpan::new(start..i, c.type_name, false));
            } else if next_non_ws == Some(b'(') {
                out.push(LexSpan::new(start..i, c.function, false));
            } else if prev_dot {
                out.push(LexSpan::new(start..i, c.property, false));
            }
            prev_dot = false;
            continue;
        }

        // 11. Operators and dot tracking.
        if b == b'.' {
            prev_dot = true;
            i += 1;
            continue;
        }
        prev_dot = false;

        if matches!(
            b,
            b'=' | b'!'
                | b'<'
                | b'>'
                | b'+'
                | b'-'
                | b'*'
                | b'/'
                | b'%'
                | b'&'
                | b'|'
                | b'^'
                | b'?'
                | b':'
        ) {
            let start = i;
            // Group multi-char operators (`->`, `=>`, `::`, `==`, `!=`, `<=`, `>=`, `&&`, `||`).
            i += 1;
            if i < len
                && matches!(
                    (b, bytes[i]),
                    (b'-', b'>')
                        | (b'=', b'>' | b'=')
                        | (b':', b':' | b'=')
                        | (b'!', b'=')
                        | (b'<', b'=' | b'<')
                        | (b'>', b'=' | b'>')
                        | (b'&', b'&')
                        | (b'|', b'|')
                )
            {
                i += 1;
            }
            out.push(LexSpan::new(start..i, c.operator, false));
            continue;
        }

        // Skip any remaining ASCII punctuation or multi-byte UTF-8 character safely.
        let ch_len = source[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }

    out
}

fn highlight_markdown_source(source: &str, c: &SyntaxColors) -> Vec<LexSpan> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let lead = line.len() - trimmed.len();
        if trimmed.starts_with('#') {
            out.push(LexSpan::new(
                offset + lead..offset + line.trim_end().len(),
                c.keyword,
                true,
            ));
        } else if trimmed.starts_with('>') {
            out.push(LexSpan::new(
                offset + lead..offset + line.trim_end().len(),
                c.comment,
                false,
            ));
        } else if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            out.push(LexSpan::new(
                offset + lead..offset + line.trim_end().len(),
                c.meta,
                false,
            ));
        } else {
            // Inline code spans `` `...` `` inside Markdown source.
            let bytes = line.as_bytes();
            let mut i = 0usize;
            while i < bytes.len() {
                if bytes[i] == b'`' {
                    let start = i;
                    i += 1;
                    while i < bytes.len() && bytes[i] != b'`' && bytes[i] != b'\n' {
                        i += 1;
                    }
                    if i < bytes.len() && bytes[i] == b'`' {
                        i += 1;
                        out.push(LexSpan::new(offset + start..offset + i, c.string, false));
                        continue;
                    }
                }
                i += 1;
            }
        }
        offset += line.len();
    }
    out
}

fn highlight_config_source(source: &str, c: &SyntaxColors) -> Vec<LexSpan> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let lead = line.len() - trimmed.len();
        let line_no_nl = line.trim_end_matches(['\r', '\n']);
        if trimmed.starts_with('#') || trimmed.starts_with(';') {
            out.push(LexSpan::new(
                offset + lead..offset + line_no_nl.len(),
                c.comment,
                false,
            ));
        } else if trimmed.starts_with('[') && line_no_nl.trim_end().ends_with(']') {
            out.push(LexSpan::new(
                offset + lead..offset + line_no_nl.trim_end().len(),
                c.type_name,
                true,
            ));
        } else if let Some(eq_rel) = trimmed.find('=') {
            let key_end = offset + lead + eq_rel;
            out.push(LexSpan::new(offset + lead..key_end, c.property, false));
            out.push(LexSpan::new(key_end..key_end + 1, c.operator, false));
            let val_start = key_end + 1;
            let val_end = offset + line_no_nl.len();
            if val_end > val_start {
                let val_str = source[val_start..val_end].trim();
                let color = if val_str.starts_with('"') || val_str.starts_with('\'') {
                    c.string
                } else if matches!(val_str, "true" | "false" | "yes" | "no")
                    || val_str.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                {
                    c.constant
                } else {
                    c.string
                };
                out.push(LexSpan::new(val_start..val_end, color, false));
            }
        } else {
            // Dockerfile instructions (`FROM`, `RUN`, `COPY`, `ENV`, `WORKDIR`, `CMD`, ...).
            let first = trimmed.split_whitespace().next().unwrap_or("");
            if !first.is_empty()
                && first.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
                && first.len() >= 2
            {
                out.push(LexSpan::new(
                    offset + lead..offset + lead + first.len(),
                    c.keyword,
                    true,
                ));
            }
        }
        offset += line.len();
    }
    out
}

fn find_line_end(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i] != b'\n' {
        i += 1;
    }
    i
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn next_non_whitespace(bytes: &[u8], mut i: usize) -> Option<u8> {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    bytes.get(i).copied()
}

fn scan_rust_attribute(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start + 1;
    if i < bytes.len() && bytes[i] == b'!' {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b'[' {
        return None;
    }
    i += 1;
    let mut depth = 1usize;
    while i < bytes.len() && depth > 0 {
        match bytes[i] {
            b'[' => depth += 1,
            b']' => depth -= 1,
            b'"' => {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                    } else if bytes[i] == b'"' {
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    Some(i)
}

fn scan_rust_raw_string(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start;
    if bytes.get(i) == Some(&b'b') {
        i += 1;
    }
    if bytes.get(i) != Some(&b'r') {
        return None;
    }
    i += 1;
    let mut hashes = 0usize;
    while i < bytes.len() && bytes[i] == b'#' {
        hashes += 1;
        i += 1;
    }
    if bytes.get(i) != Some(&b'"') {
        return None;
    }
    i += 1;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            i += 1;
            let mut matched = 0usize;
            while matched < hashes && i + matched < bytes.len() && bytes[i + matched] == b'#' {
                matched += 1;
            }
            if matched == hashes {
                return Some(i + matched);
            }
        } else {
            i += 1;
        }
    }
    Some(bytes.len())
}

fn scan_rust_char_literal(bytes: &[u8], start: usize) -> Option<usize> {
    let len = bytes.len();
    if start + 2 >= len || bytes[start] != b'\'' {
        return None;
    }
    if bytes[start + 1] == b'\\' {
        let mut i = start + 2;
        while i < len && i < start + 12 && bytes[i] != b'\n' {
            if bytes[i] == b'\'' {
                return Some(i + 1);
            }
            i += 1;
        }
        return None;
    }
    // Single scalar character `'x'` (up to 4 UTF-8 bytes) followed by `'`.
    let rest = std::str::from_utf8(&bytes[start + 1..]).ok()?;
    let ch = rest.chars().next()?;
    if ch == '\n' || ch == '\'' {
        return None;
    }
    let close = start + 1 + ch.len_utf8();
    if close < len && bytes[close] == b'\'' {
        Some(close + 1)
    } else {
        None
    }
}

fn scan_number(bytes: &[u8], start: usize) -> usize {
    let len = bytes.len();
    let mut i = start;
    if bytes[i] == b'0'
        && i + 1 < len
        && matches!(bytes[i + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
    {
        i += 2;
        while i < len && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
            i += 1;
        }
    } else {
        while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
            i += 1;
        }
        if i + 1 < len && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
            i += 1;
            while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                i += 1;
            }
        }
        if i < len && matches!(bytes[i], b'e' | b'E') {
            let save = i;
            i += 1;
            if i < len && matches!(bytes[i], b'+' | b'-') {
                i += 1;
            }
            if i < len && bytes[i].is_ascii_digit() {
                while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                    i += 1;
                }
            } else {
                i = save;
            }
        }
    }
    // Optional numeric type suffix (`u32`, `f64`, `usize`, `L`, `f`).
    while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    i
}

fn is_screaming_const(word: &str) -> bool {
    word.len() >= 2
        && word.bytes().any(|b| b.is_ascii_uppercase())
        && word
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

fn is_pascal_type(word: &str) -> bool {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_uppercase() && chars.any(|c| c.is_ascii_lowercase())
}

fn is_constant_literal(lang: LexLang, word: &str) -> bool {
    match lang {
        LexLang::Rust => matches!(word, "true" | "false" | "None" | "Some" | "Ok" | "Err"),
        LexLang::Go => matches!(word, "true" | "false" | "nil" | "iota"),
        LexLang::CFamily => matches!(
            word,
            "true" | "false" | "nullptr" | "NULL" | "nil" | "YES" | "NO"
        ),
        LexLang::JavaLike => matches!(word, "true" | "false" | "null"),
        LexLang::Swift => matches!(word, "true" | "false" | "nil"),
        LexLang::RubyLike => matches!(
            word,
            "true" | "false" | "nil" | "null" | "TRUE" | "FALSE" | "NULL"
        ),
        LexLang::Lua => matches!(word, "true" | "false" | "nil"),
        LexLang::Markdown | LexLang::Config => false,
    }
}

fn is_primitive_type(lang: LexLang, word: &str) -> bool {
    match lang {
        LexLang::Rust => matches!(
            word,
            "bool"
                | "char"
                | "str"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "u128"
                | "usize"
                | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "i128"
                | "isize"
                | "f32"
                | "f64"
                | "Self"
        ),
        LexLang::Go => matches!(
            word,
            "bool"
                | "byte"
                | "complex64"
                | "complex128"
                | "error"
                | "float32"
                | "float64"
                | "int"
                | "int8"
                | "int16"
                | "int32"
                | "int64"
                | "rune"
                | "string"
                | "uint"
                | "uint8"
                | "uint16"
                | "uint32"
                | "uint64"
                | "uintptr"
                | "any"
                | "comparable"
        ),
        LexLang::CFamily => matches!(
            word,
            "void"
                | "bool"
                | "char"
                | "short"
                | "int"
                | "long"
                | "float"
                | "double"
                | "signed"
                | "unsigned"
                | "size_t"
                | "ssize_t"
                | "ptrdiff_t"
                | "int8_t"
                | "int16_t"
                | "int32_t"
                | "int64_t"
                | "uint8_t"
                | "uint16_t"
                | "uint32_t"
                | "uint64_t"
                | "auto"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "usize"
                | "i32"
                | "i64"
                | "f32"
                | "f64"
        ),
        LexLang::JavaLike => matches!(
            word,
            "void"
                | "boolean"
                | "bool"
                | "byte"
                | "short"
                | "int"
                | "long"
                | "float"
                | "double"
                | "char"
                | "string"
                | "object"
                | "decimal"
                | "dynamic"
        ),
        LexLang::Swift => matches!(
            word,
            "Self"
                | "Any"
                | "AnyObject"
                | "Void"
                | "Never"
                | "Int"
                | "Double"
                | "Float"
                | "Bool"
                | "String"
        ),
        _ => false,
    }
}

fn is_keyword(lang: LexLang, word: &str) -> bool {
    match lang {
        LexLang::Rust => matches!(
            word,
            "as" | "async"
                | "await"
                | "break"
                | "const"
                | "continue"
                | "crate"
                | "dyn"
                | "else"
                | "enum"
                | "extern"
                | "fn"
                | "for"
                | "if"
                | "impl"
                | "in"
                | "let"
                | "loop"
                | "match"
                | "mod"
                | "move"
                | "mut"
                | "pub"
                | "ref"
                | "return"
                | "self"
                | "static"
                | "struct"
                | "super"
                | "trait"
                | "type"
                | "unsafe"
                | "use"
                | "where"
                | "while"
        ),
        LexLang::Go => matches!(
            word,
            "break"
                | "case"
                | "chan"
                | "const"
                | "continue"
                | "default"
                | "defer"
                | "else"
                | "fallthrough"
                | "for"
                | "func"
                | "go"
                | "goto"
                | "if"
                | "import"
                | "interface"
                | "map"
                | "package"
                | "range"
                | "return"
                | "select"
                | "struct"
                | "switch"
                | "type"
                | "var"
        ),
        LexLang::CFamily => matches!(
            word,
            "alignas"
                | "alignof"
                | "asm"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "const"
                | "constexpr"
                | "consteval"
                | "continue"
                | "default"
                | "defer"
                | "delete"
                | "do"
                | "else"
                | "enum"
                | "explicit"
                | "extern"
                | "fn"
                | "for"
                | "friend"
                | "goto"
                | "if"
                | "inline"
                | "mutable"
                | "namespace"
                | "new"
                | "noexcept"
                | "operator"
                | "override"
                | "private"
                | "protected"
                | "pub"
                | "public"
                | "return"
                | "sizeof"
                | "static"
                | "struct"
                | "switch"
                | "template"
                | "this"
                | "throw"
                | "try"
                | "typedef"
                | "typename"
                | "union"
                | "using"
                | "var"
                | "virtual"
                | "volatile"
                | "while"
        ),
        LexLang::JavaLike => matches!(
            word,
            "abstract"
                | "as"
                | "async"
                | "await"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "const"
                | "continue"
                | "data"
                | "default"
                | "do"
                | "else"
                | "enum"
                | "extends"
                | "final"
                | "finally"
                | "for"
                | "fun"
                | "if"
                | "implements"
                | "import"
                | "in"
                | "instanceof"
                | "interface"
                | "internal"
                | "is"
                | "lateinit"
                | "message"
                | "namespace"
                | "new"
                | "object"
                | "open"
                | "override"
                | "package"
                | "private"
                | "protected"
                | "public"
                | "query"
                | "readonly"
                | "record"
                | "repeated"
                | "return"
                | "sealed"
                | "service"
                | "static"
                | "struct"
                | "super"
                | "suspend"
                | "switch"
                | "syntax"
                | "this"
                | "throw"
                | "throws"
                | "try"
                | "type"
                | "using"
                | "val"
                | "var"
                | "when"
                | "while"
                | "yield"
        ),
        LexLang::Swift => matches!(
            word,
            "actor"
                | "as"
                | "async"
                | "await"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "continue"
                | "default"
                | "defer"
                | "do"
                | "else"
                | "enum"
                | "extension"
                | "fileprivate"
                | "for"
                | "func"
                | "guard"
                | "if"
                | "import"
                | "in"
                | "init"
                | "inout"
                | "internal"
                | "is"
                | "let"
                | "mutating"
                | "open"
                | "override"
                | "private"
                | "protocol"
                | "public"
                | "repeat"
                | "return"
                | "self"
                | "some"
                | "static"
                | "struct"
                | "super"
                | "switch"
                | "throw"
                | "throws"
                | "try"
                | "typealias"
                | "var"
                | "where"
                | "while"
        ),
        LexLang::RubyLike => matches!(
            word,
            "and"
                | "begin"
                | "break"
                | "case"
                | "class"
                | "def"
                | "defp"
                | "do"
                | "echo"
                | "elif"
                | "else"
                | "elsif"
                | "end"
                | "ensure"
                | "for"
                | "foreach"
                | "function"
                | "if"
                | "in"
                | "include"
                | "module"
                | "namespace"
                | "new"
                | "next"
                | "not"
                | "or"
                | "private"
                | "protected"
                | "public"
                | "require"
                | "rescue"
                | "return"
                | "self"
                | "static"
                | "super"
                | "switch"
                | "then"
                | "throw"
                | "try"
                | "unless"
                | "until"
                | "use"
                | "when"
                | "while"
                | "yield"
        ),
        LexLang::Lua => matches!(
            word,
            "and"
                | "break"
                | "do"
                | "else"
                | "elseif"
                | "end"
                | "for"
                | "function"
                | "goto"
                | "if"
                | "in"
                | "local"
                | "not"
                | "or"
                | "repeat"
                | "return"
                | "then"
                | "until"
                | "while"
        ),
        LexLang::Markdown | LexLang::Config => false,
    }
}
