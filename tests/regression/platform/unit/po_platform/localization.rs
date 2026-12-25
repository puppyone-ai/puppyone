/// `fixtures/ui/number-format-oracle.json`: Intl itself, in every
/// product language.
#[test]
fn numbers_and_money_read_as_intl_writes_them() {
    let oracle: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../fixtures/ui/number-format-oracle.json"
    ))
    .unwrap();
    let mut wrong = Vec::new();
    for case in oracle["cases"].as_array().unwrap() {
        let locale = case["locale"].as_str().unwrap();
        let value = case["value"].as_f64().unwrap();
        let actual = if case["kind"] == "percent" {
            super::format_percent_in(locale, value)
        } else if case["kind"] == "currency" {
            super::format_currency_in(
                locale,
                value,
                case["currency"].as_str().unwrap(),
                case["fraction"].as_u64().unwrap() as usize,
            )
        } else {
            super::format_decimal_in(locale, value, case["max"].as_u64().unwrap() as usize)
        };
        if actual != case["expected"].as_str().unwrap() {
            wrong.push(format!("{case} -> {actual:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
#[test]
fn days_and_dates_follow_intl() {
    use super::{month_day_in, relative_day_in};
    assert_eq!(relative_day_in("en", -1), "yesterday");
    assert_eq!(relative_day_in("zh-Hans", 0), "今天");
    assert_eq!(month_day_in("en", None, 10, 23), "Oct 23");
    assert_eq!(month_day_in("en", Some(2025), 1, 5), "Jan 5, 2025");
    assert_eq!(month_day_in("zh-Hans", None, 10, 23), "10月23日");
    assert_eq!(month_day_in("de", None, 3, 2), "2. März");
    assert_eq!(
        month_day_in("pt-BR", Some(2024), 10, 23),
        "23 de out. de 2024"
    );
}
/// `formatList`: Intl's conjunction, however many there are.
#[test]
fn lists_join_as_intl_list_format_does() {
    let names = |n: usize| {
        ["A", "B", "C", "D"][..n]
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(super::and_list_in("en", &names(0)), "");
    assert_eq!(super::and_list_in("en", &names(1)), "A");
    assert_eq!(super::and_list_in("en", &names(2)), "A and B");
    assert_eq!(super::and_list_in("en", &names(4)), "A, B, C, and D");
    assert_eq!(super::and_list_in("zh-Hans", &names(2)), "A和B");
    assert_eq!(super::and_list_in("zh-Hans", &names(3)), "A、B和C");
    assert_eq!(super::and_list_in("ja", &names(3)), "A、B、C");
    assert_eq!(super::and_list_in("ko", &names(3)), "A, B 및 C");
    assert_eq!(super::and_list_in("de", &names(3)), "A, B und C");
    assert_eq!(super::and_list_in("fr", &names(3)), "A, B et C");
    assert_eq!(super::and_list_in("es", &names(2)), "A y B");
    assert_eq!(super::and_list_in("pt-BR", &names(3)), "A, B e C");
}
#[test]
fn relative_past_follows_intl_relative_time_format() {
    use super::{TimeUnit::*, relative_past_in, relative_past_short_in};
    assert_eq!(relative_past_in("en", 1, Day), "1 day ago");
    assert_eq!(relative_past_in("en", 2, Minute), "2 minutes ago");
    assert_eq!(relative_past_in("zh-Hans", 3, Hour), "3小时前");
    assert_eq!(relative_past_in("de", 1, Day), "vor 1 Tag");
    assert_eq!(relative_past_in("fr", 1, Minute), "il y a 1 minute");
    assert_eq!(relative_past_in("ja", 5, Day), "5 日前");
    assert_eq!(relative_past_short_in("en", 4, Hour), "4h ago");
    assert_eq!(relative_past_short_in("en", 12, Minute), "12m ago");
    assert_eq!(relative_past_short_in("en", 3, Day), "3d ago");
    assert_eq!(relative_past_short_in("zh-Hans", 4, Hour), "4小时前");
    assert_eq!(relative_past_short_in("ja", 5, Day), "5日前");
    assert_eq!(relative_past_short_in("ko", 2, Hour), "2시간 전");
}
use super::*;

/// `settingsVisualArchitecture`: every product locale carries the core
/// Settings, Typography, Privacy, Local Agents, Agent file activity,
/// Language and Local Project copy, and none the retired sidebar entries.
#[test]
fn core_settings_copy_is_complete_in_every_product_locale() {
    let mut present: Vec<String> = [
        "sidebar.localProject",
        "sidebar.privacy",
        "sidebar.projectInfo",
        "sidebar.localAgents",
        "sidebar.agents",
        "sidebar.createNew",
        "sidebar.typography",
        "general.title",
        "general.detail",
        "localAgents.title",
        "localAgents.detail",
        "localAgents.activeChat.title",
        "localAgents.toggle",
        "localAgents.history.title",
        "localAgents.history.detail",
        "localAgents.history.toggle",
        "localAgentHooks.title",
        "localAgentHooks.manage",
        "localAgentHooks.choose",
        "localAgentHooks.status.installed",
        "appearance.agentFileActivity.title",
    ]
    .map(String::from)
    .into();
    let groups: [(&str, &[&str]); 5] = [
        (
            "typography",
            &[
                "title",
                "detail",
                "textSize.title",
                "textSize.ariaLabel",
                "textSize.scale.small",
                "textSize.scale.medium",
                "textSize.scale.large",
                "textSize.useScale",
                "preview.ariaLabel",
                "preview.leftSidebar",
                "preview.editor",
                "preview.rightSidebar",
                "preview.chat",
                "preview.message",
            ],
        ),
        (
            "privacy",
            &[
                "title",
                "detail",
                "productAnalyze.title",
                "productAnalyze.detail",
                "productAnalyze.error",
                "productAnalyze.learnMore",
            ],
        ),
        (
            "appearance.agentFileActivity.permission",
            &[
                "title",
                "detail",
                "accessTitle",
                "accessDetail",
                "localOnly",
                "enable",
                "enabling",
                "error",
            ],
        ),
        (
            "language",
            &["selectorLabel", "system", "changing", "changeFailed"],
        ),
        (
            "localProject",
            &[
                "title",
                "detail",
                "name",
                "path",
                "mode",
                "modeLocal",
                "status",
                "protected",
                "recentWorkspace",
                "unlink.title",
                "unlink.action",
                "unlink.progress",
                "unlink.confirm",
            ],
        ),
    ];
    for (group, keys) in groups {
        present.extend(keys.iter().map(|key| format!("{group}.{key}")));
    }
    let retired = [
        "sidebar.language",
        "sidebar.editor",
        "sidebar.defaultApps",
        "sidebar.localAgentHooks",
    ];
    let catalogs = data()["catalogs"].as_object().unwrap();
    assert_eq!(catalogs.len(), 8);
    for (locale, catalog) in catalogs {
        for key in &present {
            assert!(
                catalog[format!("settings.{key}")]
                    .as_str()
                    .is_some_and(|text| !text.is_empty()),
                "{locale}: settings.{key}"
            );
        }
        for key in retired {
            assert!(
                catalog[format!("settings.{key}")].is_null(),
                "{locale}: settings.{key}"
            );
        }
    }
}
/// `DesktopLocaleService`: the system's first supported language is
/// chosen (regional tags fall back to their language), the OS is
/// followed only while the preference is System, an unsupported
/// preference is not kept, and a locale whose release flag is off is
/// neither offered nor resolved for the system.
#[test]
fn the_system_language_is_followed_only_while_the_preference_is_system() {
    let langs = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(resolve_system(&langs(&["fr-CA", "en-US"])), "fr");
    assert_eq!(
        resolve_preference("system", &langs(&["zh-TW", "es-MX"])),
        "es"
    );
    assert_eq!(resolve_preference("system", &langs(&["ja-JP"])), "ja");
    assert_eq!(resolve_preference("ko", &langs(&["fr-FR"])), "ko");
    assert_eq!(resolve_preference("it", &langs(&["de-DE"])), "de");
    let fr = Locale { code: "fr".into() };
    assert_eq!(fr.text("native.dock.newWindow"), "Nouvelle fenêtre");
    assert_eq!(fr.text("native.menu.file"), "Fichier");
    let mut manifest = data().clone();
    for entry in manifest["locales"].as_array_mut().unwrap() {
        if entry["locale"] == "es" {
            entry["productionReady"] = false.into();
        }
    }
    let choices: Vec<&str> = ready(&manifest).map(|(id, _)| id).collect();
    assert!(!choices.contains(&"es") && choices.contains(&"fr"));
    assert_eq!(resolve_among(&choices, &langs(&["es-MX", "en-US"])), "en");
}
#[test]
fn languages_come_from_product_and_invalid_updates_keep_previous_state() {
    let mut locale = Locale { code: "en".into() };
    assert_eq!(Locale::choices().count(), 8);
    assert!(locale.set("zh-Hans"));
    assert_eq!(locale.text("settings.general.title"), "通用");
    assert!(!locale.set("unknown"));
    assert_eq!(locale.code, "zh-Hans");
    assert!(!locale.set("zh-Hans"));
}
#[test]
fn icu_subset_matches_product_catalog_usage() {
    let en = Locale { code: "en".into() };
    assert_eq!(
        en.format("agent.header.newSession", &[("agent", "Codex".into())]),
        "New Codex session"
    );
    assert_eq!(
        en.format("workspace.node.deleteItems", &[("count", 1usize.into())]),
        "Delete item"
    );
    assert_eq!(
        en.format("workspace.node.deleteItems", &[("count", 3usize.into())]),
        "Delete 3 items"
    );
    assert_eq!(
        en.format("agent.reference.batchResult", &[("count", 0usize.into())]),
        "Added no references."
    );
    let zh = Locale {
        code: "zh-Hans".into(),
    };
    assert!(
        zh.format("workspace.node.deleteItems", &[("count", 1usize.into())])
            .contains('1')
    );
    assert_eq!(format_message("{x}", &[], "en"), "{x}");
    // `select`: the matching branch, else `other`; nested arguments render.
    let select = "{kind, select, folder {Folder {name}} file {File} other {Item}}";
    let kind =
        |k: &str| format_message(select, &[("kind", k.into()), ("name", "docs".into())], "en");
    assert_eq!(kind("folder"), "Folder docs");
    assert_eq!(kind("file"), "File");
    assert_eq!(kind("link"), "Item");
    let langs = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(resolve_system(&langs(&["zh-Hans-CN", "en"])), "zh-Hans");
    assert_eq!(resolve_system(&langs(&["pt-PT"])), "pt-BR");
    assert_eq!(resolve_system(&langs(&["de-AT"])), "de");
    assert_eq!(resolve_system(&langs(&["xx"])), "en");
    assert_eq!(resolve_preference("ja", &[]), "ja");
    // Every native-only message exists in every production locale.
    let en = native()["catalogs"]["en"].as_object().unwrap();
    for (code, _) in Locale::choices() {
        let catalog = native()["catalogs"][code].as_object().unwrap();
        for key in en.keys() {
            assert!(catalog.contains_key(key), "{code} lacks {key}");
        }
    }
}
#[test]
fn workers_inherit_the_spawning_locale() {
    // Runs on its own thread so the per-thread locale does not leak.
    std::thread::spawn(|| {
        set_current("zh-Hans");
        let (tx, rx) = std::sync::mpsc::channel();
        spawn(move || {
            let _ = tx.send(t("native.workspace.nameExists"));
        })
        .join()
        .unwrap();
        assert_eq!(rx.recv().unwrap(), "已存在同名项目。");
        let plain = std::thread::spawn(|| t("native.workspace.nameExists"));
        assert_ne!(plain.join().unwrap(), "已存在同名项目。");
    })
    .join()
    .unwrap();
}
#[test]
fn sign_in_explainer_messages_resolve_in_every_product_locale() {
    let keys = [
        "cloud.auth.explainer.dots",
        "cloud.auth.explainer.cloud.label",
        "cloud.auth.explainer.cloud.title",
        "cloud.auth.explainer.cloud.body",
        "cloud.auth.explainer.share.label",
        "cloud.auth.explainer.share.title",
        "cloud.auth.explainer.share.body",
        "cloud.auth.explainer.submit",
        "cloud.auth.explainer.later",
        "onboarding.value.folder",
        "onboarding.value.scene.dashboard",
        "onboarding.value.scene.changedBy",
    ];
    for (code, _) in Locale::choices() {
        let locale = Locale { code: code.into() };
        for key in keys {
            let value = locale.text(key);
            assert_ne!(value, key, "{code} lacks {key}");
            assert!(!value.trim().is_empty(), "{code} has empty {key}");
        }
    }
}
#[test]
fn onboarding_home_messages_resolve_in_every_product_locale() {
    let keys = [
        "onboarding.agents.cloud",
        "onboarding.agents.connect",
        "onboarding.agents.connected",
        "onboarding.agents.lastActive",
        "onboarding.agents.start",
        "onboarding.agentStart.promptLabel",
        "onboarding.agentStart.promptPlaceholder",
        "onboarding.agentStart.note",
        "onboarding.agentStart.submit",
        "onboarding.sharing.thisMac",
    ];
    for (code, _) in Locale::choices() {
        let locale = Locale { code: code.into() };
        for key in keys {
            let value = locale.text(key);
            assert_ne!(value, key, "{code} lacks {key}");
            assert!(!value.trim().is_empty(), "{code} has empty {key}");
        }
    }
}
#[test]
fn cloud_computer_screen_messages_resolve_in_every_product_locale() {
    let keys = [
        "cloud.sandbox.screen.label",
        "cloud.sandbox.screen.open",
        "cloud.sandbox.screen.preview-note",
        "cloud.sandbox.screen.not-installed",
        "cloud.sandbox.screen.install",
        "cloud.sandbox.screen.install-pending",
        "cloud.sandbox.screen.stream-off",
        "cloud.sandbox.screen.stream-on",
        "cloud.sandbox.screen.unavailable",
        "cloud.sandbox.screen.asleep",
        "cloud.sandbox.screen.wake",
        "cloud.sandbox.screen.connecting",
        "cloud.sandbox.screen.disconnected",
        "cloud.sandbox.screen.retry",
        "cloud.settings.tab.computer",
        "cloud.settings.computer.title",
        "cloud.settings.computer.detail",
        "cloud.settings.computer.desktop",
        "cloud.settings.computer.desktopHelp",
        "cloud.settings.computer.desktopPending",
        "cloud.settings.computer.stream",
        "cloud.settings.computer.streamHelp",
        "cloud.settings.computer.failed",
        "settings.experimental.cloudComputerScreen.title",
        "settings.experimental.cloudComputerScreen.detail",
        "settings.experimental.isolatedAgentSandboxes.title",
        "settings.experimental.isolatedAgentSandboxes.detail",
        "settings.experimental.hiddenHeader.title",
        "settings.experimental.hiddenHeader.detail",
        "cloud.settings.computer.isolatedAgents",
        "cloud.settings.computer.isolatedAgentsHelp",
    ];
    for (code, _) in Locale::choices() {
        let locale = Locale { code: code.into() };
        for key in keys {
            let value = locale.text(key);
            assert_ne!(value, key, "{code} lacks {key}");
            assert!(!value.trim().is_empty(), "{code} has empty {key}");
        }
    }
}
#[test]
fn cloud_start_recovery_messages_exist_in_every_native_catalog() {
    for (locale, catalog) in native()["catalogs"].as_object().unwrap() {
        for key in [
            "cloud.recovery.hoursTitle",
            "cloud.recovery.billingTitle",
            "cloud.recovery.permissionTitle",
            "cloud.message.workspace-hours-exhausted",
            "cloud.message.workspace-billing-pending",
            "cloud.message.workspace-billing-conflict",
            "cloud.message.workspace-billing-unavailable",
            "cloud.message.workspace-start-conflict",
            "cloud.message.workspace-start-failed",
        ] {
            assert!(catalog[key].is_string(), "{locale} lacks {key}");
        }
    }
}

/// `cloudOpeningFailureClassification`: every message the opening table
/// names, and the diagnostic copy, exists in every product locale.
#[test]
fn cloud_opening_failure_copy_exists_in_every_product_locale() {
    let keys = [
        "message.workspace-start-timeout",
        "message.workspace-preparing",
        "message.workspace-connection-unavailable",
        "message.workspace-open-failed",
        "message.workspace-changed",
        "message.workspace-disk-lost",
        "message.workspace-recovery-required",
        "message.workspace-plan-required",
        "message.workspace-access-denied",
        "message.project-unavailable",
        "message.workspace-not-configured",
        "opening.failedTitle",
        "opening.diagnosticCode",
        "opening.diagnosticRequest",
        "opening.copyDiagnostic",
        "opening.diagnosticCopied",
    ];
    let catalogs = data()["catalogs"].as_object().unwrap();
    assert_eq!(catalogs.len(), 8);
    for (locale, catalog) in catalogs {
        for key in keys {
            assert!(
                catalog[format!("cloud.{key}")].is_string(),
                "{locale}: cloud.{key}"
            );
        }
    }
}
#[test]
fn computer_mode_messages_resolve_in_every_product_locale() {
    let keys = [
        "onboarding.computerMode.sectionTitle",
        "onboarding.computerMode.createAction",
        "onboarding.computerMode.thisMacTitle",
        "onboarding.computerMode.thisComputerTitle",
        "onboarding.computerMode.emptyOnDevice",
        "onboarding.computerMode.plainFolders.title",
        "onboarding.computerMode.plainFolders.hint",
        "onboarding.computerMode.status.running",
        "onboarding.computerMode.status.provisioning",
        "onboarding.computerMode.status.asleep",
        "onboarding.computerMode.dialog.title",
        "onboarding.computerMode.dialog.whereLabel",
        "onboarding.computerMode.dialog.cloudTitle",
        "onboarding.computerMode.dialog.cloudDetail",
        "onboarding.computerMode.dialog.cloudUnavailable",
        "onboarding.computerMode.dialog.onDeviceTitle",
        "onboarding.computerMode.dialog.onDeviceDetail",
        "onboarding.computerMode.dialog.runtimeReady",
        "onboarding.computerMode.dialog.runtimeManaged",
        "onboarding.computerMode.dialog.nameLabel",
        "onboarding.computerMode.dialog.defaultName",
        "onboarding.computerMode.dialog.submit",
        "onboarding.computerMode.dialog.submitting",
        "onboarding.computerMode.screen.asleepNote",
        "onboarding.computerMode.screen.wakeAction",
        "onboarding.computerMode.screen.sleepAction",
        "onboarding.computerMode.screen.provisioningNote",
        "onboarding.computerMode.screen.workspaceReadyNote",
        "onboarding.computerMode.screen.startDesktopAction",
        "settings.experimental.computerMode.title",
        "settings.experimental.computerMode.detail",
    ];
    for (code, _) in Locale::choices() {
        let locale = Locale { code: code.into() };
        for key in keys {
            let value = locale.text(key);
            assert_ne!(value, key, "{code} lacks {key}");
            assert!(!value.trim().is_empty(), "{code} has empty {key}");
        }
    }
}

#[test]
fn space_livery_and_presence_messages_resolve_in_every_product_locale() {
    let keys = [
        "settings.space.livery.title",
        "settings.space.livery.description",
        "settings.space.livery.current",
        "settings.space.livery.currentHint",
        "settings.space.livery.reroll",
        "settings.space.livery.family.camo",
        "settings.space.livery.family.stars",
        "settings.space.livery.family.tartan",
        "settings.space.livery.family.topo",
        "settings.space.livery.family.crackle",
        "settings.space.livery.family.signal",
        "cloud.presence.onSpaceNow",
        "cloud.presence.onlineCount",
        "cloud.presence.you",
        "cloud.presence.working",
        "cloud.presence.online",
        "cloud.presence.viewing",
        "cloud.presence.awayCount",
        "cloud.presence.customizeLivery",
        "puppytwo.place.newCloudMachine",
    ];
    for (code, _) in Locale::choices() {
        let locale = Locale { code: code.into() };
        for key in keys {
            let value = locale.text(key);
            assert_ne!(value, key, "{code} lacks {key}");
            assert!(!value.trim().is_empty(), "{code} has empty {key}");
        }
    }
}

#[test]
fn ade_files_browser_messages_resolve_in_every_product_locale() {
    let keys = [
        "ade.files.back",
        "ade.files.forward",
        "ade.files.view.icons",
        "ade.files.view.list",
        "ade.files.view.outline",
        "ade.files.search",
        "ade.files.searchPlaceholder",
        "ade.files.col.name",
        "ade.files.col.modified",
        "ade.files.col.size",
        "ade.files.today",
        "ade.files.yesterday",
        "ade.files.itemCount",
        "ade.files.loading",
        "ade.files.emptyFolder",
        "ade.files.noMatches",
        "ade.switch.connectingMachine",
    ];
    for (code, _) in Locale::choices() {
        let locale = Locale { code: code.into() };
        for key in keys {
            let value = locale.text(key);
            assert_ne!(value, key, "{code} lacks {key}");
            assert!(!value.trim().is_empty(), "{code} has empty {key}");
        }
    }
    assert_eq!(
        Locale {
            code: "zh-Hans".into()
        }
        .text("ade.files.back"),
        "返回"
    );
    assert_ne!(
        Locale {
            code: "pt-BR".into()
        }
        .text("ade.files.back"),
        "Back"
    );
}

#[test]
fn left_sidebar_feature_messages_resolve_in_every_product_locale() {
    let keys = [
        "settings.experimental.groups.leftSidebar",
        "settings.experimental.leftSidebarCardMark.title",
        "settings.experimental.leftSidebarCardMark.detail",
        "settings.experimental.leftSidebarCardMark.badge",
        "settings.experimental.leftSidebarCardMark.minimap",
    ];
    for (code, _) in Locale::choices() {
        let locale = Locale { code: code.into() };
        for key in keys {
            let value = locale.text(key);
            assert_ne!(value, key, "{code} lacks {key}");
            assert!(!value.trim().is_empty(), "{code} has empty {key}");
        }
    }
}

#[test]
fn computer_ownership_and_access_refer_to_the_organization() {
    let keys = [
        "ade.newMachine.for",
        "ade.newMachine.organizationInvite",
        "puppytwo.computer.teammates",
        "puppytwo.computer.organizationWide",
        "native.organization.settings",
        "native.organization.name",
        "native.organization.choose",
    ];
    for (code, _) in Locale::choices() {
        let locale = Locale { code: code.into() };
        for key in keys {
            let value = locale.text(key);
            assert_ne!(value, key, "{code} lacks {key}");
            assert!(!value.trim().is_empty(), "{code} has empty {key}");
            match code {
                "en" => assert!(
                    value.to_lowercase().contains("organization"),
                    "{key}: {value}"
                ),
                "zh-Hans" => assert!(value.contains("组织"), "{key}: {value}"),
                _ => {}
            }
        }
    }
}

#[test]
fn ade_new_machine_messages_resolve_in_every_product_locale() {
    let keys = [
        "ade.newMachine.title",
        "ade.newMachine.alreadyYours",
        "ade.newMachine.for",
        "ade.newMachine.justMe",
        "ade.newMachine.justMeDetail",
        "ade.newMachine.teamDetail",
        "ade.newMachine.withScreen",
        "ade.newMachine.withScreenDetail",
        "ade.newMachine.note",
        "ade.newMachine.cancel",
        "ade.newMachine.turnOn",
        "ade.newMachine.turningOn",
        "ade.newMachine.creatingBadge",
        "ade.newMachine.justForYou",
        "ade.newMachine.forTeam",
        "ade.newMachine.withScreenSuffix",
        "ade.newMachine.step.getting",
        "ade.newMachine.step.workspace",
        "ade.newMachine.step.connecting",
        "ade.newMachine.detail.creatingRecord",
        "ade.newMachine.detail.configuringAccess",
        "ade.newMachine.detail.queueing",
        "ade.newMachine.detail.provisioningVm",
        "ade.newMachine.detail.startingServices",
        "ade.newMachine.detail.initializingWorkspace",
        "ade.newMachine.detail.verifyingConnection",
        "ade.newMachine.bootNote",
        "ade.newMachine.keepWorking",
        "ade.newMachine.retry",
        "ade.newMachine.noSpaceAvailable",
    ];
    for (code, _) in Locale::choices() {
        let locale = Locale { code: code.into() };
        for key in keys {
            let value = locale.text(key);
            assert_ne!(value, key, "{code} lacks {key}");
            assert!(!value.trim().is_empty(), "{code} has empty {key}");
        }
    }
}

#[test]
fn computer_names_sit_in_chinese_sentences_without_stray_spaces() {
    // Runs on its own thread so the per-thread locale does not leak.
    std::thread::spawn(|| {
        set_current("zh-Hans");
        let say = |name: &str| {
            tf(
                "cloud.agentCompute.status.preparing",
                &[
                    ("computer", Arg::Text(cjk_spaced(name))),
                    ("agent", Arg::Text("Codex".into())),
                ],
            )
        };
        assert_eq!(say("这台云电脑"), "正在这台云电脑上准备 Codex");
        assert_eq!(say("Trash can"), "正在 Trash can 上准备 Codex");
        assert_eq!(say("项目 v2"), "正在项目 v2 上准备 Codex");
        set_current("en");
        assert_eq!(cjk_spaced("Trash can"), "Trash can");
    })
    .join()
    .unwrap();
}

#[test]
fn cloud_agent_compute_messages_complete_and_zh_free_of_engineering_jargon() {
    let keys = [
        "cloud.agentCompute.error.signInCloudFirst",
        "cloud.agentCompute.error.startingOrReconnecting",
        "cloud.agentCompute.error.connectionInterrupted",
        "cloud.agentCompute.error.restarting",
        "cloud.agentCompute.error.runtimeUpdating",
        "cloud.agentCompute.error.commandFailed",
        "cloud.agentCompute.error.paused",
        "cloud.agentCompute.error.accessDenied",
        "cloud.agentCompute.error.temporarilyUnavailable",
        "cloud.agentCompute.error.requestFailed",
        "cloud.agentCompute.error.unexpectedResponse",
        "cloud.agentCompute.error.unknownOutcome",
        "cloud.agentCompute.error.billingDisabled",
        "cloud.agentCompute.error.projectLimitReached",
        "cloud.agentCompute.error.startFailed",
        "cloud.agentCompute.error.startTimedOut",
        "cloud.agentCompute.error.streamConnectFailed",
        "cloud.agentCompute.error.localRuntimeFailed",
        "cloud.agentCompute.error.authUrlMissing",
        "cloud.agentCompute.error.authModeUnsupported",
        "cloud.agentCompute.error.authTimedOut",
        "cloud.agentCompute.error.authPortBusy",
        "cloud.agentCompute.error.authCancelled",
        "cloud.agentCompute.error.authMalformedRedirect",
        "cloud.agentCompute.error.authRelayFailed",
        "cloud.agentCompute.error.browserOpenFailed",
        "cloud.agentCompute.error.deviceAuthFailed",
        "cloud.agentCompute.error.authStillLoggedOut",
        "cloud.agentCompute.error.logoutStillSignedIn",
        "cloud.agentCompute.thisComputer",
        "cloud.agentCompute.billing.hosted",
        "cloud.agentCompute.billing.byo",
        "cloud.agentCompute.signIn",
        "cloud.agentCompute.signInAgain",
        "cloud.agentCompute.signedIn",
        "cloud.agentCompute.signedInAs",
        "cloud.agentCompute.setup.firstUseTitle",
        "cloud.agentCompute.setup.firstUseBody",
        "cloud.agentCompute.setup.anotherComputerBody",
        "cloud.agentCompute.setup.signedOutTitle",
        "cloud.agentCompute.setup.signedOutBody",
        "cloud.agentCompute.status.preparing",
        "cloud.agentCompute.status.thenSignIn",
        "cloud.agentCompute.status.thenSend",
        "cloud.agentCompute.status.needsSignIn",
        "cloud.agentCompute.status.signedOut",
        "cloud.agentCompute.status.pasteCode",
        "cloud.agentCompute.status.authorize",
        "cloud.agentCompute.status.openingSignIn",
        "cloud.agentCompute.status.reopen",
        "cloud.agentCompute.status.checkingSignIn",
        "cloud.agentCompute.status.signingOut",
        "cloud.agentCompute.status.noModels",
        "cloud.agentCompute.status.failed",
        "cloud.agentCompute.status.notOffered",
    ];
    // The person never needs our machinery's words: no VM, step numbers,
    // or quota labels in Chinese copy.
    let forbidden_zh = ["VM", "exec", "stream", "HTTP", "Step", "quota"];
    for (code, _) in Locale::choices() {
        let locale = Locale { code: code.into() };
        for key in keys {
            let value = locale.text(key);
            assert_ne!(value, key, "{code} lacks {key}");
            assert!(!value.trim().is_empty(), "{code} has empty {key}");
            if code.starts_with("zh") {
                for term in forbidden_zh {
                    assert!(
                        !value
                            .to_ascii_lowercase()
                            .contains(&term.to_ascii_lowercase()),
                        "Chinese copy for {key} ({code}) contains forbidden term {term}: {value}"
                    );
                }
            }
        }
    }
}

#[test]
fn app_menu_messages_resolve_in_every_product_locale() {
    let keys = [
        "native.menu.about",
        "native.menu.quit",
        "native.menu.services",
        "native.menu.hideApp",
        "native.menu.hideOthers",
        "native.menu.showAll",
        "native.menu.closeWindow",
        "native.menu.edit",
        "native.menu.undo",
        "native.menu.redo",
        "native.menu.cut",
        "native.menu.copy",
        "native.menu.paste",
        "native.menu.pasteAndMatchStyle",
        "native.menu.selectAll",
        "native.menu.view",
        "native.menu.toggleFullScreen",
        "native.menu.window",
        "native.menu.zoom",
        "native.menu.help",
        "native.menu.file",
        "native.menu.settings",
        "native.menu.checkForUpdates",
        "native.menu.theme",
        "native.menu.theme.pack",
        "native.menu.theme.openFolder",
        "native.window.minimize",
        "native.window.maximize",
        "native.window.menu",
        "shell.feedback.label",
        "native.editor.externalDrop.title",
        "native.editor.externalDrop.message",
        "native.editor.externalDrop.cancel",
        "native.editor.externalDrop.openInFileWindow",
        "native.editor.externalDrop.copyToWorkspace",
        "native.markdown.htmlDeferredNotice",
        "native.markdown.htmlDeferredAction",
        "native.start.dropLocalComputer",
        "fileMode.html.chatTooltipComputer",
    ];
    for (code, _) in Locale::choices() {
        let locale = Locale { code: code.into() };
        for key in keys {
            let value = locale.text(key);
            assert_ne!(value, key, "{code} lacks {key}");
            assert!(!value.trim().is_empty(), "{code} has empty {key}");
        }
    }
}

#[test]
fn typed_msg_keys_and_locale_id_round_trip() {
    for id in LocaleId::ALL {
        assert_eq!(LocaleId::from_code(id.code()), Some(id));
        assert_eq!(LocaleId::from_index(id.index()), id);
    }
    std::thread::spawn(|| {
        set_current("zh-Hans");
        assert_eq!(current_id(), LocaleId::ZhHans);
        assert_eq!(t_key(keys::NATIVE_MENU_VIEW), "视图");
        assert_eq!(
            tf_key(keys::NATIVE_MENU_QUIT, &[("app", "PuppyOne".into())]),
            "退出 PuppyOne"
        );
        assert_eq!(
            tf_key(
                keys::NATIVE_EDITOR_UPDATED_FROM_DISK_UNDO,
                &[("shortcut", "Ctrl+Z".into())]
            ),
            "已从磁盘更新 — 按 Ctrl+Z 可撤销"
        );
    })
    .join()
    .unwrap();
}
