use core::prelude::v1::test;

#[test]
fn the_architecture_boundaries_hold() {
    let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let output = crate::platform::process::python_command_for_test()
        .arg(root.join("tools/check-ui-boundaries.py"))
        .current_dir(root)
        .output()
        .expect("python3 runs the boundary check");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
