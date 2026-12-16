//! Community panel host. Only explicitly compiled native styles can replace the panel content.
use crate::features::{
    agent_bench::{
        AgentBench, AgentBenchItem, CardActivity, CloseCopy, CloseDecision, ItemKind, ItemSnapshot,
        ItemStatus, RetainedItem,
    },
    ui_templates::{self, TemplateStore},
};
use crate::localization::t;
use gpui::{prelude::*, *};
use std::rc::Rc;
mod view;
mod web;

pub(crate) struct TemplatePanelItem {
    view: Entity<PanelView>,
    package: String,
    panel: String,
    instance: String,
}
pub(crate) type OpenChat = Rc<dyn Fn(&mut Window, &mut App)>;
struct PanelView {
    catalog: Entity<TemplateStore>,
    package: String,
    panel: String,
    focus: FocusHandle,
    details: bool,
    counts: CardActivity,
    new_chat: Option<OpenChat>,
    presented: bool,
    page: Option<web::Page>,
}
impl TemplatePanelItem {
    pub(crate) fn create(
        package: String,
        panel: String,
        instance: String,
        new_chat: Option<OpenChat>,
        cx: &mut App,
    ) -> Self {
        let catalog = ui_templates::global(cx);
        let view = cx.new(|cx| {
            cx.observe(&catalog, |view: &mut PanelView, _, cx| {
                view.reconcile_page(cx);
                cx.notify();
            })
            .detach();
            PanelView {
                catalog,
                package: package.clone(),
                panel: panel.clone(),
                focus: cx.focus_handle(),
                details: false,
                counts: CardActivity::default(),
                new_chat,
                presented: false,
                page: None,
            }
        });
        Self {
            view,
            package,
            panel,
            instance,
        }
    }
}
impl AgentBenchItem for TemplatePanelItem {
    fn kind(&self) -> ItemKind {
        ItemKind::Panel
    }
    fn snapshot(&self, _cx: &App) -> ItemSnapshot {
        let title = format!("{} / {}", self.package, self.panel);
        ItemSnapshot {
            accessible_label: format!("{} · {title}", t("workbench.panel.title")),
            title,
            detail: None,
            icon_key: None,
            status: ItemStatus::Idle,
            running: false,
            waiting: false,
            own_title: true,
            resource_id: None,
        }
    }
    fn view(&self) -> AnyView {
        self.view.clone().into()
    }
    fn retained(&self, _cx: &App) -> RetainedItem {
        RetainedItem::Panel {
            package: self.package.clone(),
            panel: self.panel.clone(),
            instance: self.instance.clone(),
        }
    }
    fn close_decision(&self, _: &App) -> CloseDecision {
        CloseDecision::Close
    }
    fn close_copy(&self, blocked: bool, title: String) -> CloseCopy {
        CloseCopy {
            title,
            detail: "",
            action: "",
            blocked,
        }
    }
    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.view.read(cx).focus.clone().focus(window, cx);
    }
    fn set_presentation(&self, presented: bool, _: bool, _: &mut Window, cx: &mut App) {
        // A sibling Chat taking keyboard focus does not hide this split.
        if self.view.read(cx).presented != presented {
            self.view.update(cx, |view, cx| {
                view.presented = presented;
                if !presented {
                    view.page = None;
                }
                cx.notify();
            });
        }
    }
    fn set_card_activity(&self, counts: CardActivity, cx: &mut App) {
        if self.view.read(cx).counts != counts {
            self.view.update(cx, |s, cx| {
                s.counts = counts;
                cx.notify()
            });
        }
    }
    fn watch(&self, cx: &mut Context<AgentBench>) -> Subscription {
        // The panel's clock and expansion are view-local. Never notify the whole bench per tick.
        let catalog = ui_templates::global(cx);
        cx.observe(&catalog, |_, _, cx| cx.notify())
    }
}
