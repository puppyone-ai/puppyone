//! Both projections edit inbound access on this computer. Selecting another
//! computer never edits its settings or opens a connection to it.
use super::*;
use po_contracts::apps::access::{Decision, Direction, Edit, Rule, State};

impl SettingsWorkspaceSurface {
    pub(super) fn app_access_panel(&self, t: Theme, cx: &Context<Self>) -> Div {
        let Some(link) = computers::read_link(cx) else {
            return panel();
        };
        let (state, busy, failed) = link.access_state(cx);
        let mut body = panel().mt(px(16.)).gap(px(8.));
        let refresh = Button::new("access-refresh")
            .label(tr("settings.apps.refresh"))
            .disabled(busy)
            .on_click(cx.listener(|_, _, _, cx| {
                computers::local_server(cx).update(cx, |l, cx| {
                    l.change_access(String::new(), 0, Edit::Read, cx)
                });
            }));
        let mut head =
            heading(t, tr("settings.apps.title"), tr("settings.apps.hint")).child(refresh);
        let Some(state) = state else {
            return body.child(head).child(access_description(
                t,
                tr(if failed {
                    "agent.computer.unavailable"
                } else {
                    "agent.computer.loading"
                }),
            ));
        };
        let Some(directory) = computers::current(cx) else {
            return body;
        };
        let device = state.device.to_string();
        let rev = state.revision;
        let action = |name: String, label: &'static str, edit: Edit, disabled: bool| {
            let device = device.clone();
            Button::new(SharedString::from(name))
                .label(tr(label))
                .disabled(busy || disabled)
                .on_click(cx.listener(move |_, _, _, cx| {
                    computers::local_server(cx).update(cx, |l, cx| {
                        l.change_access(device.clone(), rev, edit.clone(), cx)
                    });
                }))
        };
        if let AccessPage::Peer(id) = &self.access_page {
            let Some(peer) = directory.others().find(|d| d.id == *id) else {
                return body;
            };
            let Ok(source) = peer.registration().parse() else {
                return body;
            };
            let current = state.computers.get(&source).copied().unwrap_or_default();
            let mut actions = h_flex().gap(px(6.)).flex_wrap();
            for (mode, label) in [
                (Direction::Apps, "settings.apps.byApp"),
                (Direction::Ask, "settings.apps.ask"),
                (Direction::Block, "settings.apps.block"),
            ] {
                actions = actions.child(action(
                    format!("direction-{mode:?}"),
                    label,
                    Edit::Computer {
                        source,
                        direction: mode,
                    },
                    mode == current,
                ));
            }
            body = body
                .child(head)
                .child(access_description(
                    t,
                    format!(
                        "{} → {}",
                        bidi_isolate(&directory.device_label(peer)),
                        computers::this_machine_label()
                    ),
                ))
                .child(actions);
            for rule in state.rules.iter().filter(|r| r.source == source) {
                body = body.child(self.permission_row(rule, state, busy, t, cx));
            }
            return body;
        }
        head = head.child(action(
            "access-inbox".into(),
            if state.requests {
                "settings.apps.stop"
            } else {
                "settings.apps.start"
            },
            Edit::Requests(!state.requests),
            false,
        ));
        body = body.child(head);
        for rule in state.rules.iter().filter(|r| {
            r.decision == Decision::Pending
                || r.app.as_ref().is_none_or(|a| !state.apps.contains(a))
        }) {
            body = body.child(self.permission_row(rule, state, busy, t, cx));
        }
        for app in &state.apps {
            let on = !state.disabled.contains(app);
            let mut row = h_flex().w_full().justify_between().child(app.clone());
            row = row.child(action(
                format!("access-toggle-{app}"),
                if on {
                    "settings.apps.disable"
                } else {
                    "settings.apps.enable"
                },
                Edit::Enabled {
                    app: app.clone(),
                    enabled: !on,
                },
                false,
            ));
            body = body.child(row);
            for rule in state
                .rules
                .iter()
                .filter(|r| r.decision != Decision::Pending && r.app.as_ref() == Some(app))
            {
                body = body.child(self.permission_row(rule, state, busy, t, cx));
            }
        }
        body
    }

    fn permission_row(
        &self,
        rule: &Rule,
        state: &State,
        busy: bool,
        t: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let id = rule.source.to_string();
        let name = computers::current(cx).and_then(|d| {
            d.others()
                .find(|p| p.registration() == id)
                .map(|p| d.device_label(p))
        });
        let known = name.is_some();
        let name = name
            .map(|name| format!("{} · {}", bidi_isolate(&name), &id[..8]))
            .unwrap_or(id);
        let key = rule.key;
        let device = state.device.to_string();
        let rev = state.revision;
        let label = match rule.decision {
            Decision::Pending => "settings.apps.pending",
            Decision::Once => "settings.apps.once",
            Decision::Always => "settings.apps.always",
            Decision::Deny => "settings.apps.deny",
        };
        let scope = rule.app.as_deref().unwrap_or("apps");
        let channel = if rule.chat { "Chat" } else { "CLI" };
        let op = rule.operation.as_deref().unwrap_or("");
        let mut row = v_flex()
            .gap(px(4.))
            .w_full()
            .min_w_0()
            .child(access_description(
                t,
                format!(
                    "{name} · {channel} · {scope} · {:?} {op} · {}",
                    rule.action,
                    tr(label)
                ),
            ));
        if let Some(path) = &rule.root {
            row = row.child(access_description(t, bidi_isolate(&path.to_string_lossy())));
        }
        if rule.decision != Decision::Pending {
            return row.child(
                Button::new(SharedString::from(format!("forget-{key}")))
                    .label(tr("settings.apps.forget"))
                    .disabled(busy)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        computers::local_server(cx).update(cx, |l, cx| {
                            l.change_access(device.clone(), rev, Edit::Forget { key }, cx)
                        });
                    })),
            );
        }
        let files = rule.operation.is_some();
        if rule.action == po_contracts::apps::Action::Run {
            row = row.child(access_description(
                t,
                tr(if files {
                    "settings.apps.folder"
                } else {
                    "settings.apps.risk"
                }),
            ));
        }
        let mut actions = h_flex().gap(px(4.)).flex_wrap();
        for (decision, label) in [
            (Decision::Deny, "settings.apps.deny"),
            (Decision::Once, "settings.apps.once"),
            (Decision::Always, "settings.apps.always"),
        ] {
            if decision == Decision::Always
                && state.computers.get(&rule.source) == Some(&Direction::Ask)
            {
                continue;
            }
            let device = device.clone();
            let deny = decision == Decision::Deny;
            actions = actions.child(
                Button::new(SharedString::from(format!("rule-{key}-{decision:?}")))
                    .label(tr(label))
                    .disabled(busy || (!deny && !known))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let link = computers::local_server(cx);
                        let device = device.clone();
                        let apply = move |root, cx: &mut App| {
                            link.update(cx, |l, cx| {
                                l.change_access(
                                    device,
                                    rev,
                                    Edit::Decide {
                                        key,
                                        decision,
                                        root,
                                    },
                                    cx,
                                )
                            });
                        };
                        if deny || !files {
                            apply(None, cx);
                            return;
                        }
                        let paths = cx.prompt_for_paths(PathPromptOptions {
                            files: false,
                            directories: true,
                            multiple: false,
                            prompt: Some(tr("puppytwo.place.chooseFolder").into()),
                        });
                        cx.spawn(async move |this, cx| {
                            if let Ok(Ok(Some(paths))) = paths.await
                                && let Some(path) = paths.into_iter().next()
                            {
                                let _ = this.update(cx, |_, cx| apply(Some(path), cx));
                            }
                        })
                        .detach();
                    })),
            );
        }
        row.child(actions)
    }
}
