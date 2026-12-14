//! Renderer-only presentation of live assistant text: a paragraph gate that
//! shows a streaming answer one finished paragraph (source line) at a time,
//! lossless stable/tail block splitting, streaming Markdown inline
//! auto-healing, and deterministic per-block soft ink reveal tracking.
use crate::text;
use regex::Regex;
use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::sync::LazyLock;

/// Duration (ms) over which each newly revealed streaming paragraph blooms
/// from translucent ink to full opacity (`ease-out-cubic`).
pub const STREAM_REVEAL_DURATION_MS: u64 = 220;
/// Sub-frame window (ms) within which consecutive reveals merge into a single
/// smooth ink wave instead of fragmenting into tiny runs.
pub const STREAM_REVEAL_COALESCE_MS: u64 = 24;
/// Starting opacity floor for newly revealed text so the leading edge feels
/// immediately responsive while still blooming softly like ink.
const STREAM_REVEAL_MIN_ALPHA: f32 = 0.08;

// ---------------------------------------------------------------- paragraph gate
//
// Codex's TUI streams the same way (`markdown_stream.rs`, `streaming/chunking.rs`):
// only finished lines show, queued lines go out one per frame, and a backlog is
// drained at once with hysteresis so the mode never flaps.

/// Queue pressure that switches the gate from one line per frame to draining
/// everything queued (Codex `ENTER_QUEUE_DEPTH_LINES` / `ENTER_OLDEST_AGE`).
const GATE_ENTER_QUEUED: usize = 8;
const GATE_ENTER_OLDEST_MS: u64 = 120;
/// Pressure low enough, for long enough, to go back to one line per frame.
const GATE_EXIT_QUEUED: usize = 2;
const GATE_EXIT_OLDEST_MS: u64 = 40;
const GATE_EXIT_HOLD_MS: u64 = 250;
/// After leaving catch-up, only a severe backlog re-enters it this soon.
const GATE_REENTER_HOLD_MS: u64 = 250;
const GATE_SEVERE_QUEUED: usize = 64;
const GATE_SEVERE_OLDEST_MS: u64 = 300;
/// A paragraph still unfinished after this long starts showing its finished
/// sentences, so one very long paragraph never leaves the answer blank.
pub const LONG_PARAGRAPH_MS: u64 = 2_500;

/// Shows a streaming answer one finished paragraph at a time.
///
/// A unit is one finished source line: a paragraph, a heading, a list item,
/// a table row or a line of code. Blank lines ride with the unit before them,
/// a fence's opening line waits for its first line of code, and a table's
/// header row waits for the next line so it never flashes as a paragraph.
/// Finished units queue and go out one per frame; a backlog drains at once.
/// The unfinished last line stays hidden, unless its paragraph has been
/// unfinished for [`LONG_PARAGRAPH_MS`]: from then on its finished sentences
/// show as they arrive.
#[derive(Clone, Debug, Default)]
pub struct ParagraphGate {
    /// Bytes of the text already split into finished lines.
    scanned: usize,
    /// The code fence open at `scanned`.
    fence: Option<OpenMarkdownFence>,
    /// Whether the last finished line was a table row.
    in_table: bool,
    /// Finished units waiting to show: (end byte, when it finished).
    queue: VecDeque<(usize, u64)>,
    /// End byte of the last queued unit (or of `shown`).
    queued_end: usize,
    /// Bytes of the text showing.
    shown: usize,
    /// When the unfinished last line started waiting.
    waiting_since: Option<u64>,
    /// The unfinished line whose paragraph ran long, by its start byte.
    long_line: Option<usize>,
    catching_up: bool,
    calm_since: Option<u64>,
    left_catch_up_at: Option<u64>,
}

impl ParagraphGate {
    /// A gate over a stream already under way (a transcript opened mid-answer):
    /// every finished line shows at once.
    pub fn primed(text: &str, now_ms: u64) -> Self {
        let mut gate = Self::default();
        gate.observe(text, now_ms);
        gate.queue.clear();
        gate.shown = gate.queued_end;
        gate
    }

    /// Bytes of the text showing.
    pub fn shown(&self) -> usize {
        self.shown
    }

    /// Whether `text` can still be the text this gate has seen: long enough,
    /// and cut on character boundaries where the gate cut it.
    pub fn fits(&self, text: &str) -> bool {
        text.len() >= self.queued_end
            && text.is_char_boundary(self.queued_end)
            && text.is_char_boundary(self.scanned)
            && text.is_char_boundary(self.shown)
    }

    /// Whether the gate still has text to show: queued units, or an
    /// unfinished line it may show once its paragraph runs long.
    pub fn is_pending(&self, text: &str) -> bool {
        !self.queue.is_empty() || text.len() > self.queued_end
    }

    /// Queues the units `text` finished since the last call. `text` only
    /// grows; a stream that rewrote its text needs a fresh gate.
    pub fn observe(&mut self, text: &str, now_ms: u64) {
        while let Some(rel) = text[self.scanned..].find('\n') {
            let line_end = self.scanned + rel + 1;
            let line = text[self.scanned..line_end - 1].trim_end_matches('\r');
            let was_open = self.fence.is_some();
            self.fence = advance_open_markdown_fence(self.fence.take(), line);
            let opens_fence = !was_open && self.fence.is_some();
            let table_row = !was_open && is_table_row(line);
            let table_header = table_row && !self.in_table;
            self.in_table = table_row;
            self.scanned = line_end;
            self.long_line = None;
            self.waiting_since = None;
            if opens_fence || table_header {
                continue;
            }
            self.queue_until(line_end, text, now_ms);
        }
        self.show_long_paragraph(text, now_ms);
    }

    /// One frame: queues what `text` finished, then shows the next unit (or,
    /// under a backlog, every queued unit). Returns the bytes showing.
    pub fn advance(&mut self, text: &str, now_ms: u64) -> usize {
        self.observe(text, now_ms);
        self.release(now_ms);
        self.shown
    }

    fn queue_until(&mut self, end: usize, text: &str, now_ms: u64) {
        if end <= self.queued_end {
            return;
        }
        let blank = text[self.queued_end..end].trim().is_empty();
        self.queued_end = end;
        match self.queue.back_mut() {
            Some(last) if blank => last.0 = end,
            None if blank => self.shown = end,
            _ => self.queue.push_back((end, now_ms)),
        }
    }

    /// Once the unfinished paragraph has waited [`LONG_PARAGRAPH_MS`], its
    /// finished sentences queue as they arrive (never inside code or a table).
    fn show_long_paragraph(&mut self, text: &str, now_ms: u64) {
        if text.len() <= self.queued_end {
            self.waiting_since = None;
            return;
        }
        let since = *self.waiting_since.get_or_insert(now_ms);
        let line = &text[self.scanned..];
        if self.fence.is_some() || is_table_row(line) {
            return;
        }
        if self.long_line != Some(self.scanned) {
            if now_ms.saturating_sub(since) < LONG_PARAGRAPH_MS {
                return;
            }
            self.long_line = Some(self.scanned);
        }
        if let Some(end) = last_sentence_end(line) {
            self.queue_until(self.scanned + end, text, now_ms);
        }
    }

    fn release(&mut self, now_ms: u64) {
        let Some(&(_, oldest_at)) = self.queue.front() else {
            if self.catching_up {
                self.catching_up = false;
                self.calm_since = None;
                self.left_catch_up_at = Some(now_ms);
            }
            return;
        };
        let queued = self.queue.len();
        let oldest = now_ms.saturating_sub(oldest_at);
        if !self.catching_up {
            let severe = queued >= GATE_SEVERE_QUEUED || oldest >= GATE_SEVERE_OLDEST_MS;
            let just_left = self
                .left_catch_up_at
                .is_some_and(|at| now_ms.saturating_sub(at) < GATE_REENTER_HOLD_MS);
            if (queued >= GATE_ENTER_QUEUED || oldest >= GATE_ENTER_OLDEST_MS)
                && (!just_left || severe)
            {
                self.catching_up = true;
                self.calm_since = None;
            }
        }
        if self.catching_up {
            if queued <= GATE_EXIT_QUEUED && oldest <= GATE_EXIT_OLDEST_MS {
                let calm = *self.calm_since.get_or_insert(now_ms);
                if now_ms.saturating_sub(calm) >= GATE_EXIT_HOLD_MS {
                    self.catching_up = false;
                    self.calm_since = None;
                    self.left_catch_up_at = Some(now_ms);
                }
            } else {
                self.calm_since = None;
            }
            if let Some(&(end, _)) = self.queue.back() {
                self.shown = end;
            }
            self.queue.clear();
        } else if let Some((end, _)) = self.queue.pop_front() {
            self.shown = end;
        }
    }
}

/// A GFM pipe-table row.
fn is_table_row(line: &str) -> bool {
    line.trim_start().starts_with('|')
}

/// The byte just past the last finished sentence in `line`, if any.
fn last_sentence_end(line: &str) -> Option<usize> {
    let mut end = None;
    let mut chars = line.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let next = chars.peek().map(|(_, n)| *n);
        let finished = match c {
            '。' | '！' | '？' | '；' | '…' => true,
            '.' | '!' | '?' | ';' => next.is_some_and(char::is_whitespace),
            _ => false,
        };
        if finished {
            end = Some(i + c.len_utf8());
        }
    }
    end
}

/// Lossless zero-copy split of streaming Markdown into `(stable, tail)` for
/// production two-zone caching:
/// - `stable` holds only blocks guaranteed to parse identically whether parsed
///   alone or concatenated with future deltas (paragraphs, headings, thematic
///   rules, closed top-level code fences, completed lists, completed GFM tables).
/// - `tail` holds the single active trailing block (open fence, active GFM
///   table, active/loose list, blockquote, or in-progress paragraph).
///
/// Documents containing footnote syntax (`[^`) stay whole in `tail` so
/// cross-block footnote numbering remains exact.
pub fn split_streaming_blocks(text: &str) -> (&str, &str) {
    if text.is_empty() || text.contains("[^") {
        return ("", text);
    }

    let lines: Vec<(&str, usize, usize)> = {
        let mut out = Vec::new();
        let mut cursor = 0usize;
        for slice in text.split_inclusive('\n') {
            let start = cursor;
            cursor += slice.len();
            let content = slice
                .strip_suffix('\n')
                .unwrap_or(slice)
                .trim_end_matches('\r');
            out.push((content, start, cursor));
        }
        out
    };

    let mut open_fence: Option<OpenMarkdownFence> = None;
    let mut table_header_columns: Option<usize> = None;
    let mut in_table = false;
    let mut in_list = false;
    let mut in_quote = false;
    let mut safe_boundary = 0usize;

    for i in 0..lines.len() {
        let (content, line_start, line_end) = lines[i];
        let terminated = text.as_bytes().get(line_end.saturating_sub(1)) == Some(&b'\n');

        // 1. Fenced code block state transitions (only top-level fences can
        //    promote a safe boundary; indented fences belong to a list item).
        if !in_list && !in_quote {
            let next_fence = advance_open_markdown_fence(open_fence.clone(), content);
            if next_fence != open_fence {
                open_fence = next_fence;
                table_header_columns = None;
                in_table = false;
                if open_fence.is_none() && terminated {
                    safe_boundary = line_end;
                }
                continue;
            }
            if open_fence.is_some() {
                continue;
            }
        } else if open_fence.is_some() {
            open_fence = advance_open_markdown_fence(open_fence, content);
            continue;
        }

        let trimmed = text::trim(content);

        // 2. Active GFM table: keep the ENTIRE table in `tail` until it
        //    terminates on a blank line or a competing flow block, so `tail`
        //    never loses its table header.
        if in_table {
            if trimmed.is_empty() {
                in_table = false;
                table_header_columns = None;
                if terminated {
                    safe_boundary = line_end;
                }
                continue;
            }
            if !terminated || !interrupts_gfm_table(content) {
                continue;
            }
            // Competing flow block ended the table right before this line.
            in_table = false;
            table_header_columns = None;
            safe_boundary = line_start;
            // Fall through to classify this competing line.
        }

        // 3. Blank line: may close a completed paragraph/heading/rule, or a
        //    list/blockquote ONLY when the next non-blank line clearly starts
        //    an unrelated top-level block (preserving loose lists and
        //    multi-paragraph blockquotes).
        if trimmed.is_empty() {
            table_header_columns = None;
            let next_non_blank = lines[i + 1..]
                .iter()
                .map(|(c, _, _)| *c)
                .find(|c| !text::trim(c).is_empty());

            if in_quote {
                if next_non_blank.is_some_and(|next| !is_blockquote_line(next)) {
                    in_quote = false;
                    if terminated {
                        safe_boundary = line_end;
                    }
                }
                continue;
            }
            if in_list {
                if next_non_blank.is_some_and(|next| !continues_list(next)) {
                    in_list = false;
                    if terminated {
                        safe_boundary = line_end;
                    }
                }
                continue;
            }
            if terminated {
                safe_boundary = line_end;
            }
            continue;
        }

        // 4. Blockquote tracking.
        if is_blockquote_line(content) {
            in_quote = true;
            in_list = false;
            table_header_columns = None;
            continue;
        } else if in_quote {
            // Lazy continuation line inside blockquote; wait for blank line.
            continue;
        }

        // 5. List tracking (stays open across tight/loose items and indented
        //    nested content until a blank line followed by a non-list block).
        if is_list_item_line(content) {
            in_list = true;
            table_header_columns = None;
            continue;
        } else if in_list {
            if is_indented_continuation(content) {
                continue;
            }
            // Non-indented text right after a list without blank line can be a
            // lazy continuation line; keep in list until blank line.
            continue;
        }

        // 6. GFM table header + delimiter detection.
        if let Some(columns) = table_header_columns {
            if terminated && is_gfm_table_delimiter(content, columns) {
                in_table = true;
            }
            table_header_columns = None;
            continue;
        }
        if terminated && line_start == safe_boundary {
            table_header_columns = gfm_table_header_column_count(content);
        }
    }

    (&text[..safe_boundary], &text[safe_boundary..])
}

/// Auto-heals an in-flight streaming Markdown `tail` block so incomplete syntax
/// never flashes raw markup characters or explodes line widths with partial
/// URLs:
/// - Strips partial closing fences (`\n`` `) at EOF and reports `open_fence`.
/// - Inside open code fences, leaves code contents untouched.
/// - Outside fences, hides incomplete link destinations (`[label](https://...`)
///   and temporarily closes unclosed inline spans (`` ` ``, `**`, `__`, `~~`,
///   `*`) in LIFO order while respecting CommonMark flaking & escape rules.
pub fn heal_streaming_markdown_tail(tail: &str) -> (Cow<'_, str>, bool) {
    let mut open: Option<OpenMarkdownFence> = None;
    for line in tail.split('\n') {
        open = advance_open_markdown_fence(open, line.trim_end_matches('\r'));
    }
    if let Some(open) = open {
        if let Some((prefix, last)) = tail.rsplit_once('\n') {
            if is_partial_closing_fence(last.trim_end_matches('\r'), &open) {
                return (Cow::Borrowed(prefix), true);
            }
        } else if is_partial_closing_fence(tail.trim_end_matches('\r'), &open) {
            return (Cow::Borrowed(""), true);
        }
        return (Cow::Borrowed(tail), true);
    }

    (heal_inline_tail(tail), false)
}

fn is_partial_closing_fence(line: &str, open: &OpenMarkdownFence) -> bool {
    let trimmed = line.trim_end();
    let leading_spaces = trimmed.bytes().take_while(|b| *b == b' ').count();
    if leading_spaces > 3 {
        return false;
    }
    let rest = &trimmed[leading_spaces..];
    !rest.is_empty() && rest.len() < open.length && rest.chars().all(|c| c == open.marker)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InlineMarker {
    Code(usize),
    StrongStar,
    StrongUnder,
    Strike,
    EmStar,
}

impl InlineMarker {
    fn closing(self) -> &'static str {
        match self {
            Self::Code(_) => "`",
            Self::StrongStar => "**",
            Self::StrongUnder => "__",
            Self::Strike => "~~",
            Self::EmStar => "*",
        }
    }
}

fn heal_inline_tail(tail: &str) -> Cow<'_, str> {
    if tail.is_empty() {
        return Cow::Borrowed(tail);
    }

    // First, heal any incomplete trailing Markdown link/image `[label](url...`
    // before scanning emphasis/code markers so a bare URL inside `(` never
    // pollutes emphasis state or spills across the paragraph width.
    let link_healed = strip_incomplete_trailing_link(tail);
    let source = link_healed.as_ref();

    // Trim dangling lone backslash at EOF (waiting for escaped char) without
    // modifying double backslashes `\\`.
    let trailing_backslashes = source.bytes().rev().take_while(|b| *b == b'\\').count();
    let scan_source = if trailing_backslashes % 2 == 1 {
        &source[..source.len() - 1]
    } else {
        source
    };

    // Scan only the final paragraph segment (after the last blank line) so
    // earlier lines inside a list/blockquote don't leak unclosed markers across
    // blank lines.
    let seg_start = last_paragraph_start(scan_source);
    let segment = &scan_source[seg_start..];

    let bytes = segment.as_bytes();
    let mut stack: Vec<(InlineMarker, usize)> = Vec::new();
    let mut i = 0usize;
    let mut at_line_start = true;
    let mut open_code_ticks: Option<usize> = None;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\n' {
            at_line_start = true;
            i += 1;
            continue;
        }

        // Skip leading indentation + list/blockquote/heading markers at line start.
        if at_line_start {
            let mut j = i;
            while j < bytes.len() && bytes[j] == b' ' && j - i < 3 {
                j += 1;
            }
            if j < bytes.len() && open_code_ticks.is_none() {
                if bytes[j] == b'>' {
                    i = j + 1;
                    if bytes.get(i) == Some(&b' ') {
                        i += 1;
                    }
                    continue;
                }
                if matches!(bytes[j], b'-' | b'*' | b'+') && bytes.get(j + 1) == Some(&b' ') {
                    i = j + 2;
                    at_line_start = false;
                    continue;
                }
                if bytes[j] == b'#' {
                    let mut h = j;
                    while h < bytes.len() && bytes[h] == b'#' && h - j < 6 {
                        h += 1;
                    }
                    if bytes.get(h) == Some(&b' ') {
                        i = h + 1;
                        at_line_start = false;
                        continue;
                    }
                }
            }
            at_line_start = false;
        }

        // Backslash escape outside inline code.
        if open_code_ticks.is_none() && b == b'\\' && i + 1 < bytes.len() {
            i += 1;
            if let Some(ch) = segment[i..].chars().next() {
                i += ch.len_utf8();
            }
            continue;
        }

        // Backtick inline code spans.
        if b == b'`' {
            let mut run = 1usize;
            while i + run < bytes.len() && bytes[i + run] == b'`' {
                run += 1;
            }
            match open_code_ticks {
                Some(expected) if expected == run => {
                    open_code_ticks = None;
                    if let Some(pos) = stack
                        .iter()
                        .rposition(|(m, _)| matches!(m, InlineMarker::Code(_)))
                    {
                        stack.remove(pos);
                    }
                }
                None => {
                    open_code_ticks = Some(run);
                    stack.push((InlineMarker::Code(run), i));
                }
                _ => {}
            }
            i += run;
            continue;
        }

        if open_code_ticks.is_some() {
            i += 1;
            continue;
        }

        // `**` (StrongStar)
        if b == b'*' && bytes.get(i + 1) == Some(&b'*') {
            // Skip runs of 3+ asterisks like `***` thematic break or bold+italic.
            if bytes.get(i + 2) == Some(&b'*') {
                let mut run = 3usize;
                while i + run < bytes.len() && bytes[i + run] == b'*' {
                    run += 1;
                }
                i += run;
                continue;
            }
            toggle_delimiter(
                segment,
                &mut stack,
                InlineMarker::StrongStar,
                i,
                2,
                false,
            );
            i += 2;
            continue;
        }

        // `__` (StrongUnder) — guard against snake_case / dunder identifiers.
        if b == b'_' && bytes.get(i + 1) == Some(&b'_') && bytes.get(i + 2) != Some(&b'_') {
            toggle_delimiter(
                segment,
                &mut stack,
                InlineMarker::StrongUnder,
                i,
                2,
                true,
            );
            i += 2;
            continue;
        }

        // `~~` (Strike)
        if b == b'~' && bytes.get(i + 1) == Some(&b'~') && bytes.get(i + 2) != Some(&b'~') {
            toggle_delimiter(segment, &mut stack, InlineMarker::Strike, i, 2, false);
            i += 2;
            continue;
        }

        // Single `*` (EmStar)
        if b == b'*' {
            toggle_delimiter(segment, &mut stack, InlineMarker::EmStar, i, 1, false);
            i += 1;
            continue;
        }

        i += 1;
    }

    if stack.is_empty() && scan_source.len() == source.len() {
        return link_healed;
    }

    // If the trailing open delimiter(s) have zero content after them yet (e.g.
    // `"Hello **"`), trim those dangling openers cleanly so raw `**` never
    // flashes before the first emphasized character arrives.
    let mut trim_end = scan_source.len();
    while let Some(&(marker, rel_pos)) = stack.last() {
        let abs_pos = seg_start + rel_pos;
        let marker_len = match marker {
            InlineMarker::Code(n) => n,
            InlineMarker::StrongStar | InlineMarker::StrongUnder | InlineMarker::Strike => 2,
            InlineMarker::EmStar => 1,
        };
        if abs_pos + marker_len == trim_end {
            trim_end = abs_pos;
            stack.pop();
        } else {
            break;
        }
    }

    let mut out = String::with_capacity(trim_end + stack.len() * 2);
    out.push_str(&scan_source[..trim_end]);
    for &(marker, _) in stack.iter().rev() {
        match marker {
            InlineMarker::Code(n) => {
                for _ in 0..n {
                    out.push('`');
                }
            }
            other => out.push_str(other.closing()),
        }
    }
    Cow::Owned(out)
}

fn toggle_delimiter(
    segment: &str,
    stack: &mut Vec<(InlineMarker, usize)>,
    marker: InlineMarker,
    pos: usize,
    len: usize,
    disallow_intraword: bool,
) {
    let prev = segment[..pos].chars().next_back();
    let next = segment[pos + len..].chars().next();
    let prev_is_alnum = prev.is_some_and(char::is_alphanumeric);
    let next_is_alnum = next.is_some_and(char::is_alphanumeric);
    let prev_is_ws = prev.is_none_or(char::is_whitespace);
    let next_is_ws = next.is_none_or(char::is_whitespace);

    if let Some(open_idx) = stack.iter().rposition(|(m, _)| *m == marker) {
        let can_close = !prev_is_ws && (!disallow_intraword || !next_is_alnum);
        if can_close {
            stack.remove(open_idx);
            return;
        }
    }

    // Left-flanking opener check: allow dangling opener right at EOF (`next.is_none()`)
    // for 2-char markers so `"Hello **"` gets cleanly trimmed instead of flashing.
    let can_open = if next.is_none() {
        len >= 2 && (prev_is_ws || !prev_is_alnum)
    } else {
        !next_is_ws && (!disallow_intraword || !prev_is_alnum)
    };
    if can_open {
        stack.push((marker, pos));
    }
}

/// Hides an unclosed trailing Markdown link/image destination such as
/// `[Architecture Doc](https://example.com/very/long...` until `)` arrives,
/// keeping the visible `label` text intact without flashing a raw URL.
fn strip_incomplete_trailing_link(tail: &str) -> Cow<'_, str> {
    // Find the last `](` outside inline code in the final paragraph.
    let seg_start = last_paragraph_start(tail);
    let segment = &tail[seg_start..];
    let bytes = segment.as_bytes();
    let mut open_code_ticks: Option<usize> = None;
    let mut last_link_sep: Option<usize> = None;
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if open_code_ticks.is_none() && b == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if b == b'`' {
            let mut run = 1usize;
            while i + run < bytes.len() && bytes[i + run] == b'`' {
                run += 1;
            }
            match open_code_ticks {
                Some(n) if n == run => open_code_ticks = None,
                None => open_code_ticks = Some(run),
                _ => {}
            }
            i += run;
            continue;
        }
        if open_code_ticks.is_none() && b == b']' && bytes.get(i + 1) == Some(&b'(') {
            last_link_sep = Some(i);
            i += 2;
            continue;
        }
        i += 1;
    }

    let Some(sep_rel) = last_link_sep else {
        return Cow::Borrowed(tail);
    };

    // Verify whether the `(` after `](` is still unclosed (respecting balanced
    // parentheses like Wikipedia URLs).
    let dest = &segment[sep_rel + 2..];
    let mut depth = 1usize;
    let mut escaped = false;
    for ch in dest.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Cow::Borrowed(tail);
                }
            }
            '\n' => {
                // Multi-line destination is not a valid inline link.
                return Cow::Borrowed(tail);
            }
            _ => {}
        }
    }

    // Find the matching `[` before `sep_rel` on the same paragraph.
    let before = &segment[..sep_rel];
    let mut bracket_depth = 1usize;
    let mut open_bracket: Option<usize> = None;
    for (idx, ch) in before.char_indices().rev() {
        match ch {
            ']' => bracket_depth += 1,
            '[' => {
                bracket_depth -= 1;
                if bracket_depth == 0 {
                    open_bracket = Some(idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(open_rel) = open_bracket else {
        return Cow::Borrowed(tail);
    };

    let is_image = open_rel > 0 && segment.as_bytes()[open_rel - 1] == b'!';
    let prefix_end = seg_start + if is_image { open_rel - 1 } else { open_rel };
    let label = &segment[open_rel + 1..sep_rel];

    let mut out = String::with_capacity(prefix_end + label.len());
    out.push_str(&tail[..prefix_end]);
    out.push_str(label);
    Cow::Owned(out)
}

fn last_paragraph_start(text: &str) -> usize {
    let mut start = 0usize;
    let mut cursor = 0usize;
    for slice in text.split_inclusive('\n') {
        cursor += slice.len();
        let content = slice
            .strip_suffix('\n')
            .unwrap_or(slice)
            .trim_end_matches('\r');
        if text::trim(content).is_empty() {
            start = cursor;
        }
    }
    start
}

/// One newly revealed byte range inside a rendered block's plain text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevealSpan {
    pub start: usize,
    pub end: usize,
    pub born_at_ms: u64,
}

/// Deterministic per-block ink fade-in timeline keyed on **rendered** plain
/// text (immune to Markdown syntax rewrites like `**` or `[label](url)`).
#[derive(Clone, Debug, Default)]
pub struct BlockRevealTrack {
    prev_text: String,
    spans: VecDeque<RevealSpan>,
}

impl BlockRevealTrack {
    /// Reconciles `rendered_text` at `now_ms`, appending a new fade span for
    /// any newly revealed trailing bytes and pruning expired spans.
    pub fn sync(&mut self, rendered_text: &str, now_ms: u64) {
        self.prune(now_ms);
        if self.prev_text == rendered_text {
            return;
        }
        let cp = common_prefix_char_boundary(&self.prev_text, rendered_text);
        // Clamp or drop any existing spans beyond the common prefix (e.g. if a
        // link collapsed from raw text into a chip).
        while let Some(back) = self.spans.back_mut() {
            if back.start >= cp {
                self.spans.pop_back();
            } else if back.end > cp {
                back.end = cp;
                break;
            } else {
                break;
            }
        }
        let new_len = rendered_text.len();
        if new_len > cp {
            let merged = self.spans.back_mut().is_some_and(|last| {
                last.end == cp && now_ms.saturating_sub(last.born_at_ms) <= STREAM_REVEAL_COALESCE_MS
            });
            if merged {
                if let Some(last) = self.spans.back_mut() {
                    last.end = new_len;
                }
            } else {
                self.spans.push_back(RevealSpan {
                    start: cp,
                    end: new_len,
                    born_at_ms: now_ms,
                });
            }
        }
        self.prev_text.clear();
        self.prev_text.push_str(rendered_text);
    }

    /// Removes spans that have completed their `STREAM_REVEAL_DURATION_MS` bloom.
    pub fn prune(&mut self, now_ms: u64) {
        while let Some(front) = self.spans.front() {
            if now_ms.saturating_sub(front.born_at_ms) >= STREAM_REVEAL_DURATION_MS {
                self.spans.pop_front();
            } else {
                break;
            }
        }
    }

    /// Whether any span is still fading in at `now_ms`.
    pub fn has_active(&self, now_ms: u64) -> bool {
        self.spans
            .iter()
            .any(|s| now_ms.saturating_sub(s.born_at_ms) < STREAM_REVEAL_DURATION_MS)
    }

    /// Returns `(byte_range, alpha_multiplier)` pairs (strictly `< 1.0`) for
    /// every active fade span within `0..text_len`, using `ease-out-cubic`.
    pub fn active_alpha_segments(&self, text_len: usize, now_ms: u64) -> Vec<(Range<usize>, f32)> {
        let mut out = Vec::new();
        for span in &self.spans {
            let elapsed = now_ms.saturating_sub(span.born_at_ms);
            if elapsed >= STREAM_REVEAL_DURATION_MS {
                continue;
            }
            let start = span.start.min(text_len);
            let end = span.end.min(text_len);
            if end <= start {
                continue;
            }
            let t = (elapsed as f32 / STREAM_REVEAL_DURATION_MS as f32).clamp(0., 1.);
            let eased = 1. - (1. - t).powi(3);
            let alpha = STREAM_REVEAL_MIN_ALPHA + (1. - STREAM_REVEAL_MIN_ALPHA) * eased;
            out.push((start..end, alpha));
        }
        out
    }
}

/// Per-message map of active block reveal tracks keyed by unified block path
/// (e.g. `"root.2"`), so blocks moving from `tail` to `stable` finish their
/// remaining fade smoothly with zero pop.
#[derive(Clone, Debug, Default)]
pub struct MessageRevealState {
    blocks: HashMap<String, BlockRevealTrack>,
}

impl MessageRevealState {
    pub fn sync_block(
        &mut self,
        path: &str,
        rendered_text: &str,
        now_ms: u64,
        allow_animate: bool,
    ) -> Vec<(Range<usize>, f32)> {
        if !allow_animate {
            self.blocks.remove(path);
            return Vec::new();
        }
        let track = self.blocks.entry(path.to_owned()).or_default();
        track.sync(rendered_text, now_ms);
        track.active_alpha_segments(rendered_text.len(), now_ms)
    }

    pub fn has_active(&mut self, now_ms: u64) -> bool {
        let mut any = false;
        for track in self.blocks.values_mut() {
            track.prune(now_ms);
            any |= track.has_active(now_ms);
        }
        any
    }
}

fn common_prefix_char_boundary(a: &str, b: &str) -> usize {
    let mut last_boundary = 0usize;
    for ((idx, ca), (_, cb)) in a.char_indices().zip(b.char_indices()) {
        if ca != cb {
            return idx;
        }
        last_boundary = idx + ca.len_utf8();
    }
    last_boundary
}

fn is_blockquote_line(line: &str) -> bool {
    let stripped = strip_up_to_3_spaces(line);
    stripped.starts_with('>')
}

fn is_list_item_line(line: &str) -> bool {
    static LIST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s{0,3}(?:[-+*](?:[ \t]+|$)|\d{1,9}[.)](?:[ \t]+|$))").expect("list")
    });
    LIST.is_match(line)
}

fn is_indented_continuation(line: &str) -> bool {
    line.starts_with("  ") || line.starts_with('\t')
}

fn continues_list(line: &str) -> bool {
    is_list_item_line(line) || is_indented_continuation(line)
}

fn strip_up_to_3_spaces(line: &str) -> &str {
    let spaces = line.bytes().take_while(|b| *b == b' ').count().min(3);
    &line[spaces..]
}

/// `splitStreamingMarkdown(text)`: `{ stable, tail }`. A validated GFM table
/// is the one exception to keeping incomplete blocks in the tail: once its
/// header contract is complete, newline-terminated body rows become stable.
#[cfg(any(test, feature = "test-support"))]
pub fn split_streaming_markdown(text: &str) -> (String, String) {
    let normalized = normalize_newlines(text);
    let mut open_fence: Option<OpenMarkdownFence> = None;
    let mut safe_boundary = 0usize;
    let mut cursor = 0usize;
    let mut table_header_columns: Option<usize> = None;
    let mut in_table = false;
    for line in normalized.split_inclusive('\n') {
        let line_start = cursor;
        cursor += line.len();
        let terminated = line.ends_with('\n');
        let content = if terminated {
            &line[..line.len() - 1]
        } else {
            line
        };
        let next_fence = advance_open_markdown_fence(open_fence.clone(), content);
        if next_fence != open_fence {
            open_fence = next_fence;
            table_header_columns = None;
            in_table = false;
            if open_fence.is_none() {
                safe_boundary = cursor;
            }
            continue;
        }
        if open_fence.is_some() {
            continue;
        }
        if in_table {
            if text::trim(content).is_empty() {
                safe_boundary = cursor;
                in_table = false;
                table_header_columns = None;
                continue;
            }
            // GFM pads pipe-less body rows with empty cells, so a structural
            // pipe is not required here. Stop only when CommonMark starts a
            // competing flow block.
            if terminated && !interrupts_gfm_table(content) {
                safe_boundary = cursor;
                continue;
            }
            in_table = false;
            table_header_columns = None;
        }
        if text::trim(content).is_empty() {
            safe_boundary = cursor;
            table_header_columns = None;
            continue;
        }
        if let Some(columns) = table_header_columns {
            if terminated && is_gfm_table_delimiter(content, columns) {
                safe_boundary = cursor;
                in_table = true;
            }
            table_header_columns = None;
            continue;
        }
        // The candidate must begin at the current stable boundary. This
        // prevents a pipe in an unfinished prose paragraph from promoting it.
        if terminated && line_start == safe_boundary {
            table_header_columns = gfm_table_header_column_count(content);
        }
    }
    (
        normalized[..safe_boundary].to_string(),
        normalized[safe_boundary..].to_string(),
    )
}

#[cfg(any(test, feature = "test-support"))]
fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn gfm_table_header_column_count(line: &str) -> Option<usize> {
    split_gfm_table_cells(line)
        .filter(|cells| !cells.is_empty())
        .map(|cells| cells.len())
}

fn is_gfm_table_delimiter(line: &str, header_columns: usize) -> bool {
    static CELL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^:?-+:?$").expect("cell"));
    split_gfm_table_cells(line).is_some_and(|cells| {
        cells.len() == header_columns && cells.iter().all(|cell| CELL.is_match(text::trim(cell)))
    })
}

const GFM_TABLE_HTML_BLOCK_TAGS: &str = "address|article|aside|base|basefont|blockquote|body|caption|center|col|\
colgroup|dd|details|dialog|dir|div|dl|dt|fieldset|figcaption|figure|footer|form|frame|frameset|h1|h2|h3|h4|h5|h6|\
head|header|hr|html|iframe|legend|li|link|main|menu|menuitem|nav|noframes|ol|optgroup|option|p|param|search|\
section|summary|table|tbody|td|tfoot|th|thead|title|tr|track|ul";

/// Flow blocks end a GFM table instead of becoming padded body rows.
fn interrupts_gfm_table(line: &str) -> bool {
    static INDENTED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?: {4}|\t)").expect("indented"));
    static HEADING: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\s{0,3}#{1,6}(?:[ \t]+|$)").expect("heading"));
    static QUOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s{0,3}>").expect("quote"));
    static LIST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s{0,3}(?:[-+*](?:[ \t]+|$)|\d{1,9}[.)](?:[ \t]+|$))").expect("list")
    });
    static RULE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s{0,3}(?:(?:\*[ \t]*){3,}|(?:-[ \t]*){3,}|(?:_[ \t]*){3,})$").expect("rule")
    });
    static HTML: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r"(?i)^\s{{0,3}}(?:<!--|<\?|<![A-Z]|<!\[CDATA\[|</?(?:{GFM_TABLE_HTML_BLOCK_TAGS})(?:\s|/?>|$))"
        ))
        .expect("html")
    });
    INDENTED.is_match(line)
        || HEADING.is_match(line)
        || QUOTE.is_match(line)
        || LIST.is_match(line)
        || RULE.is_match(line)
        || HTML.is_match(line)
}

/// Splits only structural pipes, leaving escaped pipes and inline code
/// intact.
fn split_gfm_table_cells(line: &str) -> Option<Vec<String>> {
    let source: Vec<char> = text::trim(line).chars().collect();
    let mut cells: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut separators = 0;
    let mut code_ticks = 0;
    let mut last_was_separator = false;
    let mut index = 0;
    while index < source.len() {
        let character = source[index];
        if character == '\\' && index + 1 < source.len() {
            cell.push(character);
            cell.push(source[index + 1]);
            last_was_separator = false;
            index += 2;
            continue;
        }
        if character == '`' {
            let mut run = 1;
            while source.get(index + run) == Some(&'`') {
                run += 1;
            }
            cell.push_str(&"`".repeat(run));
            if code_ticks == 0 {
                code_ticks = run;
            } else if code_ticks == run {
                code_ticks = 0;
            }
            last_was_separator = false;
            index += run;
            continue;
        }
        if character == '|' && code_ticks == 0 {
            cells.push(std::mem::take(&mut cell));
            separators += 1;
            last_was_separator = true;
            index += 1;
            continue;
        }
        cell.push(character);
        last_was_separator = false;
        index += 1;
    }
    if separators == 0 {
        return None;
    }
    cells.push(cell);
    if source.first() == Some(&'|') {
        cells.remove(0);
    }
    if last_was_separator {
        cells.pop();
    }
    Some(cells)
}

/// `OpenMarkdownFence`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenMarkdownFence {
    pub marker: char,
    pub length: usize,
    pub info: String,
}

/// `advanceOpenMarkdownFence(openFence, line)`.
pub fn advance_open_markdown_fence(
    open_fence: Option<OpenMarkdownFence>,
    line: &str,
) -> Option<OpenMarkdownFence> {
    static FENCE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\s{0,3}(`{3,}|~{3,})(.*)$").expect("fence"));
    let Some(captures) = FENCE.captures(line) else {
        return open_fence;
    };
    let run = &captures[1];
    let marker = run.chars().next().unwrap_or('`');
    let remainder = &captures[2];
    let Some(open) = open_fence else {
        if marker == '`' && remainder.contains('`') {
            return None;
        }
        return Some(OpenMarkdownFence {
            marker,
            length: run.len(),
            info: text::trim(remainder).to_string(),
        });
    };
    if open.marker != marker || run.len() < open.length || !text::trim(remainder).is_empty() {
        return Some(open);
    }
    None
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    /// What `gate` shows of `text` after one more frame at `now_ms`.
    fn frame<'a>(gate: &mut ParagraphGate, text: &'a str, now_ms: u64) -> &'a str {
        &text[..gate.advance(text, now_ms)]
    }

    #[test]
    fn every_stream_prefix_keeps_codepoints_and_source_bytes_intact() {
        for source in [
            "👩‍💻 e\u{301}。\n\n中文 **链接 [a](src/文件.md) **\n",
            "```未知\nlet s = \"~~~\";\n```\n\n尾部\n",
            "|a|b|\n|---|---|\n|中|`a\\|b`|\n\nend\n",
            "> 1. 单\n> 2. 双\n\n~~~ts\n未完成🌍",
            "# Title\r\n\r\n- [x] 完成\r\n- [ ] 👋🏽\r\n",
        ] {
            let mut gate = ParagraphGate::default();
            let mut visible = 0;
            for (offset, ch) in source.char_indices() {
                let text = &source[..offset + ch.len_utf8()];
                let now = offset as u64 * 17;
                let shown = gate.advance(text, now);
                assert!(shown >= visible && text.is_char_boundary(shown), "{text:?}");
                visible = shown;
                let (stable, tail) = split_streaming_blocks(text);
                assert_eq!(format!("{stable}{tail}"), text);
                let _ = heal_streaming_markdown_tail(tail);
            }
        }
    }

    #[test]
    fn a_large_burst_drains_without_skipping_a_line_or_leaving_a_timer() {
        let text = "聊天流 🌱\n".repeat(10_000);
        let mut gate = ParagraphGate::default();
        gate.observe(&text, 10);
        assert_eq!(frame(&mut gate, &text, 10_000), text);
        assert!(!gate.is_pending(&text));
    }

    #[test]
    fn reveal_spans_after_a_stream_rewrite_are_always_valid_utf8_ranges() {
        let mut track = BlockRevealTrack::default();
        for (index, text) in ["abc", "abc💡", "a中", "a中文", "", "🎵🎶", "🎷", "终"]
            .iter()
            .enumerate()
        {
            let now = index as u64 * 31;
            track.sync(text, now);
            for (range, alpha) in track.active_alpha_segments(text.len(), now) {
                assert!(text.get(range.clone()).is_some(), "{text:?}: {range:?}");
                assert!((0.0..=1.0).contains(&alpha));
            }
        }
        track.prune(1_000);
        assert!(!track.has_active(1_000));
    }

    #[test]
    fn a_paragraph_shows_only_once_it_is_finished() {
        let mut gate = ParagraphGate::default();
        assert_eq!(frame(&mut gate, "第一段还没写完", 0), "");
        let text = "第一段写完了。\n第二段";
        assert_eq!(frame(&mut gate, text, 16), "第一段写完了。\n");
        assert_eq!(frame(&mut gate, text, 32), "第一段写完了。\n");
        assert!(
            gate.is_pending(text),
            "the unfinished second paragraph still waits"
        );
    }

    #[test]
    fn finished_lines_go_out_one_per_frame_and_a_backlog_drains_at_once() {
        let mut gate = ParagraphGate::default();
        let list = "- 一\n- 二\n- 三\n";
        assert_eq!(frame(&mut gate, list, 0), "- 一\n");
        assert_eq!(frame(&mut gate, list, 16), "- 一\n- 二\n");
        assert_eq!(frame(&mut gate, list, 32), list);
        assert!(!gate.is_pending(list));

        let mut gate = ParagraphGate::default();
        let many: String = (0..10).map(|n| format!("第 {n} 行。\n")).collect();
        assert_eq!(
            frame(&mut gate, &many, 0),
            many,
            "eight or more queued lines drain together"
        );
    }

    #[test]
    fn blank_lines_ride_along_and_fences_and_tables_wait_for_their_next_line() {
        let mut gate = ParagraphGate::default();
        let text = "一段。\n\n两段。\n";
        assert_eq!(frame(&mut gate, text, 0), "一段。\n\n");
        assert_eq!(frame(&mut gate, text, 16), text);

        let mut gate = ParagraphGate::default();
        assert_eq!(
            frame(&mut gate, "```rust\n", 0),
            "",
            "an empty code box never shows"
        );
        let code = "```rust\nlet a = 1;\nlet b";
        assert_eq!(frame(&mut gate, code, 16), "```rust\nlet a = 1;\n");

        let mut gate = ParagraphGate::default();
        assert_eq!(
            frame(&mut gate, "| A | B |\n", 0),
            "",
            "a header row waits for its delimiter"
        );
        let table = "| A | B |\n| - | - |\n";
        assert_eq!(frame(&mut gate, table, 16), table);
    }

    #[test]
    fn a_long_paragraph_shows_its_finished_sentences_after_a_while() {
        let mut gate = ParagraphGate::default();
        let text = "第一句。第二句。第三句还没";
        assert_eq!(frame(&mut gate, text, 0), "");
        assert_eq!(frame(&mut gate, text, LONG_PARAGRAPH_MS - 1), "");
        assert_eq!(
            frame(&mut gate, text, LONG_PARAGRAPH_MS),
            "第一句。第二句。"
        );
        let more = "第一句。第二句。第三句写完。第四";
        assert_eq!(
            frame(&mut gate, more, LONG_PARAGRAPH_MS + 16),
            "第一句。第二句。第三句写完。",
            "once a paragraph runs long its sentences follow as they finish"
        );
        let done = "第一句。第二句。第三句写完。第四句。\n下一段";
        assert_eq!(
            frame(&mut gate, done, LONG_PARAGRAPH_MS + 32),
            "第一句。第二句。第三句写完。第四句。\n"
        );
        assert_eq!(
            frame(&mut gate, done, LONG_PARAGRAPH_MS + 48),
            "第一句。第二句。第三句写完。第四句。\n",
            "the next paragraph waits afresh"
        );
    }

    #[test]
    fn a_gate_over_a_stream_under_way_shows_its_finished_paragraphs_at_once() {
        let text = "一。\n二。\n三";
        let gate = ParagraphGate::primed(text, 0);
        assert_eq!(&text[..gate.shown()], "一。\n二。\n");
        assert!(gate.fits(text));
        assert!(
            !gate.fits("一"),
            "a rewritten, shorter stream needs a fresh gate"
        );
    }

    #[test]
    fn split_streaming_blocks_freezes_completed_blocks_and_preserves_tables_and_lists() {
        assert_eq!(
            split_streaming_blocks("Para 1\n\n**typing"),
            ("Para 1\n\n", "**typing")
        );
        assert_eq!(
            split_streaming_blocks("Intro\n\n```rust\nfn main() {}\n```\nNext"),
            ("Intro\n\n```rust\nfn main() {}\n```\n", "Next")
        );
        // Active GFM table stays whole in tail so header + rows parse together.
        assert_eq!(
            split_streaming_blocks("Intro\n\n| A | B |\n| - | - |\n| 1 | 2"),
            ("Intro\n\n", "| A | B |\n| - | - |\n| 1 | 2")
        );
        // Completed GFM table promotes to stable after blank line.
        assert_eq!(
            split_streaming_blocks("Intro\n\n| A | B |\n| - | - |\n| 1 | 2 |\n\nAfter"),
            ("Intro\n\n| A | B |\n| - | - |\n| 1 | 2 |\n\n", "After")
        );
        // Loose list stays together instead of splitting into two separate lists.
        assert_eq!(
            split_streaming_blocks("- one\n\n- two"),
            ("", "- one\n\n- two")
        );
        // Finished list promotes once an unrelated paragraph starts after blank line.
        assert_eq!(
            split_streaming_blocks("- one\n- two\n\nParagraph"),
            ("- one\n- two\n\n", "Paragraph")
        );
        // Footnotes stay whole so cross-block numbering remains exact.
        assert_eq!(
            split_streaming_blocks("Note[^1]\n\n[^1]: Detail"),
            ("", "Note[^1]\n\n[^1]: Detail")
        );
    }

    #[test]
    fn heal_streaming_markdown_tail_closes_inline_syntax_without_false_positives() {
        assert_eq!(
            heal_streaming_markdown_tail("这是 **正在加粗的文"),
            (Cow::Borrowed("这是 **正在加粗的文**"), false)
        );
        // Dangling opener without text yet is trimmed cleanly so raw `**` never flashes.
        assert_eq!(
            heal_streaming_markdown_tail("Hello **"),
            (Cow::Borrowed("Hello "), false)
        );
        // Nested strong + inline code closes in LIFO order.
        assert_eq!(
            heal_streaming_markdown_tail("**bold and `code"),
            (Cow::Borrowed("**bold and `code`**"), false)
        );
        // Incomplete link hides bare URL while preserving visible label text.
        assert_eq!(
            heal_streaming_markdown_tail("参考 [架构文档](https://example.com/very/long"),
            (Cow::Borrowed("参考 架构文档"), false)
        );
        // Closed link stays untouched.
        assert_eq!(
            heal_streaming_markdown_tail("参考 [架构文档](https://example.com/doc)"),
            (
                Cow::Borrowed("参考 [架构文档](https://example.com/doc)"),
                false
            )
        );
        // Math/snake_case/brackets/list bullets are never mangled.
        for safe in [
            "3 * 4 = 12",
            "foo__bar_baz",
            "arr[0] + map[key]",
            "- item one",
            "* item two",
        ] {
            assert_eq!(
                heal_streaming_markdown_tail(safe),
                (Cow::Borrowed(safe), false)
            );
        }
        // Open code fences strip partial closing fence and skip inline healing.
        assert_eq!(
            heal_streaming_markdown_tail("```rust\nlet x = **ptr;\n``"),
            (Cow::Borrowed("```rust\nlet x = **ptr;"), true)
        );
    }

    #[test]
    fn block_reveal_track_tracks_new_bytes_eases_and_expires() {
        let mut track = BlockRevealTrack::default();
        track.sync("Hello ", 100);
        let segs0 = track.active_alpha_segments(6, 100);
        assert_eq!(segs0.len(), 1);
        assert_eq!(segs0[0].0, 0..6);
        assert!((segs0[0].1 - STREAM_REVEAL_MIN_ALPHA).abs() < 0.01);

        // Within coalesce window (<= 24ms), merges into the same wave.
        track.sync("Hello world ", 116);
        let segs1 = track.active_alpha_segments(12, 116);
        assert_eq!(segs1.len(), 1);
        assert_eq!(segs1[0].0, 0..12);

        // After coalesce window, starts a second fresher wave.
        track.sync("Hello world today", 180);
        let segs2 = track.active_alpha_segments(17, 180);
        assert_eq!(segs2.len(), 2);
        assert_eq!(segs2[0].0, 0..12);
        assert_eq!(segs2[1].0, 12..17);
        assert!(segs2[0].1 > segs2[1].1);

        // Once 220ms pass from the last span, everything settles cleanly.
        assert!(track.has_active(399));
        track.prune(400);
        assert!(!track.has_active(400));
        assert!(track.active_alpha_segments(17, 400).is_empty());
    }
}
