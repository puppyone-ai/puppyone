//! Floating save, Cloud conflict, local overwrite, and draft recovery notices
//! rendered over the active editor region.
use super::{EditorArea, EditorEvent};
use crate::app::Command;
use gpui::{prelude::*, *};

impl EditorArea {
    /// `.editor-notice-stack`, 48px below the top of the editor region
    /// `editor`, 12px in from its end (`end` from the window's): the active
    /// document's 4-exit Cloud conflict, local overwrite undo notice, draft
    /// recovery notice, or typed save failure (`DP-04`, `DP-05`, `DP-11`, `DP-43`).
    pub(in crate::app) fn notices(
        &self,
        editor: crate::geometry::Rect,
        end: f32,
        cx: &App,
    ) -> Option<AnyElement> {
        use crate::{
            localization::{t as tr, tf},
            platform::conventions::Conventions,
            ui::components::{
                FloatingNotice, NoticeAction, NoticePlacement, NoticeStack, NoticeTone,
            },
        };
        let docs = self.docs.read(cx);
        if docs.cloud_conflict() {
            let compare_area = self.weak.clone();
            let keep_area = self.weak.clone();
            let accept_area = self.weak.clone();
            let copy_area = self.weak.clone();
            return Some(
                NoticeStack::new(
                    NoticePlacement::TopEnd,
                    editor.y + 48.,
                    end + 12.,
                    (editor.w - 24.).min(620.),
                )
                .child(
                    FloatingNotice::new(
                        "editor-session-notice",
                        tr("editor.session.cloudConflict"),
                    )
                    .tone(NoticeTone::Danger)
                    .action(NoticeAction::new(
                        "editor-conflict-compare",
                        tr("native.editor.conflictCompare"),
                        move |_, cx| {
                            let _ = compare_area.update(cx, |_, cx| {
                                cx.emit(EditorEvent::Command(Command::CompareCloudConflict))
                            });
                        },
                    ))
                    .action(
                        NoticeAction::new(
                            "editor-conflict-keep-mine",
                            tr("native.editor.conflictKeepMine"),
                            move |_, cx| {
                                let _ = keep_area.update(cx, |_, cx| {
                                    cx.emit(EditorEvent::Command(Command::KeepLocalCloudDraft))
                                });
                            },
                        )
                        .emphasis(),
                    )
                    .action(NoticeAction::new(
                        "editor-session-reload",
                        tr("native.editor.conflictAcceptRemote"),
                        move |_, cx| {
                            let _ = accept_area.update(cx, |_, cx| {
                                cx.emit(EditorEvent::Command(Command::ReloadCloudBaseline))
                            });
                        },
                    ))
                    .action(NoticeAction::new(
                        "editor-conflict-save-copy",
                        tr("native.editor.conflictSaveCopy"),
                        move |_, cx| {
                            let _ = copy_area.update(cx, |_, cx| {
                                cx.emit(EditorEvent::Command(Command::SaveConflictCopy))
                            });
                        },
                    )),
                )
                .into_any_element(),
            );
        }

        let mut items = Vec::new();

        if docs.local_overwrite_notice.is_some() {
            let undo_area = self.weak.clone();
            let dismiss_area = self.weak.clone();
            let undo_shortcut = Conventions::current().format_primary_shortcut("Z");
            items.push(
                FloatingNotice::new(
                    "editor-local-overwrite-notice",
                    tf(
                        "native.editor.updatedFromDiskUndo",
                        &[("shortcut", undo_shortcut.into())],
                    ),
                )
                .tone(NoticeTone::Neutral)
                .action(NoticeAction::new(
                    "editor-local-overwrite-undo",
                    tr("native.editor.undo"),
                    move |_, cx| {
                        let _ = undo_area
                            .update(cx, |_, cx| cx.emit(EditorEvent::Command(Command::Undo)));
                    },
                ))
                .on_dismiss(move |_, cx| {
                    let _ = dismiss_area.update(cx, |e, cx| {
                        e.docs.update(cx, |d, _| d.dismiss_local_overwrite_notice());
                        cx.notify();
                    });
                }),
            );
        }

        if docs.recovered_draft_notice.is_some() {
            let dismiss_area = self.weak.clone();
            items.push(
                FloatingNotice::new(
                    "editor-draft-recovered-notice",
                    tr("native.editor.draftRecovered"),
                )
                .tone(NoticeTone::Info)
                .on_dismiss(move |_, cx| {
                    let _ = dismiss_area.update(cx, |e, cx| {
                        e.docs.update(cx, |d, _| d.dismiss_recovered_draft_notice());
                        cx.notify();
                    });
                }),
            );
        }

        if let Some(detail) = docs
            .save_error
            .clone()
            .filter(|e| self.dismissed_save_error.as_ref() != Some(e))
        {
            let area = self.weak.clone();
            let dismissed = detail.clone();
            let message = crate::documents::localized_save_error(docs.save_error_kind, &detail);
            items.push(
                FloatingNotice::new("editor-save-failure", message)
                    .tone(NoticeTone::Danger)
                    .on_dismiss(move |_, cx| {
                        let _ = area.update(cx, |e, cx| {
                            e.dismissed_save_error = Some(dismissed.clone());
                            cx.notify();
                        });
                    }),
            );
        }

        // `workspace.drag.exportFailed` / `imageInsertFailed` (`dropFailure`).
        if let Some(key) = self.drop_failure {
            let area = self.weak.clone();
            items.push(
                FloatingNotice::new("editor-drop-failure", tr(key))
                    .tone(NoticeTone::Danger)
                    .on_dismiss(move |_, cx| {
                        let _ = area.update(cx, |e, cx| {
                            e.drop_failure = None;
                            cx.notify();
                        });
                    }),
            );
        }

        if items.is_empty() {
            return None;
        }
        Some(
            NoticeStack::new(
                NoticePlacement::TopEnd,
                editor.y + 48.,
                end + 12.,
                (editor.w - 24.).min(420.),
            )
            .children(items)
            .into_any_element(),
        )
    }
}
