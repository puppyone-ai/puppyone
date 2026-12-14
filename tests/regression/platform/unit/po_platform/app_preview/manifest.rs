use super::*;
use core::prelude::v1::test;

#[test]
fn manifests_follow_the_product_contract() {
    let local = parse(
            r#"{"type":"puppyone.app","version":1,"name":" Shop ","launch":{"kind":"local-server",
                "command":["npm","run","dev","--","--port","${port}"],"cwd":"web/./app/..","url":"http://127.0.0.1:${port}/",
                "env":{"VITE_PORT":"${port}"},"health":{"path":"/health","expectStatus":204}},
                "permissions":{"workspace":["read","read"]}}"#,
            "apps/shop.puppyoneapp",
        )
        .unwrap();
    assert_eq!(local.name, "Shop");
    assert_eq!(local.workspace_permissions, ["read"]);
    let Some(Launch::LocalServer {
        command,
        cwd,
        health,
        ..
    }) = &local.launch
    else {
        panic!("local server")
    };
    assert_eq!(cwd, "web");
    assert_eq!(health.expect_status, 204);
    assert_eq!(interpolate_command(command, 5173).unwrap()[5], "5173");
    let unconfigured = parse(
        r#"{"type":"puppyone.app","version":1}"#,
        "a/My App.puppyoneapp",
    )
    .unwrap();
    assert_eq!(unconfigured.name, "My App");
    assert!(unconfigured.launch.is_none());
    for (content, message) in [
        ("{", "App manifest is not valid JSON."),
        (r#"{"type":"x","version":1}"#, "App manifest type must be"),
        (
            r#"{"type":"puppyone.app","version":2}"#,
            "Unsupported PuppyOne App manifest version.",
        ),
        (
            r#"{"type":"puppyone.app","version":1,"extra":1}"#,
            "App manifest contains unsupported fields: extra.",
        ),
        (
            r#"{"type":"puppyone.app","version":1,"launch":{"kind":"local-server","command":["x"],"url":"http://127.0.0.1/"}}"#,
            "App preview URL must include ${port}.",
        ),
        (
            r#"{"type":"puppyone.app","version":1,"launch":{"kind":"static-file","path":"../x.html"}}"#,
            "App preview HTML file must stay inside the workspace.",
        ),
        (
            r#"{"type":"puppyone.app","version":1,"launch":{"kind":"local-server","command":["${host}"],"url":"http://127.0.0.1:${port}"}}"#,
            "App preview command uses unsupported variable ${host}.",
        ),
        (
            r#"{"type":"puppyone.app","version":1,"launch":{"kind":"existing-url","url":"ftp://x"}}"#,
            "credential-free HTTP or HTTPS URL",
        ),
    ] {
        let error = parse(content, "a.puppyoneapp").unwrap_err();
        assert!(
            error.message.contains(message),
            "{content}: {}",
            error.message
        );
    }
    assert_eq!(
            parse(r#"{"type":"puppyone.app","version":1,"launch":{"kind":"existing-url","url":"https://example.com"}}"#, "a.puppyoneapp")
                .unwrap()
                .launch,
            Some(Launch::ExistingUrl { url: "https://example.com/".into() })
        );
}
