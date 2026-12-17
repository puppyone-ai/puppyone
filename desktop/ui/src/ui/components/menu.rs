//! Menus: the product surface of `components/DesktopMenu.tsx`
//! (`.desktop-menu-surface`, `.desktop-menu-item`, `.desktop-menu-separator`)
//! and its variants, built on [`super::SurfaceFrame`]. Opening, placement and
//! dismissal belong to [`super::PopoverMenu`] / [`super::AnchoredMenu`], which
//! run on GPUI Kit.
use super::{
    Icon,
    surface::{SurfaceElevation, SurfaceFrame, SurfaceVariant, child_id},
};
use crate::{
    theme::{self, Theme, metric},
    ui::appearance::ActiveAppearance,
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Positioner, StyledExt as _},
    component::Sizable as _,
};
use std::{
    cell::Cell,
    rc::{Rc, Weak},
    time::Duration,
};

mod keyboard;
pub use keyboard::bind_keys;
#[cfg(test)]
#[path = "../../../../../tests/regression/ui/component/po_ui/components/menu/tests.rs"]
mod component_tests;

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;
type HoverHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;
type KeyDownHandler = Rc<dyn Fn(&KeyDownEvent, &mut Window, &mut App)>;
type MouseDownHandler = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;
type SubmenuBuilder = Rc<dyn Fn(&mut Window, &mut App) -> Menu>;

/// Brief grace window when moving the pointer from a submenu trigger or surface
/// before closing an unhovered submenu chain.
const SUBMENU_CLOSE_GRACE: Duration = Duration::from_millis(180);

/// Which `.desktop-menu-surface` a menu is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuVariant {
    /// `DesktopMenuSurface` defaults: UI type, popover elevation.
    #[default]
    Default,
    /// `DesktopSidebarActionMenu`: left-sidebar type, compact elevation.
    SidebarAction,
    /// The Explorer's list-end "New" menu: sidebar row geometry, no separators.
    SidebarLauncher,
    /// Right-rail / Agent session pickers: right-panel type, compact elevation.
    RightRail,
    /// `.desktop-project-menu` under the Header.
    Project,
}
/// Resolved metrics of a menu variant.
#[derive(Clone, Copy, Debug)]
struct MenuStyle {
    font: f32,
    line_height: f32,
    meta: f32,
    padding: f32,
    item_height: f32,
    item_padding: f32,
    item_gap: f32,
    item_radius: f32,
    hide_separators: bool,
    icon_opacity: f32,
    trailing: Trailing,
    label_weight: FontWeight,
    /// Where a hover-only end control sits.
    hover_trailing_inset: f32,
}
/// How trailing text (shortcuts, times) is painted.
#[derive(Clone, Copy, Debug)]
enum Trailing {
    /// `--po-text-disabled` (shortcuts).
    Disabled,
    /// The row's own colour.
    Inherit,
}
impl MenuVariant {
    pub const fn surface_variant(self) -> SurfaceVariant {
        match self {
            Self::Default => SurfaceVariant::Menu,
            Self::SidebarAction | Self::SidebarLauncher | Self::RightRail => {
                SurfaceVariant::CompactMenu
            }
            Self::Project => SurfaceVariant::ProjectMenu,
        }
    }
    fn style(self) -> MenuStyle {
        let m = theme::ty();
        let (font, line_height, meta) = match self {
            Self::Default => (m.ui.control, 18., m.ui.meta),
            Self::RightRail => (m.right.content, m.right.control_line_height, m.right.meta),
            Self::SidebarAction | Self::SidebarLauncher | Self::Project => {
                (m.left.content, m.left.line_height, m.left.meta)
            }
        };
        MenuStyle {
            font,
            line_height,
            meta,
            padding: if self == Self::Project {
                metric::PROJECT_MENU_SPACING
            } else {
                metric::MENU_PADDING
            },
            item_height: theme::control(),
            item_padding: if self == Self::SidebarLauncher {
                metric::SIDEBAR_ROW_CONTENT_LEFT
            } else {
                metric::MENU_ITEM_PADDING_INLINE
            },
            item_gap: if self == Self::SidebarLauncher {
                metric::SIDEBAR_ICON_LABEL_GAP
            } else {
                metric::MENU_ITEM_GAP
            },
            item_radius: metric::CONTROL_RADIUS,
            hide_separators: self == Self::SidebarLauncher,
            icon_opacity: if self == Self::Project { 1. } else { 0.82 },
            trailing: if self == Self::Project {
                Trailing::Inherit
            } else {
                Trailing::Disabled
            },
            label_weight: FontWeight::NORMAL,
            hover_trailing_inset: metric::MENU_ITEM_PADDING_INLINE,
        }
    }
    /// The surface's elevation (`--po-elevation-*`).
    pub fn shadow(self, t: Theme) -> Vec<BoxShadow> {
        self.surface_variant().elevation().shadows(t)
    }
}

/// One row of a [`Menu`].
pub struct MenuItem {
    id: Option<ElementId>,
    /// The row's test selector when `menu-item:{label}` is ambiguous.
    selector: Option<SharedString>,
    label: SharedString,
    label_view: Option<AnyElement>,
    icon: Option<Icon>,
    glyph: Option<AnyElement>,
    detail: Option<SharedString>,
    shortcut: Option<SharedString>,
    trailing: Option<AnyElement>,
    hover_trailing: Option<AnyElement>,
    /// The row reads as hovered (its hover control's menu is open).
    hover_held: bool,
    selected: bool,
    checked: Option<bool>,
    /// One choice of several (`menuitemradio`) and whether it is the current one.
    radio: Option<bool>,
    disabled: bool,
    danger: bool,
    submenu: Option<SubmenuBuilder>,
    open_submenu: bool,
    /// A choice that accumulates (`menuitemcheckbox`): the menu stays open.
    stay_open: bool,
    /// The detail stacks under the name (a second line).
    stacked: bool,
    /// A row that states a fact: no hover and no dimming, though it does
    /// nothing (`aria-disabled` with `opacity: 1`).
    fact: bool,
    /// A line under a row (`.project-audience-detail`): the smaller type,
    /// starting where the row's words start.
    line: bool,
    /// The row's own ink at rest, as a warning line has.
    color: Option<Rgba>,
    on_click: Option<Handler>,
}
impl MenuItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            id: None,
            selector: None,
            label: label.into(),
            label_view: None,
            icon: None,
            glyph: None,
            detail: None,
            shortcut: None,
            trailing: None,
            hover_trailing: None,
            hover_held: false,
            selected: false,
            checked: None,
            radio: None,
            disabled: false,
            danger: false,
            submenu: None,
            open_submenu: false,
            stay_open: false,
            stacked: false,
            fact: false,
            line: false,
            color: None,
            on_click: None,
        }
    }
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
    /// Names the row for tests in place of `menu-item:{label}`.
    pub fn selector(mut self, selector: impl Into<SharedString>) -> Self {
        self.selector = Some(selector.into());
        self
    }
    /// States a fact rather than offering an action; it is not dimmed.
    pub fn fact(mut self, fact: bool) -> Self {
        self.fact = fact;
        self
    }
    /// A quiet line under the row before it, in the menu's smaller type.
    pub fn line(mut self) -> Self {
        self.line = true;
        self
    }
    /// The row's ink at rest (a warning line, a quiet choice).
    pub fn color(mut self, color: Rgba) -> Self {
        self.color = Some(color);
        self
    }
    /// A second line under the name (`:has(.desktop-menu-item-detail)`
    /// rows of the place menu).
    pub fn detail_below(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self.stacked = true;
        self
    }
    /// Choosing this row leaves its menu open.
    pub fn stay_open(mut self) -> Self {
        self.stay_open = true;
        self
    }
    /// A Lucide icon at the product's menu default (14px, stroke 2).
    pub fn icon(self, name: impl Into<SharedString>) -> Self {
        self.icon_sized(Icon::new(name).small().stroke(2.))
    }
    pub fn product_icon(self, meaning: super::ProductIcon) -> Self {
        self.icon_sized(Icon::product(meaning).small().stroke(2.))
    }
    /// An icon drawn at its own size and stroke; it follows the row's hover.
    pub fn icon_sized(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Any other glyph: a file icon, a brand mark.
    /// Replaces the visible label only; keyboard navigation and the accessible name stay native.
    pub fn label_view(mut self, view: AnyElement) -> Self {
        self.label_view = Some(view);
        self
    }
    pub fn icon_element(mut self, element: impl IntoElement) -> Self {
        self.glyph = Some(element.into_any_element());
        self
    }
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }
    /// Keyboard shortcut hint (`⌘C`).
    pub fn shortcut(mut self, text: impl Into<SharedString>) -> Self {
        self.shortcut = Some(text.into());
        self
    }
    /// A note at the row end (`.desktop-menu-item-trailing`: an activity time).
    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing = Some(element.into_any_element());
        self
    }
    /// Shown in place of the trailing content while the row is hovered.
    pub fn hover_trailing(mut self, element: impl IntoElement) -> Self {
        self.hover_trailing = Some(element.into_any_element());
        self
    }
    /// Keeps the hovered look while a hover control's menu is open
    /// (`[aria-expanded="true"]`).
    pub fn hold_hover(mut self, held: bool) -> Self {
        self.hover_held = held;
        self
    }
    /// Keeps `width` free at the row end while hovered, so the label
    /// truncates before the hover controls (`padding-inline-end`).
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    /// Expose a checkbox menu item and its current value to native accessibility.
    /// The caller still chooses its checkmark placement and dismissal policy.
    pub fn checkbox(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }
    /// One choice of several (`menuitemradio`, `aria-checked`); the keyboard
    /// starts on the current one.
    pub fn radio(mut self, checked: bool) -> Self {
        self.radio = Some(checked);
        self
    }
    /// A selected row with a check at its end.
    pub fn checked(self, checked: bool) -> Self {
        if checked {
            self.selected(true)
                .trailing(Icon::new("check").small().stroke(2.))
        } else {
            self
        }
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Accent text at rest and on hover (a create action among choices).
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    /// A submenu opened by hovering or clicking the row.
    pub fn submenu(mut self, build: impl Fn(&mut Window, &mut App) -> Menu + 'static) -> Self {
        self.submenu = Some(Rc::new(build));
        self
    }
    /// Opens the submenu without a hover, as keyboard navigation does; the
    /// pointer closes it as usual afterwards.
    pub fn open_submenu(mut self, open: bool) -> Self {
        self.open_submenu = open;
        self
    }
    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

enum MenuEntry {
    Item(Box<MenuItem>),
    /// Rows `gap` apart (`.desktop-project-list`).
    List(Vec<MenuItem>, f32),
    Separator,
    /// A non-interactive block, such as `ProjectMenuHeader`.
    Element(AnyElement),
}

#[cfg(any(test, feature = "test-support"))]
impl Menu {
    /// What the menu offers, separators and blocks left out.
    pub fn labels(&self) -> Vec<String> {
        self.entries
            .iter()
            .flat_map(|entry| match entry {
                MenuEntry::Item(item) => vec![item.label.to_string()],
                MenuEntry::List(items, _) => items.iter().map(|i| i.label.to_string()).collect(),
                _ => vec![],
            })
            .collect()
    }
    /// Number of separator rows currently in this menu surface.
    pub fn separator_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| matches!(entry, MenuEntry::Separator))
            .count()
    }
}
/// A menu surface. Items run their handler, then `on_dismiss`.
#[derive(IntoElement)]
pub struct Menu {
    id: ElementId,
    variant: MenuVariant,
    palette: Option<Theme>,
    elevation: Option<SurfaceElevation>,
    fill: Option<Rgba>,
    radius: Option<f32>,
    leading: Option<AnyElement>,
    header: Option<AnyElement>,
    footer: Option<AnyElement>,
    scroll: Option<ScrollHandle>,
    focus: Option<FocusHandle>,
    keyboard_navigation: bool,
    /// What Escape does once no submenu is open; without one the surface
    /// around the menu answers it.
    escape: Option<Handler>,
    /// A submenu's row in the menu that opened it.
    parent: Option<keyboard::Parent>,
    /// Parent menu coordinator & row id when this menu is rendered as a submenu.
    parent_coordinator: Option<(Entity<SubmenuCoordinator>, ElementId)>,
    on_hover: Option<HoverHandler>,
    key_down: Option<KeyDownHandler>,
    mouse_down_out: Option<MouseDownHandler>,
    absorb_mouse_down: bool,
    entries: Vec<MenuEntry>,
    on_dismiss: Option<Handler>,
    depth: usize,
    style: StyleRefinement,
}
impl Menu {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            variant: MenuVariant::Default,
            palette: None,
            elevation: None,
            fill: None,
            radius: None,
            leading: None,
            header: None,
            footer: None,
            scroll: None,
            focus: None,
            keyboard_navigation: false,
            escape: None,
            parent: None,
            parent_coordinator: None,
            on_hover: None,
            key_down: None,
            mouse_down_out: None,
            absorb_mouse_down: false,
            entries: vec![],
            on_dismiss: None,
            depth: 0,
            style: StyleRefinement::default(),
        }
    }
    pub fn variant(mut self, variant: MenuVariant) -> Self {
        self.variant = variant;
        self
    }
    pub fn palette(mut self, palette: Theme) -> Self {
        self.palette = Some(palette);
        self
    }
    pub fn elevation(mut self, elevation: SurfaceElevation) -> Self {
        self.elevation = Some(elevation);
        self
    }
    /// A fixed column before the header, rows and footer (such as a rail of
    /// choices the rows depend on), running the surface's full height.
    pub fn fill(mut self, fill: Rgba) -> Self {
        self.fill = Some(fill);
        self
    }
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = Some(radius);
        self
    }
    pub fn leading(mut self, leading: impl IntoElement) -> Self {
        self.leading = Some(leading.into_any_element());
        self
    }
    /// A fixed header band above the scrollable rows (such as a search input).
    pub fn header(mut self, header: impl IntoElement) -> Self {
        self.header = Some(header.into_any_element());
        self
    }
    /// A fixed footer band below the scrollable rows (such as a count note).
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }
    pub fn scroll_handle(mut self, scroll: ScrollHandle) -> Self {
        self.scroll = Some(scroll);
        self
    }
    pub fn track_focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }
    /// Focusable rows, wrapping arrows, Home/End, Enter/Space activation,
    /// submenus entered with ArrowRight and left with ArrowLeft or Escape,
    /// and Tab leaving the menu ([`keyboard`]). The popover around it owns
    /// Escape once no submenu is open, and returns focus to its trigger.
    pub fn keyboard_navigation(mut self) -> Self {
        self.keyboard_navigation = true;
        self
    }
    /// Escape, once no submenu is open, for a menu no popover owns.
    pub fn on_escape(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.escape = Some(Rc::new(handler));
        self
    }
    pub fn on_key_down(
        mut self,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.key_down = Some(Rc::new(handler));
        self
    }
    pub fn on_mouse_down_out(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.mouse_down_out = Some(Rc::new(handler));
        self
    }
    pub fn absorb_mouse_down(mut self) -> Self {
        self.absorb_mouse_down = true;
        self
    }
    pub fn item(mut self, item: MenuItem) -> Self {
        self.entries.push(MenuEntry::Item(Box::new(item)));
        self
    }
    pub fn items(mut self, items: impl IntoIterator<Item = MenuItem>) -> Self {
        self.entries.extend(
            items
                .into_iter()
                .map(|item| MenuEntry::Item(Box::new(item))),
        );
        self
    }
    /// Rows spaced `gap` apart, as one group (`.desktop-project-list`).
    pub fn list(mut self, gap: f32, items: impl IntoIterator<Item = MenuItem>) -> Self {
        self.entries
            .push(MenuEntry::List(items.into_iter().collect(), gap));
        self
    }
    /// A non-interactive block in the menu's flow.
    pub fn child_element(mut self, element: impl IntoElement) -> Self {
        self.entries
            .push(MenuEntry::Element(element.into_any_element()));
        self
    }
    pub fn separator(mut self) -> Self {
        self.entries.push(MenuEntry::Separator);
        self
    }
    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
    /// What closes this menu, for content that is not a row (a card's button).
    pub fn dismissal(&self) -> Option<Handler> {
        self.on_dismiss.clone()
    }
    fn dismiss_handler(&mut self, handler: Option<Handler>) {
        if self.on_dismiss.is_none() {
            self.on_dismiss = handler;
        }
    }
    fn submenu_depth(&mut self, depth: usize) {
        self.depth = depth;
    }
}
impl Styled for Menu {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
impl RenderOnce for Menu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.palette.unwrap_or_else(|| cx.palette());
        let s = self.variant.style();
        let max_height = window.viewport_size().height - px(24.);
        let dismiss = self.on_dismiss.clone();
        let depth = self.depth;
        let id = self.id.clone();
        let has_submenus = self.entries.iter().any(|entry| match entry {
            MenuEntry::Item(item) => item.submenu.is_some(),
            MenuEntry::List(items, _) => items.iter().any(|item| item.submenu.is_some()),
            _ => false,
        });
        let coordinator = has_submenus.then(|| {
            window.use_keyed_state(child_id(&id, "submenus"), cx, |_, _| {
                SubmenuCoordinator::default()
            })
        });
        if let (Some((parent_coord, parent_row)), Some(coord)) =
            (&self.parent_coordinator, &coordinator)
        {
            let parent_weak = parent_coord.downgrade();
            let parent_row_id = parent_row.clone();
            coord.update(cx, |s, _| {
                s.parent = Some((parent_weak, parent_row_id));
            });
            let child_weak = coord.downgrade();
            parent_coord.update(cx, |s, _| {
                if s.active.as_ref() == Some(parent_row) {
                    s.child = Some(child_weak);
                }
            });
        }
        let keyboard = self.keyboard_navigation.then(|| {
            Rc::new(keyboard::Keyboard::new(
                &id,
                &self.entries,
                coordinator.clone(),
                dismiss.clone(),
                self.escape.clone(),
                self.parent.clone(),
                self.focus.clone(),
                window,
                cx,
            ))
        });
        let scroll = self
            .scroll
            .unwrap_or_else(|| crate::ui::scrollbar::handle(child_id(&id, "scroll"), window, cx));
        // The rows scroll inside; `SurfaceFrame` keeps the border, the shadow
        // and the fill clipped to its padding box (`background-clip`).
        let mut surface = div()
            .id(child_id(&id, "rows"))
            .flex()
            .flex_col()
            .flex_shrink(1.)
            .min_h_0()
            .p(px(s.padding))
            .overflow_y_scroll()
            .track_scroll(&scroll);
        for (index, entry) in self.entries.into_iter().enumerate() {
            surface = match entry {
                MenuEntry::Separator if s.hide_separators => surface,
                MenuEntry::Separator => surface.child(separator(t)),
                MenuEntry::Element(element) => surface.child(element),
                MenuEntry::List(items, gap) => surface.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .gap(px(gap))
                        .children(items.into_iter().enumerate().map(|(row_index, item)| {
                            let fallback = child_id(&id, format!("{index}-{row_index}"));
                            row(
                                fallback,
                                item,
                                s,
                                t,
                                dismiss.clone(),
                                keyboard.as_deref(),
                                coordinator.clone(),
                                depth,
                            )
                        })),
                ),
                MenuEntry::Item(item) => {
                    let fallback = child_id(&id, index.to_string());
                    surface.child(row(
                        fallback,
                        *item,
                        s,
                        t,
                        dismiss.clone(),
                        keyboard.as_deref(),
                        coordinator.clone(),
                        depth,
                    ))
                }
            };
        }
        let mut frame = SurfaceFrame::new(self.id)
            .variant(self.variant.surface_variant())
            .when_some(self.fill, |frame, fill| frame.fill(fill))
            .when_some(self.radius, |frame, radius| frame.radius(radius))
            .palette(t)
            .max_h(max_height);
        if let Some(elevation) = self.elevation {
            frame = frame.elevation(elevation);
        }
        if let Some(focus) = keyboard
            .as_ref()
            .map(|keyboard| &keyboard.scope)
            .or(self.focus.as_ref())
        {
            frame = frame.track_focus(focus);
        }
        if let Some(keyboard) = &keyboard {
            use keyboard::Step;
            let k = |keyboard: &Rc<keyboard::Keyboard>| keyboard.clone();
            let (next, previous, first, last) =
                (k(keyboard), k(keyboard), k(keyboard), k(keyboard));
            let (activate, open, back, escape, leave) = (
                k(keyboard),
                k(keyboard),
                k(keyboard),
                k(keyboard),
                k(keyboard),
            );
            frame = frame
                .key_context(keyboard::KEY_CONTEXT)
                .on_action(move |_: &keyboard::SelectNext, w, cx| next.step(Step::Next, w, cx))
                .on_action(move |_: &keyboard::SelectPrevious, w, cx| {
                    previous.step(Step::Previous, w, cx)
                })
                .on_action(move |_: &keyboard::SelectFirst, w, cx| first.step(Step::First, w, cx))
                .on_action(move |_: &keyboard::SelectLast, w, cx| last.step(Step::Last, w, cx))
                .on_action(move |_: &keyboard::Activate, w, cx| activate.activate(false, w, cx))
                .on_action(move |_: &keyboard::OpenSubmenu, w, cx| open.activate(true, w, cx))
                .on_action(move |_: &keyboard::LeaveSubmenu, w, cx| back.leave_submenu(w, cx))
                .on_action(move |_: &keyboard::CloseSubmenu, w, cx| escape.escape(w, cx))
                .on_action(move |_: &keyboard::LeaveMenu, w, cx| leave.leave(w, cx));
        }
        if let Some(on_key) = self.key_down {
            frame = frame.on_key_down(move |e, w, cx| on_key(e, w, cx));
        }
        if let Some(outside) = self.mouse_down_out {
            frame = frame.on_mouse_down_out(move |e, w, cx| outside(e, w, cx));
        }
        if let Some(on_hover) = self.on_hover {
            frame = frame.on_hover(move |hovered, w, cx| on_hover(hovered, w, cx));
        }
        if self.absorb_mouse_down {
            frame = frame.absorb_mouse_down();
        }
        // The rows take any height the menu is given beyond its content, so a
        // fixed-height menu keeps its footer at the bottom.
        let rows = div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .flex_grow(1.)
            .flex_shrink(1.)
            .child(surface)
            .child(crate::ui::scrollbar::vertical(
                child_id(&id, "scrollbar"),
                &scroll,
            ));
        match self.leading {
            None => frame
                .children(self.header)
                .child(rows)
                .children(self.footer),
            // The leading column beside a column of header, rows and footer.
            Some(leading) => frame.child(
                div()
                    .flex()
                    .min_h_0()
                    .flex_grow(1.)
                    .flex_shrink(1.)
                    .child(leading)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .children(self.header)
                            .child(rows)
                            .children(self.footer),
                    ),
            ),
        }
        .refine_style(&self.style)
    }
}
/// `.desktop-menu-separator`: 1px with `margin: 4px 2px`.
fn separator(t: Theme) -> Div {
    div()
        .h(px(1.))
        .mx(px(2.))
        .my(px(4.))
        .flex_shrink_0()
        .bg(t.divider)
}
#[derive(Clone, Copy)]
enum HoverSurface {
    Trigger,
    Bridge,
    Submenu,
}

/// Coordinates all sibling submenus inside one [`Menu`] surface so hovering
/// another row switches or closes the previous submenu on the same frame
/// without overlap, while tracking trigger, bridge, submenu, and nested child
/// hover states independently of event order.
#[derive(Default)]
struct SubmenuCoordinator {
    active: Option<ElementId>,
    /// The keyboard moved into the active submenu: its first row takes focus.
    entered: bool,
    /// One-shot `open_submenu(true)` request already honoured.
    requested: Option<ElementId>,
    hovered_trigger: Option<ElementId>,
    hovered_bridge: Option<ElementId>,
    hovered_submenu: Option<ElementId>,
    /// Coordinator of the currently open nested submenu (when it also has submenus).
    child: Option<WeakEntity<SubmenuCoordinator>>,
    /// Parent coordinator & row id when this menu is itself rendered as a submenu.
    parent: Option<(WeakEntity<SubmenuCoordinator>, ElementId)>,
    epoch: u64,
}

impl SubmenuCoordinator {
    fn clear_active(&mut self) {
        self.epoch += 1;
        self.active = None;
        self.entered = false;
        self.hovered_bridge = None;
        self.hovered_submenu = None;
        self.child = None;
    }
}

fn coordinator_hovered_tree(coord: &Entity<SubmenuCoordinator>, cx: &App) -> bool {
    let mut current = Some(coord.clone());
    while let Some(entity) = current {
        let s = entity.read(cx);
        let Some(active) = s.active.as_ref() else {
            return false;
        };
        if s.hovered_trigger.as_ref() == Some(active)
            || s.hovered_bridge.as_ref() == Some(active)
            || s.hovered_submenu.as_ref() == Some(active)
        {
            return true;
        }
        current = s.child.as_ref().and_then(WeakEntity::upgrade);
    }
    false
}

fn schedule_close_chain(
    coord: Entity<SubmenuCoordinator>,
    row_id: ElementId,
    window: &mut Window,
    cx: &mut App,
) {
    let mut cursor = Some((coord, row_id));
    while let Some((entity, target_row)) = cursor {
        let (epoch, parent) = entity.update(cx, |s, _| {
            let parent = s
                .parent
                .as_ref()
                .and_then(|(weak, row)| weak.upgrade().map(|p| (p, row.clone())));
            if s.active.as_ref() != Some(&target_row) {
                return (None, parent);
            }
            s.epoch += 1;
            (Some(s.epoch), parent)
        });
        if let Some(epoch) = epoch
            && !coordinator_hovered_tree(&entity, cx)
        {
            let entity_for_timer = entity.clone();
            let row_for_timer = target_row.clone();
            window
                .spawn(cx, async move |cx| {
                    cx.background_executor().timer(SUBMENU_CLOSE_GRACE).await;
                    let _ = cx.update(|_, cx| {
                        if coordinator_hovered_tree(&entity_for_timer, cx) {
                            return;
                        }
                        entity_for_timer.update(cx, |s, cx| {
                            if s.epoch == epoch && s.active.as_ref() == Some(&row_for_timer) {
                                s.clear_active();
                                cx.notify();
                            }
                        });
                    });
                })
                .detach();
        }
        cursor = parent;
    }
}

/// Live deferred submenu bounds currently on screen. Each entry is held alive
/// by the submenu host's frame mouse listener, so cached view replays keep it
/// alive and closing/unmounting the submenu drops it automatically.
#[derive(Default)]
struct ActiveSubmenus(Vec<(WindowId, Weak<Cell<Bounds<Pixels>>>)>);
impl Global for ActiveSubmenus {}

/// Whether `position` lies inside an open deferred submenu of `window`.
pub(super) fn submenu_contains(position: Point<Pixels>, window: &Window, cx: &App) -> bool {
    let Some(active) = cx.try_global::<ActiveSubmenus>() else {
        return false;
    };
    let window_id = window.window_handle().window_id();
    active.0.iter().any(|(id, weak)| {
        *id == window_id && weak.upgrade().is_some_and(|b| b.get().contains(&position))
    })
}

fn register_active_submenu(window: &Window, surface: &Rc<Cell<Bounds<Pixels>>>, cx: &mut App) {
    let window_id = window.window_handle().window_id();
    let weak = Rc::downgrade(surface);
    if !cx.has_global::<ActiveSubmenus>() {
        cx.set_global(ActiveSubmenus::default());
    }
    cx.update_global::<ActiveSubmenus, _>(|active, _| {
        active.0.retain(|(_, entry)| entry.strong_count() > 0);
        active.0.push((window_id, weak));
    });
}
/// `.desktop-menu-item`.
#[allow(clippy::too_many_arguments)]
fn row(
    fallback_id: ElementId,
    item: MenuItem,
    s: MenuStyle,
    t: Theme,
    dismiss: Option<Handler>,
    keyboard: Option<&keyboard::Keyboard>,
    coordinator: Option<Entity<SubmenuCoordinator>>,
    depth: usize,
) -> AnyElement {
    let element_id = item.id.unwrap_or(fallback_id);
    let focus = keyboard.and_then(|keyboard| keyboard.focus(&element_id));
    let restore_focus = focus.clone().filter(|_| item.stay_open);
    let group = SharedString::from(format!("menu-row-{element_id}"));
    let fact = item.fact || (item.on_click.is_none() && item.line);
    let disabled = item.disabled || fact;
    let danger = item.danger;
    let lit = item.selected;
    let line = item.line;
    let resting = if let Some(color) = item.color {
        color
    } else if line {
        t.subtle
    } else if danger {
        t.danger
    } else if lit {
        t.text
    } else if disabled && !fact {
        t.text_disabled
    } else {
        t.muted
    };
    let hover_fg = if danger { t.danger } else { t.text };
    let hover_bg = if danger {
        theme::alpha(t.danger, 0.10)
    } else {
        t.hover
    };
    let trailing_fg = match s.trailing {
        Trailing::Inherit => resting,
        Trailing::Disabled => t.text_disabled,
    };
    let has_hover_trailing = item.hover_trailing.is_some();
    let held = item.hover_held && !disabled;
    let submenu = item.submenu.clone();
    let open_submenu = item.open_submenu;
    let action = item.on_click.clone();
    let dismiss = dismiss.filter(|_| !item.stay_open);
    let selector = item
        .selector
        .clone()
        .unwrap_or_else(|| format!("menu-item:{}", item.label).into());
    let stacked = item.stacked;
    let row = h_row()
        .id(element_id.clone())
        .role(if item.radio.is_some() {
            Role::MenuItemRadio
        } else if item.checked.is_some() {
            Role::MenuItemCheckBox
        } else {
            Role::MenuItem
        })
        .aria_label(item.label.clone())
        .when_some(item.checked.or(item.radio), |row, checked| {
            row.aria_toggled(if checked {
                accesskit::Toggled::True
            } else {
                accesskit::Toggled::False
            })
        })
        .debug_selector(move || selector.to_string())
        .group(group.clone())
        .relative()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .when(!stacked && !line, |d| d.h(px(s.item_height)))
        .when(line, |d| d.min_h(px(26.)))
        .when(stacked, |d| {
            d.min_h(px(s.item_height)).items_start().py(px(6.))
        })
        .gap(px(if line { 6. } else { s.item_gap }))
        .px(px(s.item_padding))
        .when(line, |d| {
            d.pl(px(s.item_padding + metric::MENU_ICON_SLOT + s.item_gap))
        })
        .rounded(px(s.item_radius))
        .text_size(px(if line { s.meta } else { s.font }))
        .line_height(px(s.line_height))
        .font_weight(FontWeight::NORMAL)
        .text_color(resting)
        .when(lit, |d| d.bg(t.hover))
        .when(disabled && !lit && !fact, |d| d.opacity(0.58))
        .when(!disabled, |d| {
            d.cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(hover_bg).text_color(hover_fg))
        })
        .when(held, |d| d.bg(hover_bg).text_color(hover_fg))
        // Keyboard focus lights the row; a menu opened by pointer does not
        // light its starting row (`:focus-visible`).
        .focus_visible(move |s| s.bg(hover_bg).text_color(hover_fg))
        .children(
            item.icon
                .map(|icon| {
                    if disabled {
                        icon.into_any_element()
                    } else {
                        icon.group_hover_color(group.clone(), hover_fg)
                            .into_any_element()
                    }
                })
                .or(item.glyph)
                .map(|icon| {
                    div()
                        .size(px(if line { 14. } else { metric::MENU_ICON_SLOT }))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(s.icon_opacity)
                        .child(icon)
                }),
        )
        .child(
            h_row()
                .flex_1()
                .min_w_0()
                .when(!stacked, |d| d.items_baseline().gap(px(7.)))
                .when(stacked, |d| d.flex_col().items_start().gap(px(1.)))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(s.label_weight)
                        .child(
                            item.label_view
                                .unwrap_or_else(|| item.label.into_any_element()),
                        ),
                )
                .children(item.detail.map(|detail| {
                    div()
                        .when(!stacked, |d| d.flex_1().min_w_0().truncate())
                        .when(stacked, |d| d.w_full().line_height(px(16.)))
                        .text_size(px(s.meta))
                        .text_color(t.subtle)
                        .child(detail)
                })),
        )
        .children(item.shortcut.map(|text| {
            div()
                .flex_shrink_0()
                .text_size(px(s.meta))
                .text_color(trailing_fg)
                .child(text)
        }))
        .children(
            item.trailing
                .or_else(|| {
                    submenu.is_some().then(|| {
                        Icon::new("chevron-right")
                            .with_size(px(12.))
                            .color(trailing_fg)
                            .group_hover_color(group.clone(), hover_fg)
                            .into_any_element()
                    })
                })
                .map(|element| {
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .text_color(trailing_fg)
                        .when(has_hover_trailing, |d| {
                            d.group_hover(group.clone(), |s| s.invisible())
                        })
                        .when(held, |d| d.invisible())
                        .child(element)
                }),
        )
        .children(item.hover_trailing.map(|element| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(s.hover_trailing_inset))
                .flex()
                .items_center()
                .when(!held, |d| {
                    d.invisible().group_hover(group.clone(), |s| s.visible())
                })
                .child(element)
        }));
    let Some(submenu) = submenu else {
        return row
            .when_some(coordinator, |d, coord| {
                // Pointer movement, not `on_hover`: hover also fires for a row
                // laid out under a resting pointer, which would close a
                // submenu opened by `open_submenu(true)` before it is shown.
                d.on_mouse_move(move |_, _, cx| {
                    if coord.read(cx).active.is_some() {
                        coord.update(cx, |s, cx| {
                            s.clear_active();
                            s.hovered_trigger = None;
                            cx.notify();
                        });
                    }
                })
            })
            .when_some(action.filter(|_| !disabled), |d, action| {
                d.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    action(window, cx);
                    if let Some(focus) = &restore_focus {
                        focus.focus(window, cx);
                    }
                    if let Some(dismiss) = &dismiss {
                        dismiss(window, cx);
                    }
                })
            })
            .test_support()
            .when_some(focus, |row, focus| row.track_focus(&focus))
            .into_any_element();
    };
    SubmenuRow {
        id: element_id,
        row,
        build: submenu,
        open: open_submenu,
        dismiss,
        coordinator,
        depth,
        trigger_focus: focus,
    }
    .into_any_element()
}
/// A row whose submenu opens immediately on hover/click, yields immediately
/// when a sibling row is hovered, and closes 120ms after the pointer leaves
/// both trigger and submenu into empty space.
#[derive(IntoElement)]
struct SubmenuRow {
    id: ElementId,
    row: Stateful<Div>,
    build: SubmenuBuilder,
    /// Open once without a hover.
    open: bool,
    dismiss: Option<Handler>,
    coordinator: Option<Entity<SubmenuCoordinator>>,
    depth: usize,
    /// The row's keyboard focus when its menu has keyboard navigation: the
    /// submenu then has it too, and returns here.
    trigger_focus: Option<FocusHandle>,
}
impl RenderOnce for SubmenuRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let coord = self.coordinator.unwrap_or_else(|| {
            window.use_keyed_state(child_id(&self.id, "submenu"), cx, |_, _| {
                SubmenuCoordinator::default()
            })
        });
        let trigger_bounds =
            window.use_keyed_state(child_id(&self.id, "submenu-trigger-bounds"), cx, |_, _| {
                Rc::new(Cell::new(Bounds::default()))
            });
        let row_id = self.id.clone();
        if self.open {
            coord.update(cx, |s, _| {
                if s.requested.as_ref() != Some(&row_id) {
                    s.requested = Some(row_id.clone());
                    s.active = Some(row_id.clone());
                }
            });
        }
        let hover = {
            let coord = coord.clone();
            let row_id = self.id.clone();
            move |surface: HoverSurface, hovered: bool, window: &mut Window, cx: &mut App| {
                if hovered {
                    coord.update(cx, |s, cx| {
                        s.epoch += 1;
                        match surface {
                            HoverSurface::Trigger => {
                                s.hovered_trigger = Some(row_id.clone());
                                if s.active.as_ref() != Some(&row_id) {
                                    s.active = Some(row_id.clone());
                                    s.entered = false;
                                    s.hovered_bridge = None;
                                    s.hovered_submenu = None;
                                    s.child = None;
                                    cx.notify();
                                }
                            }
                            HoverSurface::Bridge => {
                                if s.active.as_ref() == Some(&row_id) {
                                    s.hovered_bridge = Some(row_id.clone());
                                }
                            }
                            HoverSurface::Submenu => {
                                if s.active.as_ref() == Some(&row_id) {
                                    s.hovered_submenu = Some(row_id.clone());
                                }
                            }
                        }
                    });
                    return;
                }
                coord.update(cx, |s, _| match surface {
                    HoverSurface::Trigger => {
                        if s.hovered_trigger.as_ref() == Some(&row_id) {
                            s.hovered_trigger = None;
                        }
                    }
                    HoverSurface::Bridge => {
                        if s.hovered_bridge.as_ref() == Some(&row_id) {
                            s.hovered_bridge = None;
                        }
                    }
                    HoverSurface::Submenu => {
                        if s.hovered_submenu.as_ref() == Some(&row_id) {
                            s.hovered_submenu = None;
                        }
                    }
                });
                schedule_close_chain(coord.clone(), row_id.clone(), window, cx);
            }
        };
        let open = coord.read(cx).active.as_ref() == Some(&self.id);
        let stored_bounds = trigger_bounds.read(cx).clone();
        let trigger = stored_bounds.get();
        // Start the submenu host flush with `trigger.right()` and pad the host
        // by 4px on the left so the visual submenu stays 4px to the right of
        // the trigger row while bridging the gap without a dead hover zone.
        let corner_cell = Rc::new(Cell::new(point(trigger.right(), trigger.top() - px(4.))));
        let measure = {
            let corner_cell = corner_cell.clone();
            canvas(
                move |bounds, _, _| {
                    stored_bounds.set(bounds);
                    corner_cell.set(point(bounds.right(), bounds.top() - px(4.)));
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        let hover_row = hover.clone();
        let click_coord = coord.clone();
        let click_id = self.id.clone();
        let t = cx.palette();
        let mut row = self
            .row
            // The trigger stays lit while its submenu is open (`data-open`).
            .when(open, |row| row.bg(t.hover).text_color(t.text))
            .child(measure)
            .on_hover(move |hovered, window, cx| {
                hover_row(HoverSurface::Trigger, *hovered, window, cx);
            })
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                click_coord.update(cx, |s, cx| {
                    s.epoch += 1;
                    if s.active.as_ref() != Some(&click_id) {
                        s.active = Some(click_id.clone());
                        s.entered = false;
                        s.hovered_bridge = None;
                        s.hovered_submenu = None;
                        s.child = None;
                    }
                    cx.notify();
                });
            });
        if open {
            let mut menu = (self.build)(window, cx);
            menu.dismiss_handler(self.dismiss);
            menu.submenu_depth(self.depth + 1);
            menu.parent_coordinator = Some((coord.clone(), self.id.clone()));
            let hover_submenu = hover.clone();
            menu.on_hover = Some(Rc::new(move |hovered, window, cx| {
                hover_submenu(HoverSurface::Submenu, hovered, window, cx);
            }));
            if let Some(trigger) = self.trigger_focus.clone() {
                menu.keyboard_navigation = true;
                menu.parent = Some(keyboard::Parent {
                    trigger,
                    coordinator: coord.clone(),
                    row: self.id.clone(),
                });
            }
            let corner = corner_cell.get();
            let surface = Rc::new(Cell::new(Bounds::default()));
            register_active_submenu(window, &surface, cx);
            let position_surface = surface.clone();
            row = row.child(
                deferred(
                    Positioner::corner(Anchor::TopLeft, corner)
                        .tracked_corner_position(corner_cell)
                        .margin(px(8.))
                        .occlude()
                        .on_position(move |resolved| position_surface.set(resolved.bounds))
                        .child(
                            div()
                                .id(child_id(&self.id, "submenu-host"))
                                .pl(px(4.))
                                .on_hover(move |hovered, window, cx| {
                                    let _keep_active = &surface;
                                    hover(HoverSurface::Bridge, *hovered, window, cx);
                                })
                                .child(menu.w(px(184.))),
                        ),
                )
                .with_priority(gpui_kit::base::POPUP_PRIORITY + 1 + self.depth),
            );
        }
        let row = row.test_support();
        match &self.trigger_focus {
            Some(focus) => row.track_focus(focus).into_any_element(),
            None => row.into_any_element(),
        }
    }
}
/// A row that centres its children on the cross axis.
fn h_row() -> Div {
    div().flex().items_center()
}
