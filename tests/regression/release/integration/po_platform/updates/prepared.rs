use super::*;
use core::prelude::v1::test;

#[path = "prepared_integration_tests.rs"]
mod prepared_integration;

/// A signed app (ad hoc is enough: its designated requirement is its
/// own code hash, which the update must then match exactly).
fn app(dir: &Path, name: &str, version: &str) -> PathBuf {
    let app = dir.join(name);
    let resources = app.join("Contents/Resources");
    std::fs::create_dir_all(&resources).unwrap();
    std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    std::fs::copy("/bin/echo", app.join("Contents/MacOS/puppy-one-rust")).unwrap();
    std::fs::write(
        app.join("Contents/Info.plist"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>puppy-one-rust</string>
<key>CFBundleIdentifier</key><string>ai.puppyone.desktop.gpui.test</string>
<key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>"#
        ),
    )
    .unwrap();
    std::fs::write(
        resources.join("build-info.json"),
        format!(r#"{{"runtime":"gpui","version":"{version}"}}"#),
    )
    .unwrap();
    run(
        "/usr/bin/codesign",
        &[os("--force"), os("--sign"), os("-"), app.as_os_str()],
    )
    .unwrap();
    app
}
/// The installed app, prepared against its own (ad hoc) code hash: a
/// real installation reads a Developer ID requirement instead.
fn prepared_for(installed: &Path, staging: &Path) -> PreparedUpdate {
    let text = run(
        "/usr/bin/codesign",
        &[os("-d"), os("-r-"), installed.as_os_str()],
    )
    .unwrap();
    assert_eq!(
        designated(&text),
        None,
        "ad hoc requirements are only implied"
    );
    let implied = text
        .lines()
        .find_map(|l| l.strip_prefix("# designated => "))
        .unwrap()
        .to_owned();
    std::fs::create_dir_all(staging).unwrap();
    PreparedUpdate {
        app: installed.to_path_buf(),
        staging: staging.to_path_buf(),
        requirement: implied,
        prepared: None,
    }
}
fn zip(app: &Path, to: &Path) {
    run(
        "/usr/bin/ditto",
        &[
            os("-c"),
            os("-k"),
            os("--keepParent"),
            app.as_os_str(),
            to.as_os_str(),
        ],
    )
    .unwrap();
}

#[test]
fn only_an_explicit_requirement_counts() {
    assert_eq!(
        designated(
            "Executable=/x\ndesignated => identifier \"ai.puppyone.desktop.gpui\" and anchor apple generic"
        ),
        Some("identifier \"ai.puppyone.desktop.gpui\" and anchor apple generic".into())
    );
    assert_eq!(designated("# designated => cdhash H\"00\""), None);
}

#[test]
fn an_update_that_is_not_this_app_is_refused_before_the_swap() {
    let dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    let installed = app(&root.join("Applications"), "PuppyOne GPUI.app", "0.4.4");
    let other = app(&root.join("build"), "PuppyOne GPUI.app", "0.4.5");
    let archive = root.join("update.zip");
    zip(&other, &archive);
    assert!(
        PreparedUpdate::new(installed.clone(), root.join("cache/prepared"))
            .err()
            .unwrap()
            .contains("no designated requirement")
    );
    let mut prepared = prepared_for(&installed, &root.join("cache/prepared"));
    // An ad hoc requirement names the installed code hash; any other
    // build fails it, as a build of another team would.
    let error = prepared.prepare(&archive, "0.4.5").unwrap_err();
    assert!(
        error.starts_with("The update is not signed as this app is"),
        "{error}"
    );
    assert!(!prepared.install_on_exit(false), "nothing prepared");
    assert!(installed.join("Contents/Info.plist").is_file());
}

#[test]
fn a_prepared_update_swaps_in_and_a_failed_swap_is_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    let installed = app(&root.join("Applications"), "PuppyOne GPUI.app", "0.4.4");
    let staging = root.join("cache/prepared");
    let mut prepared = prepared_for(&installed, &staging);
    // The same code, version 0.4.4 in its build information: the
    // version check refuses a payload that claims another one.
    let archive = root.join("same.zip");
    zip(&installed, &archive);
    assert!(
        prepared
            .prepare(&archive, "0.4.5")
            .unwrap_err()
            .contains("instead of 0.4.5")
    );
    prepared.prepare(&archive, "0.4.4").unwrap();
    assert!(prepared.install_on_exit(false));
    assert!(
        installed
            .join("Contents/Resources/build-info.json")
            .is_file()
    );
    assert!(staging.join("previous/PuppyOne GPUI.app").is_dir());
    // A folder that cannot change makes no prepared update at all.
    let marker = PreparedUpdate::failure_marker(&staging);
    std::fs::write(&marker, "earlier failure").unwrap();
    let refused = PreparedUpdate::new(installed, staging).err().unwrap();
    assert!(refused.starts_with("A swap failed before"), "{refused}");
}
