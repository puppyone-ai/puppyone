//! `SharedFoldersDialog`: what the owner's other computers may do with
//! one folder on this computer. Every choice applies at once; the person is
//! asked in plain words before anything is widened (`native.host.*`), so
//! the dialog never asks a second time. Stopping asks first, too.
use super::window_cloud::WindowCloud;
use super::*;
use crate::features::computers::{LocalServerConnection, SharedFolder};
use crate::localization::{bidi_isolate, t as tr, tf};
use crate::ui::components::{Button, ButtonVariant, Dialog, Switch};
use po_client::server_access::access::Execution;
use gpui_kit::base::{Disableable as _, h_flex, v_flex};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Target {
    /// Open a folder that is not shared yet.
    Share { root: PathBuf, name: String },
    /// A shared folder's settings.
    Settings { folder: String, name: String },
}
/// The question before a change takes effect.
#[derive(Clone, Debug, PartialEq)]
enum Ask {
    Share,
    Widen {
        previous: SharedFolder,
        writable: bool,
        execution: Execution,
    },
    Stop,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ComputerSharing {
    target: Target,
    writable: bool,
    pending: bool,
    error: Option<String>,
    ask: Option<Ask>,
    /// A preset chosen from Computers returns directly to that page.
    from_preset: bool,
    /// Who was signed in (and which sign-in) when it was asked: an answer
    /// given under anyone else changes nothing.
    account: Option<(String, u64)>,
}
/// The account and sign-in a sharing answer is given under.
fn signed_in(cx: &App) -> Option<(String, u64)> {
    crate::features::cloud::account::broker_and_binding(cx).map(|(_, b)| (b.user, b.epoch))
}

impl WindowCloud {
    /// Choosing a directory does not grant access. Existing grants go
    /// straight to their settings, including a separate Agent opt-in.
    pub(super) fn choose_shared_folder(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = signed_in(cx) else { return };
        let prompt = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr("puppytwo.place.chooseFolder").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let root = crate::platform::paths::canonical_user_path_or_self(&path);
            let _ = this.update_in(cx, |s, window, cx| {
                if signed_in(cx).as_ref() != Some(&account) {
                    return;
                }
                let existing = crate::features::computers::read_link(cx)
                    .and_then(|link| link.sharing())
                    .and_then(|status| status.folders.into_iter().find(|f| f.root_path == root));
                if let Some(folder) = existing {
                    s.device_settings(folder.folder_id, &root, false, window, cx);
                } else {
                    s.request_device_sharing(root, window, cx);
                }
            });
        })
        .detach();
    }

    /// Opens the dialog; `stop` goes straight to "Stop access to this folder?".
    pub(super) fn open_computer_sharing(
        &mut self,
        target: Target,
        stop: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let link = crate::features::computers::local_server(cx);
        link.update(cx, |l, cx| {
            l.ensure(true, cx);
            l.refresh(cx);
        });
        self.computer_sharing = Some(ComputerSharing {
            target,
            writable: false,
            pending: false,
            error: None,
            ask: stop.then_some(Ask::Stop),
            from_preset: false,
            account: signed_in(cx),
        });
        self.open_dialog(DialogKey::ComputerSharing, cx);
        self.dialog_focus.focus(window, cx);
        cx.notify();
    }
    pub(super) fn close_computer_sharing(&mut self, cx: &mut Context<Self>) {
        if self.computer_sharing.as_ref().is_some_and(|s| s.pending) {
            return;
        }
        self.computer_sharing = None;
        self.close_dialog(DialogKey::ComputerSharing, cx);
        cx.notify();
    }
    fn shared_folder(&self, cx: &App) -> Option<SharedFolder> {
        let Target::Settings { folder, .. } = &self.computer_sharing.as_ref()?.target else {
            return None;
        };
        crate::features::computers::read_link(cx)?
            .status
            .as_ref()?
            .folders
            .iter()
            .find(|f| &f.folder_id == folder)
            .cloned()
    }
    fn sharing_done(&mut self, result: Result<(), String>, close: bool, cx: &mut Context<Self>) {
        let Some(sharing) = self.computer_sharing.as_mut() else {
            return;
        };
        sharing.pending = false;
        sharing.ask = None;
        match result {
            Ok(()) if close => self.close_computer_sharing(cx),
            Ok(()) => {}
            Err(error) => sharing.error = Some(error),
        }
        cx.notify();
    }
    /// The answer to the question on screen.
    fn sharing_allow(&mut self, cx: &mut Context<Self>) {
        let Some(sharing) = self.computer_sharing.clone() else {
            return;
        };
        let Some(ask) = sharing.ask.clone() else {
            return;
        };
        // Another account, or another sign-in, since it was asked: the
        // question is no longer the one answered.
        if signed_in(cx) != sharing.account {
            return self.close_computer_sharing(cx);
        }
        if let Some(s) = self.computer_sharing.as_mut() {
            s.pending = true;
            s.error = None;
        }
        let link = crate::features::computers::local_server(cx);
        let this = cx.weak_entity();
        let finish = move |close: bool| {
            let this = this.clone();
            move |_: &mut LocalServerConnection, result: Result<(), String>, cx: &mut Context<LocalServerConnection>| {
                // A local capability check can fail synchronously, while the
                // dialog is still being updated by sharing_allow.
                cx.defer(move |cx| {
                    let _ = this.update(cx, |s, cx| s.sharing_done(result, close, cx));
                });
            }
        };
        match (ask, sharing.target) {
            (Ask::Share, Target::Share { root, name }) => {
                let personal = link
                    .read(cx)
                    .status
                    .as_ref()
                    .is_some_and(|s| s.owner_paths());
                let writable = personal || sharing.writable;
                let account = sharing.account;
                let next = cx.weak_entity();
                link.update(cx, |l, cx| {
                    let done = finish(true);
                    l.share(root.clone(), writable, cx, move |l, result, cx| {
                        let folder = match result {
                            Ok(folder) if writable && !personal => folder,
                            other => return done(l, other.map(|_| ()), cx),
                        };
                        // A writable grant still carries no execution rights.
                        // Keep the same dialog open for a separate opt-in.
                        l.refresh_then(cx, move |cx| {
                            cx.defer(move |cx| {
                                let _ = next.update(cx, |s, cx| {
                                    let Some(state) = s.computer_sharing.as_mut() else { return };
                                    if !state.pending || state.account != account
                                        || !matches!(&state.target, Target::Share { root: current, .. } if *current == root)
                                    {
                                        return;
                                    }
                                    if signed_in(cx) != account {
                                        return s.sharing_done(Ok(()), true, cx);
                                    }
                                    state.target = Target::Settings { folder, name };
                                    s.sharing_done(Ok(()), false, cx);
                                });
                            });
                        });
                    })
                });
            }
            (Ask::Stop, Target::Settings { folder, .. }) => {
                link.update(cx, |l, cx| l.stop(folder, cx, finish(true)));
            }
            (
                Ask::Widen {
                    previous,
                    writable,
                    execution,
                },
                Target::Settings { .. },
            ) => {
                if self.shared_folder(cx).as_ref() == Some(&previous) {
                    link.update(cx, |l, cx| {
                        l.set_access(
                            &previous,
                            writable,
                            execution,
                            cx,
                            finish(sharing.from_preset),
                        )
                    });
                } else {
                    self.sharing_done(Err(tr("hosts.folder.revoked").into()), false, cx);
                }
            }
            _ => self.sharing_done(Ok(()), false, cx),
        }
        cx.notify();
    }
    /// A preset from Computers changes only write and Agent access. Keep
    /// independently configured shell/Git grants when editing stays enabled.
    pub(super) fn choose_folder_permission(
        &mut self,
        writable: bool,
        agent: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.shared_folder(cx) else {
            return;
        };
        let execution = if writable {
            Execution {
                agent,
                ..folder.execution
            }
        } else {
            Execution::default()
        };
        if let Some(sharing) = &mut self.computer_sharing {
            sharing.from_preset = true;
        }
        self.sharing_choose(writable, execution, cx);
    }

    /// A choice in the dialog: asked first when it widens, applied at once
    /// when it narrows.
    fn sharing_choose(&mut self, writable: bool, execution: Execution, cx: &mut Context<Self>) {
        let Some(sharing) = self.computer_sharing.as_mut() else {
            return;
        };
        if sharing.pending {
            return;
        }
        if matches!(sharing.target, Target::Share { .. }) {
            sharing.writable = writable;
            return cx.notify();
        }
        let Some(folder) = self.shared_folder(cx) else {
            return;
        };
        let widening = (writable && !folder.writable)
            || (execution.terminal && !folder.execution.terminal)
            || (execution.git && !folder.execution.git)
            || (execution.agent && !folder.execution.agent);
        let sharing = self.computer_sharing.as_mut().unwrap();
        sharing.error = None;
        sharing.ask = Some(Ask::Widen {
            previous: folder,
            writable,
            execution,
        });
        if !widening {
            self.sharing_allow(cx);
        }
        cx.notify();
    }

    /// Tests: the dialog's buttons, by what they say.
    #[cfg(test)]
    pub(super) fn sharing_press(&mut self, what: &str, cx: &mut Context<Self>) {
        match what {
            "share" | "stop" => {
                if let Some(sharing) = self.computer_sharing.as_mut() {
                    sharing.ask = Some(if what == "share" {
                        Ask::Share
                    } else {
                        Ask::Stop
                    });
                }
            }
            "allow" => self.sharing_allow(cx),
            _ => {}
        }
        cx.notify();
    }
    #[cfg(test)]
    pub(super) fn sharing_set(
        &mut self,
        writable: bool,
        execution: Execution,
        cx: &mut Context<Self>,
    ) {
        self.sharing_choose(writable, execution, cx);
    }
    #[cfg(test)]
    pub(super) fn sharing_state(&self) -> Option<(bool, Option<String>)> {
        self.computer_sharing
            .as_ref()
            .map(|s| (s.ask.is_some(), s.error.clone()))
    }
    pub(super) fn computer_sharing_dialog(&self, cx: &mut Context<Self>) -> Dialog {
        let t = cx.palette();
        let ty = theme::ty().ui;
        let host = self.weak.clone();
        let sharing = self.computer_sharing.clone().expect("open sharing dialog");
        let (name, share) = match &sharing.target {
            Target::Share { name, .. } => (name.clone(), true),
            Target::Settings { name, .. } => (name.clone(), false),
        };
        let shown = bidi_isolate(&name);
        let folder = self.shared_folder(cx);
        let link = crate::features::computers::read_link(cx);
        let supported = link
            .and_then(|l| l.status.as_ref())
            .map(|s| s.access())
            .unwrap_or_default();
        let personal = link
            .and_then(|l| l.status.as_ref())
            .is_some_and(|s| s.owner_paths());
        let loaded = link.is_some_and(|l| l.status.is_some());
        let sandboxed = supported.execution.terminal || supported.execution.git;
        let pending = sharing.pending;
        let close = {
            let host = host.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = host.update(cx, |s, cx| s.close_computer_sharing(cx));
            }
        };
        // The person's own answer, in the system's words.
        if let Some(ask) = &sharing.ask {
            let (title, message, detail, allow) = match ask {
                Ask::Share if personal => (
                    tr("native.host.share.title").to_owned(),
                    tf("hosts.paths.ownerTitle", &[("name", shown.as_str().into())]),
                    Some(tr("hosts.paths.ownerDetail").to_owned()),
                    tr("native.host.allow"),
                ),
                Ask::Share => (
                    tr("native.host.share.title").to_owned(),
                    tf(
                        if sharing.writable {
                            "native.host.share.write"
                        } else {
                            "native.host.share.read"
                        },
                        &[("name", shown.as_str().into())],
                    ),
                    Some(format!(
                        "{}\n\n{}",
                        tr("native.host.share.detail"),
                        tr("native.host.share.background")
                    )),
                    tr("native.host.allow"),
                ),
                Ask::Widen {
                    writable,
                    execution,
                    ..
                } => {
                    let run = execution.terminal || execution.git || execution.agent;
                    let current = folder.as_ref().map(|f| f.execution).unwrap_or_default();
                    let more_run = (execution.terminal && !current.terminal)
                        || (execution.git && !current.git)
                        || (execution.agent && !current.agent);
                    if run && more_run {
                        (
                            tr("native.host.execution.title").to_owned(),
                            tf(
                                "native.host.execution.sandboxed",
                                &[("name", shown.as_str().into())],
                            ),
                            Some(tr("native.host.execution.sandboxedDetail").to_owned()),
                            tr("native.host.allow"),
                        )
                    } else {
                        let _ = writable;
                        (
                            tr("native.host.share.title").to_owned(),
                            tf(
                                "native.host.share.write",
                                &[("name", shown.as_str().into())],
                            ),
                            None,
                            tr("native.host.allow"),
                        )
                    }
                }
                Ask::Stop => (
                    tr("native.host.remove.title").to_owned(),
                    tr("native.host.remove.message").to_owned(),
                    None,
                    tr("native.host.remove"),
                ),
            };
            let danger = matches!(ask, Ask::Stop);
            return Dialog::new("host-sharing-ask")
                .width(420.)
                .title(title)
                .on_close(close.clone())
                .child(
                    v_flex()
                        .gap(px(8.))
                        .text_size(px(ty.body))
                        .line_height(relative(1.5))
                        .text_color(t.muted)
                        .child(message)
                        .children(detail.map(|d| div().text_size(px(ty.meta)).child(d)))
                        .children(sharing.error.clone().map(|e| {
                            div()
                                .debug_selector(|| "host-sharing-error".into())
                                .text_color(t.danger)
                                .child(e)
                        })),
                )
                .footer(
                    // Cancel holds the focus: nothing widens on one Enter.
                    Button::new("host-sharing-cancel")
                        .variant(ButtonVariant::Secondary)
                        .label(tr("native.host.cancel"))
                        .disabled(pending)
                        .track_focus(&self.dialog_focus.clone())
                        .on_click(cx.listener(|s, _, _, cx| {
                            let returning = s.computer_sharing.as_ref().is_some_and(|h| {
                                h.from_preset
                                    || h.ask == Some(Ask::Stop)
                                        && matches!(h.target, Target::Settings { .. })
                            });
                            if let Some(sharing) = s.computer_sharing.as_mut() {
                                sharing.ask = None;
                            }
                            if returning {
                                s.close_computer_sharing(cx);
                            }
                            cx.notify();
                        })),
                )
                .footer(
                    Button::new("host-sharing-allow")
                        .variant(if danger {
                            ButtonVariant::SolidDanger
                        } else {
                            ButtonVariant::Solid
                        })
                        .label(allow)
                        .disabled(pending)
                        .on_click(cx.listener(|s, _, _, cx| s.sharing_allow(cx))),
                );
        }
        let writable = folder.as_ref().map_or(sharing.writable, |f| f.writable);
        let execution = folder.as_ref().map(|f| f.execution).unwrap_or_default();
        let unavailable = !share && folder.is_none();
        let option = |id: &'static str,
                      value: bool,
                      label: &'static str,
                      detail: &'static str,
                      cx: &mut Context<Self>| {
            let selected = writable == value;
            h_flex()
                .id(id)
                .debug_selector(move || id.into())
                .gap(px(10.))
                .items_start()
                .px(px(10.))
                .py(px(8.))
                .rounded(px(8.))
                .border_1()
                .border_color(if selected { t.accent } else { t.border })
                .when(selected, |d| d.bg(theme::alpha(t.accent, 0.06)))
                .when(!pending, |d| {
                    d.cursor(theme::clickable_cursor())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.sharing_choose(
                                value,
                                if value {
                                    execution
                                } else {
                                    Execution::default()
                                },
                                cx,
                            )
                        }))
                })
                .child(
                    div()
                        .mt(px(3.))
                        .size(px(12.))
                        .flex_none()
                        .rounded_full()
                        .border_1()
                        .border_color(if selected { t.accent } else { t.muted })
                        .when(selected, |d| d.border_4()),
                )
                .child(
                    v_flex()
                        .child(
                            div()
                                .text_size(px(ty.body))
                                .text_color(t.text)
                                .child(tr(label)),
                        )
                        .child(
                            div()
                                .text_size(px(ty.meta))
                                .text_color(t.muted)
                                .child(tr(detail)),
                        ),
                )
        };
        let run_row = |kind: &'static str,
                       available: bool,
                       on: bool,
                       change: fn(Execution, bool) -> Execution| {
            let host = host.clone();
            h_flex()
                .justify_between()
                .items_center()
                .py(px(4.))
                .child(div().text_size(px(ty.body)).child(tr(kind)))
                .child(
                    Switch::new(SharedString::from(format!("host-run-{kind}")), tr(kind))
                        .checked(on)
                        .disabled(pending || (!available && !on))
                        .on_change(move |next, _, cx| {
                            let _ = host.update(cx, |s, cx| {
                                s.sharing_choose(
                                    true,
                                    supported.restrict_execution(change(execution, next)),
                                    cx,
                                )
                            });
                        }),
                )
                .into_any_element()
        };
        let mut dialog = Dialog::new("host-sharing")
            .width(440.)
            .title(tf(
                if share {
                    "hosts.dialog.shareTitle"
                } else {
                    "hosts.dialog.settingsTitle"
                },
                &[("name", shown.as_str().into())],
            ))
            .on_close(close.clone());
        let mut body = v_flex()
            .gap(px(12.))
            .text_size(px(ty.body))
            .line_height(relative(1.5))
            .child(
                div()
                    .text_color(t.muted)
                    .child(tf("hosts.dialog.intro", &[("name", shown.as_str().into())])),
            );
        if unavailable {
            body = body.child(div().text_color(t.muted).child(tr(if loaded {
                "hosts.folder.revoked"
            } else {
                "hosts.sharing.connecting"
            })));
        } else if personal {
            body = body.child(
                div()
                    .text_color(t.muted)
                    .child(tr("hosts.paths.ownerDetail")),
            );
        } else {
            body = body.child(
                v_flex()
                    .gap(px(4.))
                    // `.host-sharing-heading`: the section's question, in the ink.
                    .child(
                        div()
                            .text_size(px(ty.body))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text)
                            .child(tr("hosts.dialog.access")),
                    )
                    .child(option(
                        "host-access-view",
                        false,
                        "hosts.register.readOnly",
                        "hosts.dialog.viewDetail",
                        cx,
                    ))
                    .child(option(
                        "host-access-edit",
                        true,
                        "hosts.register.editable",
                        "hosts.dialog.editDetail",
                        cx,
                    )),
            );
        }
        if !unavailable && folder.is_some() && writable && (!personal || sandboxed) {
            body = body.child(
                v_flex()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(ty.meta))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.subtle)
                            .child(tr("hosts.dialog.run")),
                    )
                    .child(run_row(
                        "hosts.execution.terminal",
                        supported.execution.terminal,
                        execution.terminal,
                        |e, on| Execution { terminal: on, ..e },
                    ))
                    .child(run_row(
                        "hosts.execution.git",
                        supported.execution.git,
                        execution.git,
                        |e, on| Execution { git: on, ..e },
                    ))
                    .when(!personal, |d| {
                        d.child(run_row(
                            "hosts.execution.agent",
                            supported.execution.agent,
                            execution.agent,
                            |e, on| Execution { agent: on, ..e },
                        ))
                    })
                    .child(
                        div()
                            .pt(px(4.))
                            .text_size(px(ty.meta))
                            .text_color(t.muted)
                            .child(tr(if sandboxed {
                                "hosts.execution.sandboxed"
                            } else {
                                "hosts.execution.noSandbox"
                            })),
                    ),
            );
        }
        if let Some(error) = sharing.error.clone() {
            body = body.child(
                div()
                    .debug_selector(|| "host-sharing-error".into())
                    .text_size(px(ty.meta))
                    .text_color(t.danger)
                    .child(error),
            );
        }
        dialog = dialog.child(body);
        if share {
            dialog = dialog
                .footer(
                    Button::new("host-sharing-close")
                        .variant(ButtonVariant::Secondary)
                        .label(tr("common.action.cancel"))
                        .disabled(pending)
                        .on_click(cx.listener(|s, _, _, cx| s.close_computer_sharing(cx))),
                )
                .footer(
                    Button::new("host-sharing-share")
                        .variant(ButtonVariant::Solid)
                        .label(tr("hosts.dialog.share"))
                        .disabled(pending || !loaded)
                        .track_focus(&self.dialog_focus.clone())
                        .on_click(cx.listener(|s, _, _, cx| {
                            if let Some(sharing) = s.computer_sharing.as_mut() {
                                sharing.ask = Some(Ask::Share);
                                sharing.error = None;
                            }
                            cx.notify();
                        })),
                );
        } else {
            if folder.is_some() {
                dialog = dialog.footer(
                    Button::new("host-sharing-stop")
                        .variant(ButtonVariant::SolidDanger)
                        .label(tr("hosts.dialog.stop"))
                        .disabled(pending)
                        .on_click(cx.listener(|s, _, _, cx| {
                            if let Some(sharing) = s.computer_sharing.as_mut() {
                                sharing.ask = Some(Ask::Stop);
                            }
                            cx.notify();
                        })),
                );
            }
            dialog = dialog.footer(
                Button::new("host-sharing-done")
                    .variant(ButtonVariant::Solid)
                    .label(tr("hosts.dialog.done"))
                    .disabled(pending)
                    .track_focus(&self.dialog_focus.clone())
                    .on_click(cx.listener(|s, _, _, cx| s.close_computer_sharing(cx))),
            );
        }
        dialog
    }
}
