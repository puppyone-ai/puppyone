use super::*;
use core::prelude::v1::test;
#[test]
fn remote_labels_and_masking() {
    assert_eq!(remote_kind_label(Some("git@github.com:a/b.git")), "GitHub");
    assert_eq!(remote_kind_label(Some("me@host:repo.git")), "SSH");
    assert_eq!(remote_kind_label(None), "git");
    assert_eq!(remote_kind_label(Some("a b@host:repo.git")), "git");
    assert_eq!(remote_kind_label(Some("ssh://me@host:22/repo.git")), "git");
    assert_eq!(
        mask_remote_url("https://user:token@example.com/a.git"),
        "https://••••:••••@example.com/a.git"
    );
    assert_eq!(
        mask_remote_url("git@github.com:a/b.git"),
        "git@github.com:a/b.git"
    );
}
#[test]
fn puppyone_remotes_follow_the_product_parser() {
    let yes = [
        "https://git.puppyone.ai/git/p7k2m9x4.git",
        "http://localhost:8080/git/proj_1/scopes/main-scope.git",
        "https://git.puppyone.ai/git/ap/0123456789abcdef.git",
    ];
    for url in yes {
        assert!(is_puppyone_remote(Some(url)), "{url}");
    }
    let no = [
        "https://user:token@git.puppyone.ai/git/p7k2m9x4.git",
        "https://git.puppyone.ai/git/p7k2m9x4.git?x=1",
        "https://git.puppyone.ai/git/_bad.git",
        "https://git.puppyone.ai/git/a/b.git",
        "https://git.puppyone.ai/git/ap/a/b.git",
        "ssh://git.puppyone.ai/git/p7k2m9x4.git",
        "git@github.com:puppyone/desktop.git",
        "not a url",
    ];
    for url in no {
        assert!(!is_puppyone_remote(Some(url)), "{url}");
    }
    assert!(!is_puppyone_remote(None));
}
/// `cloudRepositoryContextResolver.test.ts`: classification, the fetch
/// and push pair, conflicts and masked access keys.
#[test]
fn the_puppyone_remote_is_one_target_or_none() {
    let project = parse_puppyone_remote(Some("https://cloud.example/git/project-1.git")).unwrap();
    assert_eq!(
        (
            project.kind,
            project.host.as_str(),
            project.display_id.as_str()
        ),
        (PuppyoneRemoteKind::Project, "cloud.example", "project-1")
    );
    let scope = parse_puppyone_remote(Some(
        "http://localhost:8080/git/project-1/scopes/scope-docs.git",
    ))
    .unwrap();
    assert_eq!(
        (scope.kind, scope.host.as_str(), scope.display_id.as_str()),
        (
            PuppyoneRemoteKind::Scope,
            "localhost:8080",
            "project-1/scope-docs"
        )
    );
    let access = parse_puppyone_remote(Some(
        "https://cloud.example/git/ap/pwg_secret-value-1234567890.git",
    ))
    .unwrap();
    assert_eq!(
        (access.kind, access.display_id.as_str()),
        (PuppyoneRemoteKind::AccessPoint, "pwg_…7890")
    );
    assert!(
        parse_puppyone_remote(Some(
            "https://cloud.example/git/project-1/scopes/scope%2Fchild.git"
        ))
        .is_none()
    );
    let remote = |name: &str, fetch: &str, push: &str| Remote {
        name: name.into(),
        fetch_url: Some(fetch.into()),
        push_url: Some(push.into()),
        branches: 0,
    };
    let one = "https://cloud.example/git/project-1.git";
    let other = "https://cloud.example/git/project-2.git";
    let github = "https://github.com/acme/desktop.git";
    let remotes = [
        remote("github", github, github),
        remote("puppyone", one, one),
    ];
    let (found, url, info) = puppyone_remote(&remotes).unwrap();
    assert_eq!(
        (found.name.as_str(), url, info.kind),
        ("puppyone", one, PuppyoneRemoteKind::Project)
    );
    // The same target under two names is still one target.
    assert!(puppyone_remote(&[remote("a", one, one), remote("b", one, one)]).is_some());
    assert!(puppyone_remote(&[remote("puppyone", one, other)]).is_none());
    assert!(puppyone_remote(&[remote("puppyone", one, github)]).is_none());
    assert!(puppyone_remote(&[remote("a", one, one), remote("b", other, other)]).is_none());
    assert!(puppyone_remote(&[remote("github", github, github)]).is_none());
}
