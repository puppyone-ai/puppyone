//! The drawer and the destination picker share the same Files presentation.
//! Navigation, drag/drop, selection and mutations belong to the calling surface.
use super::{FilesBrowser, reflow::GridGeometry};
use crate::{
    theme::{self, visuals},
    ui::{
        appearance::ActiveAppearance,
        components::{FileTileIcon, Icon, TilePose, overflow_tooltip, tooltip},
    },
    workspace::files_browser::BrowserEntry,
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};
use po_ui_templates::surface::Region;

pub(in crate::app) fn file_control(
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    enabled: bool,
    active: bool,
    cx: &App,
) -> Stateful<Div> {
    let t = cx.palette();
    let colors = t.drawer_colors();
    let metrics = visuals::drawer();
    div()
        .id(id)
        .debug_selector(move || id.into())
        .aria_label(label)
        .tooltip(tooltip(label))
        .size(px(metrics.controls.button))
        .flex_none()
        .rounded(px(visuals::corners().field))
        .flex()
        .items_center()
        .justify_center()
        .when(active, |d| d.bg(t.selected))
        .when(enabled, |d| {
            d.cursor(theme::clickable_cursor())
                .when(!active, |d| d.hover(move |s| s.bg(colors.hover)))
        })
        .child(
            Icon::new(icon)
                .with_size(px(metrics.controls.icon))
                .stroke(metrics.lines.icon)
                .color(if active {
                    t.text
                } else if enabled {
                    t.muted
                } else {
                    colors.disabled
                }),
        )
}

pub(in crate::app) fn grid_row(pitch: f32) -> Div {
    h_flex()
        .w_full()
        .h(px(pitch))
        .pb(px(visuals::spacing().micro))
        .gap(px(visuals::files().column_gap))
        .items_start()
}

impl FilesBrowser {
    pub(in crate::app) fn icon_theme(&self, cx: &App) -> String {
        self.preferences.read(cx).state.file_icon_theme.clone()
    }
    pub(in crate::app) fn grid_geometry(&self) -> GridGeometry {
        let card = self.skin.root(Region::FileCard);
        GridGeometry {
            width: card
                .paint
                .width_px()
                .map(f32::from)
                .unwrap_or(visuals::files().tile_width),
            pitch: card
                .paint
                .height_px()
                .map(|h| f32::from(h) + 2.)
                .unwrap_or(visuals::files().row_height),
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(in crate::app) fn grid_tile(
        &self,
        id: impl Into<ElementId>,
        entry: &BrowserEntry,
        selected: bool,
        pose: TilePose,
        label_opacity: f32,
        icon_theme: &str,
        cx: &App,
    ) -> Stateful<Div> {
        let geometry = self.grid_geometry();
        let name = entry.name.clone();
        let folder = entry.folder;
        let folder_empty = entry.folder_empty;
        let t = cx.palette();
        let custom = self.file_card(
            &entry.name,
            (entry.folder, entry.folder_empty),
            selected,
            &entry.size_text,
            icon_theme,
            Some(pose),
        );
        let content = if let Some(card) = custom {
            vec![card]
        } else {
            let drawer_ty = self
                .skin
                .resolve_drawer()
                .reading
                .map(|r| r.at(theme::scale().index()));
            let (icon_box, label) = grid_tile_visuals(
                entry.name.clone(),
                folder,
                folder_empty,
                icon_theme.to_owned(),
                pose,
                label_opacity,
                t.text,
                drawer_ty,
            );
            vec![icon_box, label]
        };

        v_flex()
            .id(id)
            .w(px(geometry.width))
            .flex_shrink_0()
            .when(content.len() == 2, |d| {
                d.items_center()
                    .gap(px(visuals::spacing().compact))
                    .pt(px(visuals::spacing().normal))
                    .pb(px(visuals::spacing().inline))
                    .px(px(visuals::spacing().micro))
            })
            .rounded(px(visuals::corners().card))
            .cursor(theme::clickable_cursor())
            .maybe_tooltip(overflow_tooltip(
                name,
                theme::ty().left.meta,
                geometry.width - 8.,
            ))
            .children(content)
    }

    pub(in crate::app) fn list_name(&self, name: String, art: AnyElement, cx: &App) -> Div {
        let t = cx.palette();
        let ty = theme::ty();
        h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(visuals::spacing().normal))
            .child(
                div()
                    .w(px(visuals::files().icon))
                    .h(px(visuals::drawer().controls.label))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(t.muted)
                    .child(art),
            )
            .child({
                let drawer_ty = self
                    .skin
                    .resolve_drawer()
                    .reading
                    .map(|r| r.at(theme::scale().index()));
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(drawer_ty.map_or(ty.left.content, |d| d.list_name)))
                    .line_height(px(
                        drawer_ty.map_or(ty.left.line_height, |d| d.list_line_height)
                    ))
                    .text_color(t.text)
                    .child(name)
            })
    }

    pub(in crate::app) fn list_row(
        &self,
        id: impl Into<ElementId>,
        entry: &BrowserEntry,
        selected: bool,
        date: Option<String>,
        icon_theme: &str,
        cx: &App,
    ) -> Stateful<Div> {
        let t = cx.palette();
        let ty = theme::ty();
        let name = entry.name.clone();
        let folder = entry.folder;
        let folder_empty = entry.folder_empty;
        let size_text = entry.size_text.clone();
        let date_text = date.clone().unwrap_or_default();
        let custom = self.file_card(
            &name,
            (folder, folder_empty),
            selected,
            &([date_text.clone(), size_text.clone()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("  ·  ")),
            icon_theme,
            None,
        );
        let height = self
            .skin
            .root(Region::FileCard)
            .paint
            .height_px()
            .map(f32::from)
            .unwrap_or(visuals::files().list_height);

        h_flex()
            .id(id)
            .w_full()
            .h(px(height))
            .when(custom.is_none(), |d| {
                let style = self.skin.root(Region::FileCard);
                style.paint.apply(d, false).gap(px(style.gap_px().into()))
            })
            .items_center()
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(t.hover))
            .map(|row| {
                if let Some(card) = custom {
                    row.child(card)
                } else {
                    row.child(self.list_name(
                        name.clone(),
                        if folder {
                            FileTileIcon::folder(icon_theme.to_owned())
                                .folder_empty(folder_empty)
                                .size_px(visuals::files().icon)
                                .into_any_element()
                        } else {
                            FileTileIcon::file(name.clone(), icon_theme.to_owned())
                                .size_px(visuals::files().icon)
                                .into_any_element()
                        },
                        cx,
                    ))
                    .when(date.is_some(), |row| {
                        row.child(
                            div()
                                .w(px(visuals::files().date_width))
                                .flex_none()
                                .truncate()
                                .text_size(px(ty.left.meta))
                                .line_height(px(ty.right.caption_line_height))
                                .text_color(t.muted)
                                .child(date_text),
                        )
                        .child(
                            div()
                                .w(px(visuals::files().size_width))
                                .flex_none()
                                .text_right()
                                .text_size(px(ty.left.meta))
                                .line_height(px(ty.right.caption_line_height))
                                .text_color(t.muted)
                                .child(size_text),
                        )
                    })
                }
            })
    }
}
#[allow(clippy::too_many_arguments)]
pub(super) fn grid_tile_visuals(
    name: String,
    folder: bool,
    folder_empty: bool,
    icon_theme: String,
    pose: TilePose,
    label_opacity: f32,
    text_color: Rgba,
    drawer_ty: Option<po_theme::visuals::DrawerType>,
) -> (AnyElement, AnyElement) {
    let art = if folder {
        FileTileIcon::folder(icon_theme)
            .folder_empty(folder_empty)
            .size_px(visuals::files().tile_icon)
            .pose(pose)
            .into_any_element()
    } else {
        FileTileIcon::file(name.clone(), icon_theme)
            .size_px(visuals::files().tile_icon)
            .pose(pose)
            .into_any_element()
    };
    let icon_box = div()
        .h(px(visuals::drawer().files.tile_art))
        .w_full()
        .flex()
        .items_center()
        .justify_center()
        .child(art)
        .into_any_element();
    let ty = theme::ty();
    let label = div()
        .w_full()
        .px(px(visuals::spacing().micro))
        .truncate()
        .text_center()
        .text_size(px(drawer_ty.map_or(ty.left.meta, |d| d.tile_name)))
        .line_height(px(
            drawer_ty.map_or(ty.right.caption_line_height, |d| d.tile_line_height)
        ))
        .text_color(text_color)
        .opacity(label_opacity)
        .child(name)
        .into_any_element();
    (icon_box, label)
}
