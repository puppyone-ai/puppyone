use super::*;
use core::prelude::v1::test;

/// The profile allows writing only the folder, temporaries, caches and
/// an Agent's own state, and denies the credentials last, so they win.
#[test]
fn the_folder_sandbox_writes_only_where_it_may_and_never_reads_credentials() {
    let home = Path::new("/Users/someone");
    let profile = seatbelt_profile(
        Path::new("/work/folder"),
        home,
        &[PathBuf::from(
            "/Users/someone/Library/Application Support/PuppyOne GPUI",
        )],
        &[PathBuf::from("/Users/someone/.codex")],
        &[PathBuf::from("/tmp")],
    )
    .unwrap();
    let allow = profile.find("(allow file-write*").unwrap();
    let deny = profile.find("(deny file-read* file-write*").unwrap();
    assert!(allow < deny);
    assert!(profile[allow..deny].contains("\"/work/folder\""));
    assert!(profile[allow..deny].contains("\"/Users/someone/.codex\""));
    assert!(profile[deny..].contains("\"/Users/someone/.ssh\""));
    assert!(profile[deny..].contains("PuppyOne GPUI"));
    assert!(profile.contains("com.apple.SecurityServer"));
    assert!(seatbelt_profile(Path::new("/a\nb"), home, &[], &[], &[]).is_err());
    let args = bubblewrap_args(Path::new("/work/folder"), home, &[], &[]);
    assert_eq!(&args[..3], ["--ro-bind", "/", "/"]);
    assert_eq!(args.last().map(String::as_str), Some("/work/folder"));
    // No sandbox: nothing runs.
    let none = FolderSandbox {
        mechanism: None,
        home: home.into(),
        app_data: vec![],
        search_path: String::new(),
        temp: vec![],
    };
    assert_eq!(
        none.prepare(Path::new("/work/folder"), &Run::Shell),
        Err("sandbox_unavailable")
    );
}

/// `bubblewrapArgs`: everything read-only but the folder, the caches and
/// the Agent's own state, which are bound writable; credentials are
/// hidden (a folder under an empty tmpfs, a file under /dev/null); the
/// program follows "--" and starts in the folder. Each Agent's state is
/// known; a shell has none.
#[test]
fn bubblewrap_binds_the_folder_writable_and_hides_credentials() {
    let temp = tempfile::tempdir().unwrap();
    let home = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    for dir in [".ssh", ".cache", ".codex", "Notes"] {
        std::fs::create_dir_all(home.join(dir)).unwrap();
    }
    std::fs::write(home.join(".netrc"), "machine x").unwrap();
    let root = home.join("Notes");
    let args = bubblewrap_args(&root, &home, &[], &[home.join(".codex")]);
    assert_eq!(&args[..4], ["--ro-bind", "/", "/", "--dev"]);
    let pairs = args.join(" ");
    let at = |p: &str| home.join(p).to_string_lossy().into_owned();
    for expected in [
        format!("--bind {0} {0}", at("Notes")),
        format!("--bind {0} {0}", at(".cache")),
        format!("--bind {0} {0}", at(".codex")),
        format!("--tmpfs {}", at(".ssh")),
        format!("--ro-bind /dev/null {}", at(".netrc")),
    ] {
        assert!(pairs.contains(&expected), "{expected} in {pairs}");
    }
    assert_eq!(args[args.len() - 2], "--chdir");
    let sandbox = FolderSandbox {
        mechanism: Some(Mechanism::Bubblewrap(PathBuf::from("/usr/bin/bwrap"))),
        home: home.clone(),
        app_data: vec![],
        search_path: "/usr/bin:/bin".into(),
        temp: vec![],
    };
    let prepared = sandbox.prepare(&root, &Run::Shell).unwrap();
    assert_eq!(prepared.program, Path::new("/usr/bin/bwrap"));
    let dash = prepared.args.iter().position(|a| a == "--").unwrap();
    assert!(prepared.args.len() > dash + 1);
    assert!(prepared.env.iter().any(|(k, v)| k == "HISTFILE"
        && v.ends_with(&format!("puppyone-host-{}.history", std::process::id()))));
    assert!(agent_state_paths("shell").is_empty());
}

/// A cloud computer has no sandbox but itself: its owner signs an Agent in
/// there, with none of the Host's environment, and runs nothing else.
#[test]
fn a_cloud_computers_owner_only_signs_agents_in() {
    crate::workspace::hosts::testing::install_fixture_providers();
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().to_path_buf();
    for program in ["codex", "pi"] {
        std::fs::write(dir.join(program), "").unwrap();
    }
    let owner = OwnerSignIn {
        search_dirs: vec!["/nowhere".into(), dir.clone()],
    };
    let prepared = owner.prepare(&dir, &Run::SignIn("codex".into())).unwrap();
    assert_eq!(prepared.program, dir.join("codex"));
    assert_eq!(prepared.args, ["login", "--device-auth"]);
    let names: Vec<&str> = prepared.env.iter().map(|(k, _)| k.as_str()).collect();
    assert!(
        names.contains(&"PATH") && names.contains(&"HOME"),
        "{names:?}"
    );
    assert!(
        !names.iter().any(|name| name.starts_with("CARGO")),
        "{names:?}"
    );
    for unknown in ["pi", "missing"] {
        let run = Run::SignIn(unknown.into());
        assert_eq!(owner.prepare(&dir, &run), Err("launcher_unavailable"));
    }
    for run in [
        Run::Shell,
        Run::Command("id".into()),
        Run::Agent("codex".into()),
    ] {
        assert_eq!(owner.prepare(&dir, &run), Err("sandbox_unavailable"));
    }
}

/// A person at another computer signs this computer's Agent in: the
/// Agent's own sign-in that needs no browser here, in the folder's
/// sandbox with the Agent's own state writable (where it keeps what it
/// signs in with). An Agent without such a sign-in is not started.
#[test]
fn an_agent_signs_in_for_another_computer_in_its_sandbox() {
    crate::workspace::hosts::testing::install_fixture_providers();
    let temp = tempfile::tempdir().unwrap();
    let home = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let bin = home.join("bin");
    for dir in [".codex", "Notes", "bin"] {
        std::fs::create_dir_all(home.join(dir)).unwrap();
    }
    for program in ["codex", "pi"] {
        std::fs::write(bin.join(program), "#!/bin/sh\n").unwrap();
    }
    let root = home.join("Notes");
    let sandbox = FolderSandbox {
        mechanism: Some(Mechanism::Bubblewrap(PathBuf::from("/usr/bin/bwrap"))),
        home: home.clone(),
        app_data: vec![],
        search_path: bin.to_string_lossy().into_owned(),
        temp: vec![],
    };
    let prepared = sandbox
        .prepare(&root, &Run::SignIn("codex".into()))
        .unwrap();
    let dash = prepared.args.iter().position(|a| a == "--").unwrap();
    assert_eq!(
        &prepared.args[dash + 1..],
        [
            bin.join("codex").to_string_lossy().into_owned(),
            "login".into(),
            "--device-auth".into(),
        ]
    );
    let state = home.join(".codex").to_string_lossy().into_owned();
    assert!(
        prepared.args[..dash]
            .join(" ")
            .contains(&format!("--bind {state} {state}")),
        "{:?}",
        prepared.args
    );
    assert_eq!(
        sandbox.prepare(&root, &Run::SignIn("pi".into())),
        Err("launcher_unavailable")
    );
}
