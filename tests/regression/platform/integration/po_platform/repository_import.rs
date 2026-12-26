use super::*;
use core::prelude::v1::test;

fn entries(parent: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(parent)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn cloning_keeps_the_destination_private_and_publishes_only_the_complete_directory() {
    let parent = tempfile::tempdir().unwrap();
    let repository = parse("https://github.com/owner/repository.git").unwrap();
    let target = parent.path().join("repository");
    let result = clone_into_with(
        parent.path(),
        &repository,
        &AtomicBool::new(false),
        |staging, url, _| {
            assert!(!target.exists());
            assert_eq!(url, "https://github.com/owner/repository.git");
            assert_eq!(staging.parent(), Some(parent.path()));
            assert!(
                staging
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(".puppyone-import-repository-")
            );
            std::fs::write(staging.join("README.md"), b"hello\n").unwrap();
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(result, target);
    assert_eq!(std::fs::read(target.join("README.md")).unwrap(), b"hello\n");
    assert_eq!(entries(parent.path()), ["repository"]);
}

#[test]
fn cancellation_before_or_after_clone_cleans_only_its_own_staging_directory() {
    let parent = tempfile::tempdir().unwrap();
    std::fs::write(parent.path().join("keep.txt"), "keep").unwrap();
    let repository = parse("https://github.com/owner/repository.git").unwrap();
    let cancel = AtomicBool::new(false);
    let result = clone_into_with(parent.path(), &repository, &cancel, |staging, _, cancel| {
        std::fs::write(staging.join("partial"), "partial").unwrap();
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    });
    assert_eq!(result.unwrap_err(), "Repository cloning was cancelled.");
    assert_eq!(entries(parent.path()), ["keep.txt"]);
    let result = clone_into_with(parent.path(), &repository, &cancel, |_, _, _| {
        panic!("cancelled import started cloning")
    });
    assert_eq!(result.unwrap_err(), "Repository cloning was cancelled.");
    assert_eq!(entries(parent.path()), ["keep.txt"]);
    assert_eq!(
        std::fs::read_to_string(parent.path().join("keep.txt")).unwrap(),
        "keep"
    );
}

#[test]
fn controlled_cancellation_after_materialization_cleans_staging_without_publishing() {
    let parent = tempfile::tempdir().unwrap();
    std::fs::write(parent.path().join("keep.txt"), "keep").unwrap();
    let repository = parse("https://github.com/owner/repository.git").unwrap();
    let cancelled = std::sync::Arc::new(AtomicBool::new(false));
    let (publication, _) = Publication::new(cancelled.clone());
    let result = clone_into_using(
        parent.path(),
        &repository,
        &cancelled,
        |staging, _, _| {
            std::fs::write(staging.join("complete.md"), "complete").unwrap();
            assert!(publication.cancel());
            Ok(())
        },
        Some(&publication),
    );
    assert!(result.is_err());
    assert_eq!(entries(parent.path()), ["keep.txt"]);
}

#[test]
fn a_destination_created_during_clone_is_preserved_even_when_empty() {
    for empty in [true, false] {
        let parent = tempfile::tempdir().unwrap();
        let repository = parse("https://github.com/owner/repository.git").unwrap();
        let target = parent.path().join("repository");
        let result = clone_into_with(
            parent.path(),
            &repository,
            &AtomicBool::new(false),
            |staging, _, _| {
                std::fs::write(staging.join("README.md"), "cloned").unwrap();
                std::fs::create_dir(&target).unwrap();
                if !empty {
                    std::fs::write(target.join("keep.txt"), "keep").unwrap();
                }
                Ok(())
            },
        );
        assert!(result.unwrap_err().contains("already exists"));
        assert_eq!(entries(parent.path()), ["repository"]);
        assert!(!target.join("README.md").exists());
        if empty {
            assert!(entries(&target).is_empty());
        } else {
            assert_eq!(
                std::fs::read_to_string(target.join("keep.txt")).unwrap(),
                "keep"
            );
        }
    }
}

#[test]
fn clone_failures_keep_provider_authentication_advice_and_bound_other_diagnostics() {
    for (provider, url) in [
        ("GitHub", "https://github.com/o/repository.git"),
        ("GitLab", "https://gitlab.com/o/repository.git"),
    ] {
        for failure in [
            "authentication failed",
            "could not read Username",
            "Permission denied (publickey)",
            "terminal prompts disabled",
        ] {
            let parent = tempfile::tempdir().unwrap();
            std::fs::write(parent.path().join("keep.txt"), "keep").unwrap();
            let repository = parse(url).unwrap();
            let error = clone_into_with(
                parent.path(),
                &repository,
                &AtomicBool::new(false),
                |staging, _, _| {
                    std::fs::write(staging.join("partial"), "partial").unwrap();
                    Err(format!("progress\nfatal: {failure}"))
                },
            )
            .unwrap_err();
            assert_eq!(
                error,
                format!(
                    "{provider} authentication failed. Use an SSH URL with a configured key or sign in with your Git credential helper."
                )
            );
            assert_eq!(entries(parent.path()), ["keep.txt"]);
        }
    }
    let parent = tempfile::tempdir().unwrap();
    let repository = parse("https://github.com/o/repository.git").unwrap();
    for (diagnostic, expected) in [
        (
            "progress\nfatal: repository not found\n".into(),
            "fatal: repository not found".into(),
        ),
        (format!("progress\n{}", "错".repeat(301)), "错".repeat(300)),
    ] {
        let error = clone_into_with(
            parent.path(),
            &repository,
            &AtomicBool::new(false),
            |_, _, _| Err(diagnostic),
        )
        .unwrap_err();
        assert_eq!(error, expected);
        assert!(entries(parent.path()).is_empty());
    }
}

#[test]
fn repository_url_validation_matches_152_frozen_ts_outcomes() {
    let oracle: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../fixtures/repository-url-oracle.json"
    )))
    .unwrap();
    let cases = oracle["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 152);
    let key = |p: Provider| match p {
        Provider::GitHub => "github",
        Provider::GitLab => "gitlab",
    };
    for case in cases {
        let value = case["value"].as_str().unwrap();
        assert_eq!(
            detect(value).map(key),
            case["detected"].as_str(),
            "provider: {value:?}"
        );
        let actual = parse(value).map(|r| {
            serde_json::json!({
                "url": r.url, "provider":key(r.provider), "owner":r.namespace,
                "namespace":r.namespace, "name":r.name
            })
        });
        assert_eq!(
            actual.as_ref(),
            (!case["expected"].is_null()).then_some(&case["expected"]),
            "URL: {value:?}"
        );
        for provider in [Provider::GitHub, Provider::GitLab] {
            let expected = actual.as_ref().filter(|r| r["provider"] == key(provider));
            assert_eq!(
                parse_for(value, provider).is_some(),
                expected.is_some(),
                "selected {provider:?}: {value:?}"
            );
        }
    }
    for case in oracle["projectNames"].as_array().unwrap() {
        assert_eq!(
            super::super::templates::require_project_name(case["value"].as_str().unwrap()).ok(),
            case["expected"].as_str(),
            "{case}"
        );
    }
}

#[test]
fn repository_urls_follow_the_product_rules() {
    let ok = |url: &str, name: &str, provider: Provider| {
        let repo = parse(url).unwrap_or_else(|| panic!("{url}"));
        assert_eq!(
            (repo.name.as_str(), repo.provider),
            (name, provider),
            "{url}"
        );
    };
    ok(
        "https://github.com/puppyone-ai/puppyone",
        "puppyone",
        Provider::GitHub,
    );
    ok(
        "https://github.com/puppyone-ai/puppyone.git",
        "puppyone",
        Provider::GitHub,
    );
    ok("git@github.com:owner/repo.git", "repo", Provider::GitHub);
    ok(
        "ssh://git@gitlab.com/group/sub/project.git",
        "project",
        Provider::GitLab,
    );
    ok(
        "https://gitlab.com/group/sub/project",
        "project",
        Provider::GitLab,
    );
    for bad in [
        "http://github.com/a/b",
        "https://user:pw@github.com/a/b",
        "https://github.com:444/a/b",
        "https://github.com/a/b?x=1",
        "https://github.com/a/b/c",
        "https://example.com/a/b",
        "https://github.com/a/..",
        "-c core.sshCommand=x",
        "file:///tmp/repo",
    ] {
        assert!(parse(bad).is_none(), "{bad}");
    }
    assert_eq!(detect("  https://GitLab.com/x"), Some(Provider::GitLab));
}

#[test]
fn a_clone_lands_in_place_and_never_replaces_an_existing_folder() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source");
    std::fs::create_dir(&source).unwrap();
    let git = |dir: &Path, args: &[&str]| {
        std::process::Command::new(crate::platform::git::git_executable())
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap()
    };
    git(&source, &["init", "-q", "-b", "main"]);
    git(&source, &["config", "user.email", "t@example.com"]);
    git(&source, &["config", "user.name", "T"]);
    std::fs::write(source.join("a.md"), "a").unwrap();
    git(&source, &["add", "a.md"]);
    git(&source, &["commit", "-q", "-m", "a"]);
    let parent = temp.path().join("projects");
    std::fs::create_dir(&parent).unwrap();
    let repository = Repository {
        url: source.display().to_string(),
        provider: Provider::GitHub,
        name: "notes".into(),
        namespace: "fixture".into(),
    };
    let (publication, _) = Publication::new(std::sync::Arc::new(AtomicBool::new(false)));
    let cloned = clone_with_publication(&parent, &repository, &publication).unwrap();
    assert!(!publication.publishing());
    assert!(cloned.join("a.md").exists());
    assert!(clone_into(&parent, &repository, &AtomicBool::new(false)).is_err());
    // No staging folder is left behind.
    let leftovers: Vec<_> = std::fs::read_dir(&parent)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(".puppyone-import")
        })
        .collect();
    assert!(leftovers.is_empty());
}
