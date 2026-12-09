//! "Let an Agent into this project": one list, on the empty Cloud project
//! and in the Agents dialog. Every Agent that connects from a message is one
//! row, led by the person's own Agents' logos (found on this computer, or
//! already in their Cloud projects), since they all connect the same way and
//! each says who it is when it asks to join. Each chat app this Cloud offers
//! is a row of its own. A row leads to that place's steps, which all end the
//! same way: it asks to join here, and is let in.
use super::chat_apps::{app_name, platform_logo};
use super::{WindowCloud, agent_brand};
use crate::localization::t as tr;
use crate::theme::{self, Theme};
use crate::ui::{
    agent_brands::{self, Brand},
    appearance::ActiveAppearance,
    components::Icon,
};
use crate::workspace::cloud::chat_apps::Platform;
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};
use std::rc::Rc;

/// What a row of the list does when pressed.
pub(in crate::app) type Pick = Rc<dyn Fn(AddTarget, &mut Window, &mut App)>;

/// Where an Agent comes in from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum AddTarget {
    /// Any Agent that connects from a message: the invite.
    Agent,
    /// The project's Agent in a chat of this app.
    Chat(Platform),
}

/// Logos on the Agent row, at most.
const FACES: usize = 4;
const FACE: f32 = 26.;
const FACE_STEP: f32 = 15.;
/// The leading slot every row shares, so the names line up.
const LEAD: f32 = FACE + FACE_STEP * (FACES - 1) as f32;
const ROW: f32 = 52.;
/// The widest the way of asking runs before it gives way to the name.
const HOW_MAX: f32 = 180.;
/// Shown while nothing of the person's own is known.
const COMMON: [&str; 4] = agent_brands::PLACEHOLDER_FACES;

/// The person's own Agents: found on this computer, then the ones in their
/// Cloud projects, as brand ids; the common ones while neither is known
/// (`false`).
pub(in crate::app) fn your_agents(cx: &App) -> (Vec<String>, bool) {
    crate::agent::host::provider_registry::ensure_builtin_providers_registered();
    let mut found: Vec<String> = Vec::new();
    let mut add = |brand: Option<Brand>| {
        if let Some(brand) = brand {
            let id = brand.id.into_owned();
            if !found.contains(&id) {
                found.push(id);
            }
        }
    };
    let installations = crate::features::local_agents::existing_installation_store(cx)
        .map(|store| store.read(cx).inventory().installations)
        .unwrap_or_default();
    for inst in installations.iter().filter(|i| !i.bundled()) {
        let icon_key = inst.runtime.icon_key();
        add(agent_brands::resolve(
            Some(inst.id),
            Some(icon_key.as_str()),
            Some(&inst.label),
        ));
    }
    if let Some(cache) = crate::features::cloud::read_home_details(cx) {
        let mut projects: Vec<&String> = cache.projects().keys().collect();
        projects.sort();
        for project in projects {
            for agent in &cache.projects()[project].agents {
                add(agent_brand(&agent.name, agent.avatar.as_deref()));
            }
        }
    }
    if found.is_empty() {
        (COMMON.iter().map(|s| (*s).to_owned()).collect(), false)
    } else {
        (found, true)
    }
}

/// One logo on a white disc ringed in the ground it stands on, so logos
/// laid over each other stay apart. A logo drawn only in white is inked.
fn face(brand: &Brand, ground: Rgba) -> Div {
    let disc = div()
        .size(px(FACE))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded_full()
        .bg(theme::brand_disc_surface())
        .border_2()
        .border_color(ground);
    let inner = FACE - 4.;
    if agent_brands::tile(brand) {
        return disc.child(agent_brands::artwork(brand, false, inner).rounded_full());
    }
    match agent_brands::disc_mark(brand) {
        Some(mark) => disc.child(
            svg()
                .path(SharedString::from(mark.to_owned()))
                .size(px(inner * 0.62))
                .text_color(theme::brand_disc_ink()),
        ),
        None => disc.child(agent_brands::artwork(
            brand,
            false,
            inner * 0.66 * brand.scale,
        )),
    }
}

/// A chat app's logo on the same disc as the Agents' logos.
fn app_face(platform: Platform, ground: Rgba) -> Div {
    let (logo, fills) = platform_logo(platform);
    let inner = FACE - 4.;
    div()
        .size(px(FACE))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded_full()
        .bg(theme::brand_disc_surface())
        .border_2()
        .border_color(ground)
        .child(
            img(logo)
                .size(px(if fills { inner } else { inner * 0.7 }))
                .flex_none(),
        )
}

/// The logos, each over the last, in a box sized for them (GPUI does not
/// size a flex parent to negative-margin overlap).
fn faces(ids: &[String], ground: Rgba) -> Div {
    let brands: Vec<Brand> = ids
        .iter()
        .filter_map(|id| agent_brands::get(id))
        .take(FACES)
        .collect();
    div()
        .relative()
        .flex_none()
        .w(px(LEAD))
        .h(px(FACE))
        .children(brands.into_iter().enumerate().map(|(i, brand)| {
            div()
                .absolute()
                .top_0()
                .left(px(i as f32 * FACE_STEP))
                .child(face(&brand, ground))
        }))
}

/// What the row says about how it is asked, at the right.
fn how(target: AddTarget) -> &'static str {
    match target {
        AddTarget::Agent => "native.agentsAdd.message",
        AddTarget::Chat(Platform::Slack) => "native.agentsAdd.slackHow",
        AddTarget::Chat(Platform::Telegram) => "native.agentsAdd.telegramHow",
        AddTarget::Chat(Platform::Wecom) => "native.agentsAdd.wecomHow",
    }
}

fn target_key(target: AddTarget) -> &'static str {
    match target {
        AddTarget::Agent => "agent",
        AddTarget::Chat(Platform::Slack) => "slack",
        AddTarget::Chat(Platform::Telegram) => "telegram",
        AddTarget::Chat(Platform::Wecom) => "wecom",
    }
}

/// The list: the Agent row (`agents`, unless this person may not invite),
/// then a row per chat app. `ground` is the surface it stands on; `pick`
/// takes the row pressed.
pub(in crate::app) fn add_list(
    agents: Option<&[String]>,
    yours: bool,
    platforms: &[Platform],
    ground: Rgba,
    t: Theme,
    pick: Pick,
) -> Stateful<Div> {
    let ty = theme::ty().ui;
    let fill = theme::mix(t.text, ground, 0.035);
    let targets = agents
        .map(|_| AddTarget::Agent)
        .into_iter()
        .chain(platforms.iter().map(|&p| AddTarget::Chat(p)));
    let rows = targets.enumerate().map(|(i, target)| {
        let key = target_key(target);
        let (lead, name, under): (AnyElement, String, Option<&str>) = match target {
            AddTarget::Agent => (
                faces(agents.unwrap_or_default(), fill).into_any_element(),
                tr("native.agentsAdd.yours").to_string(),
                Some(if yours {
                    "native.agentsAdd.yoursHint"
                } else {
                    "native.agentsAdd.anyHint"
                }),
            ),
            AddTarget::Chat(platform) => (
                div()
                    .w(px(LEAD))
                    .flex_none()
                    .child(app_face(platform, fill))
                    .into_any_element(),
                app_name(platform),
                None,
            ),
        };
        let pick = pick.clone();
        h_flex()
            .id(SharedString::from(format!("agents-add:{key}")))
            .debug_selector(move || format!("agents-add:{key}"))
            .relative()
            .w_full()
            .h(px(ROW))
            .px(px(12.))
            .gap(px(12.))
            .items_center()
            .cursor(theme::clickable_cursor())
            .hover(move |d| d.bg(t.hover))
            .when(i > 0, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(px(12. + LEAD + 12.))
                        .right_0()
                        .h(px(1.))
                        .bg(t.divider),
                )
            })
            .child(lead)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_size(px(ty.control))
                            .line_height(px(18.))
                            .text_color(t.text)
                            .child(name),
                    )
                    .when_some(under, |d, key| {
                        d.child(
                            div()
                                .truncate()
                                .text_size(px(ty.meta))
                                .line_height(px(16.))
                                .text_color(t.subtle)
                                .child(tr(key)),
                        )
                    }),
            )
            // The name keeps its line; a long way of asking gives way.
            .child(
                div()
                    .min_w_0()
                    .max_w(px(HOW_MAX))
                    .truncate()
                    .text_size(px(ty.meta))
                    .text_color(t.subtle)
                    .child(tr(how(target))),
            )
            .child(
                Icon::new("chevron-right")
                    .with_size(px(14.))
                    .color(t.subtle),
            )
            .on_click(move |_, window, cx| pick(target, window, cx))
    });
    v_flex()
        .id("agents-add")
        .debug_selector(|| "agents-add".into())
        .w_full()
        .overflow_hidden()
        .rounded(px(10.))
        .bg(fill)
        .border_1()
        .border_color(t.divider)
        .children(rows)
}

impl WindowCloud {
    /// A manager can pick between an Agent and a chat: the list shows.
    pub(super) fn can_choose(&self, cx: &App) -> bool {
        let chats = self.chats.read(cx);
        chats.available() && chats.can_manage
    }
    /// Opens the Agents / Add-to-chat dialog explicitly scoped to `project_id`
    /// (used from ADE View's Cloud Machine `⋯` menu, where `session.hosted`
    /// may not match the clicked Cloud Machine).
    pub(in crate::app) fn open_agents_add_for_project(
        &mut self,
        project_id: String,
        project_name: String,
        target: Option<AddTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agents_project_override = Some((project_id, project_name));
        self.sync_cloud_agents(cx);
        self.open_agents_add(target, window, cx);
    }
    /// The Agents dialog on the list, or straight on a place's steps; with
    /// no chat apps to pick from, on the invite.
    pub(in crate::app) fn open_agents_add(
        &mut self,
        target: Option<AddTarget>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agents_panel = false;
        self.show_popover(None, cx);
        self.agents.update(cx, |a, cx| a.open_roster(cx));
        let wait_for_chats = self.agents_project_override.is_some() && !self.chats.read(cx).known;
        match target
            .or_else(|| (!self.can_choose(cx) && !wait_for_chats).then_some(AddTarget::Agent))
        {
            Some(target) => self.pick_add(target, cx),
            None => self.agents_choosing = true,
        }
        if !self.dialog_open(super::DialogKey::Agents, cx) {
            self.open_dialog(super::DialogKey::Agents, cx);
        }
        self.refresh(cx);
    }
    /// A row of the list: its place's steps. A chat app's wait already
    /// under way is picked up where it stands.
    pub(super) fn pick_add(&mut self, target: AddTarget, cx: &mut Context<Self>) {
        self.agents_choosing = false;
        match target {
            AddTarget::Agent => self.agents.update(cx, |a, cx| a.start_invite(cx)),
            AddTarget::Chat(platform) => {
                self.agents.update(cx, |a, cx| a.close_invite(cx));
                self.chats.update(cx, |c, cx| {
                    c.managing = None;
                    c.choose(platform, cx)
                });
            }
        }
        cx.notify();
    }
    /// Back from a place's steps to the list; an invite or a link already
    /// out keeps waiting.
    fn back_to_list(&mut self, cx: &mut Context<Self>) {
        self.agents_choosing = true;
        self.agents.update(cx, |a, cx| a.close_invite(cx));
        self.chats.update(cx, |c, cx| {
            if c.flow.as_ref().is_some_and(|f| !f.waiting()) {
                c.close_add(cx);
            }
        });
        cx.notify();
    }
    /// "‹ All" above a place's steps, when there is a list to go back to.
    pub(super) fn add_back(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.can_choose(cx) {
            return None;
        }
        let t = cx.palette();
        Some(
            h_flex()
                .id("agents-add-back")
                .debug_selector(|| "agents-add-back".into())
                .gap(px(2.))
                .items_center()
                .text_size(px(theme::ty().ui.meta))
                .text_color(t.subtle)
                .cursor(theme::clickable_cursor())
                .hover(move |d| d.text_color(t.text))
                .child(Icon::new("chevron-left").with_size(px(13.)))
                .child(tr("native.agentsAdd.all"))
                .on_click(cx.listener(|s, _, _, cx| s.back_to_list(cx)))
                .into_any_element(),
        )
    }
    /// The dialog's list: a line on what it means, then the rows.
    pub(super) fn agents_choose(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let (agents, yours) = your_agents(cx);
        let invites = self.agents.read(cx).manageable;
        let platforms = self.chats.read(cx).platforms.clone();
        let weak = self.weak.clone();
        v_flex()
            .id("cloud-agents-choose")
            .debug_selector(|| "cloud-agents-choose".into())
            .gap(px(12.))
            .pb(px(4.))
            .child(
                div()
                    .text_size(px(theme::ty().ui.meta))
                    .line_height(px(17.))
                    .text_color(t.subtle)
                    .child(tr("native.agentsAdd.hint")),
            )
            .child(add_list(
                invites.then_some(agents.as_slice()),
                yours,
                &platforms,
                t.overlay,
                t,
                Rc::new(move |target, _, cx| {
                    let _ = weak.update(cx, |s, cx| {
                        s.pick_add(target, cx);
                        s.refresh(cx);
                    });
                }),
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    /// Every row names how it is asked, and every line is in every language.
    #[test]
    fn every_line_exists_in_every_language() {
        let source = include_str!("add.rs").to_owned() + include_str!("../editor_start.rs");
        let keys: std::collections::BTreeSet<&str> = source
            .match_indices("\"native.agentsAdd.")
            .map(|(i, _)| {
                let rest = &source[i + 1..];
                &rest[..rest.find('"').unwrap()]
            })
            .filter(|key| key.len() > "native.agentsAdd.".len())
            .collect();
        assert!(keys.len() >= 10);
        for (code, _) in crate::localization::Locale::choices() {
            let locale = crate::localization::Locale { code: code.into() };
            for key in &keys {
                let value = locale.text(key);
                assert_ne!(value, *key, "{code} lacks {key}");
                assert!(!value.trim().is_empty(), "{code} has empty {key}");
            }
        }
    }

    /// The common Agents are known brands, so the row never stands empty.
    #[test]
    fn the_common_agents_are_brands() {
        // The brands of Agents PuppyOne runs come from the provider catalog,
        // which the app registers at start; a lone test registers it itself.
        crate::agent::host::provider_registry::ensure_builtin_providers_registered();
        assert!(COMMON.iter().all(|id| agent_brands::get(id).is_some()));
    }
}
