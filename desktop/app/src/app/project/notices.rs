//! `.desktop-workspace-notice-stack`: what is wrong with the workspace's
//! change subscription (`workspaceSurfaceError`), with Retry, or a hosted
//! Project reconnecting on its own, under the notices about the window's
//! folder that lead it.
use super::{ProjectEvent, ProjectLifecycle, WorkspaceNotice};
use crate::{
    geometry::Rect,
    localization::t as tr,
    ui::components::{FloatingNotice, NoticeAction, NoticePlacement, NoticeStack, NoticeTone},
};
use gpui::{prelude::*, *};

impl ProjectLifecycle {
    /// The stack 12px below the top of the editor region `editor`, 16px in
    /// from its end (`end` from the window's), led by `folder` — what is
    /// said about the window's folder (it cannot be opened, its Cloud link).
    pub(in crate::app) fn notices(
        &self,
        editor: Rect,
        end: f32,
        folder: Vec<FloatingNotice>,
        weak: WeakEntity<Self>,
    ) -> Option<AnyElement> {
        let stack = || {
            NoticeStack::new(
                NoticePlacement::TopEnd,
                editor.y + 12.,
                end + 16.,
                (editor.w - 40.).min(400.),
            )
        };
        let Some(message) = &self.record.notice else {
            // Reconnecting on its own: said quietly, nothing to press.
            if self.record.reconnecting {
                return Some(
                    stack()
                        .children(folder)
                        .child(FloatingNotice::new(
                            "workspace-reconnecting",
                            tr("native.cloud.reconnecting"),
                        ))
                        .into_any_element(),
                );
            }
            return (!folder.is_empty()).then(|| stack().children(folder).into_any_element());
        };
        let dismiss = weak.clone();
        let review = weak.clone();
        let (text, project) = match message {
            WorkspaceNotice::Message(text) => (text.clone(), None),
            WorkspaceNotice::Hours { project } => (
                tr("cloud.message.workspace-hours-exhausted").to_owned(),
                Some(project.clone()),
            ),
        };
        Some(
            stack()
                .children(folder)
                .child(
                    FloatingNotice::new("workspace-notice", text)
                        .tone(NoticeTone::Warning)
                        .when_some(project, |notice, project| {
                            notice.action(NoticeAction::new(
                                "workspace-notice-hours",
                                tr("native.billing.reviewPlanAction"),
                                move |_, cx| {
                                    let _ = review.update(cx, |p, cx| {
                                        if matches!(&p.record.notice, Some(WorkspaceNotice::Hours { project: id }) if *id == project)
                                            && p.hours_target_current(&project, cx)
                                        {
                                            cx.emit(ProjectEvent::ReviewHours(project.clone()));
                                        }
                                    });
                                },
                            ))
                        })
                        .action(NoticeAction::new(
                            "workspace-notice-retry",
                            tr("common.action.retry"),
                            move |_, cx| {
                                let _ = weak.update(cx, |p, cx| {
                                    p.record.notice = None;
                                    cx.emit(ProjectEvent::Retry);
                                });
                            },
                        ))
                        .on_dismiss(move |_, cx| {
                            let _ = dismiss.update(cx, |p, cx| {
                                p.record.notice = None;
                                cx.notify();
                            });
                        }),
                )
                .into_any_element(),
        )
    }
}
