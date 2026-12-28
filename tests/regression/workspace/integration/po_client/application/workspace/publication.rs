use super::*;

fn git(root: &Path, args: &[&str]) {
    assert!(
        std::process::Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn a_review_only_detaches_the_same_checkout_and_exact_remotes() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let root = dir.path();
    for path in [root, other.path()] {
        git(path, &["init"]);
        assert_eq!(ReviewedLink::read(path), None);
        git(
            path,
            &[
                "remote",
                "add",
                "puppyone",
                "http://api.puppyone.ai/git/project-1.git",
            ],
        );
    }
    let review = ReviewedLink::read(root).unwrap();
    assert!(!format!("{review:?}").contains("api.puppyone"));
    assert_eq!(
        review.disconnect(other.path()).unwrap_err().code,
        Code::RemoteConflict
    );
    assert!(ReviewedLink::read(other.path()).is_some());
    git(
        root,
        &["remote", "add", "origin", "https://example.test/repo.git"],
    );
    assert_eq!(
        review.disconnect(root).unwrap_err().code,
        Code::RemoteConflict
    );
    ReviewedLink::read(root).unwrap().disconnect(root).unwrap();
    assert_eq!(ReviewedLink::read(root), None);
    assert_eq!(git::reviewed_remotes(root)[0].0, "origin");
}
