//! `tests/unit/agent/references/agentWorkspacePath.test.ts`: Local Host
//! workspace provider path normalization tests.
use super::agent_workspace_path::resolve_agent_workspace_provider_path;

#[test]
fn converts_absolute_paths_inside_the_assigned_workspace_folder() {
    assert_eq!(
        resolve_agent_workspace_provider_path(
            "/Users/example/To-Do-List",
            "/Users/example/To-Do-List/guanqun.md"
        ),
        Some("guanqun.md".into())
    );
}

#[test]
fn keeps_provider_relative_paths_and_resolves_dot_segments() {
    assert_eq!(
        resolve_agent_workspace_provider_path(
            "/Users/example/To-Do-List",
            "docs/./notes/../guanqun.md"
        ),
        Some("docs/guanqun.md".into())
    );
}

#[test]
fn does_not_route_an_absolute_path_through_the_wrong_workspace_folder() {
    assert_eq!(
        resolve_agent_workspace_provider_path(
            "/Users/example/project-a",
            "/Users/example/project-b/guanqun.md"
        ),
        None
    );
    assert_eq!(
        resolve_agent_workspace_provider_path(
            "/Users/example/project-a",
            "../project-b/guanqun.md"
        ),
        None
    );
}

#[test]
fn supports_windows_paths_case_insensitively() {
    assert_eq!(
        resolve_agent_workspace_provider_path(
            "C:\\Users\\Example\\Project",
            "c:\\users\\example\\project\\src\\App.tsx"
        ),
        Some("src/App.tsx".into())
    );
}
