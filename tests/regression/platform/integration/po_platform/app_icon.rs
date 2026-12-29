use super::*;
use core::prelude::v1::test;

#[test]
fn channel_icon_sources_match_release_policy() {
    assert_eq!(
        channel_icon_source(Channel::Dev),
        "puppy-app-image-gpui-dev.png"
    );
    assert_eq!(
        channel_icon_source(Channel::Internal),
        "puppy-app-image.png"
    );
    assert_eq!(channel_icon_source(Channel::Stable), "puppy-app-image.png");
}

#[cfg(target_os = "macos")]
#[test]
fn embedded_dev_dock_icon_decodes_at_1024px() {
    let icon = decode_dev_dock_icon().expect("decode embedded Blue-D dev icon");
    let size: objc2_foundation::NSSize = unsafe { objc2::msg_send![&*icon, size] };
    assert_eq!((size.width, size.height), (1024.0, 1024.0));
}

#[cfg(target_os = "macos")]
#[test]
fn materialize_dev_bundle_writes_plist_and_icns() {
    let tmp = tempfile::tempdir().unwrap();
    let target_debug = tmp.path().join("target/debug");
    std::fs::create_dir_all(&target_debug).unwrap();
    let fake_exe = target_debug.join("puppy-one-rust");
    std::fs::write(&fake_exe, b"#!/bin/sh\n").unwrap();

    let bundled = development_executable(
        &target_debug,
        &fake_exe,
        "PuppyOne Rust Dev [cloud-desktop]",
    )
    .unwrap()
    .expect("materialize dev bundle");
    assert!(bundled.is_file());
    let app_dir = target_debug.join("PuppyOne Rust Dev [cloud-desktop].app");
    let plist = std::fs::read_to_string(app_dir.join("Contents/Info.plist")).unwrap();
    assert!(plist.contains("<string>PuppyOne Rust Dev [cloud-desktop]</string>"));
    assert!(app_dir.join("Contents/Resources/icon.icns").is_file());
}

#[cfg(target_os = "macos")]
#[test]
fn a_signed_wrapper_cannot_be_relinked_to_cargo_even_if_the_signer_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let debug = tmp.path().join("target/debug");
    let name = "PuppyOne Rust Dev [Qubits]";
    let app = debug.join(format!("{name}.app"));
    let contents = app.join("Contents");
    let executable = contents.join("MacOS/puppy-one-rust");
    let raw = debug.join("puppy-one-rust");
    std::fs::create_dir_all(contents.join("MacOS")).unwrap();
    std::fs::create_dir_all(contents.join("_CodeSignature")).unwrap();
    std::fs::create_dir_all(tmp.path().join("tools")).unwrap();
    std::fs::write(contents.join("_CodeSignature/CodeResources"), "signed").unwrap();
    std::fs::write(contents.join("Info.plist"), "original").unwrap();
    std::fs::write(&executable, "signed").unwrap();
    std::fs::write(&raw, "new linker output").unwrap();

    let signer = tmp.path().join("tools/sign-macos-dev.py");
    std::fs::write(&signer, "raise SystemExit(1)").unwrap();
    assert!(development_executable(&debug, &raw, name).is_err());
    assert_eq!(std::fs::read_to_string(&executable).unwrap(), "signed");
    assert_eq!(
        std::fs::read_to_string(contents.join("Info.plist")).unwrap(),
        "original"
    );

    std::fs::write(&signer, "import sys, pathlib\nassert sys.argv[1] == '--ensure'\nassert pathlib.Path(sys.argv[2]).name == 'PuppyOne Rust Dev [Qubits].app'").unwrap();
    assert_eq!(
        development_executable(&debug, &raw, name).unwrap(),
        Some(executable)
    );
}
