use super::*;
use core::prelude::v1::test;

#[test]
fn fence_markers_follow_product_thresholds() {
    assert_eq!(fence_marker("   ```rust\n"), Some((b'`', 3)));
    assert_eq!(fence_marker("~~~~\n"), Some((b'~', 4)));
    assert_eq!(fence_marker("    ```\n"), None);
    assert_eq!(fence_marker("``\n"), None);
    assert_eq!(
        fence_delimiter_ranges(&(10..50), &(18..46)),
        (10..18, 46..50)
    );
}

/// `markdownCodeBlockMetadata.test.ts`: legacy `start:end:path` and
/// structured (quoted) metadata name the quoted file and lines, the
/// language follows the first token or else the file; a language-only
/// fence quotes nothing; common extensions map to their languages.
#[test]
fn fence_info_names_the_quoted_file_and_infers_its_language() {
    let source = |path: &str, start_line, end_line| {
        Some(SourceReference {
            path: path.into(),
            start_line,
            end_line,
        })
    };
    let info = |language: &str, source| FenceInfo {
        language: language.into(),
        source,
    };
    assert_eq!(
        parse_fence_info("83:99:package.json"),
        info("json", source("package.json", 83, 99))
    );
    assert_eq!(
        parse_fence_info(r#"typescript file="src/components/My View.tsx" lines="12-18""#),
        info("typescript", source("src/components/My View.tsx", 12, 18))
    );
    assert_eq!(
        parse_fence_info(r#"file="scripts/release.py" lines="4""#),
        info("python", source("scripts/release.py", 4, 4))
    );
    assert_eq!(
        parse_fence_info("ts path='src/odd`name.ts' lines=L7..L9"),
        info("ts", source("src/odd`name.ts", 7, 9))
    );
    assert_eq!(parse_fence_info("tsx"), info("tsx", None));
    assert_eq!(parse_fence_info("99:83:x.rs"), info("99:83:x.rs", None));
    assert_eq!(language_from_path("src/main.mts"), "typescript");
    assert_eq!(language_from_path("Dockerfile"), "dockerfile");
    assert_eq!(language_from_path("notes.weird_ext"), "");
}
