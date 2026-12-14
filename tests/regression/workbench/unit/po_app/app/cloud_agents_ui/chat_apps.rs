use super::*;
use core::prelude::v1::test;

#[test]
fn wecom_says_its_own_name_and_names_its_groups_in_the_language() {
    let unnamed = chat(serde_json::json!({"platform": "wecom", "display_name": "WeCom group"}));
    let renamed = chat(serde_json::json!({"platform": "wecom", "display_name": "研发群"}));
    assert_eq!(chat_title(&unnamed), tr("native.chatApps.wecomGroup"));
    let direct = chat(serde_json::json!({"platform": "wecom", "chat_kind": "dm",
            "display_name": "WeCom direct message", "knock_hint": "305617"}));
    assert_eq!(chat_title(&direct), tr("native.chatApps.wecomDm"));
    assert_eq!(
        knock_name(&direct),
        tf("native.chatApps.wecomDmSent", &[("code", "305617".into())])
    );
    assert_eq!(chat_title(&renamed), "研发群");
    assert_eq!(app_name(Platform::Wecom), tr("native.chatApps.wecomName"));
    assert_eq!(app_name(Platform::Slack), "Slack");
}

/// A glyph missing from the icon set draws nothing, so every chat glyph
/// is checked against the bundled files.
#[test]
fn every_chat_glyph_is_bundled() {
    let paths = [Platform::Telegram, Platform::Slack, Platform::Wecom]
        .map(|p| platform_logo(p).0.to_owned());
    for path in paths {
        assert!(
            po_ui::assets::embedded(&path).is_some(),
            "{path} is not bundled"
        );
    }
}

fn chat(changes: serde_json::Value) -> Chat {
    let mut base = serde_json::json!({"id": "c1", "platform": "telegram", "chat_kind": "group",
            "display_name": "Design team", "state": "active", "enabled": true,
            "owner_user_id": "u1", "who_can_ask": "owner", "daily_limit_units": 60,
            "used_today_units": 10});
    for (key, value) in changes.as_object().unwrap() {
        base[key] = value.clone();
    }
    serde_json::from_value(base).unwrap()
}

#[test]
fn a_direct_chat_is_asked_without_a_mention() {
    let hint = |changes| ask_hint(&chat(changes));
    assert_eq!(
        hint(serde_json::json!({"chat_kind": "dm"})),
        "native.chatApps.direct"
    );
    assert_eq!(
        hint(serde_json::json!({"platform": "wecom", "chat_kind": "dm"})),
        "native.chatApps.direct"
    );
    assert_eq!(
        hint(serde_json::json!({})),
        "native.chatApps.replyOrMention"
    );
    assert_eq!(
        hint(serde_json::json!({"platform": "slack"})),
        "native.chatApps.mention"
    );
    assert!(!tr("native.chatApps.direct").contains('{'));
}

#[test]
fn a_tile_says_one_thing_about_the_chat() {
    let now = 1_795_000_000;
    let status = |changes| chat_status(&chat(changes), now);
    assert_eq!(
        status(serde_json::json!({"working": true})),
        tr("native.chatApps.statusWorking")
    );
    assert_eq!(
        status(serde_json::json!({"enabled": false})),
        tr("native.chatApps.statusPaused")
    );
    assert_eq!(
        status(serde_json::json!({"used_today_units": 60})),
        tr("native.chatApps.statusLimit")
    );
    assert_eq!(
        status(serde_json::json!({"stopped_reason": "removed_there", "working": true})),
        tr("native.chatApps.statusRemoved")
    );
    assert_eq!(
        status(serde_json::json!({})),
        tr("native.chatApps.noRecent")
    );
}

#[test]
fn what_it_reads_differs_in_groups_telegram_and_direct_chats() {
    assert_eq!(
        reads_line(&chat(serde_json::json!({}))),
        tr("native.chatApps.readsTelegram")
    );
    assert_eq!(
        reads_line(&chat(serde_json::json!({"platform": "slack"}))),
        tr("native.chatApps.readsMention")
    );
    assert_eq!(
        reads_line(&chat(serde_json::json!({"chat_kind": "dm"}))),
        tr("native.chatApps.readsDm")
    );
}

#[test]
fn a_wecom_knock_shows_the_code_it_carried() {
    let wecom = chat(
        serde_json::json!({"platform": "wecom", "display_name": "WeCom group",
            "knock_hint": "482731", "connection_id": "x"}),
    );
    assert!(knock_name(&wecom).contains("482731"));
    assert_eq!(knock_name(&chat(serde_json::json!({}))), "Design team");
}

#[test]
fn one_banner_at_most_and_the_most_pressing() {
    assert_eq!(banner(&chat(serde_json::json!({}))), None);
    assert_eq!(
        banner(&chat(serde_json::json!({"used_today_units": 60}))),
        Some(Banner::Limit)
    );
    assert_eq!(
        banner(&chat(
            serde_json::json!({"no_hours": true, "used_today_units": 60})
        )),
        Some(Banner::NoHours)
    );
    assert_eq!(
        banner(&chat(
            serde_json::json!({"stopped_reason": "owner_left", "no_hours": true})
        )),
        Some(Banner::OwnerLeft)
    );
    assert_eq!(
        banner(&chat(
            serde_json::json!({"stopped_reason": "removed_there"})
        )),
        Some(Banner::RemovedThere)
    );
}

#[test]
fn settings_read_back_as_their_choices() {
    assert_eq!(LIMITS.map(limit_label).len(), 4);
    assert_eq!(limit_label(None), tr("native.chatApps.noLimit"));
    assert_eq!(limit_label(Some(60)), tr("native.chatApps.limit60"));
    assert_eq!(who_label(WhoCanAsk::Owner), tr("native.chatApps.onlyMe"));
}

#[test]
fn every_chat_string_exists_in_every_language() {
    let source =
        include_str!("../../../../../../../desktop/app/src/app/cloud_agents_ui/chat_apps.rs")
            .to_owned()
            + include_str!("../../../../../../../desktop/app/src/features/cloud/chat_apps.rs")
            + include_str!("../../../../../../../desktop/app/src/app/window_cloud.rs");
    let keys: std::collections::BTreeSet<&str> = source
        .match_indices("\"native.chatApps.")
        .map(|(i, _)| {
            let rest = &source[i + 1..];
            &rest[..rest.find('"').unwrap()]
        })
        .filter(|key| key.len() > "native.chatApps.".len())
        .collect();
    assert!(keys.len() > 80);
    for (code, _) in crate::localization::Locale::choices() {
        let locale = crate::localization::Locale { code: code.into() };
        for key in &keys {
            let value = locale.text(key);
            assert_ne!(value, *key, "{code} lacks {key}");
            assert!(!value.trim().is_empty(), "{code} has empty {key}");
        }
    }
}
