//! `protocols/pi-rpc/pi-file-query-result.mjs`: Pi `find` and `ls` print
//! paths relative to the queried directory, followed by optional
//! blank-line-separated notices. Only complete file entries become
//! navigation (`outputPaths`) and counted results (`metadata.resultCount`).
use crate::text;
use serde_json::{Map, Value, json};

/// Lengths count UTF-16 code units, like every other bounded preview.
const PREVIEW_LIMIT: usize = 32 * 1024;
const LINK_LIMIT: usize = 80;
const MAX_ENTRY_UNITS: usize = 4096;

/// `piFileQueryResult(tool, args, output, failed)`: the completed tool's
/// result fields, merged over its payload.
pub fn pi_file_query_result(
    tool: &str,
    args: &Map<String, Value>,
    output: &str,
    failed: bool,
) -> Map<String, Value> {
    if tool != "find" && tool != "ls" {
        let start = text::len16(output).saturating_sub(PREVIEW_LIMIT);
        return fields(json!({ "outputPreview": text::tail16(output, start) }));
    }
    // Result text is already bounded per block; an exact budget may be a cut
    // line.
    let truncated = text::len16(output) >= PREVIEW_LIMIT;
    let preview = text::head16(output, PREVIEW_LIMIT);
    if failed {
        return fields(json!({
            "outputPreview": preview, "outputPaths": [], "truncated": truncated,
        }));
    }
    if preview == "No files found matching pattern" || preview == "(empty directory)" {
        return fields(json!({
            "outputPreview": preview, "outputPaths": [],
            "metadata": { "resultCount": 0 }, "truncated": truncated,
        }));
    }
    let base = args
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
        .unwrap_or(".");
    let windows = is_windows_path(base);
    let mut output_paths: Vec<String> = Vec::new();
    let mut result_count = 0u64;
    let mut notices = false;
    let lines: Vec<&str> = preview.split('\n').collect();
    let last = lines.len() - 1;
    let formatted = lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            if text::trim(line).is_empty() {
                notices = true;
                return (*line).to_string();
            }
            if notices || (truncated && index == last) || !is_file_entry(line, windows) {
                return (*line).to_string();
            }
            result_count += 1;
            let resolved = join(base, line, windows);
            if !line.ends_with('/') && !base.starts_with('~') && output_paths.len() < LINK_LIMIT {
                output_paths.push(resolved.clone());
            }
            resolved
        })
        .collect::<Vec<_>>()
        .join("\n");
    fields(json!({
        "outputPreview": text::head16(&formatted, PREVIEW_LIMIT),
        "outputPaths": output_paths,
        "metadata": { "resultCount": result_count },
        "truncated": truncated || text::len16(&formatted) > PREVIEW_LIMIT,
    }))
}

fn fields(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// A Windows drive root or UNC query directory (`C:\`, `C:/`, `\\server`).
fn is_windows_path(base: &str) -> bool {
    let bytes = base.as_bytes();
    base.starts_with("\\\\")
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/'))
}

/// A newline, a traversal, a drive or URI, or an absolute path is not a
/// trustworthy native file entry.
fn is_file_entry(line: &str, windows: bool) -> bool {
    let absolute = if windows {
        line.starts_with('/') || line.starts_with('\\')
    } else {
        line.starts_with('/')
    };
    text::len16(line) <= MAX_ENTRY_UNITS
        && !line.contains(['\0', '\\', ':'])
        && !absolute
        && !line.split('/').any(|segment| segment == "..")
}

/// `path.join(base, line)` in the query directory's flavor, with `/`
/// separators (`.split(sep).join("/")`).
fn join(base: &str, line: &str, windows: bool) -> String {
    let separators: &[char] = if windows { &['\\', '/'] } else { &['/'] };
    let (root, rest) = split_root(base, windows);
    let mut segments: Vec<&str> = Vec::new();
    for segment in rest.split(separators).chain(line.split('/')) {
        match segment {
            "" | "." => {}
            ".." => match segments.last() {
                Some(last) if *last != ".." => {
                    segments.pop();
                }
                // An absolute path cannot climb above its root.
                _ if !root.is_empty() => {}
                _ => segments.push(".."),
            },
            other => segments.push(other),
        }
    }
    let mut joined = format!("{root}{}", segments.join("/"));
    if joined.is_empty() {
        joined.push('.');
    }
    if line.ends_with('/') && !joined.ends_with('/') {
        joined.push('/');
    }
    joined
}

/// The root of `base` in `/` form (`/`, `C:/`, `//server/`), and the rest.
fn split_root(base: &str, windows: bool) -> (String, &str) {
    if !windows {
        return match base.strip_prefix('/') {
            Some(rest) => ("/".into(), rest),
            None => (String::new(), base),
        };
    }
    let bytes = base.as_bytes();
    if bytes.len() >= 3 && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/') {
        return (format!("{}/", &base[..2]), &base[3..]);
    }
    if base.starts_with("\\\\") || base.starts_with("//") {
        return ("//".into(), &base[2..]);
    }
    match base.strip_prefix(['\\', '/']) {
        Some(rest) => ("/".into(), rest),
        None => (String::new(), base),
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    fn query(tool: &str, output: &str, path: Option<&str>, failed: bool) -> Map<String, Value> {
        let args = path.map_or_else(Map::new, |path| fields(json!({ "path": path })));
        pi_file_query_result(tool, &args, output, failed)
    }

    /// `resolves %s files against their query directory and keeps notices
    /// inert`.
    #[test]
    fn files_resolve_against_the_query_directory_and_notices_stay_inert() {
        for tool in ["find", "ls"] {
            let result = query(
                tool,
                "a.ts\nsub/\nsub/b.ts\n\n[3 results limit reached]",
                Some("src"),
                false,
            );
            assert_eq!(result["outputPaths"], json!(["src/a.ts", "src/sub/b.ts"]));
            assert_eq!(
                result["outputPreview"],
                "src/a.ts\nsrc/sub/\nsrc/sub/b.ts\n\n[3 results limit reached]"
            );
            assert_eq!(result["metadata"]["resultCount"], 3);
            assert_eq!(result["truncated"], false);
        }
        let root = query("find", "./a.ts\nlib/b.rs", None, false);
        assert_eq!(root["outputPaths"], json!(["a.ts", "lib/b.rs"]));
    }

    /// `does not count %s empty output as a file`.
    #[test]
    fn empty_listings_count_no_files() {
        for (tool, output) in [
            ("find", "No files found matching pattern"),
            ("ls", "(empty directory)"),
        ] {
            let result = query(tool, output, Some("src"), false);
            assert_eq!(result["outputPaths"], json!([]));
            assert_eq!(result["metadata"]["resultCount"], 0);
        }
    }

    /// `does not turn errors, partial lines or malformed paths into
    /// navigation`.
    #[test]
    fn errors_partial_lines_and_malformed_paths_never_navigate() {
        let failed = query("find", "Path not found: src", None, true);
        assert_eq!(failed["outputPaths"], json!([]));
        assert!(failed.get("metadata").is_none());
        let long = format!("a.ts\n{}", "x".repeat(40_000));
        let partial = query("find", &long, Some("src"), false);
        assert_eq!(partial["outputPaths"], json!(["src/a.ts"]));
        assert_eq!(partial["truncated"], true);
        assert_eq!(
            text::len16(partial["outputPreview"].as_str().unwrap()),
            PREVIEW_LIMIT
        );
        for output in [
            "../outside",
            "a/../../outside",
            "https://example.com",
            "secret\\0.txt",
            "secret\0.txt",
            "/etc/passwd",
        ] {
            let result = query("ls", output, Some("src"), false);
            assert_eq!(result["outputPaths"], json!([]), "{output:?}");
            assert_eq!(result["metadata"]["resultCount"], 0, "{output:?}");
        }
        let home = query("ls", "notes.md", Some("~/docs"), false);
        assert_eq!(home["outputPaths"], json!([]));
        assert_eq!(home["metadata"]["resultCount"], 1);
    }

    /// `bounds links and supports Windows query roots`.
    #[test]
    fn links_are_bounded_and_windows_query_roots_resolve() {
        let windows = query("find", "a.ts", Some("C:\\project\\src"), false);
        assert_eq!(windows["outputPaths"], json!(["C:/project/src/a.ts"]));
        let unc = query("ls", "a.ts", Some("\\\\server\\share\\src"), false);
        assert_eq!(unc["outputPaths"], json!(["//server/share/src/a.ts"]));
        let many = (0..150)
            .map(|index| format!("file-{index}.ts"))
            .collect::<Vec<_>>()
            .join("\n");
        let bounded = query("ls", &many, None, false);
        assert_eq!(bounded["outputPaths"].as_array().unwrap().len(), LINK_LIMIT);
        assert_eq!(bounded["metadata"]["resultCount"], 150);
    }

    #[test]
    fn other_tools_keep_only_the_bounded_output_tail() {
        let output = format!("head{}", "y".repeat(PREVIEW_LIMIT));
        let result = query("grep", &output, Some("src"), false);
        assert_eq!(result.len(), 1);
        assert_eq!(
            result["outputPreview"].as_str().unwrap(),
            &output[output.len() - PREVIEW_LIMIT..]
        );
    }

    #[test]
    fn joins_fold_dot_segments_like_node() {
        assert_eq!(join(".", "a.ts", false), "a.ts");
        assert_eq!(join("./src/", "a.ts", false), "src/a.ts");
        assert_eq!(join("src/../lib", "a.ts", false), "lib/a.ts");
        assert_eq!(join("../up", "a.ts", false), "../up/a.ts");
        assert_eq!(join("/abs", "sub/", false), "/abs/sub/");
        assert_eq!(join("C:/", "a.ts", true), "C:/a.ts");
    }
}
