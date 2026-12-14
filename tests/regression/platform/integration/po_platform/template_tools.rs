use super::*;

#[test]
fn template_tools_verify_the_pinned_installer_before_launch() {
    let data = b"test";
    let sum = format!("{:x}", Sha256::digest(data));
    assert!(verify(data, &sum).is_ok());
    assert!(verify(b"changed", &sum).is_err());
    if let Some((_, sum)) = installer() {
        assert_eq!(sum.len(), 64);
        assert!(sum.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(verify(data, sum).is_err());
    }
}
#[test]
fn template_tools_cancel_before_launch_and_ignore_partial_installs() {
    let cache = tempfile::tempdir().unwrap();
    let tools = Tools::local(cache.path());
    fs::create_dir_all(tools.cargo.parent().unwrap()).unwrap();
    fs::write(&tools.cargo, b"").unwrap();
    assert!(Tools::discover(cache.path()).is_none_or(|t| t.private.is_none()));
    let cancelled = AtomicBool::new(true);
    let result = tools.run(
        &tools.cargo,
        &["--version"],
        cache.path(),
        &[],
        1,
        &cancelled,
    );
    assert!(result.unwrap_err().contains("cancelled"));
}
