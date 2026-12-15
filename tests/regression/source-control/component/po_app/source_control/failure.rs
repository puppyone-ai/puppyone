use super::*;
use core::prelude::v1::test;

// Use the production dialog and its pointer listeners. With no workspace
// attached, SourceControl records dispatch without starting a Git process.
struct FailureSurface(Entity<SourceControl>);
impl Render for FailureSurface {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0.update(cx, |view, cx| view.failure_dialog(cx))
    }
}
fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}
#[gpui::test]
fn a_rejected_push_renders_primary_pull_and_dispatches_it_once(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (surface, cx) = cx
        .add_window_view(|window, cx| FailureSurface(cx.new(|cx| SourceControl::new(window, cx))));
    let view = surface.read_with(cx, |surface, _| surface.0.clone());
    let dismissed = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = dismissed.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, _: &super::super::SourceControlEvent, _| {
            count.set(count.get() + 1);
        })
    });
    view.update(cx, |view, _| {
        let failure = Failure::new("push", "! [rejected] main -> main (fetch first)", None);
        assert_eq!(failure.action_variant(), ButtonVariant::Solid);
        view.failure = Some(failure);
    });
    draw(cx);
    assert!(cx.debug_bounds("git-error-close").is_none());
    let pull = cx
        .debug_bounds("git-error-pull")
        .expect("Pull action is visible");
    cx.simulate_click(pull.center(), Modifiers::default());
    draw(cx);
    view.read_with(cx, |view, _| {
        assert!(!view.has_failure());
        assert_eq!(view.running, Some("pull"));
        assert!(view.queued_operation.is_none());
    });
    assert_eq!(dismissed.get(), 1);
    assert!(cx.debug_bounds("git-error-pull").is_none());
    cx.simulate_click(pull.center(), Modifiers::default());
    view.read_with(cx, |view, _| assert!(view.queued_operation.is_none()));
    assert_eq!(dismissed.get(), 1);
}

#[gpui::test]
fn a_pull_conflict_renders_neutral_close_without_dispatching_an_operation(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (surface, cx) = cx
        .add_window_view(|window, cx| FailureSurface(cx.new(|cx| SourceControl::new(window, cx))));
    let view = surface.read_with(cx, |surface, _| surface.0.clone());
    view.update(cx, |view, _| {
        let failure = Failure::new(
            "pull",
            "CONFLICT (content): Merge conflict in shared.md\nerror: could not apply abc123",
            None,
        );
        assert_eq!(failure.code, Code::PullConflict);
        assert_eq!(failure.action_variant(), ButtonVariant::Secondary);
        assert!(failure.message().contains("Resolve the conflicted files"));
        view.failure = Some(failure);
    });
    draw(cx);
    assert!(cx.debug_bounds("git-error-pull").is_none());
    let close = cx
        .debug_bounds("git-error-close")
        .expect("Close action is visible");
    cx.simulate_click(close.center(), Modifiers::default());
    draw(cx);
    view.read_with(cx, |view, _| {
        assert!(!view.has_failure());
        assert!(view.running.is_none());
        assert!(!view.busy);
        assert!(view.queued_operation.is_none());
    });
}

/// `gitOperationErrorDialog.test.tsx` and `classifyGitOperationError`.
#[test]
fn failures_are_classified_like_the_product() {
    let kind = |error: &str, operation| classify(error, operation);
    assert_eq!(
        kind(
            "CONFLICT (content): Merge conflict in shared.md\nerror: could not apply abc123",
            "pull"
        ),
        (Code::PullConflict, None)
    );
    assert_eq!(
        kind(
            "Unable to pull changes: fatal: Not possible to fast-forward, aborting.",
            "pull"
        ),
        (Code::PullDiverged, None)
    );
    assert_eq!(
        kind(
            "Unable to pull changes: fatal: unable to access 'x'",
            "pull"
        ),
        (Code::Pull, Some("fatal: unable to access 'x'".into()))
    );
    let rejected =
        " ! [rejected]        main -> main (fetch first)\nerror: failed to push some refs";
    for operation in ["push", "publish"] {
        assert_eq!(
            kind(&format!("Unable to push changes: {rejected}"), operation),
            (Code::PushRejected, None)
        );
    }
    assert_eq!(
        kind(
            "Unable to push changes: no Git remote is configured.",
            "push"
        ),
        (Code::Push, Some("no Git remote is configured.".into()))
    );
    assert_eq!(
        kind("nothing to commit, working tree clean", "commit").0,
        Code::Commit
    );
    // "Conflicts" is not the word "conflict"; other operations are generic.
    assert_eq!(kind("Conflicts ahead", "pull").0, Code::Pull);
    assert_eq!(
        kind("Error: Command failed: git -C /x add\nfatal: bad", "stage"),
        (Code::Generic, Some("fatal: bad".into()))
    );
    assert_eq!(kind("", "init"), (Code::Init, None));
}
#[test]
fn the_prompt_carries_the_summary_and_the_raw_output() {
    let failure = Failure::new(
        "push",
        "Unable to push changes: ! [rejected] main -> main (fetch first)",
        Some("/workspace".into()),
    );
    assert!(failure.recommends_pull());
    let prompt = failure.prompt();
    assert!(prompt.starts_with(tr("source-control.prompt.intro")));
    assert!(prompt.contains("Operation: push"));
    assert!(prompt.contains("Workspace: /workspace"));
    assert!(prompt.contains(&failure.message()));
    assert!(prompt.contains("```text\nUnable to push changes: ! [rejected]"));
    assert!(prompt.ends_with(tr("source-control.prompt.request")));
    let quiet = Failure::new("commit", "  ", None);
    assert!(!quiet.recommends_pull() && quiet.raw.is_none());
    assert_eq!(quiet.message(), tr("source-control.error.commit"));
    assert!(quiet.prompt().contains(tr("source-control.prompt.unknown")));
}
