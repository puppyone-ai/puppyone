use super::*;
use core::prelude::v1::test;
/// Engine fixtures: the platform crate owns no product data, so its tests
/// inject routes shaped like the shipped catalog. The shipped routes are
/// checked against the TypeScript oracle in `agent::bootstrap` tests.
fn fixture_codex_recipe(platform: &str, arch: &str) -> Option<Recipe> {
    if platform != "darwin" {
        return None;
    }
    let triple = if arch == "arm64" { "aarch64" } else { "x86_64" };
    Some(Recipe {
        setup_id: "codex",
        version: "0.155.1",
        entry: "codex",
        binary: format!("vendor/{triple}-apple-darwin/bin/codex"),
        url: format!("https://registry.npmjs.org/@openai/codex/-/codex-0.155.1-darwin-{arch}.tgz"),
        algorithm: Algorithm::Sha512,
        digest: "cYxzGcRRoBrncyHlR8ed4yXwcoVJZC1pipGULSyJkGFKXJw/Uu57BklvzayuAptjJIipamnOk32CfUkk1F0bLw==",
    })
}
fn fixture_cursor_recipe(platform: &str, arch: &str) -> Option<Recipe> {
    (platform == "darwin").then(|| Recipe {
        setup_id: "cursor",
        version: "2026.09.18-9a7762b",
        entry: "cursor-agent",
        binary: "cursor-agent".into(),
        url: format!(
            "https://downloads.cursor.com/lab/2026.09.18-9a7762b/darwin/{arch}/agent-cli-package.tar.gz"
        ),
        algorithm: Algorithm::Sha256,
        digest: "Tme5rIDMSlbgqRs7Q3iU4LpInvfsN/Eg2AhNK/0CCV0=",
    })
}
pub(super) fn fixture_routes() -> Vec<Route> {
    let route = |id, display_name, platforms, strategy, terminal, order, companion, recipe| Route {
        id,
        display_name,
        publisher: display_name,
        guide_url: "https://example.com/guide",
        platforms,
        strategy,
        chat: true,
        terminal,
        terminal_sort_order: order,
        companion,
        recipe,
        chat_note_key: None,
    };
    let mac_linux: &'static [&'static str] = &["darwin", "linux"];
    let mac_windows: &'static [&'static str] = &["darwin", "win32"];
    let external = Strategy::ExternalCli;
    vec![
        route(
            "claude",
            "Claude Code",
            ALL_PLATFORMS,
            external,
            true,
            2,
            None,
            guided,
        ),
        Route {
            publisher: "OpenAI",
            guide_url: "https://example.com/codex",
            ..route(
                "codex",
                "Codex",
                ALL_PLATFORMS,
                external,
                true,
                1,
                Some("com.openai.codex"),
                fixture_codex_recipe,
            )
        },
        route(
            "cursor",
            "Cursor Agent",
            mac_linux,
            external,
            true,
            3,
            Some("com.todesktop.230313mzl4w4u92"),
            fixture_cursor_recipe,
        ),
        route(
            "hermes",
            "Hermes Agent",
            mac_linux,
            Strategy::CompanionManagedRuntime,
            true,
            6,
            None,
            guided,
        ),
        route(
            "opencode",
            "OpenCode",
            ALL_PLATFORMS,
            external,
            true,
            4,
            None,
            guided,
        ),
        route(
            "pi",
            "Pi Agent",
            ALL_PLATFORMS,
            external,
            true,
            5,
            None,
            guided,
        ),
        route(
            "workbuddy-china",
            "WorkBuddy (China)",
            mac_windows,
            Strategy::AppBundledRuntime,
            false,
            100,
            None,
            guided,
        ),
        route(
            "workbuddy-international",
            "WorkBuddy (International)",
            mac_windows,
            Strategy::AppBundledRuntime,
            false,
            100,
            None,
            guided,
        ),
    ]
}
/// Every platform test registers the same fixture set, so parallel tests
/// never observe a different global catalog.
pub(super) fn install_fixture_routes() {
    register_routes(fixture_routes());
}
#[test]
fn the_registry_sorts_by_name_and_orders_terminals_by_declared_rank() {
    install_fixture_routes();
    let names: Vec<_> = routes().iter().map(|r| r.display_name).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    assert_eq!(
        terminal_ids(),
        ["codex", "claude", "cursor", "opencode", "pi", "hermes"]
    );
    assert_eq!(chat_ids().len(), 8);
    assert!(route("codex").unwrap().recipe("linux", "x64").is_none());
    assert!(route("claude").unwrap().recipe("darwin", "arm64").is_none());
    assert!(
        !route("workbuddy-china")
            .unwrap()
            .supports(Surface::Terminal)
    );
}
#[test]
fn only_a_missing_cli_beside_its_app_is_recommended() {
    install_fixture_routes();
    let hidden = vec![];
    let dismissed = vec![];
    let snoozed = std::collections::BTreeMap::from([("cursor".to_owned(), 2_000)]);
    let chat = chat_ids();
    let request = Request {
        surface: Surface::Chat,
        eligible: &chat,
        hidden: &hidden,
        enabled: true,
        dismissed: &dismissed,
        snoozed_until: &snoozed,
    };
    let companions = [
        ("codex", companion::Presence::Present),
        ("cursor", companion::Presence::Present),
    ];
    let entries = advise(
        &request,
        "darwin",
        &completed_observations(&["claude"]),
        &companions,
        1_000,
        &Default::default(),
    );
    assert_eq!(entries.len(), 8);
    let get = |id: &str| entries.iter().find(|e| e.setup_id == id).unwrap();
    assert_eq!(get("claude").status, Found::Found);
    assert!(get("codex").recommended);
    // Snoozed until later.
    assert!(!get("cursor").recommended);
    assert!(!get("opencode").recommended);
    let linux = advise(
        &request,
        "linux",
        &[],
        &companions,
        1_000,
        &Default::default(),
    );
    assert!(linux.iter().all(|e| !e.setup_id.starts_with("workbuddy")));
    let terminal_ids = terminal_ids();
    let terminal = Request {
        surface: Surface::Terminal,
        eligible: &terminal_ids,
        ..request
    };
    assert_eq!(
        advise(&terminal, "darwin", &[], &[], 0, &Default::default()).len(),
        6
    );
}
