use super::*;
use core::prelude::v1::test;
use serde_json::json;

#[test]
fn fragments_become_display_blocks_with_counts() {
    let evidence = create_agent_file_change_evidence(&[json!({
        "path": "a.md", "before": "one\ntwo\n", "after": "one\nthree\n", "scope": "fragment", "basis": "request",
    })]);
    assert_eq!(evidence.len(), 1);
    let change = &evidence[0];
    assert_eq!(change["kind"], "update");
    assert_eq!(change["additions"], 1);
    assert_eq!(change["deletions"], 1);
    assert_eq!(
        change["blocks"],
        json!([{"removed": "two", "added": "three"}])
    );
    assert_eq!(change["diff"], "@@\n one\n-two\n+three");
}

// `tests/unit/agent/references/electron.agent-file-change-evidence.test.mjs`.

fn one(entry: Value) -> Value {
    create_agent_file_change_evidence(&[entry]).remove(0)
}

#[test]
fn computes_real_changed_lines_without_counting_unchanged_context() {
    for (before, after, additions, deletions) in [
        ("", "added\n", 1, 0),
        ("removed\n", "", 0, 1),
        ("same\n", "same\n", 0, 0),
        ("  old\n\nend\n", "  new\n\nend\n", 1, 1),
    ] {
        let change = one(json!({"path": "file", "before": before, "after": after}));
        assert_eq!(
            (change["additions"].clone(), change["deletions"].clone()),
            (json!(additions), json!(deletions)),
            "{before:?} -> {after:?}"
        );
    }
}

#[test]
fn preserves_whitespace_and_does_not_invent_absolute_line_numbers_for_fragments() {
    let change =
        one(json!({"path": "file", "before": "  old\n", "after": "  new\n", "scope": "fragment"}));
    assert_eq!(change["diff"], "@@\n-  old\n+  new");
    assert_eq!(
        change["blocks"],
        json!([{"removed": "  old", "added": "  new"}])
    );
}

#[test]
fn keeps_separate_changed_regions_paired_without_painting_unchanged_context() {
    let change = one(
        json!({"path": "file", "diff": "--- a/file\n+++ b/file\n@@ -1,3 +1,3 @@\n-old\n+new\n context\n-first\n+second\n@@ -90 +90 @@\n-last\n+end"}),
    );
    assert_eq!(
        change["blocks"],
        json!([{"removed": "old", "added": "new"}, {"removed": "first", "added": "second"}, {"removed": "last", "added": "end"}])
    );
}

#[test]
fn distinguishes_an_edited_blank_line_from_an_absent_side() {
    for (diff, block) in [
        ("+", json!({"added": ""})),
        ("-", json!({"removed": ""})),
        ("+added", json!({"added": "added"})),
        ("-removed", json!({"removed": "removed"})),
    ] {
        assert_eq!(
            one(json!({"path": "file", "diff": diff}))["blocks"],
            json!([block])
        );
    }
}

#[test]
fn leaves_unknown_write_bodies_and_binary_evidence_neutral() {
    assert_eq!(
        one(json!({"path": "file", "after": "+this is literal file content"}))["blocks"],
        json!([])
    );
    let binary = one(json!({"path": "file", "diff": "Binary files differ"}));
    assert_eq!(binary["blocks"], json!([]));
    assert_eq!(binary["diff"], "Binary files differ");
    assert!(binary.get("additions").is_none());
}

#[test]
fn distinguishes_diff_file_headers_from_content_beginning_with_triple_signs() {
    let change = one(
        json!({"path": "file", "diff": "--- a/file\n+++ b/file\n@@ -1 +1 @@\n--- content\n+++ content"}),
    );
    assert_eq!(
        (change["additions"].clone(), change["deletions"].clone()),
        (json!(1), json!(1))
    );
}

#[test]
fn keeps_unknown_counts_absent_for_path_only_overwritten_write_and_replace_all_requests() {
    for entry in [
        json!({"path": "file"}),
        json!({"path": "file", "after": "new file content"}),
        json!({"path": "file", "before": "old", "after": "new", "unknownMultiplicity": true}),
    ] {
        assert!(one(entry).get("additions").is_none());
    }
}

#[test]
fn bounds_large_work_and_marks_omitted_previews_without_claiming_a_partial_count_as_the_total() {
    let large = one(json!({"path": "file", "diff": "+line\n".repeat(30_000)}));
    assert!(large["diff"].as_str().unwrap().len() <= 24 * 1024);
    assert_eq!(large["truncated"], true);
    assert!(large.get("additions").is_none());
    let many = create_agent_file_change_evidence(
        &(0..200)
            .map(|i| json!({"path": format!("file-{i}"), "diff": "+line\n".repeat(1000)}))
            .collect::<Vec<_>>(),
    );
    assert_eq!(many.len(), 100);
    let diff_total: usize = many.iter().map(|c| c["diff"].as_str().unwrap().len()).sum();
    assert!(diff_total <= 24 * 1024);
    let block_total: usize = many
        .iter()
        .flat_map(|c| c["blocks"].as_array().unwrap().iter())
        .map(|b| {
            b.get("removed").and_then(Value::as_str).map_or(0, str::len)
                + b.get("added").and_then(Value::as_str).map_or(0, str::len)
        })
        .sum();
    assert!(diff_total + block_total <= 24 * 1024);
    assert_eq!(many.last().unwrap()["truncated"], true);
    let blank_edits = create_agent_file_change_evidence(&vec![
        json!({"path": "file", "diff": "+\n context\n".repeat(101)});
        100
    ]);
    assert_eq!(
        blank_edits
            .iter()
            .map(|c| c["blocks"].as_array().unwrap().len())
            .sum::<usize>(),
        100
    );
    assert_eq!(blank_edits.last().unwrap()["truncated"], true);
}

#[test]
fn redacts_secrets_in_generated_previews() {
    let change =
        one(json!({"path": "file", "before": "", "after": "password=example-private-value\n"}));
    let diff = change["diff"].as_str().unwrap();
    assert!(diff.contains("[redacted]") && !diff.contains("example-private-value"));
    assert!(
        !change["blocks"]
            .to_string()
            .contains("example-private-value")
    );
}

#[test]
fn native_diffs_are_counted_and_written_files_are_not() {
    let evidence = create_agent_file_change_evidence(&[
        json!({"path": "a.md", "diff": "--- a\n+++ b\n@@ -1 +1 @@\n-x\n+y"}),
        json!({"path": "b.md", "after": "new text"}),
        json!({"path": "  "}),
    ]);
    assert_eq!(evidence.len(), 2);
    assert_eq!(
        (
            evidence[0]["additions"].clone(),
            evidence[0]["deletions"].clone()
        ),
        (json!(1), json!(1))
    );
    assert_eq!(evidence[1]["blocks"], json!([]));
    assert_eq!(evidence[1]["diff"], "new text");
    assert!(evidence[1].get("additions").is_none());
}
