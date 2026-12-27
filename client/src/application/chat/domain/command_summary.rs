//! Pure domain formatting for shell command step summaries and compact step
//! durations (`v1` Option A: quiet single-line step summaries).
use crate::text;

const SUBCOMMAND_CLIS: &[&str] = &[
    "brew",
    "bun",
    "cargo",
    "docker",
    "gh",
    "git",
    "go",
    "kubectl",
    "mise",
    "npm",
    "pip",
    "pip3",
    "pnpm",
    "poetry",
    "rustup",
    "systemctl",
    "uv",
    "yarn",
];

const SETUP_COMMANDS: &[&str] = &["cd", "pushd", "export", "set", "source", "."];
const MAX_CHAIN_LABELS: usize = 4;

/// Summarizes a shell command for a collapsed step row:
/// - Leading `cd <dir> &&` / setup segments are dropped when real commands follow.
/// - Single-command runs keep their concise first-line command (e.g. `npm test`).
/// - Chained commands summarize to readable verb-noun labels (e.g.
///   `cd /workspace/repo && git status --short && git log --oneline -5 && ls Archive`
///   -> `git status, git log, ls`).
pub fn summarize_shell_command(command: &str) -> String {
    let trimmed = text::trim(command);
    if trimmed.is_empty() {
        return String::new();
    }
    let segments = split_command_chain(trimmed);
    if segments.is_empty() {
        return first_line_trimmed(trimmed);
    }
    let non_setup: Vec<&str> = segments
        .iter()
        .copied()
        .filter(|seg| !is_setup_segment(seg))
        .collect();
    let effective = if non_setup.is_empty() {
        segments
    } else {
        non_setup
    };
    if effective.len() == 1 {
        return first_line_trimmed(effective[0]);
    }
    let mut labels: Vec<String> = Vec::new();
    let mut truncated = false;
    for seg in effective {
        let Some(label) = command_segment_label(seg) else {
            continue;
        };
        if labels.last().is_some_and(|prev| prev == &label) {
            continue;
        }
        if labels.len() >= MAX_CHAIN_LABELS {
            truncated = true;
            break;
        }
        labels.push(label);
    }
    if labels.is_empty() {
        return first_line_trimmed(trimmed);
    }
    let mut joined = labels.join(", ");
    if truncated {
        joined.push_str(", …");
    }
    joined
}

/// Compact step duration: `0.4s` / `2.1s` / `3s` / `1m 12s` (or with a space
/// before `s` for terminal card footers, e.g. `0.4 s`, `2.1 s`, `3 s`).
pub fn format_compact_step_duration(ms: f64, spaced: bool) -> String {
    let bounded = if ms.is_finite() { ms.max(0.) } else { 0. };
    let sp = if spaced { " " } else { "" };
    let tenths = (bounded / 100.).round() as u64;
    if tenths == 0 {
        return format!("<0.1{sp}s");
    }
    if tenths < 100 {
        let secs = tenths / 10;
        let frac = tenths % 10;
        if frac == 0 && secs >= 1 {
            return format!("{secs}{sp}s");
        }
        return format!("{secs}.{frac}{sp}s");
    }
    let total_secs = (bounded / 1_000.).round() as u64;
    if total_secs < 60 {
        return format!("{total_secs}{sp}s");
    }
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    if mins < 60 {
        if secs == 0 {
            return format!("{mins}m");
        }
        return format!("{mins}m {secs}s");
    }
    let hours = mins / 60;
    let rem_mins = mins % 60;
    if rem_mins == 0 {
        format!("{hours}h")
    } else {
        format!("{hours}h {rem_mins}m")
    }
}

fn first_line_trimmed(s: &str) -> String {
    let line = text::trim(s).split('\n').next().unwrap_or_default();
    let line = line.strip_suffix('\r').unwrap_or(line);
    text::trim(line).to_string()
}

/// Splits a shell string on top-level `&&`, `||`, `;`, or `\n` while
/// respecting single/double quotes and backslash escapes.
fn split_command_chain(command: &str) -> Vec<&str> {
    let bytes = command.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut paren_depth = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if b == b'\\' && !in_single {
            escaped = true;
            i += 1;
            continue;
        }
        if b == b'\'' && !in_double {
            in_single = !in_single;
            i += 1;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            i += 1;
            continue;
        }
        if !in_single && !in_double {
            if b == b'(' {
                paren_depth += 1;
                i += 1;
                continue;
            }
            if b == b')' && paren_depth > 0 {
                paren_depth -= 1;
                i += 1;
                continue;
            }
            if paren_depth == 0 {
                let sep_len = if b == b';' || b == b'\n' {
                    1
                } else if (b == b'&' || b == b'|') && i + 1 < bytes.len() && bytes[i + 1] == b {
                    2
                } else {
                    0
                };
                if sep_len > 0 {
                    let piece = text::trim(&command[start..i]);
                    if !piece.is_empty() {
                        parts.push(piece);
                    }
                    i += sep_len;
                    start = i;
                    continue;
                }
            }
        }
        i += 1;
    }
    if start < command.len() {
        let piece = text::trim(&command[start..]);
        if !piece.is_empty() {
            parts.push(piece);
        }
    }
    parts
}

fn is_setup_segment(segment: &str) -> bool {
    let mut tokens = segment.split_whitespace();
    let Some(first) = tokens.next() else {
        return true;
    };
    let head = executable_basename(first);
    SETUP_COMMANDS.contains(&head)
}

fn command_segment_label(segment: &str) -> Option<String> {
    // For piped commands (`a | b`), label by the primary leading command.
    let head_pipe = segment.split('|').next().unwrap_or(segment);
    let mut tokens = head_pipe.split_whitespace().peekable();
    let mut wrapped = false;
    while let Some(tok) = tokens.peek() {
        if *tok == "command" || *tok == "env" || *tok == "sudo" || is_env_assignment(tok) {
            wrapped |= !is_env_assignment(tok);
            let wrapper = tokens.next().unwrap_or_default();
            // `command -v x` looks `x` up rather than running it.
            if wrapper == "command" && matches!(tokens.peek(), Some(&"-v" | &"-V")) {
                return Some("command -v".to_owned());
            }
        } else if wrapped && tok.starts_with('-') {
            // A wrapper's own options (`env -i`, `sudo -E`) name no program.
            tokens.next();
        } else {
            break;
        }
    }
    let raw_exec = tokens.next()?;
    let exec = executable_basename(raw_exec);
    if exec.is_empty() {
        return None;
    }
    if SUBCOMMAND_CLIS.contains(&exec) {
        for next in tokens {
            if !next.starts_with('-') && !next.contains('/') && !next.contains('=') {
                return Some(format!("{exec} {next}"));
            }
        }
    }
    Some(exec.to_string())
}

fn executable_basename(token: &str) -> &str {
    let clean = token.trim_matches(|c| c == '\'' || c == '"');
    clean.rsplit('/').next().unwrap_or(clean)
}

fn is_env_assignment(token: &str) -> bool {
    let Some((name, _)) = token.split_once('=') else {
        return false;
    };
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
