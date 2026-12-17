use super::*;

#[test]
fn detects_brace_and_indent_fold_regions() {
    let js = Buffer::new("function f() {\n  const x = [1,\n    2];\n}\n");
    let folds = compute_fold_ranges(&js, Language("javascript"));
    assert_eq!(folds, vec![0..4, 1..3]);

    let py = Buffer::new("def f():\n    if ok:\n        pass\n\ndef g():\n    return 1\n");
    let py_folds = compute_fold_ranges(&py, Language("python"));
    assert_eq!(py_folds, vec![0..3, 1..3, 4..6]);
}
