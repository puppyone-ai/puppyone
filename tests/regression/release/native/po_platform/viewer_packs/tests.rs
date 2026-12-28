use super::*;

#[test]
fn the_actual_pinned_pack_installs_all_sdk_fonts_without_network_fallback() {
    let spec = excalidraw_spec();
    let archive = std::env::var_os("PUPPYONE_TEST_EXCALIDRAW_ARCHIVE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../artifacts/viewer-packs")
                .join(format!("{EXCALIDRAW_PACK_ID}-{}.tar.gz", spec.version))
        });
    let bytes = read_archive_file(&archive)
        .expect("the required built pack is missing or exceeds its budget");
    let temp = tempfile::tempdir().unwrap();
    let installed = install_excalidraw_bytes(temp.path(), &bytes).unwrap();
    assert_eq!(sha256_hex(&installed.script), spec.script_sha256);
    assert_eq!(sha256_hex(&installed.style), spec.style_sha256);
    assert_eq!(spec.fonts.len(), 234);
    for (font, digest) in &spec.fonts {
        assert_eq!(
            sha256_hex(&std::fs::read(installed.dir.join("fonts").join(font)).unwrap()),
            *digest,
            "{font}"
        );
    }
    let js = std::str::from_utf8(&installed.script).unwrap();
    assert!(!js.contains("esm.sh"));
    assert!(js.contains("()=>{this.callbacks.delete("));
    assert!(!js.contains("if(!this.callbacks.has("));
    for marker in [
        "__assets__/excalidraw/",
        "matchMedia?.(\"(pointer: coarse)\")",
        "getElementById(\"desktop-overlay-root\")??document.body",
    ] {
        assert!(js.contains(marker), "{marker}");
    }
    assert!(
        std::str::from_utf8(&installed.style)
            .unwrap()
            .contains("url(excalidraw/fonts/Assistant/Assistant-Regular.woff2)")
    );
    assert!(load_excalidraw_from(temp.path()).is_some());
    assert_eq!(
        std::fs::read(installed.dir.join("LICENSE")).unwrap(),
        include_bytes!("../../../../../../licenses/excalidraw/LICENSE")
    );
}
