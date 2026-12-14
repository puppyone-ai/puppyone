use super::*;
use core::prelude::v1::test;

/// `localFiles.appPreviewSetup.test.ts`: a setup whose package script is
/// missing is refused before anything is written; an advanced
/// package-manager command is not mistaken for a script; a setup whose
/// script exists is saved against the content the page read.
#[test]
fn configure_saves_only_a_setup_whose_package_script_exists() {
    let dir = tempfile::tempdir().unwrap();
    let empty = r#"{"type":"puppyone.app","version":1}"#;
    std::fs::write(dir.path().join("demo.puppyoneapp"), empty).unwrap();
    let workspace = Workspace::open(dir.path()).unwrap();
    let setup = |command: &str| {
        format!(
            r#"{{"type":"puppyone.app","version":1,"name":"Demo","launch":{{"kind":"local-server","command":{command},"cwd":".","url":"http://127.0.0.1:${{port}}/"}}}}"#
        )
    };
    let configure = |content: &str| {
        preflight_launch(&workspace, "demo.puppyoneapp", content).and_then(|()| {
            workspace_port::write_expected(
                &workspace,
                "demo.puppyoneapp",
                empty,
                content,
                "changed",
            )
        })
    };
    let run_dev = setup(r#"["npm","run","dev"]"#);
    std::fs::write(dir.path().join("package.json"), r#"{"scripts":{}}"#).unwrap();
    let refused = configure(&run_dev).unwrap_err();
    assert!(
        refused.contains("Package script not found: dev"),
        "{refused}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("demo.puppyoneapp")).unwrap(),
        empty
    );

    // An advanced package-manager command is not a script name.
    let exec = setup(r#"["npm","exec","vite"]"#);
    assert_eq!(configure(&exec).unwrap()["content"], exec.as_str());

    std::fs::write(dir.path().join("demo.puppyoneapp"), empty).unwrap();
    std::fs::write(
        dir.path().join("package.json"),
        r#"{"scripts":{"dev":"vite"}}"#,
    )
    .unwrap();
    let workspace = Workspace::open(dir.path()).unwrap();
    preflight_launch(&workspace, "demo.puppyoneapp", &run_dev).unwrap();
    let saved =
        workspace_port::write_expected(&workspace, "demo.puppyoneapp", empty, &run_dev, "changed")
            .unwrap();
    assert!(saved["content"].as_str().unwrap().contains("local-server"));
}

#[test]
fn requests_are_typed_and_the_frame_admits_only_the_running_app() {
    assert_eq!(
        serde_json::from_str::<Inbound>(
            r#"{"type":"openExternal","request":3,"path":"a.puppyoneapp"}"#
        )
        .unwrap(),
        Inbound::OpenExternal {
            request: 3,
            path: "a.puppyoneapp".into()
        }
    );
    assert!(serde_json::from_str::<Inbound>(r#"{"type":"spawn","request":1}"#).is_err());
    let frames = Frames::default();
    frames.allow("http://127.0.0.1:5173/app");
    assert!(frames.allows("http://127.0.0.1:5173/other?x=1"));
    assert!(!frames.allows("http://127.0.0.1:5174/"));
    assert!(!frames.allows("puppyone-local://local/x"));
    let html = page(&serde_json::json!({ "text": "</script>" }), false);
    assert!(html.contains("__assets__/app-preview.js") && !html.contains("\"</script>"));
}
