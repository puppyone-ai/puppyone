//! Only an untouched launcher can become a community panel.
use super::*;
use crate::{
    features::{
        template_panel::{OpenChat, TemplatePanelItem},
        ui_templates,
    },
    localization::t,
    ui::components::{Select, SelectOption},
};

impl AgentBenchLauncher {
    fn available_panels(&self, cx: &mut App) -> Vec<(String, String)> {
        let catalog = ui_templates::global(cx);
        let Some(prefs) = &self.preferences else {
            return Vec::new();
        };
        let state = &prefs.read(cx).state;
        if state.workspace_view != crate::features::settings::WorkspaceView::Agent {
            return Vec::new();
        }
        catalog
            .read(cx)
            .panels(state.experimental.workbench_template.as_deref())
    }

    fn panel_target(&self, group: Id, tab: Id, cx: &App) -> bool {
        self.is_untouched_blank_launcher(group, tab, cx)
            && !self.has_cloud_attachments(LauncherSlot::of(group, Some(tab)))
    }
    pub(super) fn panel_picker(
        &self,
        group: Id,
        tab: Id,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let panels = self.available_panels(cx);
        if panels.is_empty() || !self.panel_target(group, tab, cx) {
            return None;
        }
        let weak = cx.weak_entity();
        Some(
            div()
                .absolute()
                .left(px(14.))
                .bottom(px(if width < 400. { 46. } else { 12. }))
                .debug_selector(|| "launcher-panel-picker".into())
                .child(
                    Select::new(
                        ("launcher-add-panel", tab),
                        t("workbench.panel.add"),
                        move |_| {
                            panels
                                .iter()
                                .map(|(pack, id)| {
                                    let weak = weak.clone();
                                    let (pack, id) = (pack.clone(), id.clone());
                                    SelectOption::new(format!("{pack} / {id}")).on_select(
                                        move |w, cx| {
                                            let _ = weak.update(cx, |s, cx| {
                                                s.open_panel(group, tab, &pack, &id, w, cx)
                                            });
                                        },
                                    )
                                })
                                .collect()
                        },
                    )
                    .width_range(108., 160.),
                )
                .into_any_element(),
        )
    }
    pub(in crate::app) fn open_panel(
        &mut self,
        group: Id,
        tab: Id,
        package: &str,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(w) = self.workbench.upgrade() else {
            return;
        };
        let bench = w.read(cx);
        if !bench.is_showing_global() || bench.active_blank_launcher() != Some((group, tab)) {
            return;
        }
        let Some(root) = bench.tab_root(tab).cloned() else {
            return;
        };
        if !self.panel_target(group, tab, cx)
            // The picker may still be open after the active appearance changed.
            || !self.available_panels(cx).iter().any(|(owner, name)| owner == package && name == id)
        {
            return;
        }
        if let Some(input) = self
            .pages
            .get(&LauncherSlot::of(group, Some(tab)))
            .and_then(|p| p.input.as_ref())
            && input.update(cx, |i, cx| {
                i.composing(window, cx) || !i.current_text(cx).is_empty()
            })
        {
            return;
        }
        let item = self.panel_item(&root, package, id, &uuid::Uuid::new_v4().to_string(), cx);
        w.update(cx, |b, cx| {
            if b.place(group, Some(tab), item, cx).is_some() {
                b.focus_active(window, cx);
            }
        });
    }
    pub(super) fn panel_item(
        &self,
        root: &std::path::Path,
        package: &str,
        panel: &str,
        instance: &str,
        cx: &mut App,
    ) -> Rc<dyn AgentBenchItem> {
        let machine = ConnectionTarget::from_tab_root(root);
        let new_chat = self.sessions.clone().map(|sessions| {
            Rc::new(move |window: &mut Window, cx: &mut App| {
                let _ = sessions.update(cx, |s, cx| {
                    s.new_session_on(machine.clone(), None, window, cx)
                });
            }) as OpenChat
        });
        Rc::new(TemplatePanelItem::create(
            package.into(),
            panel.into(),
            instance.into(),
            new_chat,
            cx,
        ))
    }
}
