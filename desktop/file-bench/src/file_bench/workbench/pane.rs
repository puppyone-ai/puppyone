//! Pane chrome (editor-workbench EditorPaneChrome / EditorPaneActionsMenu,
//! desktop-editor-split-view.css): the ⋯ handle centred 4px below the pane's
//! top edge — revealed while the pointer is in the pane's leading third, over
//! the handle, or while its menu is open — and the actions menu anchored
//! 4px below it: the editor's segmented mode control, find, open in the
//! default app and close, then the editor's view toggles and commands.
use crate::{
    localization::t,
    theme::{self, Theme, metric},
    ui::components::{Icon, Menu, MenuItem, SurfaceElevation, tooltip},
};
use gpui::{prelude::*, *};
use std::rc::Rc;

/// `PANE_HANDLE_REVEAL_RATIO`.
pub const REVEAL_RATIO: f32 = 1. / 3.;
const MENU_MAX_HEIGHT: f32 = 360.;
/// Top offset of the floating micro-pill handle inside its pane.
pub const HANDLE_TOP: f32 = 4.;
/// Width of the unified micro-pill handle (`⋯`).
pub const HANDLE_WIDTH: f32 = 34.;
/// Height of the unified micro-pill handle (`⋯`).
pub const HANDLE_HEIGHT: f32 = 16.;
/// Full-pill corner radius (`HANDLE_HEIGHT / 2`).
pub const HANDLE_RADIUS: f32 = HANDLE_HEIGHT / 2.;
/// Height of the docked fallback strip when a native WebView backend cannot
/// cut floating holes without hiding the entire view (e.g. Win32 WebView2).
pub const DOCKED_STRIP_HEIGHT: f32 = 22.;
/// The menu's top inside its pane: the 16px pill handle 4px down, then a 4px gap.
const MENU_TOP: f32 = HANDLE_TOP + HANDLE_HEIGHT + 4.;

/// `useAnchoredOverlayPosition` with `placementPreference: "below"`: the
/// menu stays below its handle and scrolls within the space left above the
/// window's 8px margin, up to its 360px maximum.
fn menu_max_height(pane_top: f32, top_offset: f32, viewport_height: f32) -> f32 {
    (viewport_height - pane_top - top_offset - 8.).clamp(1., MENU_MAX_HEIGHT)
}

/// Where a pane menu draws: its pane, vertical offsets, and the height of the
/// window it must stay inside.
#[derive(Clone, Copy, Debug)]
pub struct MenuPlace {
    pub pane: Bounds<Pixels>,
    pub viewport_height: Pixels,
    /// Extra top inset above the handle (headerless pane chrome).
    pub top_inset: f32,
    /// Whether the handle sits in a docked strip above the pane body.
    pub docked: bool,
}
const ACTION: f32 = 28.;

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub id: &'static str,
    pub icon: &'static str,
    pub label: SharedString,
}

/// `EditorPaneMenuSegmentedControl`.
#[derive(Clone, Debug, PartialEq)]
pub struct Segmented {
    pub label: SharedString,
    pub options: Vec<Segment>,
    pub value: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ItemKind {
    /// Toggles keep the menu open.
    Toggle(bool),
    Command {
        disabled: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: &'static str,
    pub label: SharedString,
    pub kind: ItemKind,
}

/// A document's own Header switch (`EditorPaneMenuToggle` with `icon`).
#[derive(Clone, Debug, PartialEq)]
pub struct Switch {
    pub id: &'static str,
    pub icon: &'static str,
    pub label: SharedString,
    pub checked: bool,
}

/// What the pane's editor contributes (`EditorPaneMenuContribution` plus
/// the find command and the external opener).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contribution {
    pub segmented: Option<Segmented>,
    pub toggles: Vec<Switch>,
    pub items: Vec<Item>,
    pub find: bool,
    pub open_external: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Segment(&'static str),
    Find,
    OpenExternal,
    Close,
    Item(&'static str),
}

impl Contribution {
    /// Every focusable menu item in order, with what it does.
    pub fn entries(&self) -> Vec<Action> {
        let mut out: Vec<Action> = self
            .segmented
            .iter()
            .flat_map(|s| s.options.iter().map(|o| Action::Segment(o.id)))
            .collect();
        if self.find {
            out.push(Action::Find);
        }
        if self.open_external {
            out.push(Action::OpenExternal);
        }
        out.push(Action::Close);
        out.extend(
            self.items
                .iter()
                .filter(|i| !matches!(i.kind, ItemKind::Command { disabled: true }))
                .map(|i| Action::Item(i.id)),
        );
        out
    }

    /// Whether running an entry closes the menu (`runAndClose`; toggles and
    /// segments stay open).
    pub fn closes(&self, action: &Action) -> bool {
        match action {
            Action::Segment(_) => false,
            Action::Item(id) => !self
                .items
                .iter()
                .any(|i| i.id == *id && matches!(i.kind, ItemKind::Toggle(_))),
            _ => true,
        }
    }
}

/// Chrome state owned by the pane.
pub struct PaneChrome {
    pub open: bool,
    /// The pointer is in the reveal zone.
    pub hot: bool,
    pub focus: FocusHandle,
    pub selected: usize,
    /// `:focus-visible` after keyboard navigation.
    pub keyboard: bool,
    /// The menu's scroller.
    pub scroll: ScrollHandle,
}

impl PaneChrome {
    pub fn new(focus: FocusHandle) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            open: false,
            hot: false,
            focus,
            selected: 0,
            keyboard: false,
        }
    }

    pub fn revealed(&self) -> bool {
        self.hot || self.open
    }

    /// `isPointInPaneHandleRevealZone`.
    pub fn reveal_zone(bounds: Bounds<Pixels>, position: Point<Pixels>) -> bool {
        bounds.contains(&position)
            && position.y < bounds.origin.y + bounds.size.height * REVEAL_RATIO
    }

    /// Arrow keys / Home / End over the menu items; returns the entry Enter
    /// / Space activates.
    pub fn key(&mut self, key: &str, count: usize) -> Option<usize> {
        let (selected, moved, run) = menu_key(self.selected, key, count);
        self.selected = selected;
        self.keyboard |= moved;
        run
    }
}

/// One key over `count` menu entries: the new selection, whether it moved,
/// and the entry to run.
pub fn menu_key(selected: usize, key: &str, count: usize) -> (usize, bool, Option<usize>) {
    if count == 0 {
        return (0, false, None);
    }
    let selected = selected.min(count - 1);
    match key {
        "down" | "right" => ((selected + 1) % count, true, None),
        "up" | "left" => ((selected + count - 1) % count, true, None),
        "home" => (0, true, None),
        "end" => (count - 1, true, None),
        "enter" | "space" => (selected, false, Some(selected)),
        _ => (selected, false, None),
    }
}

type OnAction = Rc<dyn Fn(Action, &mut Window, &mut App)>;
type OnDismiss = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type OnKey = Rc<dyn Fn(&KeyDownEvent, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct PaneDrag {
    pub owner: EntityId,
    pub slot: u64,
    /// The pane's bounds in the window, which its preview takes the shape
    /// and a bitmap of.
    pub pane: Option<Bounds<Pixels>>,
    /// Live pane bounds populated by the host's measurement canvas without
    /// forcing an extra initial re-render.
    pub live_bounds: Option<Rc<std::cell::Cell<Option<Bounds<Pixels>>>>>,
}

impl PaneDrag {
    pub fn resolved_pane(&self) -> Option<Bounds<Pixels>> {
        self.pane
            .or_else(|| self.live_bounds.as_ref().and_then(|b| b.get()))
    }
}
/// The unified micro-pill handle (`.desktop-editor-pane-handle-shell` / `-handle`).
///
/// Every editor pane — pure GPUI (Markdown, Code, CSV, PDF, Image) and native
/// WebView (HTML, Whiteboard, Office, Structured, Media, App Preview) — shares
/// the same rounded pill capsule so it stays legible over both light documents
/// and dark/vivid HTML pages. When floating (`!docked`) and revealed, the pill
/// reports its exact rounded bounds to `ui::native_cover` so cutout-capable
/// WebView hosts (`WKWebView`) punch a matching rounded hole with click/drag
/// pass-through. On WebView backends that cannot cut floating holes (`docked`),
/// the same pill sits centered in a slim canvas strip above the WebView.
#[allow(clippy::too_many_arguments)]
pub fn handle(
    dark: bool,
    revealed: bool,
    open: bool,
    top_inset: f32,
    docked: bool,
    cutout_native: bool,
    name: &str,
    label: SharedString,
    drag: Option<PaneDrag>,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let t_ = Theme::new(dark);
    let pill_bg = theme::mix(t_.overlay, t_.panel_raised, 0.92);
    let pill_border = if dark {
        theme::alpha(t_.border, 0.92)
    } else {
        theme::mix(t_.border_subtle, Rgba::default(), 0.92)
    };
    let pill_border_hover = theme::mix(t_.muted, t_.border, 0.45);
    let dot_color = if open {
        t_.text
    } else {
        theme::mix(t_.muted, Rgba::default(), 0.78)
    };
    let dot_hover = t_.text;
    let shadow = theme::elevation_low(&t_);
    let dot = || {
        div()
            .size(px(2.5))
            .rounded_full()
            .bg(dot_color)
            .group_hover("desktop-editor-pane-handle", move |s| s.bg(dot_hover))
    };
    let pill = div()
        .id("desktop-editor-pane-handle")
        .debug_selector({
            let name = name.to_owned();
            move || format!("pane-handle:{name}")
        })
        .group("desktop-editor-pane-handle")
        .relative()
        .w(px(HANDLE_WIDTH))
        .h(px(HANDLE_HEIGHT))
        .rounded(px(HANDLE_RADIUS))
        .border_1()
        .border_color(if open { pill_border_hover } else { pill_border })
        .bg(pill_bg)
        .shadow(vec![shadow])
        .hover(move |s| s.border_color(pill_border_hover))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(3.))
        .cursor(CursorStyle::OpenHand)
        .tooltip(tooltip(label))
        .when_some(drag, |d, drag| {
            d.on_drag(drag, |drag, offset, window, cx| {
                super::pane_preview::PanePreview::start(drag, offset, window, cx)
            })
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| on_toggle(window, cx))
        .child(dot())
        .child(dot())
        .child(dot())
        .when(!docked && revealed && cutout_native, |d| {
            // `-1.` expands out of the 1px border box so the rounded cutout
            // matches the pill's outer border edge (`34 × 16`) without clipping it.
            d.child(crate::ui::native_cover::reporter(-1., HANDLE_RADIUS))
        });

    if docked {
        return div()
            .id("desktop-editor-pane-handle-shell")
            .group("desktop-editor-pane-handle-shell")
            .flex_none()
            .h(px(DOCKED_STRIP_HEIGHT))
            .w_full()
            .bg(t_.canvas)
            .border_b_1()
            .border_color(t_.divider)
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .opacity(if revealed || open { 1. } else { 0.72 })
                    .hover(|s| s.opacity(1.))
                    .child(pill),
            )
            .into_any_element();
    }

    div()
        .id("desktop-editor-pane-handle-shell")
        .group("desktop-editor-pane-handle-shell")
        .absolute()
        .top(px(HANDLE_TOP + top_inset))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            div()
                .w(px(52.))
                .h(px(20.))
                .flex()
                .justify_center()
                .items_start()
                .opacity(if revealed { 1. } else { 0. })
                .hover(|s| s.opacity(1.))
                .child(pill),
        )
        .into_any_element()
}

/// The actions menu: centred under the handle (gap 4), content-sized,
/// within the pane less 8px margins, at most 360px tall.
pub fn menu(
    chrome: &PaneChrome,
    contribution: &Contribution,
    dark: bool,
    place: MenuPlace,
    on_action: OnAction,
    on_dismiss: OnDismiss,
    on_key: OnKey,
) -> Option<AnyElement> {
    let MenuPlace {
        pane,
        viewport_height,
        top_inset,
        docked,
    } = place;
    if !chrome.open {
        return None;
    }
    let t_ = Theme::new(dark);
    let selected = chrome.keyboard.then_some(chrome.selected);
    let mut index = 0;
    let mut next = || {
        let i = index;
        index += 1;
        i
    };
    let icon_button = |id: ElementId,
                       icon: &'static str,
                       label: SharedString,
                       show_tooltip: bool,
                       fg: Rgba,
                       hover_bg: Rgba,
                       hover_fg: Rgba,
                       focused: bool,
                       action: Action,
                       on_action: OnAction| {
        gpui_kit::base::Button::new(id)
            .accessibility_label(label.clone())
            .size(px(ACTION))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .cursor(theme::clickable_cursor())
            .when(focused, |d| d.bg(hover_bg))
            .hover(move |s| s.bg(hover_bg))
            .when(show_tooltip, |d| d.tooltip(tooltip(label)))
            .on_click(move |_, window, cx| on_action(action.clone(), window, cx))
            .child(Icon::new(icon).color(if focused { hover_fg } else { fg }))
    };
    let mut primary = div().flex().items_center().gap(px(3.));
    if let Some(segmented) = &contribution.segmented {
        let mut group = div().flex().gap(px(1.)).h(px(ACTION));
        for option in &segmented.options {
            let n = next();
            let checked = option.id == segmented.value;
            let focused = selected == Some(n);
            let bg = if checked {
                t_.selected
            } else if focused {
                t_.hover
            } else {
                Rgba::default()
            };
            let fg = if checked || focused {
                t_.text
            } else {
                t_.muted
            };
            let action = Action::Segment(option.id);
            let on_action = on_action.clone();
            let hover = t_.hover;
            group = group.child(
                div()
                    .id(("desktop-editor-pane-menu-segment", n))
                    .size(px(ACTION))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .bg(bg)
                    .cursor(theme::clickable_cursor())
                    .when(!checked, |d| d.hover(move |s| s.bg(hover)))
                    .tooltip(tooltip(option.label.clone()))
                    .on_click(move |_, window, cx| on_action(action.clone(), window, cx))
                    .child(
                        svg()
                            .path(format!("icons/{}.svg", option.icon))
                            .size(px(12.))
                            .text_color(fg),
                    ),
            );
        }
        primary = primary.child(group);
    }
    let mut end = div().flex().items_center().gap(px(3.));
    if contribution.segmented.is_some() {
        end = end.child(
            div()
                .w(px(1.))
                .h(px(18.))
                .mx(px(3.))
                .flex_shrink_0()
                .bg(t_.divider),
        );
    }
    if contribution.find {
        let n = next();
        end = end.child(icon_button(
            "desktop-editor-pane-menu-find".into(),
            "search",
            t("editor.find.label").into(),
            false,
            t_.muted,
            t_.hover,
            t_.text,
            selected == Some(n),
            Action::Find,
            on_action.clone(),
        ));
    }
    if contribution.open_external {
        let n = next();
        end = end.child(icon_button(
            "desktop-editor-pane-menu-external".into(),
            "external-link",
            t("editor.openDefaultApp").into(),
            true,
            t_.muted,
            t_.hover,
            t_.text,
            selected == Some(n),
            Action::OpenExternal,
            on_action.clone(),
        ));
    }
    let n = next();
    end = end.child(icon_button(
        "desktop-editor-pane-menu-close".into(),
        "x",
        t("editor.panes.closePane").into(),
        false,
        t_.danger,
        theme::alpha(t_.danger, 0.10),
        t_.danger,
        selected == Some(n),
        Action::Close,
        on_action.clone(),
    ));
    primary = primary.child(end);
    let mut rows = Vec::with_capacity(contribution.items.len());
    for item in &contribution.items {
        let disabled = matches!(item.kind, ItemKind::Command { disabled: true });
        let focused = !disabled && selected == Some(next());
        let action = Action::Item(item.id);
        let on_action = on_action.clone();
        let mut row = MenuItem::new(item.label.clone())
            .id(SharedString::from(format!(
                "desktop-editor-pane-menu-item-{}",
                item.id
            )))
            .selected(focused)
            .disabled(disabled)
            .on_click(move |window, cx| on_action(action.clone(), window, cx));
        row = match item.kind {
            ItemKind::Toggle(true) => row.icon("check"),
            ItemKind::Toggle(false) => row.icon_element(div().size(px(metric::MENU_ICON_SLOT))),
            ItemKind::Command { .. } => row,
        };
        rows.push(row);
    }
    let dismiss = on_dismiss.clone();
    let top_offset = if docked { 4. } else { MENU_TOP + top_inset };
    let max_h_offset = if docked {
        DOCKED_STRIP_HEIGHT + 4.
    } else {
        MENU_TOP + top_inset
    };
    let handle_center_y = if docked {
        pane.origin.y + px(DOCKED_STRIP_HEIGHT / 2.)
    } else {
        pane.origin.y + px(HANDLE_TOP + top_inset + HANDLE_HEIGHT / 2.)
    };
    let top = px(top_offset);
    let mut surface = Menu::new("desktop-editor-pane-menu")
        .palette(t_)
        .elevation(SurfaceElevation::Low)
        .max_w(pane.size.width - px(16.))
        .max_h(px(menu_max_height(
            f32::from(pane.origin.y),
            max_h_offset,
            f32::from(viewport_height),
        )))
        .scroll_handle(chrome.scroll.clone())
        .track_focus(&chrome.focus)
        .on_key_down(move |e: &KeyDownEvent, window, cx| on_key(e, window, cx))
        .on_mouse_down_out(move |e: &MouseDownEvent, window, cx| {
            // A press on the handle toggles instead (it is "inside").
            let handle = Bounds::centered_at(
                point(pane.center().x, handle_center_y),
                size(px(HANDLE_WIDTH), px(HANDLE_HEIGHT)),
            );
            if !handle.contains(&e.position) {
                dismiss(false, window, cx);
            }
        })
        .child_element(primary);
    if !rows.is_empty() {
        surface = surface.separator().list(2., rows);
    }
    Some(
        deferred(
            div()
                .absolute()
                .left(px(8.))
                .w(pane.size.width - px(16.))
                .top(top)
                .flex()
                .justify_center()
                .child(surface),
        )
        .with_priority(3)
        .into_any_element(),
    )
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    fn contribution() -> Contribution {
        Contribution {
            segmented: Some(Segmented {
                label: "Mode".into(),
                options: vec![
                    Segment {
                        id: "live",
                        icon: "editor-mode-edit",
                        label: "Live".into(),
                    },
                    Segment {
                        id: "source",
                        icon: "editor-mode-source",
                        label: "Source".into(),
                    },
                ],
                value: "live",
            }),
            toggles: vec![],
            items: vec![
                Item {
                    id: "toggle",
                    label: "Toggle".into(),
                    kind: ItemKind::Toggle(true),
                },
                Item {
                    id: "off",
                    label: "Off".into(),
                    kind: ItemKind::Command { disabled: true },
                },
                Item {
                    id: "run",
                    label: "Run".into(),
                    kind: ItemKind::Command { disabled: false },
                },
            ],
            find: true,
            open_external: true,
        }
    }

    #[test]
    fn entries_follow_the_menu_order_and_skip_disabled_commands() {
        let c = contribution();
        assert_eq!(
            c.entries(),
            vec![
                Action::Segment("live"),
                Action::Segment("source"),
                Action::Find,
                Action::OpenExternal,
                Action::Close,
                Action::Item("toggle"),
                Action::Item("run")
            ]
        );
        assert!(
            !c.closes(&Action::Item("toggle"))
                && c.closes(&Action::Item("run"))
                && !c.closes(&Action::Segment("source"))
                && c.closes(&Action::Find)
        );
    }

    /// `titlebarMenuOverlayArchitecture`: a pane menu stays below its
    /// handle and, near the window's bottom, scrolls within the space left.
    #[test]
    fn the_menu_scrolls_within_the_space_below_its_handle() {
        assert_eq!(menu_max_height(0., MENU_TOP, 800.), MENU_MAX_HEIGHT);
        // A pane starting 426px down a 600px window: 600 - 426 - 24 - 8.
        assert_eq!(menu_max_height(426., MENU_TOP, 600.), 142.);
        assert_eq!(menu_max_height(590., MENU_TOP, 600.), 1.);
    }

    #[test]
    fn keys_cycle_and_activate() {
        assert_eq!(menu_key(0, "up", 7), (6, true, None));
        assert_eq!(menu_key(6, "down", 7), (0, true, None));
        assert_eq!(menu_key(2, "end", 7), (6, true, None));
        assert_eq!(menu_key(4, "enter", 7), (4, false, Some(4)));
        assert_eq!(menu_key(9, "x", 7), (6, false, None));
    }
}
