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

#[cfg(target_os = "macos")]
#[test]
fn native_preview_can_export_but_cannot_access_neighbouring_files() {
    let cache = tempfile::tempdir().unwrap();
    let dir = cache.path();
    let sdk = dir.join("kit");
    let src = dir.join("static");
    let out = dir.join("output");
    fs::create_dir_all(sdk.join("src")).unwrap();
    fs::create_dir_all(&src).unwrap();
    fs::write(sdk.join("Cargo.toml"), "[package]\nname='po-ui-templates'\nversion='0.1.0'\nedition='2024'\n[[bin]]\nname='puppyone-template'\npath='src/main.rs'\n").unwrap();
    fs::write(sdk.join("src/lib.rs"), "").unwrap();
    fs::write(dir.join("private"), "private").unwrap();
    fs::write(
        sdk.join("src/main.rs"),
        r#"
        fn main(){
            let source=std::path::Path::new(env!("PUPPYONE_TEMPLATE_SOURCE"));
            assert!(std::fs::read(source.join("../private")).is_err());
            assert!(std::fs::write(source.join("../escaped"),"no").is_err());
            let out=std::path::PathBuf::from(std::env::args_os().nth(1).unwrap());
            std::fs::write(out.join("ok"), "success").unwrap();
        }"#,
    )
    .unwrap();
    build(dir, &sdk, &src, &out, &AtomicBool::new(false)).unwrap();
    assert_eq!(fs::read(out.join("ok")).unwrap(), b"success");
    assert!(!dir.join("escaped").exists());
    fs::write(sdk.join("src/main.rs"),r#"fn main(){println!("{}",include_str!(concat!(env!("PUPPYONE_TEMPLATE_SOURCE"), "/../private")));}"#).unwrap();
    assert!(
        build(dir, &sdk, &src, &out, &AtomicBool::new(false))
            .unwrap_err()
            .contains("Operation not permitted")
    );
}
