//! The first row selects a presentation within the active computer. This
//! selection never changes the chat, the workspace, or the remote display.
use super::{ContextDrawer, ContextDrawerEvent, ResolvedComputer};
use crate::{
    app::sessions::Machine,
    features::computers::{AttachmentOwner, PreviewTarget, saved_phone},
    features::{flags::iphone_mirroring_enabled, screen::Stills, settings::PreferencesStore},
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

use po_client::application::computers::attached_devices::{AttachmentId, Kind, Source};

mod android;
mod iphone;
pub(in crate::app) use iphone::Preview as PhonePreview;

/// Resource availability belongs to the device, independently of the
/// computer's remembered Surface. A mirror can never dispatch OpenScreen.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ScreenSource {
    Computer,
    Attachment,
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

pub(super) struct Devices {
    owner: Option<(AttachmentOwner, AttachmentId)>,
    #[cfg(any(test, feature = "dev-capture"))]
    fixture: bool,
    preview: Option<Entity<iphone::Preview>>,
    android: Option<(PreviewTarget, Entity<android::Preview>)>,
    /// What the phone last showed, and when.
    last: Option<(ScreenSurface, i64)>,
    /// The same picture on disk, for the next launch.
    stills: Stills,
    /// Whose pictures `stills` has open.
    scope: Option<String>,
    load: Option<Task<()>>,
}

/// How a phone's picture is filed.
fn still_key(id: AttachmentId) -> String {
    id.0.to_string()
}

impl Devices {
    pub(super) fn showing_phone(&self) -> bool {
        self.preview.is_some() || self.android.is_some()
    }

    pub(super) fn restore(preferences: &Entity<PreferencesStore>, cx: &App) -> Self {
        Self {
            owner: saved_phone(preferences, cx),
            #[cfg(any(test, feature = "dev-capture"))]
            fixture: false,
            preview: None,
            android: None,
            last: None,
            stills: Stills::new("phone-stills", cx),
            scope: None,
            load: None,
        }
    }

    /// Keep what the phone shows right now. A setup window or a phone that is
    /// not mirrored leaves the picture from before.
    fn keep(&mut self, cx: &mut App) {
        let Some(still) = self.preview.as_ref().and_then(|p| p.read(cx).still()) else {
            return;
        };
        let at_ms = crate::clock::now_ms();
        if let Some((_, id)) = &self.owner {
            self.stills
                .save(("phone", &still_key(*id)), &still, at_ms, None);
        }
        self.remember(Some((still, at_ms)), cx);
    }

    fn remember(&mut self, last: Option<(ScreenSurface, i64)>, cx: &mut App) {
        if let Some((old, _)) = std::mem::replace(&mut self.last, last) {
            old.drop_gpu_resources(cx);
        }
    }

    pub(super) fn body(&self) -> Option<AnyElement> {
        if let Some((_, view)) = &self.android {
            return Some(view.clone().into_any_element());
        }
        self.preview.clone().map(IntoElement::into_any_element)
    }
}

impl ContextDrawer {
    pub(in crate::app::right_sidebar) fn active_attachment(
        &self,
        cx: &App,
    ) -> Option<PreviewTarget> {
        if let Some((target, _)) = &self.devices.android {
            return target.valid(&self.preferences, cx).then_some(*target);
        }
        self.devices.preview.as_ref()?;
        self.phone_target(cx)
    }

    pub(in crate::app::right_sidebar) fn open_android(
        &mut self,
        target: PreviewTarget,
        cx: &mut Context<Self>,
    ) {
        if self.panel.is_none()
            || !self.agent_shell
            || self.showing_phone()
            || !self.panes.read(cx).right().open
            || target.apple()
            || !target.valid(&self.preferences, cx)
        {
            return;
        }
        let view = cx.new(|cx| android::Preview::new(target, self.preferences.clone(), cx));
        self.devices.android = Some((target, view));
        cx.emit(ContextDrawerEvent::DevicesChanged);
        cx.notify();
    }

    pub(in crate::app::right_sidebar) fn has_phone(&self, cx: &App) -> bool {
        self.phone_target(cx).is_some()
    }

    pub(in crate::app::right_sidebar) fn phone_target(&self, cx: &App) -> Option<PreviewTarget> {
        let (owner, id) = self.devices.owner.as_ref()?;
        if !iphone_mirroring_enabled(&self.preferences, cx)
            || AttachmentOwner::current(cx).as_ref() != Some(owner)
        {
            return None;
        }
        #[cfg(any(test, feature = "dev-capture"))]
        if self.devices.fixture {
            return Some(owner.target(*id, Source::AppleMirroring));
        }
        let book = &self.preferences.read(cx).state.attached_devices;
        (book.resolve(&owner.storage_key(), *id) == Some(Source::AppleMirroring))
            .then(|| owner.target(*id, Source::AppleMirroring))
    }

    /// A phone that was looked at before, with what it showed then.
    #[cfg(any(test, feature = "dev-capture"))]
    pub(in crate::app::right_sidebar) fn lab_phone(
        &mut self,
        picture: Option<&[u8]>,
        cx: &mut Context<Self>,
    ) {
        self.devices.owner =
            AttachmentOwner::current(cx).map(|o| (o, AttachmentId(uuid::Uuid::new_v4())));
        self.devices.fixture = true;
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
                screen: self.active_attachment(cx).map(|_| ScreenSource::Attachment),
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
        let change = self.showing_phone() || (forget && self.devices.owner.is_some());
        if !change {
            return;
        }
        if let Some((_, view)) = self.devices.android.take() {
            view.update(cx, |v, cx| v.stop(cx));
        }
        if !forget {
            self.devices.keep(cx);
        }
        if let Some(preview) = self.devices.preview.take() {
            preview.update(cx, |p, cx| p.stop(cx));
        }
        if forget {
            self.devices.remember(None, cx);
            self.devices.owner = None;
            self.devices.load = None;
            #[cfg(any(test, feature = "dev-capture"))]
            {
                self.devices.fixture = false;
            }
        }
        self.actions_menu_open = false;
        cx.emit(ContextDrawerEvent::DevicesChanged);
        cx.notify();
    }

    /// Only a deliberate disconnect removes the entry. Losing the preview,
    /// closing a window or switching accounts only releases window resources.
    pub(in crate::app::right_sidebar) fn disconnect_phone(&mut self, cx: &mut Context<Self>) {
        if let Some((target, _)) = self.devices.android.as_ref() {
            let target = *target;
            if target.valid(&self.preferences, cx)
                && let Some(owner) = AttachmentOwner::current(cx)
            {
                self.preferences.update(cx, |store, cx| {
                    store.change(
                        |p| p.attached_devices.remove(&owner.storage_key(), target.id),
                        cx,
                    )
                });
            }
            self.leave_phone(false, cx);
            return;
        }
        if self.showing_phone()
            && self.has_phone(cx)
            && let Some((owner, id)) = &self.devices.owner
        {
            self.devices.stills.remove(("phone", &still_key(*id)));
            self.preferences.update(cx, |store, cx| {
                store.change(
                    |prefs| {
                        prefs.attached_devices.remove(&owner.storage_key(), *id);
                    },
                    cx,
                )
            });
        }
        self.leave_phone(true, cx);
    }

    /// Bring back what the phone last showed to this account. Nothing connects.
    pub(super) fn restore_phone_still(&mut self, cx: &mut Context<Self>) {
        // Unknown while a login is resolving: nothing is read or removed.
        let Some(scope) = AttachmentOwner::current(cx).map(|owner| owner.storage_key()) else {
            return;
        };
        let missing = self.devices.owner.is_some()
            && self.devices.last.is_none()
            && self.devices.load.is_none();
        if self.devices.scope.as_ref() == Some(&scope) && !missing {
            return;
        }
        let work = self.devices.stills.open(&scope, cx);
        self.devices.scope = Some(scope);
        self.devices.load = work.map(|work| {
            cx.spawn(async move |this, cx| {
                let kept = work.await;
                let _ = this.update(cx, |s, cx| {
                    let Some(id) = s.devices.owner.as_ref().map(|(_, id)| still_key(*id)) else {
                        return;
                    };
                    let found = kept
                        .into_iter()
                        .find(|(_, saved)| saved.kind == "phone" && saved.id == id);
                    // What this window has seen since then is newer.
                    if let Some((still, saved)) = found.filter(|_| s.devices.last.is_none()) {
                        s.devices.remember(Some((still, saved.at_ms)), cx);
                        cx.emit(ContextDrawerEvent::DevicesChanged);
                        cx.notify();
                    }
                });
            })
        });
    }

    /// The window closes or the app quits with the phone still on the page.
    pub(super) fn keep_phone_still(&mut self, cx: &mut App) {
        self.devices.keep(cx);
    }

    pub(super) fn finish_phone_stills(&self) {
        self.devices.stills.finish();
    }

    pub(in crate::app::right_sidebar) fn reconcile_phone(&mut self, cx: &mut Context<Self>) {
        if let Some((target, _)) = &self.devices.android {
            if self.agent_shell
                && self.panel.is_some()
                && self.panes.read(cx).right().open
                && target.valid(&self.preferences, cx)
            {
                return;
            }
            self.leave_phone(false, cx);
        }
        #[cfg(any(test, feature = "dev-capture"))]
        let fixture = self.devices.fixture && self.has_phone(cx);
        #[cfg(not(any(test, feature = "dev-capture")))]
        let fixture = false;
        if !fixture {
            let saved = saved_phone(&self.preferences, cx);
            if self.devices.owner != saved {
                self.leave_phone(true, cx);
                if saved.is_some() {
                    self.devices.owner = saved;
                    cx.emit(ContextDrawerEvent::DevicesChanged);
                    cx.notify();
                }
            }
        }
        self.restore_phone_still(cx);
        if self.showing_phone() && (!self.phone_offered(cx) || !self.panes.read(cx).right().open) {
            self.leave_phone(false, cx);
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
        if !self.has_phone(cx) {
            // Only the wizard can hand over a verified first picture.
            let Some(owner) =
                AttachmentOwner::current(cx).filter(|_| preview.read(cx).has_picture())
            else {
                preview.update(cx, |p, cx| p.stop(cx));
                return;
            };
            self.preferences.update(cx, |store, cx| {
                store.change(
                    |prefs| {
                        prefs.attached_devices.add(
                            &owner.storage_key(),
                            "darwin",
                            Source::AppleMirroring,
                            Kind::Phone,
                            "iPhone",
                        );
                    },
                    cx,
                )
            });
            self.devices.owner = saved_phone(&self.preferences, cx);
            if self.devices.owner.is_none() {
                preview.update(cx, |p, cx| p.stop(cx));
                return;
            }
        }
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
