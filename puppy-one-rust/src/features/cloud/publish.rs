//! `useCloudInitialization` + `useCloudPublishHeaderStatus`: the first
//! publication of the open checkout, one per window. The coordinator runs on
//! a worker (Git, keychain and Cloud are blocking); its stages and outcome
//! come back here. The run outlives its dialog: the Header states it and
//! reopens the same view.
use crate::cloud::publication::{
    Action, Coordinator, Outcome, Request, Stage,
    api::{self, CloudOps, Organization},
    git,
    transfer::Transfer,
    vault,
};
use gpui::*;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Organizations {
    Idle,
    Loading,
    Ready(Vec<Organization>),
    Failed,
}
/// `CloudPublishHeaderStatus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderStatus {
    Running,
    /// Published this session (shown briefly).
    Completed,
    /// Stopped before it finished; Retry continues it.
    Paused,
    /// Stopped while discarding.
    DiscardPaused,
    /// Stopped without a way to continue by retrying.
    Attention,
}

/// `formatCloudPublishTransfer`: "45% · 12.3 MB · 1.1 MB/s", leaving out
/// what Git has not measured yet, and the rate once the send is done. No
/// total and no time left: Git does not know the total until it finishes.
pub fn format_transfer(transfer: &Transfer) -> String {
    use crate::localization::format_percent;
    let mut parts = vec![format_percent(f64::from(transfer.percent) / 100.)];
    if let Some(sent) = transfer.sent_bytes {
        parts.push(transfer_bytes(sent, false));
    }
    if let Some(rate) = transfer.bytes_per_second.filter(|_| transfer.percent < 100) {
        parts.push(transfer_bytes(rate, true));
    }
    parts.join(" · ")
}

/// `formatTransferBytes`: decimal units, as network speeds are quoted, in
/// the locale's short unit names.
fn transfer_bytes(bytes: u64, per_second: bool) -> String {
    let code = crate::localization::current_code();
    let (unit, scale) = [(3, 1e9), (2, 1e6), (1, 1e3)]
        .into_iter()
        .find(|(_, scale)| bytes as f64 >= *scale)
        .unwrap_or((0, 1.));
    let amount = bytes as f64 / scale;
    let fraction = if unit == 0 || amount >= 100. { 0 } else { 1 };
    let number = crate::localization::format_decimal_in(&code, amount, fraction);
    let names: [&str; 4] = match code.as_str() {
        "fr" => ["octet", "ko", "Mo", "Go"],
        "de" => ["Byte", "kB", "MB", "GB"],
        "es" => ["B", "kB", "MB", "GB"],
        _ => ["byte", "kB", "MB", "GB"],
    };
    let space = if code == "en" { " " } else { "\u{a0}" };
    let suffix = if per_second { "/s" } else { "" };
    format!("{number}{space}{}{suffix}", names[unit])
}

/// How a run of this session ended, until the person has seen it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    Published,
    Failed,
}
/// `CLOUD_PUBLISH_COMPLETED_VISIBLE_MS`: long enough to notice after looking
/// back at the window, short enough not to linger.
pub const COMPLETED_VISIBLE: std::time::Duration = std::time::Duration::from_millis(8000);

/// Builds the coordinator for an account (tests replace it).
pub type Factory = Arc<
    dyn Fn(Arc<crate::cloud::auth::Broker>, crate::cloud::auth::model::Binding) -> Coordinator
        + Send
        + Sync,
>;
struct FactoryOverride(Factory);
impl Global for FactoryOverride {}
#[cfg(test)]
pub fn install_factory(factory: Factory, cx: &mut App) {
    cx.set_global(FactoryOverride(factory));
}
fn coordinator(cx: &App) -> Option<Coordinator> {
    let (broker, binding) = crate::features::cloud::account::broker_and_binding(cx)?;
    if let Some(factory) = cx.try_global::<FactoryOverride>() {
        return Some((factory.0)(broker, binding));
    }
    let hosted = binding.environment.hosted_git_origin();
    Some(Coordinator {
        git: Arc::new(git::Cli { helper: None }),
        cloud: Arc::new(api::Http {
            broker,
            binding,
            hosted_git_origin: hosted,
        }),
        vault: Arc::new(vault::Keychain),
        lease: Default::default(),
    })
}

/// What a run in flight reports: its step, or how far its upload has got.
enum Running {
    Stage(Stage),
    Transfer(Transfer),
}

pub struct CloudPublish {
    key: Option<String>,
    root: Option<PathBuf>,
    pub organizations: Organizations,
    pub selected: Option<String>,
    /// `publishOrganizationId`: a space chosen before the page opened (a
    /// drop on a team's group, Copy to a team). It is the destination and
    /// is never swapped for another or a default.
    pub target: Option<String>,
    /// The checkout has a commit (`hasHeadCommit`): its history is sent;
    /// otherwise an initial commit is made from the folder.
    pub has_head: bool,
    /// The visible step while a run is in flight.
    pub running: Option<Stage>,
    /// How far the upload has got, while uploading (`progress.transfer`).
    pub transfer: Option<Transfer>,
    /// The saved operation and the last result, when one is pending.
    pub outcome: Option<Outcome>,
    pub reading: bool,
    /// Discard's inline confirmation is open.
    pub confirming_discard: bool,
    /// A run finished with this Project during this session.
    pub published: Option<String>,
    /// The publication dialog shows the run or its ending (`surfaceOpen`).
    pub watching: bool,
    /// How the last run ended, until seen (`outcome !== seen`): seeing it in
    /// the dialog, clicking the Header or, for a success, a short delay
    /// retires it.
    pub ending: Option<Ending>,
    ending_count: u64,
    epoch: u64,
}
impl Default for CloudPublish {
    fn default() -> Self {
        Self {
            key: None,
            root: None,
            organizations: Organizations::Idle,
            selected: None,
            target: None,
            has_head: true,
            running: None,
            transfer: None,
            outcome: None,
            reading: false,
            confirming_discard: false,
            published: None,
            watching: false,
            ending: None,
            ending_count: 0,
            epoch: 0,
        }
    }
}
impl CloudPublish {
    /// The checkout this window shows under the current account; a change
    /// reads the saved operation again.
    pub fn sync(&mut self, root: Option<&Path>, enabled: bool, cx: &mut Context<Self>) {
        let account = crate::features::cloud::account::broker_and_binding(cx)
            .map(|(_, b)| format!("{}\n{}", b.user, b.environment.api()));
        let key = root
            .filter(|_| enabled)
            .zip(account)
            .map(|(root, account)| format!("{}\n{account}", root.display()));
        if key == self.key {
            return;
        }
        // A run in flight keeps its own scope; only its result is dropped.
        self.key = key;
        self.root = root.filter(|_| enabled).map(Path::to_path_buf);
        self.epoch += 1;
        self.running = None;
        self.outcome = None;
        self.organizations = Organizations::Idle;
        self.selected = None;
        self.target = None;
        self.confirming_discard = false;
        // A result belongs to the checkout and account it was for.
        self.published = None;
        self.ending = None;
        if let Some(root) = self.root.clone() {
            self.read_state(cx);
            self.read_head(root, cx);
        }
        cx.notify();
    }
    fn request(&self, action: Action, cx: &App) -> Option<Request> {
        let (_, binding) = crate::features::cloud::account::broker_and_binding(cx)?;
        let root = self.root.clone()?;
        let pending = self.outcome.as_ref().and_then(|o| o.record.as_ref());
        let branch = pending
            .map(|r| r.selected_source_branch.clone())
            .or_else(|| current_branch(&root))
            .unwrap_or_default();
        Some(Request {
            project_name: pending
                .map(|r| r.project_name.clone())
                .unwrap_or_else(|| project_name(&root)),
            organization_id: pending
                .map(|r| r.organization_id.clone())
                .or_else(|| self.selected.clone())
                .unwrap_or_default(),
            root,
            api_base_url: binding.environment.api().to_owned(),
            user_id: binding.user.clone(),
            source_branch: branch,
            operation_id: pending.map(|r| r.operation_id.clone()),
            action,
        })
    }
    /// `getState`: the saved operation of this checkout, if any.
    fn read_state(&mut self, cx: &mut Context<Self>) {
        let (Some(coordinator), Some(request)) =
            (coordinator(cx), self.request(Action::Initialize, cx))
        else {
            return;
        };
        let epoch = self.epoch;
        self.reading = true;
        let task = cx
            .background_executor()
            .spawn(async move { coordinator.state(&request) });
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.epoch != epoch {
                    return;
                }
                s.reading = false;
                s.absorb(outcome);
                cx.notify();
            });
        })
        .detach();
    }
    fn absorb(&mut self, outcome: Outcome) {
        if outcome.ok && outcome.record.is_none() {
            if let Some(project) = outcome.project.clone() {
                self.published = Some(project);
            }
            self.outcome = None;
        } else {
            self.outcome = Some(outcome);
        }
    }
    /// The organizations that may own the new Project; one is chosen
    /// automatically (`organizationStatus`).
    pub fn load_organizations(&mut self, cx: &mut Context<Self>) {
        if !matches!(
            self.organizations,
            Organizations::Idle | Organizations::Failed
        ) {
            return;
        }
        let Some((broker, binding)) = crate::features::cloud::account::broker_and_binding(cx)
        else {
            return;
        };
        let epoch = self.epoch;
        self.organizations = Organizations::Loading;
        let cloud = api::Http {
            broker,
            binding,
            hosted_git_origin: None,
        };
        let task = cx
            .background_executor()
            .spawn(async move { cloud.organizations() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.epoch != epoch {
                    return;
                }
                match result {
                    Ok(list) => {
                        s.selected = match &s.target {
                            // The chosen space, when this account may still
                            // create projects in it; never another.
                            Some(target) => list
                                .iter()
                                .find(|o| &o.id == target && o.can_create_projects == Some(true))
                                .map(|o| o.id.clone()),
                            None if list.len() == 1 => Some(list[0].id.clone()),
                            None => s.selected.clone(),
                        };
                        s.organizations = Organizations::Ready(list);
                    }
                    Err(_) => s.organizations = Organizations::Failed,
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn select(&mut self, organization: String, cx: &mut Context<Self>) {
        if self.target.is_none() {
            self.selected = Some(organization);
            cx.notify();
        }
    }
    /// A destination chosen before the page opened; `None` returns to the
    /// page's own choice. A durable operation keeps its original space.
    pub fn set_target(&mut self, target: Option<String>, cx: &mut Context<Self>) {
        if self.target == target {
            return;
        }
        self.target = target;
        self.selected = None;
        if let Organizations::Ready(list) = &self.organizations {
            self.selected = match &self.target {
                Some(target) => list
                    .iter()
                    .find(|o| &o.id == target && o.can_create_projects == Some(true))
                    .map(|o| o.id.clone()),
                None if list.len() == 1 => Some(list[0].id.clone()),
                None => None,
            };
        }
        cx.notify();
    }
    /// The destination a target names, once the organizations are known:
    /// `Some(None)` when it cannot be used.
    pub fn destination(&self) -> Option<Option<api::Organization>> {
        let target = self.target.as_ref()?;
        match &self.organizations {
            Organizations::Ready(list) => Some(
                list.iter()
                    .find(|o| &o.id == target && o.can_create_projects == Some(true))
                    .cloned(),
            ),
            Organizations::Failed => Some(None),
            _ => None,
        }
    }
    /// Whether the checkout has a commit, read off the main thread.
    fn read_head(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let epoch = self.epoch;
        let task = cx.background_executor().spawn(async move {
            crate::platform::git::command()
                .args(["rev-parse", "--verify", "--quiet", "HEAD"])
                .current_dir(crate::platform::paths::process_cwd(&root))
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        });
        cx.spawn(async move |this, cx| {
            let has_head = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.epoch == epoch && s.has_head != has_head {
                    s.has_head = has_head;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    /// Upload to Cloud / Retry: start or continue from the checkpoint.
    pub fn start(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.running.is_some() {
            return;
        }
        let (Some(coordinator), Some(request)) = (coordinator(cx), self.request(action, cx)) else {
            return;
        };
        self.confirming_discard = false;
        self.running = Some(Stage::Validating);
        cx.notify();
        let epoch = self.epoch;
        // A first publication prepares the folder itself (`useCloudInitialization`):
        // version history, a first snapshot signed by the account, a branch.
        let prepare = matches!(action, Action::Initialize) && request.operation_id.is_none();
        let author = crate::features::cloud::account::snapshot(cx)
            .and_then(|s| s.account)
            .map(|a| a.email);
        let (tx, rx) = async_channel::unbounded::<Result<Running, Outcome>>();
        std::thread::spawn(move || {
            let progress_tx = tx.clone();
            let mut request = request;
            if prepare {
                use crate::cloud::publication::preparation::{Step, prepare};
                let prepared = prepare(&request.root, author.as_deref(), &mut |step| {
                    let _ = progress_tx.send_blocking(Ok(Running::Stage(match step {
                        Step::EnablingVersionControl => Stage::EnablingVersionControl,
                        Step::CreatingSnapshot => Stage::CreatingSnapshot,
                        Step::CreatingBranch => Stage::CreatingBranch,
                    })));
                });
                if let Err(code) = prepared {
                    let error = crate::cloud::publication::PublishError::new(
                        code,
                        "The folder could not be prepared for publishing.",
                        true,
                    );
                    let _ = tx.send_blocking(Err(Outcome {
                        ok: false,
                        state: None,
                        record: None,
                        error: Some(error),
                        project: None,
                    }));
                    return;
                }
                if let Some(branch) = current_branch(&request.root) {
                    request.source_branch = branch;
                }
            }
            let transfer_tx = progress_tx.clone();
            let outcome = coordinator.start_with(
                &request,
                &mut |stage| {
                    let _ = progress_tx.send_blocking(Ok(Running::Stage(stage)));
                },
                &move |transfer| {
                    let _ = transfer_tx.send_blocking(Ok(Running::Transfer(transfer)));
                },
            );
            let _ = tx.send_blocking(Err(outcome));
        });
        cx.spawn(async move |this, cx| {
            while let Ok(message) = rx.recv().await {
                let done = this
                    .update(cx, |s, cx| {
                        if s.epoch != epoch {
                            return true;
                        }
                        match message {
                            Ok(Running::Stage(stage)) => {
                                s.running = Some(stage);
                                if stage != Stage::Uploading {
                                    s.transfer = None;
                                }
                                cx.notify();
                                false
                            }
                            Ok(Running::Transfer(transfer)) => {
                                if s.running == Some(Stage::Uploading) {
                                    s.transfer = Some(transfer);
                                    cx.notify();
                                }
                                false
                            }
                            Err(outcome) => {
                                s.running = None;
                                s.transfer = None;
                                let published = outcome.ok && outcome.record.is_none();
                                s.absorb(outcome);
                                if s.ended(published) {
                                    s.retire_success_later(cx);
                                }
                                cx.notify();
                                true
                            }
                        }
                    })
                    .unwrap_or(true);
                if done {
                    break;
                }
            }
        })
        .detach();
    }
    /// Discard: delete the empty Cloud Project of the pending operation.
    pub fn discard(&mut self, cx: &mut Context<Self>) {
        if self.running.is_some() {
            return;
        }
        let (Some(coordinator), Some(request)) =
            (coordinator(cx), self.request(Action::Initialize, cx))
        else {
            return;
        };
        self.confirming_discard = false;
        self.reading = true;
        let epoch = self.epoch;
        let task = cx
            .background_executor()
            .spawn(async move { coordinator.cleanup(&request) });
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.epoch != epoch {
                    return;
                }
                s.reading = false;
                if outcome.ok && outcome.record.is_none() && outcome.project.is_none() {
                    s.outcome = None;
                } else {
                    s.absorb(outcome);
                }
                cx.notify();
            });
        })
        .detach();
    }
    /// `getCloudPushAction`: what the saved state says continues it.
    pub fn push_action(&self) -> Action {
        use crate::workspace::cloud::publish::Action as A;
        match self.outcome.as_ref().and_then(|o| o.state.as_ref()) {
            Some(s) if s.actions.contains(&A::Reconcile) => Action::Reconcile,
            Some(s) if s.actions.contains(&A::PushLatest) && !s.actions.contains(&A::RetryPush) => {
                Action::PushLatest
            }
            _ => Action::RetryPush,
        }
    }
    /// A run of this session ended: the Header states it unless the dialog
    /// already shows it. `true` when it is a success to retire after
    /// [`COMPLETED_VISIBLE`].
    pub fn ended(&mut self, published: bool) -> bool {
        self.ending_count += 1;
        self.ending = (!self.watching).then_some(if published {
            Ending::Published
        } else {
            Ending::Failed
        });
        self.ending == Some(Ending::Published)
    }
    fn retire_success_later(&self, cx: &mut Context<Self>) {
        let count = self.ending_count;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COMPLETED_VISIBLE).await;
            let _ = this.update(cx, |s, cx| {
                if s.ending_count == count && s.ending == Some(Ending::Published) {
                    s.ending = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    /// The dialog that shows the run opened or closed; showing an ending
    /// there is seeing it.
    pub fn set_watching(&mut self, watching: bool, cx: &mut Context<Self>) {
        if watching {
            self.ending = None;
        }
        if self.watching != watching {
            self.watching = watching;
            cx.notify();
        }
    }
    /// The person looked at the Header's ending (`acknowledge`).
    pub fn acknowledge(&mut self) {
        self.ending = None;
    }
    /// `useCloudPublishHeaderStatus`: what the Header shows. A running send
    /// always, wherever the person looks; otherwise nothing while the dialog
    /// shows the run; a fresh ending until it is seen; then the unfinished
    /// publication it left, for as long as it stays unfinished.
    pub fn header_mark(&self) -> Option<HeaderStatus> {
        if self.running.is_some() {
            return Some(HeaderStatus::Running);
        }
        if self.watching {
            return None;
        }
        match self.ending {
            Some(Ending::Published) => Some(HeaderStatus::Completed),
            Some(Ending::Failed) => Some(HeaderStatus::Attention),
            None => self
                .header_status()
                .filter(|s| *s != HeaderStatus::Completed),
        }
    }
    /// Where this checkout's publication stands: running, its saved
    /// unfinished state, or published this session.
    pub fn header_status(&self) -> Option<HeaderStatus> {
        use crate::workspace::cloud::publish::{Action as A, Cleanup};
        if self.running.is_some() {
            return Some(HeaderStatus::Running);
        }
        if let Some(outcome) = &self.outcome
            && outcome.record.is_some()
        {
            let state = outcome.state.as_ref();
            if state.is_some_and(|s| !matches!(s.cleanup, Cleanup::None | Cleanup::Completed)) {
                return Some(HeaderStatus::DiscardPaused);
            }
            let retryable = state.is_some_and(|s| {
                s.actions
                    .iter()
                    .any(|a| matches!(a, A::RetryPush | A::PushLatest | A::Reconcile))
            }) || outcome.error.as_ref().is_some_and(|e| e.retryable);
            return Some(if retryable {
                HeaderStatus::Paused
            } else {
                HeaderStatus::Attention
            });
        }
        self.published.as_ref().map(|_| HeaderStatus::Completed)
    }
}

fn project_name(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Project".into())
}
fn current_branch(root: &Path) -> Option<String> {
    use git::GitOps as _;
    git::Cli { helper: None }.status(root).ok()?.branch
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use core::prelude::v1::test;
    use std::sync::Arc;

    fn organizations(list: serde_json::Value) -> crate::cloud::auth::Responder {
        Arc::new(move |request| {
            assert_eq!(request.path, "/organizations/");
            Ok(serde_json::json!({"code": 0, "data": list.clone()}))
        })
    }
    fn settle(
        cx: &mut gpui::TestAppContext,
        mut done: impl FnMut(&mut gpui::TestAppContext) -> bool,
    ) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        loop {
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            assert!(std::time::Instant::now() < deadline, "did not settle");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    fn signed_in(cx: &mut gpui::TestAppContext, list: serde_json::Value) -> Entity<CloudPublish> {
        cx.executor().allow_parking();
        let (broker, browser) = crate::cloud::auth::responding_account_fixture(organizations(list));
        cx.update(|cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
        settle(cx, |cx| {
            cx.update(|cx| crate::features::cloud::account::has_account(cx))
        });
        cx.new(|_| CloudPublish::default())
    }
    fn ready(cx: &mut gpui::TestAppContext, publish: &Entity<CloudPublish>) {
        publish.update(cx, |p, cx| p.load_organizations(cx));
        settle(cx, |cx| {
            publish.read_with(cx, |p, _| {
                matches!(p.organizations, Organizations::Ready(_))
            })
        });
    }

    /// `useCloudOrganizationData`: several organizations need an explicit
    /// choice and nothing is remembered from before; a single one is the
    /// choice; a destination chosen before the page opened is kept only if
    /// the account may still create projects there, never swapped.
    #[gpui::test]
    fn a_publication_asks_which_organization_unless_there_is_only_one(
        cx: &mut gpui::TestAppContext,
    ) {
        let two = serde_json::json!([
            {"id": "a", "name": "A", "can_create_projects": true},
            {"id": "b", "name": "B", "can_create_projects": false}]);
        let publish = signed_in(cx, two);
        ready(cx, &publish);
        publish.read_with(cx, |p, _| assert_eq!(p.selected, None));
        publish.update(cx, |p, cx| p.select("a".into(), cx));
        publish.read_with(cx, |p, _| assert_eq!(p.selected.as_deref(), Some("a")));
        // A destination the account may not create in is not swapped for
        // another: it cannot be used.
        publish.update(cx, |p, cx| p.set_target(Some("b".into()), cx));
        publish.read_with(cx, |p, _| {
            assert_eq!(p.selected, None);
            assert_eq!(p.destination(), Some(None));
        });
        publish.update(cx, |p, cx| p.select("a".into(), cx));
        publish.read_with(cx, |p, _| assert_eq!(p.selected, None));
        let one = signed_in(cx, serde_json::json!([{"id": "solo", "name": "Solo"}]));
        ready(cx, &one);
        one.read_with(cx, |p, _| assert_eq!(p.selected.as_deref(), Some("solo")));
    }

    /// `revokes a displayed result when the account or repository changes`,
    /// `clears the signed-out body error when an authenticated identity
    /// arrives`: another checkout or account starts from nothing.
    #[gpui::test]
    fn another_checkout_or_account_drops_the_shown_result_and_error(cx: &mut gpui::TestAppContext) {
        use super::states::{Code, saved, state};
        use crate::workspace::cloud::publish::{Action as A, Cleanup, Push};
        let publish = signed_in(cx, serde_json::json!([]));
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        publish.update(cx, |p, cx| {
            p.sync(Some(a.path()), true, cx);
            p.published = Some("project-a".into());
            p.outcome = Some(saved(
                state(Push::Failed, Cleanup::None, &[A::RetryPush]),
                Some((Code::SessionRequired, true)),
            ));
            p.sync(Some(b.path()), true, cx);
            assert!(p.published.is_none() && p.outcome.is_none());
            assert_eq!(p.header_status(), None);
        });
    }

    /// `drops an old account response that completes after the active
    /// account`: a list read for an earlier scope is not adopted.
    #[gpui::test]
    fn a_list_read_for_an_earlier_scope_is_dropped(cx: &mut gpui::TestAppContext) {
        let publish = signed_in(cx, serde_json::json!([{"id": "a", "name": "A"}]));
        publish.update(cx, |p, cx| {
            p.load_organizations(cx);
            // Another checkout or account: the scope's epoch moves on.
            p.epoch += 1;
        });
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        publish.read_with(cx, |p, _| {
            assert!(matches!(p.organizations, Organizations::Loading));
            assert_eq!(p.selected, None);
        });
    }
}

#[cfg(test)]
pub(crate) mod states {
    //! Saved publications in the states the dialog and Header draw.
    use super::*;
    pub(crate) use crate::cloud::publication::Code;
    use crate::cloud::publication::{Outcome, PublishError, Request, initial_record};
    use crate::workspace::cloud::publish::{
        Action as A, Cleanup, Local, Project, Push, Session, State,
    };

    pub(crate) fn state(push: Push, cleanup: Cleanup, actions: &[A]) -> State {
        State {
            session: Session::SignedIn,
            project: Project::Empty,
            push,
            local: Local::Dirty,
            cleanup,
            actions: actions.to_vec(),
        }
    }
    /// A saved operation in `state`, with `error` if it stopped on one.
    pub(crate) fn saved(state: State, error: Option<(Code, bool)>) -> Outcome {
        let request = Request {
            root: "/tmp/notes".into(),
            api_base_url: "https://api.puppyone.ai/api/v1".into(),
            user_id: "user-1".into(),
            organization_id: "org-1".into(),
            project_name: "Notes".into(),
            source_branch: "topic".into(),
            operation_id: None,
            action: Action::Initialize,
        };
        Outcome {
            ok: false,
            state: Some(state),
            record: Some(initial_record(&request, "fingerprint", &"a".repeat(40))),
            error: error.map(|(code, retryable)| PublishError::new(code, "", retryable)),
            project: None,
        }
    }
}

#[cfg(test)]
mod component_tests {
    use super::states::{Code, saved, state};
    use super::*;
    use crate::workspace::cloud::publish::{Action as A, Cleanup, Push};
    use core::prelude::v1::test;

    /// `says only the share before Git has measured bytes, and drops the
    /// rate once done`: decimal units in the locale's short names.
    #[test]
    fn the_transfer_reads_what_git_has_measured() {
        use crate::cloud::publication::transfer::Transfer;
        crate::localization::set_current("en");
        let read = |percent, sent_bytes, bytes_per_second| {
            super::format_transfer(&Transfer {
                percent,
                sent_bytes,
                bytes_per_second,
            })
        };
        assert_eq!(read(2, None, None), "2%");
        assert_eq!(read(100, Some(48_000_000), Some(1_000_000)), "100% · 48 MB");
        assert_eq!(
            read(10, Some(640_000), Some(512_000)),
            "10% · 640 kB · 512 kB/s"
        );
        assert_eq!(
            read(80, Some(1_250_000_000), Some(999)),
            "80% · 1.3 GB · 999 byte/s"
        );
        assert_eq!(
            read(45, Some(12_340_000), Some(1_060_000)),
            "45% · 12.3 MB · 1.1 MB/s"
        );
    }

    /// `keeps spinning while the dialog shows the run, but leaves its ending
    /// to the dialog`: a running send is stated wherever the person looks;
    /// its ending, shown in the open dialog, is not stated again once the
    /// dialog closes.
    #[test]
    fn a_watched_run_spins_but_its_ending_is_left_to_the_dialog() {
        let mut publish = CloudPublish {
            watching: true,
            running: Some(Stage::Uploading),
            ..Default::default()
        };
        assert_eq!(publish.header_mark(), Some(HeaderStatus::Running));
        publish.running = None;
        publish.outcome = Some(saved(
            state(Push::Failed, Cleanup::None, &[A::RetryPush]),
            None,
        ));
        assert!(!publish.ended(false));
        assert_eq!(publish.header_mark(), None, "the dialog states it");
        publish.watching = false;
        assert_eq!(
            publish.header_mark(),
            Some(HeaderStatus::Paused),
            "only what it left behind"
        );
    }

    /// `states a fresh failure first, then the paused task it leaves
    /// behind`: an unwatched failure asks for attention until looked at,
    /// then the unfinished publication it left is stated.
    #[test]
    fn a_fresh_failure_comes_first_then_the_paused_task() {
        let mut publish = CloudPublish {
            outcome: Some(saved(
                state(Push::Failed, Cleanup::None, &[A::RetryPush]),
                None,
            )),
            ..Default::default()
        };
        assert!(!publish.ended(false));
        assert_eq!(publish.header_mark(), Some(HeaderStatus::Attention));
        publish.acknowledge();
        assert_eq!(publish.header_mark(), Some(HeaderStatus::Paused));
    }

    /// `announces an unwatched success briefly`: done is stated for
    /// [`COMPLETED_VISIBLE`], then nothing.
    #[gpui::test]
    fn an_unwatched_success_is_announced_briefly(cx: &mut gpui::TestAppContext) {
        let publish = cx.new(|_| CloudPublish::default());
        publish.update(cx, |p, cx| {
            assert!(p.ended(true));
            p.retire_success_later(cx);
        });
        let mark = |cx: &mut gpui::TestAppContext| publish.read_with(cx, |p, _| p.header_mark());
        assert_eq!(mark(cx), Some(HeaderStatus::Completed));
        cx.executor()
            .advance_clock(COMPLETED_VISIBLE - std::time::Duration::from_millis(1));
        cx.run_until_parked();
        assert_eq!(mark(cx), Some(HeaderStatus::Completed));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(1));
        cx.run_until_parked();
        assert_eq!(mark(cx), None);
    }

    /// `CloudPublishHeaderStatus`: a run in flight spins; a saved unfinished
    /// publication (after a restart too) is a warning that Retry continues,
    /// and turns back into the spinner the moment a retry runs; an
    /// unfinished discard is a discard, never a send to retry; a stop with
    /// no retry asks for attention; a finished one is announced as done.
    #[test]
    fn the_header_states_the_publication_where_it_stands() {
        let mut publish = CloudPublish::default();
        assert_eq!(publish.header_status(), None);
        publish.running = Some(Stage::Uploading);
        assert_eq!(publish.header_status(), Some(HeaderStatus::Running));
        publish.running = None;
        publish.outcome = Some(saved(
            state(Push::Failed, Cleanup::None, &[A::RetryPush]),
            None,
        ));
        assert_eq!(publish.header_status(), Some(HeaderStatus::Paused));
        assert_eq!(publish.push_action(), Action::RetryPush);
        publish.running = Some(Stage::Validating);
        assert_eq!(publish.header_status(), Some(HeaderStatus::Running));
        publish.running = None;
        publish.outcome = Some(saved(
            state(Push::Failed, Cleanup::Failed, &[A::FinishCleanup]),
            Some((Code::CleanupFailed, true)),
        ));
        assert_eq!(publish.header_status(), Some(HeaderStatus::DiscardPaused));
        publish.outcome = Some(saved(
            state(Push::Conflict, Cleanup::None, &[]),
            Some((Code::RemoteConflict, false)),
        ));
        assert_eq!(publish.header_status(), Some(HeaderStatus::Attention));
        publish.outcome = Some(saved(
            state(Push::Uncertain, Cleanup::None, &[A::Reconcile]),
            None,
        ));
        assert_eq!(publish.push_action(), Action::Reconcile);
        publish.outcome = Some(saved(
            state(Push::Failed, Cleanup::None, &[A::PushLatest]),
            None,
        ));
        assert_eq!(publish.push_action(), Action::PushLatest);
        publish.outcome = None;
        publish.absorb(Outcome {
            ok: true,
            state: None,
            record: None,
            error: None,
            project: Some("project-a".into()),
        });
        assert_eq!(publish.header_status(), Some(HeaderStatus::Completed));
    }
}
