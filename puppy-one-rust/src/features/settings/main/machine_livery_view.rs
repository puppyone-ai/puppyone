//! Settings CloudMachine Livery picker (`SpaceLiverySettings`):
//! 6 deterministic pattern families (`camo`, `stars`, `tartan`, `topo`,
//! `crackle`, `signal`), live mini header/tray preview with frosted decals and
//! CloudMachine member faces, `"Reroll (same family)"` button, and `No.XXXX` serial.
//!
//! Shown for **every** CloudMachine:
//! - Personal CloudMachine on `Page::Account` (always owned & editable by the signed-in user)
//! - Team CloudMachine on `Page::SpaceSettings` and `Page::Space` (editable by owner)
//!
//! Saves optimistically: updates `global_machines` immediately on click so every
//! Header, ADE composer place tray, `MachineMark`, and place menu chip repaints on
//! the very next frame with zero loading flicker, while coalescing rapid clicks
//! into a single debounced `PUT /organizations/{id}` request.
use super::super::settings_workspace_surface::SettingsWorkspaceSurface;
use crate::localization::t as tr;
use crate::theme::{self, Theme};
use crate::ui::components::{
    Button, SettingRow, SettingsNote, SettingsSubsection, MachineMark, MachineMarkSize,
};
use crate::ui::livery::{LiverySurface, livery_plate, livery_rgba};
use crate::workspace::cloud::livery::{
    LIVERY_SEED_MODULO, LiveryFamily, LiveryStarMember, format_livery_serial,
    member_avatar_color, member_avatar_initial, reroll_livery_seed, resolve_livery_accent,
};
use crate::workspace::cloud::machines::CloudMachine;
use gpui::{prelude::*, *};
use gpui_kit::base::{Disableable as _, h_flex, v_flex};
use std::time::Duration;

const SAVE_DEBOUNCE: Duration = Duration::from_millis(180);

impl SettingsWorkspaceSurface {
    /// Optimistically apply a new livery for `org_id` locally and debounce
    /// the `PUT /organizations/{id}` save so rapid family clicks or rerolls
    /// never flicker or drop intermediate choices.
    pub(super) fn apply_space_livery(
        &mut self,
        org_id: String,
        family: LiveryFamily,
        seed: u32,
        cx: &mut Context<Self>,
    ) {
        let safe_seed = seed % LIVERY_SEED_MODULO;
        crate::features::cloud::global_machines(cx).update(cx, |spaces, cx| {
            spaces.set_machine_livery(&org_id, family, safe_seed, cx);
        });
        let Some(client) = crate::features::cloud::services_client(cx) else {
            return;
        };
        self.space_page.livery_save_seq += 1;
        let seq = self.space_page.livery_save_seq;
        self.space_page.livery_failed = false;
        self.space_page.livery_save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DEBOUNCE).await;
            let save_org = org_id.clone();
            let result = cx
                .background_spawn(async move { client.update_space_livery(&save_org, family, safe_seed) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.space_page.livery_save_seq != seq {
                    return;
                }
                match result {
                    Ok(()) => {
                        s.space_page.livery_failed = false;
                        crate::features::cloud::global_machines(cx)
                            .update(cx, |spaces, cx| spaces.ensure(true, true, true, cx));
                    }
                    Err(_) => {
                        s.space_page.livery_failed = true;
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// CloudMachine Livery picker subsection for `space`.
    pub(in crate::features::settings) fn space_livery_subsection(
        &self,
        space: &CloudMachine,
        editable: bool,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let spec = space.livery();
        let space_name = crate::features::cloud::machine_name(space);
        let accent = livery_rgba(resolve_livery_accent(spec.family, spec.seed), 1.0);
        let plate = livery_plate(t.dark);
        let ui = &theme::ty().ui;
        let org_id = space.id.clone();

        // Preview faces from real CloudMachine members when loaded for this CloudMachine, else
        // the signed-in account / CloudMachine initial.
        let members_for_space: Vec<(String, String, bool, bool)> = if self.space_page.org()
            == Some(space.id.as_str())
            && !self.space_page.members.is_empty()
        {
            self.space_page
                .members
                .iter()
                .take(3)
                .enumerate()
                .map(|(idx, m)| {
                    (
                        m.user_id.clone(),
                        member_avatar_initial(m.display_name.as_deref(), m.email.as_deref()),
                        idx < 2,
                        idx == 0,
                    )
                })
                .collect()
        } else {
            let initial = crate::features::cloud::account::snapshot(cx)
                .and_then(|s| s.account)
                .map(|a| member_avatar_initial(None, Some(&a.email)))
                .unwrap_or_else(|| member_avatar_initial(Some(&space_name), None));
            vec![(space.id.clone(), initial, true, true)]
        };

        let star_members: Vec<LiveryStarMember> = members_for_space
            .iter()
            .map(|(id, _, here, working)| LiveryStarMember {
                id: id.clone(),
                here: *here,
                working: *working,
            })
            .collect();

        // 6 family swatch buttons (`84×30`), laid out in a clean 3×2 grid.
        let mut family_cards = h_flex().flex_wrap().max_w(px(320.)).gap(px(10.));
        for (idx, family) in LIVERY_FAMILIES_LIST.iter().copied().enumerate() {
            let selected = family == spec.family;
            let card_org = org_id.clone();
            let seed = spec.seed;
            let ring_color = if selected {
                t.text
            } else {
                theme::fade(t.border, 0.0)
            };
            let swatch = div()
                .p(px(2.))
                .rounded(px(8.))
                .border(px(1.5))
                .border_color(ring_color)
                .child(
                    LiverySurface::new(crate::workspace::cloud::livery::LiverySpec {
                        family,
                        seed,
                    })
                    .size(84., 30.)
                    .rounded(6.)
                    .preview_mode(true)
                    .inner_border(true),
                );
            family_cards = family_cards.child(
                v_flex()
                    .id(("space-livery-family", idx))
                    .debug_selector(move || format!("space-livery-option:{}", family.key()))
                    .items_center()
                    .gap(px(5.))
                    .when(editable, |d| d.cursor(theme::clickable_cursor()))
                    .when(!editable, |d| d.opacity(0.75))
                    .child(swatch)
                    .child(
                        div()
                            .text_size(px(ui.caption))
                            .font_weight(if selected {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if selected { t.text } else { t.muted })
                            .child(tr(family.label_key())),
                    )
                    .when(editable, |d| {
                        d.on_click(cx.listener(move |s, _, _, cx| {
                            s.apply_space_livery(card_org.clone(), family, seed, cx);
                        }))
                    }),
            );
        }

        // Live 40px mini header/tray preview with frosted decals.
        let mut preview_faces = h_flex().items_center();
        for (idx, (id, initial, _, working)) in members_for_space.iter().enumerate() {
            let bg = livery_rgba(member_avatar_color(id), 1.0);
            let mut face = div()
                .relative()
                .flex_none()
                .size(px(18.))
                .when(idx > 0, |d| d.ml(px(-3.)))
                .rounded_full()
                .bg(bg)
                .border(px(1.5))
                .border_color(plate.solid)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(9.5))
                .line_height(px(9.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Rgba { r: 1., g: 1., b: 1., a: 1. })
                .child(initial.clone());
            if *working {
                face = face.child(
                    div()
                        .absolute()
                        .inset(px(-3.))
                        .rounded_full()
                        .border(px(1.5))
                        .border_color(accent),
                );
            }
            preview_faces = preview_faces.child(face);
        }

        let preview_banner = div()
            .debug_selector(|| "space-livery-preview".into())
            .relative()
            .w_full()
            .max_w(px(420.))
            .h(px(40.))
            .rounded(px(8.))
            .overflow_hidden()
            .border(px(0.5))
            .border_color(Rgba { r: 0., g: 0., b: 0., a: 0.18 })
            .child(
                div().absolute().inset_0().child(
                    LiverySurface::new(spec)
                        .rounded(8.)
                        .members(star_members)
                        .free_span_ratio(0.32, 0.70)
                        .preview_mode(true),
                ),
            )
            .child(
                h_flex()
                    .relative()
                    .size_full()
                    .px(px(8.))
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .h(px(24.))
                            .px(px(6.))
                            .gap(px(6.))
                            .items_center()
                            .rounded(px(6.))
                            .bg(plate.bg)
                            .border(px(0.5))
                            .border_color(plate.edge)
                            .shadow(plate.shadow.clone())
                            .child(
                                MachineMark::new(0, "S")
                                    .size(MachineMarkSize::Medium)
                                    .livery(spec),
                            )
                            .child(
                                div()
                                    .max_w(px(160.))
                                    .truncate()
                                    .text_size(px(ui.caption))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text)
                                    .child(space_name),
                            ),
                    )
                    .child(
                        h_flex()
                            .h(px(24.))
                            .px(px(6.))
                            .items_center()
                            .rounded_full()
                            .bg(plate.bg)
                            .border(px(0.5))
                            .border_color(plate.edge)
                            .shadow(plate.shadow)
                            .child(preview_faces),
                    ),
            );

        let reroll_org = org_id;
        let next_seed = reroll_livery_seed(spec.seed);
        let family_now = spec.family;
        let serial_label = format!(
            "{} {}",
            tr(spec.family.label_key()),
            format_livery_serial(spec.seed)
        );
        let controls = h_flex()
            .items_center()
            .gap(px(10.))
            .when(editable, |d| {
                d.child(
                    Button::new("space-livery-reroll")
                        .debug_selector(|| "space-livery-reroll".into())
                        .label(tr("settings.space.livery.reroll"))
                        .disabled(!editable)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.apply_space_livery(reroll_org.clone(), family_now, next_seed, cx);
                        })),
                )
            })
            .child(
                div()
                    .debug_selector(|| "space-livery-serial".into())
                    .font_family(theme::mono())
                    .text_size(px(ui.caption))
                    .text_color(t.subtle)
                    .child(serial_label),
            );

        let row_label = |title: &str, desc: &str| {
            v_flex()
                .max_w(px(230.))
                .gap(px(3.))
                .child(div().text_color(t.text).child(title.to_owned()))
                .child(
                    div()
                        .text_size(px(ui.caption))
                        .line_height(px(16.))
                        .text_color(t.subtle)
                        .whitespace_normal()
                        .child(desc.to_owned()),
                )
        };

        v_flex()
            .id("space-livery-section")
            .debug_selector(|| "space-livery-settings".into())
            .w_full()
            .gap(px(6.))
            .child(
                SettingsSubsection::new()
                    .title(tr("settings.space.livery.title"))
                    .child(
                        SettingRow::new("")
                            .items_start()
                            .py(px(10.))
                            .label_element(row_label(
                                tr("settings.space.livery.title"),
                                tr("settings.space.livery.description"),
                            ))
                            .control(family_cards),
                    )
                    .child(
                        SettingRow::new("")
                            .items_start()
                            .py(px(10.))
                            .label_element(row_label(
                                tr("settings.space.livery.current"),
                                tr("settings.space.livery.currentHint"),
                            ))
                            .control(
                                v_flex()
                                    .w_full()
                                    .max_w(px(360.))
                                    .gap(px(10.))
                                    .child(preview_banner)
                                    .child(controls),
                            ),
                    ),
            )
            .when(self.space_page.livery_failed, |d| {
                d.child(SettingsNote::new(tr("native.space.failed")).danger())
            })
            .into_any_element()
    }
}

const LIVERY_FAMILIES_LIST: [LiveryFamily; 6] = LiveryFamily::ALL;
