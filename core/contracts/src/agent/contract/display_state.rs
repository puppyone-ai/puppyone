//! `shared/agent-contract/display-state.mjs`: process-neutral display data
//! operations. They never interpret Harness events.
use super::display_types::{AgentDisplay, Entry, same};
use super::js::{self, Obj};
use super::validation::{Contract, type_error};
use crate::text;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// `DISPLAY_COLLECTION_KEYS`: each collection and its identity field.
pub const DISPLAY_COLLECTION_KEYS: &[(&str, &str)] = &[
    ("messages", "id"),
    ("activities", "id"),
    ("approvals", "requestId"),
    ("questions", "requestId"),
    ("turns", "id"),
    ("parts", "id"),
    ("rows", "id"),
];

pub const DISPLAY_VALUE_KEYS: &[&str] = &[
    "sessionState",
    "lastSequence",
    "history",
    "displayWindow",
    "missingRanges",
    "connectionStatus",
    "runningTurnId",
    "terminalState",
    "usage",
    "presentation",
];

const APPENDABLE: &[&str] = &["text", "output", "label"];

/// The title a session carries until it has one of its own: the record's
/// `"<Agent> session"` default or a runtime's `"New <Agent> session"`.
pub fn is_placeholder_session_title(title: &str, display_name: &str) -> bool {
    let title = title.trim();
    title.is_empty()
        || title.strip_suffix(" session").is_some_and(|name| {
            let name = name.strip_prefix("New ").unwrap_or(name);
            name == display_name || name == "Agent"
        })
}

/// Returns `true` when `line` is the backend chat-app gateway's attribution
/// header (`[Slack · #channel · Name]`, `[Telegram · …]`, `[WeCom · …]`, or an
/// 80-char SQL-truncated `[Slack · …` prefix without a closing `]`).
fn is_chat_origin_header(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.contains(" · ") {
        return true;
    }
    matches!(
        trimmed.strip_prefix('['),
        Some(rest)
            if rest.starts_with("Slack · ")
                || rest.starts_with("Telegram · ")
                || rest.starts_with("WeCom · ")
                || rest.starts_with("企业微信 · ")
    )
}

/// Strips a leading backend gateway attribution line (`[Slack · #channel · Name]\n`)
/// from a message body when non-empty body text follows it.
pub fn strip_chat_origin_prefix(text: &str) -> &str {
    if let Some((first, rest)) = text.split_once('\n')
        && first.trim().starts_with('[')
        && first.trim().ends_with(']')
        && first.contains(" · ")
        && !rest.trim().is_empty()
    {
        return rest;
    }
    text
}

/// Strips a leading backend gateway attribution header from a prompt or title.
/// Returns `""` when `text` consists solely of the (possibly truncated) header.
pub fn strip_chat_origin_title(text: &str) -> &str {
    let trimmed = text.trim();
    if let Some((first, rest)) = trimmed.split_once('\n') {
        if is_chat_origin_header(first) {
            return rest.trim();
        }
    } else if is_chat_origin_header(trimmed) {
        return "";
    }
    trimmed
}

/// Strips any leading backend chat-app attribution header (`[Slack · …]`) and
/// returns the first non-empty line suitable for a sidebar card or tab title.
pub fn sanitize_session_title(title: &str) -> Option<&str> {
    strip_chat_origin_title(title)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
}

/// A conversation named by its prompt: the first non-empty line with
/// whitespace collapsed, at most 80 characters.
pub fn session_title_from_prompt(prompt: &str) -> Option<String> {
    const MAX: usize = 80;
    let prompt = strip_chat_origin_title(prompt);
    let line = prompt.lines().map(str::trim).find(|l| !l.is_empty())?;
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MAX {
        return Some(line);
    }
    let head: String = line.chars().take(MAX - 1).collect();
    Some(format!("{}…", head.trim_end()))
}

/// Display-column budget for sidebar-friendly provisional titles (~18 CJK chars
/// or ~36 Latin chars).
pub const PROVISIONAL_TITLE_MAX_COLS: usize = 36;

/// Returns `true` when `prompt` carries too little topical signal to serve as
/// a meaningful session title on its own (e.g. `"?"`, `"你好"`, `"hi"`,
/// `"test"`, pure punctuation/emoji/digits).
pub fn is_low_signal_prompt(prompt: &str) -> bool {
    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        return true;
    }
    let normalized: String = trimmed
        .chars()
        .filter(|c| !is_title_noise_punct(*c))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if normalized.is_empty() {
        return true;
    }
    if normalized
        .chars()
        .all(|c| c.is_ascii_digit() || c.is_whitespace())
    {
        return true;
    }
    const FILLERS: &[&str] = &[
        "hi",
        "hello",
        "hey",
        "yo",
        "sup",
        "hola",
        "test",
        "testing",
        "ping",
        "pong",
        "ok",
        "okay",
        "k",
        "kk",
        "yes",
        "yeah",
        "yep",
        "no",
        "nope",
        "thanks",
        "thank you",
        "thx",
        "ty",
        "help",
        "start",
        "continue",
        "go",
        "go on",
        "你好",
        "您好",
        "你好呀",
        "你好啊",
        "在吗",
        "在么",
        "在不在",
        "哈喽",
        "嗨",
        "喂",
        "测试",
        "测试一下",
        "试试",
        "试一下",
        "好",
        "好的",
        "行",
        "可以",
        "嗯",
        "哦",
        "谢谢",
        "感谢",
        "继续",
        "开始",
        "帮我",
        "请问",
    ];
    if FILLERS.contains(&normalized.as_str()) {
        return true;
    }
    let has_wide = normalized.chars().any(is_title_wide_char);
    let char_count = normalized.chars().count();
    if has_wide {
        char_count <= 2
    } else {
        char_count <= 2 && !normalized.contains(' ')
    }
}

/// Produces a clean, sidebar-friendly provisional title from a user prompt:
/// skips code fences, strips Markdown prefixes/inline formatting/bare URLs,
/// trims dangling punctuation, and breaks cleanly at word/CJK boundaries within
/// [`PROVISIONAL_TITLE_MAX_COLS`].
pub fn clean_provisional_title(prompt: &str) -> Option<String> {
    let prompt = strip_chat_origin_title(prompt);
    if prompt.is_empty() {
        return None;
    }
    let candidate = pick_best_prompt_line(prompt)?;
    let cleaned = strip_title_markdown_and_noise(&candidate);
    let cleaned = trim_title_outer_quotes_and_trailing_punct(&cleaned);
    if cleaned.is_empty() {
        let raw = prompt
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(collapse_title_ws)?;
        if raw.is_empty() {
            return None;
        }
        return Some(truncate_display_width(&raw, PROVISIONAL_TITLE_MAX_COLS));
    }
    Some(truncate_display_width(&cleaned, PROVISIONAL_TITLE_MAX_COLS))
}

/// Display width of `s` in approximate terminal/sidebar columns (CJK = 2,
/// Latin = 1).
pub fn title_display_width(s: &str) -> usize {
    s.chars()
        .map(|c| if is_title_wide_char(c) { 2 } else { 1 })
        .sum()
}

/// Truncates `s` to at most `max_cols` display columns (CJK = 2, Latin = 1),
/// preferring clean word boundaries for Latin text and appending `…` when
/// shortened.
pub fn truncate_display_width(s: &str, max_cols: usize) -> String {
    if title_display_width(s) <= max_cols {
        return s.to_owned();
    }
    let budget = max_cols.saturating_sub(1);
    let mut cols = 0usize;
    let mut cut_byte = 0usize;
    let mut last_space_byte: Option<usize> = None;
    for (byte_idx, ch) in s.char_indices() {
        let w = if is_title_wide_char(ch) { 2 } else { 1 };
        if cols + w > budget {
            break;
        }
        cols += w;
        cut_byte = byte_idx + ch.len_utf8();
        if ch.is_whitespace() {
            last_space_byte = Some(byte_idx);
        }
    }
    let final_cut = if let Some(space_at) = last_space_byte
        && cut_byte < s.len()
        && s[cut_byte..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && title_display_width(&s[..space_at]) * 2 >= budget
    {
        space_at
    } else {
        cut_byte
    };
    let head = s[..final_cut].trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, ',' | '，' | '.' | '。' | ':' | '：' | ';' | '；' | '-')
    });
    if head.is_empty() {
        format!("{}…", s[..cut_byte].trim_end())
    } else {
        format!("{head}…")
    }
}

pub fn strip_title_markdown_and_noise(input: &str) -> String {
    let mut s = input.trim();
    loop {
        let before = s;
        s = s.trim_start_matches('#').trim_start();
        if let Some(rest) = s.strip_prefix("> ") {
            s = rest.trim_start();
        } else if let Some(rest) = s.strip_prefix("- ").or_else(|| s.strip_prefix("* ")) {
            s = rest.trim_start();
        } else if let Some(rest) = strip_numbered_list_prefix(s) {
            s = rest.trim_start();
        }
        if s == before {
            break;
        }
    }
    let s = unwrap_markdown_links(s);
    let s = s.replace(['`', '*'], "");
    let collapsed = collapse_title_ws(&s);
    let tokens: Vec<&str> = collapsed.split_whitespace().collect();
    let without_urls: Vec<&str> = tokens
        .iter()
        .copied()
        .filter(|tok| !tok.starts_with("http://") && !tok.starts_with("https://"))
        .collect();
    if !without_urls.is_empty() {
        without_urls.join(" ")
    } else {
        collapsed
    }
}

pub fn trim_title_outer_quotes_and_trailing_punct(input: &str) -> String {
    let mut s = input.trim();
    const PAIRS: &[(char, char)] = &[
        ('"', '"'),
        ('\'', '\''),
        ('“', '”'),
        ('‘', '’'),
        ('「', '」'),
        ('『', '』'),
        ('《', '》'),
        ('【', '】'),
    ];
    fn strip_trailing(val: &str) -> &str {
        val.trim_end_matches(|c: char| {
            matches!(
                c,
                '.' | '。' | ',' | '，' | ';' | '；' | ':' | '：' | '、' | '-' | '—' | '–'
            )
        })
        .trim()
    }
    loop {
        let before = s;
        s = strip_trailing(s);
        for &(open, close) in PAIRS {
            if let Some(inner) = s.strip_prefix(open).and_then(|t| t.strip_suffix(close)) {
                s = inner.trim();
            }
        }
        s = strip_trailing(s);
        if s == before {
            break;
        }
    }
    s.to_owned()
}

pub fn collapse_title_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn pick_best_prompt_line(prompt: &str) -> Option<String> {
    let mut in_fence = false;
    let mut first_non_empty: Option<&str> = None;
    let mut first_prose: Option<&str> = None;
    for raw_line in prompt.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if first_non_empty.is_none() {
            first_non_empty = Some(trimmed);
        }
        if !in_fence && first_prose.is_none() {
            first_prose = Some(trimmed);
        }
    }
    first_prose.or(first_non_empty).map(str::to_owned)
}

fn strip_numbered_list_prefix(s: &str) -> Option<&str> {
    let bytes = s.as_bytes();
    let mut idx = 0;
    while idx < bytes.len() && bytes[idx].is_ascii_digit() {
        idx += 1;
    }
    if idx == 0 || idx > 3 || idx + 1 >= bytes.len() {
        return None;
    }
    if (bytes[idx] == b'.' || bytes[idx] == b')') && bytes[idx + 1] == b' ' {
        Some(&s[idx + 2..])
    } else {
        None
    }
}

fn unwrap_markdown_links(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open_bracket) = rest.find('[') {
        out.push_str(&rest[..open_bracket]);
        let after_open = &rest[open_bracket + 1..];
        if let Some(close_bracket) = after_open.find("](") {
            let label = &after_open[..close_bracket];
            let after_paren = &after_open[close_bracket + 2..];
            if let Some(close_paren) = after_paren.find(')') {
                out.push_str(label);
                rest = &after_paren[close_paren + 1..];
                continue;
            }
        }
        out.push('[');
        rest = after_open;
    }
    out.push_str(rest);
    out
}

fn is_title_noise_punct(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(
            c,
            '？' | '！'
                | '。'
                | '，'
                | '、'
                | '；'
                | '：'
                | '…'
                | '—'
                | '–'
                | '·'
                | '～'
                | '（'
                | '）'
                | '【'
                | '】'
                | '《'
                | '》'
                | '「'
                | '」'
                | '“'
                | '”'
                | '‘'
                | '’'
        )
        || is_title_emoji(c)
}

fn is_title_emoji(c: char) -> bool {
    let cp = c as u32;
    (0x1F300..=0x1FAFF).contains(&cp)
        || (0x2600..=0x27BF).contains(&cp)
        || (0xFE00..=0xFE0F).contains(&cp)
        || cp == 0x200D
}

fn is_title_wide_char(c: char) -> bool {
    let cp = c as u32;
    (0x4E00..=0x9FFF).contains(&cp)
        || (0x3400..=0x4DBF).contains(&cp)
        || (0x3000..=0x30FF).contains(&cp)
        || (0xAC00..=0xD7AF).contains(&cp)
        || (0xFF00..=0xFFEF).contains(&cp)
}

/// The identity field of a display collection.
pub fn collection_identity(key: &str) -> Option<&'static str> {
    DISPLAY_COLLECTION_KEYS
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, identity)| *identity)
}

/// `createEmptyAgentDisplay()`.
pub fn create_empty_agent_display() -> AgentDisplay {
    AgentDisplay::from_value(&json!({
        "schemaVersion": 1, "sessionState": "empty", "lastSequence": 0,
        "history": { "coverage": "not-requested", "reason": null }, "displayWindow": { "truncated": false },
        "missingRanges": [], "messages": [], "activities": [], "approvals": [], "questions": [],
        "turns": [], "parts": [], "rows": [], "connectionStatus": null, "runningTurnId": null,
        "terminalState": null, "usage": null,
        "presentation": { "phase": "ready", "terminalState": "idle", "pendingPrompt": null, "submitting": false, "stopping": false },
    }))
    .expect("the empty display is well formed")
}

fn identity_of<'a>(entry: &'a Value, identity: &str) -> &'a str {
    js::str_or_empty(entry.get(identity))
}

/// `createAgentDisplayPatch(previous, next)`: Main computes structural
/// changes; a replica only applies these committed changes.
pub fn create_agent_display_patch(previous: &AgentDisplay, next: &AgentDisplay) -> Value {
    let mut values = Map::new();
    for key in DISPLAY_VALUE_KEYS {
        if previous.get(key) != next.get(key) {
            values.insert((*key).into(), next.get(key).cloned().unwrap_or(Value::Null));
        }
    }
    let mut collections = Map::new();
    for (key, identity) in DISPLAY_COLLECTION_KEYS {
        if let Some(delta) =
            collection_delta(previous.collection(key), next.collection(key), identity)
        {
            collections.insert((*key).into(), delta);
        }
    }
    json!({ "schemaVersion": 1, "values": values, "collections": collections })
}

fn collection_delta(
    before_entries: &[Entry],
    after_entries: &[Entry],
    identity: &str,
) -> Option<Value> {
    // Unchanged collections share every entry: nothing to compare.
    if before_entries.len() == after_entries.len()
        && before_entries
            .iter()
            .zip(after_entries)
            .all(|(a, b)| Arc::ptr_eq(a, b))
    {
        return None;
    }
    let before: HashMap<&str, &Entry> = before_entries
        .iter()
        .map(|entry| (identity_of(entry, identity), entry))
        .collect();
    let after: HashSet<&str> = after_entries
        .iter()
        .map(|entry| identity_of(entry, identity))
        .collect();
    let remove: Vec<&str> = before_entries
        .iter()
        .map(|entry| identity_of(entry, identity))
        .filter(|id| !after.contains(id))
        .collect();
    let mut upsert = Vec::new();
    let mut update = Vec::new();
    for entry in after_entries {
        let id = identity_of(entry, identity);
        let Some(old) = before.get(id) else {
            upsert.push((**entry).clone());
            continue;
        };
        if same(old, entry) {
            continue;
        }
        let mut changes = Map::new();
        let mut append = Map::new();
        let empty = Map::new();
        let entry_map = entry.as_object().unwrap_or(&empty);
        for (field, value) in entry_map {
            let old_value = old.get(field);
            if old_value == Some(value) {
                continue;
            }
            match (old_value.and_then(Value::as_str), value.as_str()) {
                (Some(old_text), Some(text))
                    if APPENDABLE.contains(&field.as_str())
                        && text::len16(old_text) > 128
                        && text.starts_with(old_text) =>
                {
                    append.insert(
                        field.clone(),
                        json!({ "offset": text::len16(old_text), "text": &text[old_text.len()..] }),
                    );
                }
                _ => {
                    changes.insert(field.clone(), value.clone());
                }
            }
        }
        let unset: Vec<&String> = old
            .as_object()
            .map(|map| map.keys().filter(|f| !entry_map.contains_key(*f)).collect())
            .unwrap_or_default();
        update.push(json!({ "id": id, "changes": changes, "append": append, "unset": unset }));
    }
    if remove.is_empty() && upsert.is_empty() && update.is_empty() {
        return None;
    }
    let old_order: Vec<&str> = before_entries
        .iter()
        .map(|e| identity_of(e, identity))
        .collect();
    let new_order: Vec<&str> = after_entries
        .iter()
        .map(|e| identity_of(e, identity))
        .collect();
    let mut delta = Obj::new()
        .set("remove", remove)
        .set("upsert", upsert)
        .set("update", update);
    if old_order != new_order {
        delta.insert("order", new_order);
    }
    Some(delta.build())
}

/// `applyAgentDisplayPatch(previous, patch)`.
pub fn apply_agent_display_patch(previous: &AgentDisplay, patch: &Value) -> Contract<AgentDisplay> {
    let mut next = previous.clone();
    if let Some(values) = patch.get("values").and_then(Value::as_object) {
        for (key, value) in values {
            next.values.insert(key.clone(), value.clone());
        }
    }
    let Some(collections) = patch.get("collections").and_then(Value::as_object) else {
        return Ok(next);
    };
    for (key, delta) in collections {
        let identity = collection_identity(key)
            .ok_or_else(|| type_error("Unknown Agent display collection."))?;
        let applied = apply_collection_delta(previous.collection(key), delta, identity)?;
        *next.collection_mut(key) = applied;
    }
    Ok(next)
}

fn apply_collection_delta(
    previous: &[Entry],
    delta: &Value,
    identity: &str,
) -> Contract<Vec<Entry>> {
    // `new Map(previous[key])`: ids in first-seen order, later entries
    // replacing earlier ones in place.
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, Entry> = HashMap::new();
    for entry in previous {
        let id = identity_of(entry, identity).to_string();
        if map.insert(id.clone(), entry.clone()).is_none() {
            order.push(id);
        }
    }
    let list = |name: &str| {
        delta
            .get(name)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
    };
    let removed: HashSet<&str> = list("remove").iter().filter_map(Value::as_str).collect();
    if !removed.is_empty() {
        order.retain(|id| !removed.contains(id.as_str()));
        map.retain(|id, _| !removed.contains(id.as_str()));
    }
    for entry in list("upsert") {
        let id = identity_of(entry, identity).to_string();
        if map.insert(id.clone(), Arc::new(entry.clone())).is_none() {
            order.push(id);
        }
    }
    for update in list("update") {
        let id = js::str_or_empty(update.get("id"));
        let Some(old) = map.get(id) else {
            return Err(type_error("Agent display update target is missing."));
        };
        let mut entry = old.as_object().cloned().unwrap_or_default();
        if let Some(changes) = update.get("changes").and_then(Value::as_object) {
            for (field, value) in changes {
                entry.insert(field.clone(), value.clone());
            }
        }
        for field in update
            .get("unset")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(field) = field.as_str() {
                entry.shift_remove(field);
            }
        }
        if let Some(appends) = update.get("append").and_then(Value::as_object) {
            for (field, suffix) in appends {
                let offset = suffix.get("offset").and_then(js::safe_integer);
                let Some(old_text) = old
                    .get(field)
                    .and_then(Value::as_str)
                    .filter(|t| Some(text::len16(t) as i64) == offset)
                else {
                    return Err(type_error("Agent display text revision is stale."));
                };
                let text = js::str_or_empty(suffix.get("text"));
                entry.insert(field.clone(), Value::String(format!("{old_text}{text}")));
            }
        }
        map.insert(id.to_string(), Arc::new(Value::Object(entry)));
    }
    match delta.get("order").and_then(Value::as_array) {
        Some(new_order) => {
            let ids: Vec<&str> = new_order
                .iter()
                .map(|id| js::str_or_empty(Some(id)))
                .collect();
            let unique: HashSet<&str> = ids.iter().copied().collect();
            if ids.len() != map.len() || unique.len() != map.len() {
                return Err(type_error("Invalid Agent display order."));
            }
            ids.iter()
                .map(|id| {
                    map.remove(*id)
                        .ok_or_else(|| type_error("Agent display order target is missing."))
                })
                .collect()
        }
        None => Ok(order.into_iter().filter_map(|id| map.remove(&id)).collect()),
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    fn display(messages: Value) -> AgentDisplay {
        let mut value = create_empty_agent_display().to_value();
        value["messages"] = messages;
        AgentDisplay::from_value(&value).unwrap()
    }

    #[test]
    fn patches_carry_appends_removals_and_order() {
        let long = "x".repeat(200);
        let previous = display(json!([
            {"id": "a", "text": long, "streaming": true, "sequence": 1},
            {"id": "b", "text": "b", "streaming": false, "sequence": 2, "extra": 1},
        ]));
        let mut next = display(json!([
            {"id": "c", "text": "c", "streaming": false, "sequence": 3},
            {"id": "a", "text": format!("{long}yz"), "streaming": false, "sequence": 1},
        ]));
        next.set("lastSequence", 3);
        let patch = create_agent_display_patch(&previous, &next);
        assert_eq!(patch["values"], json!({"lastSequence": 3}));
        let delta = &patch["collections"]["messages"];
        assert_eq!(delta["remove"], json!(["b"]));
        assert_eq!(
            delta["update"][0]["append"]["text"],
            json!({"offset": 200, "text": "yz"})
        );
        assert_eq!(delta["update"][0]["changes"], json!({"streaming": false}));
        assert_eq!(delta["order"], json!(["c", "a"]));
        assert_eq!(apply_agent_display_patch(&previous, &patch).unwrap(), next);
    }

    #[test]
    fn stale_appends_are_rejected() {
        let long = "x".repeat(200);
        let previous = display(json!([{"id": "a", "text": long}]));
        let next = display(json!([{"id": "a", "text": format!("{long}!")}]));
        let patch = create_agent_display_patch(&previous, &next);
        let stale = display(json!([{"id": "a", "text": "short"}]));
        assert_eq!(
            apply_agent_display_patch(&stale, &patch).unwrap_err().0,
            "Agent display text revision is stale."
        );
        assert_eq!(apply_agent_display_patch(&previous, &patch).unwrap(), next);
    }

    #[test]
    fn shared_entries_are_not_compared() {
        let previous = display(json!([{"id": "a", "text": "a"}]));
        let next = previous.clone();
        let patch = create_agent_display_patch(&previous, &next);
        assert_eq!(patch["collections"], json!({}));
    }

    #[test]
    fn chat_origin_headers_are_stripped_from_titles_and_prompts() {
        assert_eq!(
            strip_chat_origin_prefix("[Slack · #kyoto-trip · 小林]\n把第三天改成岚山"),
            "把第三天改成岚山"
        );
        assert_eq!(
            sanitize_session_title("[Slack · #kyoto-trip · 小林]\n把第三天改成岚山\n补充细节"),
            Some("把第三天改成岚山")
        );
        assert_eq!(
            clean_provisional_title("[Slack · #kyoto-trip · 小林]\n把第三天改成岚山"),
            Some("把第三天改成岚山".to_owned())
        );
        assert_eq!(
            session_title_from_prompt("[Slack · #kyoto-trip · 小林]\n把第三天改成岚山"),
            Some("把第三天改成岚山".to_owned())
        );
        assert_eq!(sanitize_session_title("[Slack · #kyoto-trip · 小林]"), None);
        assert_eq!(
            sanitize_session_title("[Slack · #a-very-long-channel-name-truncated-at-80-chars"),
            None
        );
        assert_eq!(
            clean_provisional_title("[Slack · #a-very-long-channel-name-truncated-at-80-chars"),
            None
        );
        // Normal bracketed titles without gateway attribution stay intact.
        assert_eq!(
            sanitize_session_title("[WIP] Update deployment docs"),
            Some("[WIP] Update deployment docs")
        );
    }
}
