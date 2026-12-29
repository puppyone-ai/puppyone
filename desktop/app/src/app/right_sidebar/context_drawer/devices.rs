//! The first row selects a presentation within the active computer. This
//! selection never changes the chat, the workspace, or the remote display.
use super::{ContextDrawer, ContextDrawerEvent, ResolvedComputer};
use crate::{
    app::{cloud_authority, sessions::Machine},
    features::flags::iphone_mirroring_enabled,
    localization::t as tr,
    platform::views::screen::ScreenSurface,
    theme::{self, visuals},
    ui::{
        appearance::ActiveAppearance,
        components::{ComputerMark, tooltip},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;
use po_ui_templates::surface::{Region, Slot};

mod iphone;
pub(in crate::app) use iphone::Preview as PhonePreview;

/// Resource availability belongs to the device, independently of the
/// computer's remembered Surface. A mirror can never dispatch OpenScreen.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ScreenSource {
    Computer,
    IPhoneMirror,
}

pub(in crate::app::right_sidebar) struct Resources {
    pub(super) files: bool,
    pub(super) screen: Option<ScreenSource>,
}

impl Resources {
    pub(in crate::app::right_sidebar) fn visible(&self) -> bool {
        self.files || self.screen.is_some()
    }
}

#[derive(Default)]
pub(super) struct Devices {
    // A local shortcut after the first video frame, scoped to this window and account.
    // Neither a phone identifier nor proof that Apple is still connected.
    added: bool,
    authority: Option<String>,
    preview: Option<Entity<iphone::Preview>>,
    /// What the phone last showed, and when. Memory only, like the shortcut.
    last: Option<(ScreenSurface, i64)>,
}

impl Devices {
    pub(super) fn showing_phone(&self) -> bool {
        self.preview.is_some()
    }

    pub(super) fn added(&self, cx: &App) -> bool {
        self.added && self.authority == cloud_authority::account_key(cx)
    }

    fn remember(&mut self, last: Option<(ScreenSurface, i64)>, cx: &mut App) {
        if let Some((old, _)) = std::mem::replace(&mut self.last, last) {
            old.drop_gpu_resources(cx);
        }
    }

    pub(super) fn body(&self) -> Option<AnyElement> {
        self.preview.clone().map(IntoElement::into_any_element)
    }
}

impl ContextDrawer {
    pub(in crate::app::right_sidebar) fn has_phone(&self, cx: &App) -> bool {
        iphone_mirroring_enabled(&self.preferences, cx) && self.devices.added(cx)
    }

    /// A phone that was looked at before, with what it showed then.
    #[cfg(any(test, feature = "dev-capture"))]
    pub(in crate::app::right_sidebar) fn lab_phone(
        &mut self,
        picture: Option<&[u8]>,
        cx: &mut Context<Self>,
    ) {
        self.devices.added = true;
        self.devices.authority = cloud_authority::account_key(cx);
        let last = picture
            .and_then(ScreenSurface::from_png)
            .map(|still| (still, crate::clock::now_ms() - 3 * 60 * 60 * 1_000));
        self.devices.remember(last, cx);
        cx.emit(ContextDrawerEvent::DevicesChanged);
        cx.notify();
    }

    pub(in crate::app::right_sidebar) fn phone_last(&self) -> Option<&(ScreenSurface, i64)> {
        self.devices.last.as_ref()
    }

    pub(in crate::app::right_sidebar) fn showing_phone(&self) -> bool {
        self.devices.showing_phone()
    }

    pub(in crate::app::right_sidebar) fn resources(&self, cx: &App) -> Resources {
        if self.showing_phone() {
            Resources {
                files: false,
                screen: self.has_phone(cx).then_some(ScreenSource::IPhoneMirror),
            }
        } else {
            Resources {
                files: true,
                screen: self
                    .screen_tab_available(cx)
                    .then_some(ScreenSource::Computer),
            }
        }
    }

    /// A custom header owns its own layout. Never put local mirroring on a
    /// remote host, the Home overlay, or a hand-authored template.
    pub(in crate::app::right_sidebar) fn two_rows(&self, cx: &App) -> bool {
        let skin = &self.files_browser.read(cx).skin;
        skin.regions.drawer_header.is_none()
            && skin.root(Region::Drawer).find(Slot::DrawerHeader).is_some()
    }

    /// The wall can link to the local phone without starting a preview.
    pub(in crate::app::right_sidebar) fn supports_local_phone(&self, cx: &App) -> bool {
        self.agent_shell
            && iphone_mirroring_enabled(&self.preferences, cx)
            && (self.panel.is_some() || self.two_rows(cx))
    }

    pub(in crate::app::right_sidebar) fn phone_offered(&self, cx: &App) -> bool {
        self.allow_phone
            // Beside the chat's own computer it is This Mac's; on a side that
            // shows every device it does not depend on the chat.
            && (self.panel.is_some()
                || (self.host.read(cx).project.is_none()
                    && self.active_machine(cx) == Some(Machine::Local)))
            && self.supports_local_phone(cx)
    }

    pub(in crate::app::right_sidebar) fn leave_phone(
        &mut self,
        forget: bool,
        cx: &mut Context<Self>,
    ) {
        let change = self.showing_phone() || (forget && self.devices.added);
        if !change {
            return;
        }
        if let Some(preview) = self.devices.preview.take() {
            if !forget && let Some(still) = preview.read(cx).still() {
                self.devices
                    .remember(Some((still, crate::clock::now_ms())), cx);
            }
            preview.update(cx, |p, cx| p.stop(cx));
        }
        if forget {
            self.devices.remember(None, cx);
            self.devices = Devices::default();
        }
        self.actions_menu_open = false;
        cx.emit(ContextDrawerEvent::DevicesChanged);
        cx.notify();
    }

    pub(in crate::app::right_sidebar) fn reconcile_phone(&mut self, cx: &mut Context<Self>) {
        let forget = (self.devices.added || self.showing_phone())
            && (!iphone_mirroring_enabled(&self.preferences, cx)
                || self.devices.authority != cloud_authority::account_key(cx));
        if forget
            || (self.showing_phone()
                && (!self.phone_offered(cx) || !self.panes.read(cx).right().open))
        {
            self.leave_phone(forget, cx);
        }
    }

    pub(in crate::app::right_sidebar) fn select_phone(&mut self, cx: &mut Context<Self>) {
        if self.showing_phone() || !self.panes.read(cx).right().open || !self.phone_offered(cx) {
            return;
        }
        if !self.has_phone(cx) {
            cx.emit(ContextDrawerEvent::AddPhone);
            return;
        }
        let preview = cx.new(iphone::Preview::new);
        self.attach_phone(preview, cx);
    }

    pub(in crate::app::right_sidebar) fn attach_phone(
        &mut self,
        preview: Entity<PhonePreview>,
        cx: &mut Context<Self>,
    ) {
        if self.showing_phone() || !self.panes.read(cx).right().open || !self.phone_offered(cx) {
            return;
        }
        if preview.read(cx).has_picture() {
            self.devices.added = true;
        }
        self.devices.authority = cloud_authority::account_key(cx);
        self.devices.preview = Some(preview);
        self.actions_menu_open = false;
        self.preview_crumbs_menu_open = false;
        cx.emit(ContextDrawerEvent::DevicesChanged);
        cx.notify();
    }

    pub(super) fn device_tabs(
        &self,
        computer: &ResolvedComputer,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let ty = theme::ty().left;
        let dims = visuals::drawer();
        let colors = t.drawer_colors();
        let phone = self.showing_phone();
        let added = self.has_phone(cx);
        let tab = |id: &'static str, label: String, selected: bool, mark: AnyElement| {
            gpui_kit::base::Button::new(id)
                .debug_selector(move || id.into())
                .accessibility_label(label.clone())
                .tooltip(tooltip(label.clone()))
                .h(px(theme::control_compact()))
                .min_w_0()
                .flex_shrink(1.)
                .flex()
                .items_center()
                .gap(px(visuals::spacing().inline))
                .px(px(visuals::spacing().normal))
                .rounded(px(visuals::corners().button))
                .when(selected, |d| d.bg(colors.selected))
                .when(!selected, |d| {
                    d.cursor(theme::navigation_cursor())
                        .hover(move |s| s.bg(colors.hover).text_color(t.text))
                })
                .text_size(px(ty.content))
                .line_height(px(ty.line_height))
                .font_weight(if selected {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if selected { t.text } else { t.muted })
                .child(mark)
                .child(
                    div()
                        .flex_shrink(1.)
                        .min_w_0()
                        .max_w(px(dims.widths.name))
                        .truncate()
                        .child(label),
                )
        };
        let computer_tab = tab(
            "inspector-device-computer",
            computer.label.clone(),
            !phone,
            div()
                .flex_none()
                .debug_selector(|| "inspector-device-computer-mark".into())
                .child(
                    ComputerMark::from_identity(&computer.identity)
                        .size(dims.controls.mark)
                        .busy(computer.busy, format!("drawer-device-{}", computer.key)),
                )
                .into_any_element(),
        )
        .on_click(cx.listener(|drawer, _, _, cx| drawer.leave_phone(false, cx)));
        h_flex()
            .min_w_0()
            .flex_shrink(1.)
            .overflow_hidden()
            .child(computer_tab)
            .when(self.phone_offered(cx), |row| {
                let icon = phone_mark(
                    if added {
                        theme::computer_mark_body(computer.identity.color, t.dark)
                    } else {
                        t.muted
                    },
                    dims.controls.mark,
                    !added,
                );
                let (id, label) = if added {
                    ("inspector-device-iphone", "iPhone")
                } else {
                    ("inspector-device-connect", tr("ade.iphone.connect"))
                };
                row.child(
                    tab(id, label.to_owned(), phone, icon)
                        .on_click(cx.listener(|drawer, _, _, cx| drawer.select_phone(cx))),
                )
            })
            .into_any_element()
    }
}

pub(in crate::app) fn phone_mark(color: Rgba, height: f32, empty: bool) -> AnyElement {
    let edge = height * 0.53;
    div()
        .w(px(edge))
        .h(px(height))
        .flex_none()
        .rounded(px(height * 0.14))
        .border_color(color)
        .border(px((height * 0.08).max(1.)))
        .flex()
        .flex_col()
        .justify_end()
        .items_center()
        .when(empty, |d| d.opacity(0.6))
        .when(!empty, |d| {
            d.child(
                div()
                    .w(px(edge * 0.4))
                    .h(px((height * 0.06).max(1.)))
                    .mb(px(height * 0.06))
                    .rounded_full()
                    .bg(color),
            )
        })
        .into_any_element()
}
