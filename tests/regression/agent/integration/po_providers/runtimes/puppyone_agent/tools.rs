use super::*;
use serde_json::json;
#[test]
fn workspace_tool_escape_and_ambiguous_edit_are_rejected() {
    let d = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    assert!(execute(d.path(), "read", &json!({"path":"../outside"}), &cancel).is_err());
    std::fs::write(d.path().join("a"), "same same").unwrap();
    assert!(
        execute(
            d.path(),
            "edit",
            &json!({"path":"a","old_text":"same","new_text":"new"}),
            &cancel
        )
        .is_err()
    );
    assert_eq!(
        std::fs::read_to_string(d.path().join("a")).unwrap(),
        "same same"
    );
}

#[test]
fn bash_tool_runs_in_workspace_across_platforms() {
    let d = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    let output = execute(
        d.path(),
        "bash",
        &json!({"command": "echo puppyone-ok"}),
        &cancel,
    )
    .expect("cross-platform shell command succeeds");
    assert!(
        output.contains("puppyone-ok"),
        "unexpected shell output: {output:?}"
    );
}
