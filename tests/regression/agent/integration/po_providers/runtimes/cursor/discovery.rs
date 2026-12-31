use super::*;
use crate::agent::tooling::discovery::bounded_process_probe::ProbeResult;
use crate::agent::tooling::discovery::command_environment::{EnvMap, EnvironmentSnapshot};
use std::path::Path;

fn fixture(path: &Path, contents: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn options(home: &Path, platform: &str) -> CursorDiscoveryOptions {
    crate::install();
    let path = ["Cursor/bin", "cli"]
        .map(|dir| home.join(dir).to_string_lossy().into_owned())
        .join(if platform == "win32" { ";" } else { ":" });
    CursorDiscoveryOptions {
        platform: Some(platform.into()),
        homedir: Some(home.to_owned()),
        env: Some(EnvMap::from([
            ("PATH".into(), path),
            ("PATHEXT".into(), ".CMD;.EXE;.BAT;.COM".into()),
        ])),
        read_environment: Some(Rc::new(|environment, _, _, _| {
            Box::pin(async move {
                Ok(EnvironmentSnapshot {
                    environment,
                    source: "fixture".into(),
                    complete: true,
                    reason_code: None,
                })
            })
        })),
        ..Default::default()
    }
}

// Use real PATH/PATHEXT resolution and the production version and status parsers.
// Record launches instead of running a foreign platform's executable.
async fn discover(home: &Path, platform: &str) -> (Value, Vec<(String, Vec<String>)>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let calls = seen.clone();
    let options = CursorDiscoveryOptions {
        run_command: Some(Rc::new(move |file, args, _| {
            let stdout = if args.last().is_some_and(|arg| arg == "--version") {
                // The editor can also print a valid semver.
                "2.3.4"
            } else {
                "Logged in"
            };
            calls.borrow_mut().push((file, args));
            Box::pin(async move {
                Ok(ProbeResult {
                    code: Some(0),
                    stdout: stdout.into(),
                    ..Default::default()
                })
            })
        })),
        ..options(home, platform)
    };
    let result = discover_cursor_backend(options, None).await.unwrap();
    let calls = seen.take();
    (result, calls)
}

#[test]
fn real_probe_never_runs_the_editor_and_runs_the_cli_without_credentials() {
    run_local(async {
        let directory = tempfile::tempdir().unwrap();
        let home = directory.path();
        let platform = crate::agent::transports::bounded_process_probe::node_platform();
        let mut options = options(home, platform);
        let env = options.env.as_mut().unwrap();
        for key in ["HOME", "USERPROFILE", "LOCALAPPDATA", "APPDATA"] {
            env.insert(key.into(), home.to_string_lossy().into_owned());
        }
        env.insert("CURSOR_API_KEY".into(), "fixture-secret".into());
        #[cfg(windows)]
        {
            for key in ["ComSpec", "SystemRoot", "TEMP", "TMP"] {
                if let Ok(value) = std::env::var(key) {
                    env.insert(key.into(), value);
                }
            }
            fixture(
                &home.join("Cursor/bin/cursor.cmd"),
                "@echo off\r\necho launched >\"%USERPROFILE%\\editor\"\r\necho 2.3.4\r\n",
            );
        }
        #[cfg(unix)]
        fixture(
            &home.join("Cursor/bin/cursor"),
            "#!/bin/sh\necho launched > \"$HOME/editor\"\necho 2.3.4\n",
        );
        for _ in 0..3 {
            let result = discover_cursor_backend(options.clone(), None)
                .await
                .unwrap();
            assert_eq!(result["status"], "not-installed");
            assert!(!home.join("editor").exists());
        }
        #[cfg(windows)]
        fixture(
            &home.join("cli/cursor-agent.cmd"),
            concat!(
                "@echo off\r\n",
                "if defined CURSOR_API_KEY exit /b 10\r\n",
                "if not defined USERPROFILE exit /b 11\r\n",
                "if not defined APPDATA exit /b 12\r\n",
                "if not defined LOCALAPPDATA exit /b 13\r\n",
                "echo %~1>>\"%USERPROFILE%\\calls\"\r\n",
                "if \"%~1\"==\"--version\" echo 2.3.4\r\n",
                "if \"%~1\"==\"status\" echo Logged in\r\n",
            ),
        );
        #[cfg(unix)]
        crate::agent::application::tests_support::installed_shell_fixture(
            &home.join("cli/cursor-agent"),
            concat!(
                "#!/bin/sh\n",
                "test -z \"$CURSOR_API_KEY\" || exit 10\n",
                "echo \"$1\" >> \"$HOME/calls\"\n",
                "if [ \"$1\" = --version ]; then echo 2.3.4; else echo 'Logged in'; fi\n",
            ),
        );
        let result = discover_cursor_backend(options, None).await.unwrap();
        assert_eq!(result["status"], "ready", "{:?}", result.get("diagnostic"));
        assert!(!home.join("editor").exists());
        let calls = std::fs::read_to_string(home.join("calls")).unwrap();
        assert_eq!(calls.lines().collect::<Vec<_>>(), ["--version", "status"]);
    });
}

#[test]
fn editor_only_never_receives_version_or_agent_status() {
    run_local(async {
        for (platform, editor) in [
            ("win32", "cursor.cmd"),
            ("win32", "cursor.exe"),
            ("win32", "cursor.bat"),
            ("win32", "cursor.com"),
            #[cfg(unix)]
            ("darwin", "cursor"),
            #[cfg(unix)]
            ("linux", "cursor"),
        ] {
            let home = tempfile::tempdir().unwrap();
            fixture(
                &home.path().join("Cursor/bin").join(editor),
                "Cursor editor",
            );
            let (result, calls) = discover(home.path(), platform).await;
            assert!(calls.is_empty(), "{editor} was launched: {calls:?}");
            assert_eq!(result["status"], "not-installed");
            assert!(result["executablePath"].is_null());
            assert!(result.get("inspectionFallback").is_none());
        }
    });
}

#[test]
fn only_a_dedicated_or_identified_cli_is_probed_even_when_the_editor_is_first() {
    run_local(async {
        for (name, evidence) in [
            ("cursor-agent.cmd", "@echo off"),
            ("cursor-agent.exe", "native CLI"),
            ("agent.cmd", "set CURSOR_INVOKED_AS=agent"),
        ] {
            let home = tempfile::tempdir().unwrap();
            fixture(&home.path().join("Cursor/bin/cursor.cmd"), "Cursor editor");
            fixture(&home.path().join("Cursor/bin/agent.exe"), "unrelated agent");
            let cli = home.path().join("cli").join(name);
            fixture(&cli, evidence);
            let (result, calls) = discover(home.path(), "win32").await;
            let cli = cli.to_string_lossy().into_owned();
            assert_eq!(
                calls,
                vec![
                    (cli.clone(), vec!["--version".to_owned()]),
                    (cli.clone(), vec!["status".to_owned()]),
                ]
            );
            assert_eq!(result["status"], "ready");
            assert_eq!(result["executablePath"], cli);
            assert_eq!(result["argsPrefix"], json!([]));
        }
    });
}

#[cfg(unix)]
#[test]
fn a_cli_alias_pointing_at_the_editor_is_not_a_cli() {
    run_local(async {
        let home = tempfile::tempdir().unwrap();
        let editor = home.path().join("Cursor/bin/Cursor.exe");
        fixture(&editor, "Cursor editor");
        std::os::unix::fs::symlink(&editor, home.path().join("Cursor/bin/cursor-agent.cmd"))
            .unwrap();
        let (result, calls) = discover(home.path(), "win32").await;
        assert!(calls.is_empty(), "the editor alias was launched: {calls:?}");
        assert_ne!(result["status"], "ready");
    });
}

#[test]
fn unverified_generic_agent_in_editor_directory_is_ignored() {
    run_local(async {
        let home = tempfile::tempdir().unwrap();
        fixture(&home.path().join("Cursor/bin/agent.exe"), "unrelated agent");
        let (result, calls) = discover(home.path(), "win32").await;
        assert!(calls.is_empty());
        assert_eq!(result["status"], "not-installed");
        assert!(result.get("inspectionFallback").is_none());
    });
}

#[test]
fn explicit_configuration_cannot_bypass_identity_checks_for_generic_names() {
    use crate::agent::tooling::installation::candidate_identity::verify_candidate_identity;
    let policy = super::super::installation::cursor_installation_definition()
        .identity_policy
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("Cursor/bin/agent.exe");
    fixture(&target, "unrelated agent");
    let mut candidate = ResolvedCandidate {
        executable_path: "/bin/cursor-agent".into(),
        canonical_identity: target.to_string_lossy().into_owned(),
        invoked_as: "cursor-agent".into(),
        source: "configured".into(),
        ..Default::default()
    };
    assert!(!verify_candidate_identity(&policy, &candidate));
    candidate.executable_path = candidate.canonical_identity.clone();
    assert!(!verify_candidate_identity(&policy, &candidate));
    fixture(&target, "set CURSOR_INVOKED_AS=agent");
    assert!(verify_candidate_identity(&policy, &candidate));
    candidate.canonical_identity = "/bin/cursor-agent".into();
    assert!(verify_candidate_identity(&policy, &candidate));
    candidate.args_prefix.push("agent".into());
    assert!(!verify_candidate_identity(&policy, &candidate));
}

#[test]
fn old_editor_recipes_cannot_reach_status_or_acp() {
    run_local(async {
        for (path, args) in [
            (r"C:\Apps\Cursor.CMD", vec!["agent"]),
            (r"C:\Apps\Cursor.exe", vec![]),
            ("/usr/local/bin/cursor", vec![]),
            ("/tools/cursor-agent", vec!["agent"]),
        ] {
            let candidate = ResolvedCandidate {
                executable_path: path.into(),
                args_prefix: args.iter().map(|arg| arg.to_string()).collect(),
                ..Default::default()
            };
            let probe = super::super::cursor_local_probe::probe_cursor_local(
                Some(&candidate),
                Some(Rc::new(|_, _, _| panic!("unexpected launch"))),
                &EnvMap::new(),
                None,
            )
            .await;
            assert_eq!(probe["installation"], "not-found");
            let options = AcpAdapterOptions::new(
                json!({"executablePath": path, "argsPrefix": args}),
                "/workspace",
                CURSOR_RUNTIME_DESCRIPTOR.clone(),
            );
            assert!(cursor_acp_adapter(options).is_err());
        }
    });
}
