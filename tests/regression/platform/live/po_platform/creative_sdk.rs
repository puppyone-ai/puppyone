//! Run individually with the corresponding PUPPYONE_SDK_SMOKE fixture.
use super::*;

#[test]
// network smoke against the signed macOS 0.6.2 SDK, requires Rust 1.97.1
fn live_creative_sdk() {
    let root = PathBuf::from(std::env::var_os("PUPPYONE_SDK_SMOKE").unwrap());
    let sdk = Sdk::read(root.join("resources"), Channel::Stable).unwrap();
    assert_eq!(
        sdk.digest,
        "331b17967ea0718db61414ded418a1062a41d857f813e7e42dc7ded0e71618df"
    );
    let cancel = AtomicBool::new(false);
    let cache = root.join("cache");
    assert!(
        !sdk.needs(&cache, &cancel).unwrap().rust,
        "smoke must use existing Rust"
    );
    let kit = sdk
        .prepare(&cache, &cancel, |p| match p {
            Progress::Download(n, _) if n % PART != 0 => (),
            _ => println!("{p:?}"),
        })
        .unwrap();
    assert!(!sdk.needs(&cache, &cancel).unwrap().missing());
    assert_eq!(sdk.local(&cache, &cancel).unwrap(), kit);
    let stage = tempfile::tempdir_in(&cache).unwrap();
    fs::write(
        stage.path().join("entry.rs"),
        r#"
        use po_ui_templates::{native::GroupedStyle, theme::*};
        fn theme(t: &mut Theme) { t.style.user_bubble = Some(rgb(0xd6e9e1)); }
        fn main() {
            let style=GroupedStyle::with_component_type("trial",|b| {
                b.theme=Some(Snapshot::capture(theme)?);
                Ok(())
            });
            puppyone_desktop::launch_with_regions(style,|r| r);
        }
    "#,
    )
    .unwrap();
    assert!(
        super::super::native_window(&cache, &kit, stage.path(), &cancel)
            .unwrap()
            .is_file()
    );
}

#[test]
// installs an isolated Rust toolchain for the macOS distribution smoke test
fn live_private_toolchain() {
    let root = PathBuf::from(std::env::var_os("PUPPYONE_SDK_SMOKE").unwrap());
    let cache = root.join("cache");
    let sdk = Sdk::read(root.join("resources"), Channel::Stable).unwrap();
    let cancel = AtomicBool::new(false);
    assert!(sdk.valid(&sdk.directory(&cache)));
    assert_eq!(
        sdk.digest,
        "331b17967ea0718db61414ded418a1062a41d857f813e7e42dc7ded0e71618df"
    );
    assert_eq!(
        std::env::var_os("RUSTUP_HOME").map(PathBuf::from),
        Some(root.join("empty-rustup"))
    );
    assert!(sdk.needs(&cache, &cancel).unwrap().rust);
    sdk.prepare(&cache, &cancel, |p| println!("{p:?}")).unwrap();
    assert!(!sdk.needs(&cache, &cancel).unwrap().missing());
    assert!(cache.join("rust/ready").is_file());
}
