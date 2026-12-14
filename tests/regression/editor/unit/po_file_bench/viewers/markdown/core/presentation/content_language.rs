use super::*;
use core::prelude::v1::test;

fn han(text: &str, locale: &str) -> bool {
    resolve(text, locale, None).han()
}

/// `markdownContentLanguage.test.ts`: `prefers kana and hangul signals
/// before the shared Han script`; `falls back to the interface language
/// when the document has no script signal`.
#[test]
fn the_language_follows_content_then_interface_and_stays_latched() {
    assert!(!han("設計資料を更新する", "zh-CN"));
    assert_eq!(resolve("設計資料を更新する", "zh-CN", None).language, "ja");
    assert!(!han("문서 설계를 업데이트합니다", "en"));
    assert_eq!(
        resolve("문서 설계를 업데이트합니다", "en", None).language,
        "ko"
    );
    assert_eq!(
        resolve("# Release notes", "en-US", None),
        Resolution {
            language: "en-US".into(),
            source: Source::Interface
        }
    );
    assert!(!han("# Release notes", "en-US"));
    assert!(!han("English", "en"));
    assert!(han("English", "zh-Hans"));
    assert!(han("中文", "en"));
    assert!(han("漢字", "en"));
    assert!(!han("漢字かな", "zh-Hans"));
    assert!(!han("한국어", "zh-Hans"));
    assert!(!han(&format!("{}中文", "x".repeat(12_000)), "en"));
    let mut language = ReadingLanguage::default();
    assert!(!language.resolve("", "en").han());
    assert!(language.resolve("中文", "en").han());
    assert!(language.resolve("English", "en").han());
    assert!(!language.resolve("English", "ja").han());
}

/// `detects a Chinese document independently from the interface locale`.
#[test]
fn a_chinese_document_names_its_script_whatever_the_interface() {
    assert_eq!(
        resolve(
            "# 计划\n\n- 用户访谈集齐十个\n- 修复编辑器问题",
            "en-US",
            None
        ),
        Resolution {
            language: "zh-Hans".into(),
            source: Source::Document
        }
    );
    assert_eq!(
        resolve(
            "# 計畫\n\n- 使用者訪談集齊十個\n- 修復編輯器問題",
            "en-US",
            None
        ),
        Resolution {
            language: "zh-Hant".into(),
            source: Source::Document
        }
    );
    // No telling character: the interface's variant.
    assert_eq!(resolve("漢字", "zh-TW", None).language, "zh-Hant");
    assert_eq!(resolve("漢字", "en", None).language, "zh-Hans");
}

/// `keeps explicit metadata authoritative and normalizes locale variants`.
#[test]
fn explicit_metadata_wins_and_locales_normalize() {
    assert_eq!(
        resolve("简体内容", "en", Some("zh_TW")),
        Resolution {
            language: "zh-Hant".into(),
            source: Source::Explicit
        }
    );
    assert_eq!(
        resolve("简体内容", "en", Some("  ")).source,
        Source::Document
    );
    assert_eq!(normalize("zh-CN"), "zh-Hans");
    assert_eq!(normalize("en-US"), "en-US");
    assert_eq!(normalize("zh-Hant-HK"), "zh-Hant");
    assert_eq!(normalize("zh-hk"), "zh-Hant");
    assert_eq!(normalize("zh"), "zh-Hans");
    assert_eq!(normalize("ja_JP"), "ja");
    assert_eq!(normalize("ko-KR"), "ko");
    assert_eq!(normalize(" "), "en");
}
