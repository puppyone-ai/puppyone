use super::*;
use crate::provider_catalog::{
    ProviderBillingMode, ProviderBrandSpec, ProviderCapabilities, ProviderId, ProviderSpec,
    register_providers,
};
use core::prelude::v1::test;

pub(crate) fn register_ui_test_providers() {
    register_providers(vec![
        ProviderSpec {
            id: ProviderId::new("claude"),
            display_name: Cow::Borrowed("Claude Code"),
            icon_key: Cow::Borrowed("claude"),
            billing: ProviderBillingMode::BringOwn,
            aliases: Cow::Borrowed(&[Cow::Borrowed("claude-code")]),
            capabilities: ProviderCapabilities::default(),
            brand: ProviderBrandSpec {
                light_asset: Cow::Borrowed("claude-code.svg"),
                brand_monochrome_svg: Some(Cow::Borrowed("agents/claude-code.svg")),
                optical_scale: 0.84,
                brand_aliases: Cow::Borrowed(&[
                    Cow::Borrowed("claude"),
                    Cow::Borrowed("anthropic"),
                ]),
                brand_sort_order: 1,
                ..Default::default()
            },
            cli_version_range: None,
            chat_variants: Cow::Borrowed(&[]),
            cloud: None,
            ..Default::default()
        },
        ProviderSpec {
            id: ProviderId::new("codex"),
            display_name: Cow::Borrowed("Codex"),
            icon_key: Cow::Borrowed("codex"),
            billing: ProviderBillingMode::BringOwn,
            aliases: Cow::Borrowed(&[]),
            capabilities: ProviderCapabilities::default(),
            brand: ProviderBrandSpec {
                light_asset: Cow::Borrowed("codex-light.png"),
                dark_asset: Some(Cow::Borrowed("codex-dark.png")),
                brand_light_asset: Some(Cow::Borrowed("chatgpt.png")),
                brand_dark_asset: Some(None),
                brand_monochrome_svg: Some(Cow::Borrowed("agents/chatgpt-mark.svg")),
                brand_aliases: Cow::Borrowed(&[Cow::Borrowed("codex"), Cow::Borrowed("openai")]),
                brand_sort_order: 2,
                ..Default::default()
            },
            cli_version_range: None,
            chat_variants: Cow::Borrowed(&[]),
            cloud: None,
            ..Default::default()
        },
        ProviderSpec {
            id: ProviderId::new("cursor"),
            display_name: Cow::Borrowed("Cursor"),
            icon_key: Cow::Borrowed("cursor"),
            billing: ProviderBillingMode::BringOwn,
            aliases: Cow::Borrowed(&[Cow::Borrowed("cursor-cli")]),
            capabilities: ProviderCapabilities::default(),
            brand: ProviderBrandSpec {
                light_asset: Cow::Borrowed("cursor.svg"),
                dark_asset: Some(Cow::Borrowed("cursor-dark.svg")),
                brand_monochrome_svg: Some(Cow::Borrowed("agents/cursor-monochrome.svg")),
                optical_scale: 0.84,
                brand_aliases: Cow::Borrowed(&[Cow::Borrowed("cursor")]),
                brand_sort_order: 3,
                ..Default::default()
            },
            cli_version_range: None,
            chat_variants: Cow::Borrowed(&[]),
            cloud: None,
            ..Default::default()
        },
        ProviderSpec {
            id: ProviderId::new("pi"),
            display_name: Cow::Borrowed("Pi"),
            icon_key: Cow::Borrowed("pi"),
            billing: ProviderBillingMode::BringOwn,
            aliases: Cow::Borrowed(&[]),
            capabilities: ProviderCapabilities::default(),
            brand: ProviderBrandSpec {
                light_asset: Cow::Borrowed("pi.svg"),
                dark_asset: Some(Cow::Borrowed("pi-dark.svg")),
                brand_monochrome_svg: Some(Cow::Borrowed("agents/pi-monochrome.svg")),
                optical_scale: 1.28,
                brand_aliases: Cow::Borrowed(&[Cow::Borrowed("pi")]),
                brand_display_name: Some(Cow::Borrowed("Pi Agent")),
                brand_sort_order: 8,
                ..Default::default()
            },
            cli_version_range: None,
            chat_variants: Cow::Borrowed(&[]),
            cloud: None,
            ..Default::default()
        },
        ProviderSpec {
            id: ProviderId::new("workbuddy"),
            display_name: Cow::Borrowed("WorkBuddy"),
            icon_key: Cow::Borrowed("workbuddy"),
            billing: ProviderBillingMode::BringOwn,
            aliases: Cow::Borrowed(&[
                Cow::Borrowed("workbuddy-china"),
                Cow::Borrowed("workbuddy-international"),
            ]),
            capabilities: ProviderCapabilities::default(),
            brand: ProviderBrandSpec {
                light_asset: Cow::Borrowed("workbuddy.png"),
                brand_aliases: Cow::Borrowed(&[
                    Cow::Borrowed("workbuddy"),
                    Cow::Borrowed("codebuddy"),
                ]),
                brand_sort_order: 9,
                ..Default::default()
            },
            cli_version_range: None,
            chat_variants: Cow::Borrowed(&[]),
            cloud: None,
            ..Default::default()
        },
        ProviderSpec {
            id: ProviderId::new("puppyone-agent"),
            display_name: Cow::Borrowed("PuppyOne Agent"),
            icon_key: Cow::Borrowed("puppyone-agent"),
            billing: ProviderBillingMode::ManagedBilled,
            aliases: Cow::Borrowed(&[
                Cow::Borrowed("built-in-agent"),
                Cow::Borrowed("workspace-agent"),
            ]),
            capabilities: ProviderCapabilities::default(),
            brand: ProviderBrandSpec {
                light_asset: Cow::Borrowed("built-in-agent.svg"),
                dark_asset: Some(Cow::Borrowed("built-in-agent-dark.svg")),
                brand_id: Some(Cow::Borrowed("built-in-agent")),
                brand_aliases: Cow::Borrowed(&[
                    Cow::Borrowed("built-in-agent"),
                    Cow::Borrowed("built-in"),
                ]),
                brand_display_name: Some(Cow::Borrowed("Built-in Agent")),
                brand_sort_order: 10,
                ..Default::default()
            },
            cli_version_range: None,
            chat_variants: Cow::Borrowed(&[]),
            cloud: None,
            ..Default::default()
        },
        ProviderSpec {
            id: ProviderId::new("github-copilot"),
            display_name: Cow::Borrowed("GitHub Copilot"),
            icon_key: Cow::Borrowed("github-copilot"),
            billing: ProviderBillingMode::BringOwn,
            aliases: Cow::Borrowed(&[Cow::Borrowed("copilot")]),
            capabilities: ProviderCapabilities::default(),
            brand: ProviderBrandSpec {
                light_asset: Cow::Borrowed("github-copilot.svg"),
                dark_asset: Some(Cow::Borrowed("github-copilot-dark.svg")),
                brand_aliases: Cow::Borrowed(&[Cow::Borrowed("github-copilot")]),
                brand_sort_order: 15,
                ..Default::default()
            },
            cli_version_range: None,
            chat_variants: Cow::Borrowed(&[]),
            cloud: None,
            ..Default::default()
        },
    ]);
}

/// O-9: whole words, and several of them.
#[test]
fn brands_are_recognized_by_whole_words() {
    register_ui_test_providers();
    let id = |label: &str| resolve(None, None, Some(label)).map(|b| b.id.into_owned());
    assert_eq!(id("Grok Bot").as_deref(), Some("grok-bot"));
    assert_eq!(id("GROK_BOT").as_deref(), Some("grok-bot"));
    assert_eq!(id("Groq"), None);
    assert_eq!(id("My Claude helper").as_deref(), Some("claude"));
    assert_eq!(
        id("GitHub Copilot agent").as_deref(),
        Some("github-copilot")
    );
    assert_eq!(id("github-copilot").as_deref(), Some("github-copilot"));
    assert_eq!(
        resolve(Some("workspace-agent"), None, None)
            .map(|b| b.id.into_owned())
            .as_deref(),
        Some("built-in-agent")
    );
    assert_eq!(
        resolve(None, Some("Cursor"), None)
            .map(|b| b.id.into_owned())
            .as_deref(),
        Some("cursor")
    );
    assert_eq!(id("pipeline"), None);
}

/// `recognizes a brand however an Agent writes its name`.
#[test]
fn recognizes_a_brand_however_an_agent_writes_its_name() {
    register_ui_test_providers();
    for (label, brand) in [
        ("Grok Bot", "grok-bot"),
        ("grok-bot", "grok-bot"),
        ("GROK_BOT", "grok-bot"),
        ("Grok", "grok-bot"),
        ("xAI Grok CLI", "grok-bot"),
        ("GitHub Copilot", "github-copilot"),
        ("github-copilot", "github-copilot"),
        ("Microsoft Copilot Studio", "copilot-studio"),
        ("Built-in Agent", "built-in-agent"),
        ("Claude Code", "claude"),
    ] {
        assert_eq!(
            resolve(None, None, Some(label))
                .map(|b| b.id.into_owned())
                .as_deref(),
            Some(brand),
            "{label}"
        );
    }
}

/// `claims no brand from part of a word or from a word two brands
/// share`.
#[test]
fn claims_no_brand_from_part_of_a_word_or_a_shared_word() {
    register_ui_test_providers();
    for label in [
        "Groq",
        "Grokking Notes",
        "Copilot",
        "GitHub",
        "Research helper",
        "我的小助手",
    ] {
        assert_eq!(resolve(None, None, Some(label)), None, "{label}");
    }
}

/// `resolves runtime aliases without confusing Pi with ordinary words`.
#[test]
fn resolves_runtime_aliases_without_confusing_pi_with_ordinary_words() {
    register_ui_test_providers();
    let id = |id: Option<&str>, icon: Option<&str>, label: Option<&str>| {
        resolve(id, icon, label).map(|b| b.id.into_owned())
    };
    assert_eq!(
        id(Some("claude-code"), None, None).as_deref(),
        Some("claude")
    );
    assert_eq!(
        id(Some("cursor-cli"), None, None).as_deref(),
        Some("cursor")
    );
    assert_eq!(
        id(None, Some("openai"), Some("Codex session")).as_deref(),
        Some("codex")
    );
    assert_eq!(id(None, None, Some("Pi Agent")).as_deref(), Some("pi"));
    for workbuddy in ["workbuddy", "workbuddy-china", "workbuddy-international"] {
        assert_eq!(
            id(Some(workbuddy), None, None).as_deref(),
            Some("workbuddy")
        );
    }
    assert_eq!(
        id(None, None, Some("CodeBuddy session")).as_deref(),
        Some("workbuddy")
    );
    assert_eq!(
        id(Some("puppyone-agent"), Some("built-in-agent"), None).as_deref(),
        Some("built-in-agent")
    );
    assert_eq!(
        get("workspace-agent").map(|b| b.id.into_owned()).as_deref(),
        Some("built-in-agent")
    );
    assert_eq!(id(None, None, Some("API session")), None);
    assert_eq!(
        get("PI").map(|b| b.name.into_owned()).as_deref(),
        Some("Pi Agent")
    );
}

/// `renders Built-in Agent with its own themed mark instead of the
/// PuppyOne product mark`; `renders WorkBuddy with the supplied local
/// color mark`; `renders Pi's existing light and dark repository marks`.
#[test]
fn colour_marks_follow_the_theme_from_their_own_assets() {
    register_ui_test_providers();
    let built_in = get("built-in-agent").unwrap();
    assert_eq!(
        (built_in.light.as_ref(), built_in.dark.as_deref()),
        ("built-in-agent.svg", Some("built-in-agent-dark.svg"))
    );
    let workbuddy = get("workbuddy").unwrap();
    assert_eq!(
        (workbuddy.light.as_ref(), workbuddy.dark.as_deref()),
        ("workbuddy.png", None)
    );
    let pi = get("pi").unwrap();
    assert_eq!(
        (pi.light.as_ref(), pi.dark.as_deref(), pi.scale),
        ("pi.svg", Some("pi-dark.svg"), 1.28)
    );
}
