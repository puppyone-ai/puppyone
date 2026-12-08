//! `ProjectOpeningSurface` and `ProjectPreparation`: a chosen project is
//! entered at once. Until it answers, the window is that project's window:
//! its name in the Header, the Explorer column waiting for its first folder
//! (the tree's skeleton), the right sidebar's column in its own ground, and
//! the loading mark at the exact centre of the editor's region. A Cloud
//! project says which stage it has reached and can be abandoned (Cancel, or
//! Escape); a local folder has no stages to name. The column edges stay, so
//! the columns can be sized while the files are on their way.
//! The project being left keeps its place behind the wait, so a failed or
//! cancelled open simply shows it again.
use super::ProjectLifecycle;
use crate::{
    geometry::Rect,
    localization::t as tr,
    theme::{self, metric},
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, covering},
        loading::{self, LoaderSize, LoadingMark, Tone, model::Shape},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::base::v_flex;

/// `ExplorerTreeSkeleton`: six rows, at these depths.
const SKELETON_DEPTHS: [f32; 6] = [0., 1., 1., 0., 1., 1.];
/// `.explorer-tree-skeleton-row:nth-child(n) .explorer-tree-skeleton-label`.
const SKELETON_LABELS: [f32; 6] = [0.52, 0.44, 0.58, 0.64, 0.38, 0.49];
/// `.desktop-project-opening-detail`: what is said hangs this far below the
/// centre, so text arriving never moves the mark.
const DETAIL_OFFSET: f32 = 24.;

impl ProjectLifecycle {
    /// The skeleton of the Explorer tree in a column `width` wide.
    fn explorer_skeleton(width: f32) -> impl IntoElement {
        let stride = theme::sidebar_stride();
        let row = stride - 2.;
        let inner = (width - metric::SIDEBAR_ROW_LEFT_GAP * 2.).max(0.);
        let shapes = SKELETON_DEPTHS
            .iter()
            .zip(SKELETON_LABELS)
            .enumerate()
            .flat_map(|(index, (depth, label))| {
                let start = metric::TREE_ROW_CONTENT_LEFT + depth * metric::TREE_INDENT;
                let y = index as f32 * stride + 1.;
                let icon = Shape {
                    x: start as f64,
                    y: (y + (row - 14.) / 2.) as f64,
                    width: 14.,
                    height: 14.,
                    radius: 4.,
                };
                let label_x = start + 14. + metric::SIDEBAR_ICON_LABEL_GAP;
                let label = Shape {
                    x: label_x as f64,
                    y: (y + (row - 9.) / 2.) as f64,
                    width: ((inner - start) * label).max(0.) as f64,
                    height: 9.,
                    radius: 4.5,
                };
                [icon, label]
            })
            .collect::<Vec<_>>();
        div()
            .pt(px(12.))
            .px(px(metric::SIDEBAR_ROW_LEFT_GAP))
            .child(loading::placeholder(
                "explorer-tree-skeleton",
                inner,
                stride * SKELETON_DEPTHS.len() as f32,
                shapes,
            ))
    }
    /// `ProjectPreparation` over a `w`×`h` window below the Header, or
    /// nothing while no project is on its way in. `explorer` is where the
    /// Explorer column is while it shows, `auxiliary` the right sidebar's
    /// column while it shows (it waits in its own ground), `editor` the
    /// editor's region.
    pub(in crate::app) fn preparation(
        &self,
        w: f32,
        h: f32,
        explorer: Option<Rect>,
        auxiliary: Option<Rect>,
        editor: Rect,
        cx: &App,
    ) -> Option<AnyElement> {
        // A file window waits in its document (`PageLoading`); a silent local
        // switch from the Agent sidebar keeps the live Agent canvas visible.
        if !self.opening(cx) || self.file_window || self.silent_opening(cx) {
            return None;
        }
        let t = cx.palette();
        let top = metric::CHROME_HEIGHT;
        let editor_top = (editor.y - top).max(0.);
        let editor_h = (editor.bottom() - top).max(0.);
        let cloud = self.files(cx).cloud_opening();
        let docs = self.docs.downgrade();
        // `CloudWorkspaceOpeningLoading`: one line for the stage, and Cancel;
        // the mark is announced by that line, else as the project loading
        // (`ProjectOpeningSurface`).
        let stage = cloud.map(|phase| {
            use crate::workspace::cloud::opening::Phase;
            tr(match phase {
                Phase::Checking | Phase::Connecting => "cloud.loading.startingWorkspace",
                Phase::Files => "cloud.loading.files",
            })
        });
        let detail = stage.map(|label| {
            let ty = theme::ty().ui;
            v_flex()
                .absolute()
                .top(px(editor_h / 2. + DETAIL_OFFSET))
                .left(px(32.))
                .right(px(32.))
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .text_size(px(ty.body))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text)
                        .child(label),
                )
                .child(
                    Button::new("project-opening-cancel")
                        .variant(ButtonVariant::Secondary)
                        .label(tr("common.action.cancel"))
                        .on_click(move |_, _, cx| {
                            let _ = docs.update(cx, |d, cx| {
                                d.cancel_cloud();
                                cx.notify();
                            });
                        }),
                )
        });
        let opening = div()
            .absolute()
            .left(px(editor.x))
            .top(px(editor_top))
            .w(px(editor.w))
            .h(px(editor_h))
            .bg(t.canvas)
            .flex()
            .items_center()
            .justify_center()
            .child(
                LoadingMark::new("project-opening")
                    .area()
                    .size(LoaderSize::Md)
                    .tone(Tone::Neutral)
                    .label(stage.unwrap_or(tr("onboarding.status.loadingProject"))),
            )
            .children(detail);
        // Over what the window showed before: none of it takes the pointer
        // or shows its web content through.
        let layer = div()
            .id("project-preparation")
            .when_some(self.opening_focus.wait.as_ref(), |d, wait| {
                d.track_focus(wait)
            })
            .debug_selector(|| "project-preparation".into())
            .absolute()
            .left_0()
            .top(px(top))
            .w(px(w))
            .h(px((h - top).max(0.)));
        Some(
            covering(layer)
                .bg(t.canvas)
                .when_some(
                    explorer.filter(|explorer| explorer.w > 0.),
                    |d, explorer| {
                        let explorer_top = (explorer.y - top).max(0.);
                        let explorer_h = (explorer.bottom() - top).max(0.);
                        d.child(
                            div()
                                .absolute()
                                .left(px(explorer.x))
                                .top(px(explorer_top))
                                .w(px(explorer.w))
                                .h(px(explorer_h))
                                .bg(t.sidebar)
                                .overflow_hidden()
                                .child(Self::explorer_skeleton(explorer.w)),
                        )
                    },
                )
                .when_some(
                    auxiliary.filter(|auxiliary| auxiliary.w > 0.),
                    |d, auxiliary| {
                        let auxiliary_top = (auxiliary.y - top).max(0.);
                        let auxiliary_h = (auxiliary.bottom() - top).max(0.);
                        d.child(
                            div()
                                .absolute()
                                .left(px(auxiliary.x))
                                .top(px(auxiliary_top))
                                .w(px(auxiliary.w))
                                .h(px(auxiliary_h))
                                .bg(t.auxiliary()),
                        )
                    },
                )
                .child(opening)
                .into_any_element(),
        )
    }
}
