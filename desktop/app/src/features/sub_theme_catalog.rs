//! The theme catalog: the built-in themes plus the Themes Folder's JSON
//! theme files, refreshed at start-up, whenever a window becomes active and
//! after the add action creates a theme. Installed families are registered
//! with `theme` so a selection paints at once; an id that is missing or has
//! no theme for the effective mode resolves to Neutral.
use crate::localization::{Arg, tf};
use crate::platform::themes::folder::{self, Diagnostic, Folder, Installed, Message};
use gpui::{Action, App, AppContext as _, Context, Entity, Global, Menu, MenuItem, actions};
use po_theme::{Appearance, Kind, Problem};

actions!(themes, [OpenThemesFolder]);
/// Theme → Visual Variant → a theme (`theme.pack.<id>`).
#[derive(Clone, PartialEq, serde::Deserialize, Action)]
#[action(no_json)]
pub struct SelectSubTheme {
    pub id: String,
}

#[derive(Default)]
pub struct Catalog {
    installed: Vec<Installed>,
    diagnostics: Vec<Diagnostic>,
    /// CSS themes converted this session: said until the app quits.
    converted: Vec<Diagnostic>,
    pub error: Option<String>,
    generation: u64,
    /// A listing is on its way.
    loading: bool,
}

struct Handle(Entity<Catalog>);
impl Global for Handle {}

fn folder() -> Folder {
    // Tests never touch the real Themes Folder.
    if cfg!(test) {
        Folder::new(
            std::env::temp_dir().join(format!("puppyone-test-themes-{}", std::process::id())),
        )
    } else {
        Folder::new(crate::platform::data_dir())
    }
}

pub fn init(cx: &mut App) {
    let catalog = cx.new(|_| Catalog::default());
    cx.set_global(Handle(catalog.clone()));
    catalog.update(cx, |c, cx| c.refresh(cx));
}

pub fn global(cx: &App) -> Option<Entity<Catalog>> {
    cx.try_global::<Handle>().map(|h| h.0.clone())
}

/// Whether the catalog shows the folder as last listed (captures wait).
#[cfg(feature = "dev-capture")]
pub fn settled(cx: &App) -> bool {
    global(cx).is_none_or(|catalog| !catalog.read(cx).loading)
}

/// Theme → Open Themes Folder.
pub fn open_directory(cx: &mut App) {
    if let Some(catalog) = global(cx) {
        catalog.update(cx, |c, cx| c.open_directory(cx));
    }
}

thread_local! {
    /// What the menu bar's Theme menu shows: selectable themes, checked id.
    static MENU: std::cell::RefCell<(Vec<(String, String)>, String)> =
        std::cell::RefCell::new((Vec::new(), crate::theme::DEFAULT_PACK.to_owned()));
}
/// `useSubThemeNativeMenu`: record the effective mode's themes and checked
/// selection; returns whether the menu bar must be rebuilt.
pub fn sync_menu(requested: &str, dark: bool, cx: &App) -> bool {
    let state = match global(cx) {
        Some(catalog) => {
            let c = catalog.read(cx);
            (c.selectable(dark), c.effective(requested, dark))
        }
        None => {
            let c = Catalog::default();
            (c.selectable(dark), c.effective(requested, dark))
        }
    };
    MENU.with(|menu| {
        let changed = *menu.borrow() != state;
        *menu.borrow_mut() = state;
        changed
    })
}
/// `createThemeMenu`: Visual Variant (radio items), then Open Themes Folder.
pub fn theme_menu(label: impl Fn(&str) -> gpui::SharedString) -> Menu {
    let items = MENU.with(|menu| {
        let (themes, pack) = &*menu.borrow();
        themes
            .iter()
            .map(|(id, name)| {
                MenuItem::action(name.clone(), SelectSubTheme { id: id.clone() })
                    .checked(id == pack)
            })
            .collect()
    });
    Menu {
        name: label("native.menu.theme"),
        disabled: false,
        items: vec![
            MenuItem::submenu(Menu {
                name: label("native.menu.theme.pack"),
                disabled: false,
                items,
            }),
            MenuItem::separator(),
            MenuItem::action(label("native.menu.theme.openFolder"), OpenThemesFolder),
        ],
    }
}

/// Refresh the catalog if it is installed (window activation, Settings).
pub fn refresh(cx: &mut App) {
    if let Some(catalog) = global(cx) {
        catalog.update(cx, |c, cx| c.refresh(cx));
    }
}

/// The theme that paints for `requested` in this mode.
pub fn effective(requested: &str, dark: bool, cx: &App) -> String {
    match global(cx) {
        Some(catalog) => catalog.read(cx).effective(requested, dark),
        None => Catalog::default().effective(requested, dark),
    }
}

impl Catalog {
    /// `listThemes` off the main thread; a later refresh wins.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.loading = true;
        let generation = self.generation;
        let task = cx.background_spawn(async move { folder().list() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |c, cx| {
                if generation != c.generation {
                    return;
                }
                c.loading = false;
                match result {
                    Ok(snapshot) => c.install(snapshot),
                    Err(error) => c.error = Some(error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    fn install(&mut self, snapshot: folder::Snapshot) {
        let families = snapshot.installed.iter().map(|i| i.family.clone()).collect();
        let broken = crate::theme::set_installed(families);
        let (converted, mut diagnostics): (Vec<_>, Vec<_>) = snapshot
            .diagnostics
            .into_iter()
            .partition(|d| matches!(d.message, Message::Converted(_)));
        for (id, problem) in broken {
            let source = snapshot
                .installed
                .iter()
                .find(|i| i.family.id == id)
                .map_or(id, |i| i.file.clone());
            diagnostics.push(Diagnostic {
                source,
                message: Message::Theme(problem),
            });
        }
        self.converted.extend(converted);
        self.installed = snapshot.installed;
        self.diagnostics = diagnostics;
        self.error = None;
    }
    /// What Settings lists under the themes: CSS themes converted this
    /// session, then what the folder's files got wrong.
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        self.converted.iter().chain(&self.diagnostics).cloned().collect()
    }
    /// `openDirectory`.
    pub fn open_directory(&mut self, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async move {
            let root = folder().ensure_root()?;
            crate::platform::desktop::open_directory(&root)
                .map_err(|e| format!("Unable to open the themes directory: {e}"))
        });
        cx.spawn(async move |this, cx| {
            if let Err(error) = task.await {
                this.update(cx, |c, cx| {
                    c.error = Some(error);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }
    /// `createTheme`: write and reveal a starter theme, refresh, then hand
    /// its id to `select`.
    pub fn create(
        &mut self,
        select: impl FnOnce(String, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let task = cx.background_spawn(async move {
            let created = folder().create()?;
            crate::platform::desktop::reveal(&created.path)
                .map_err(|e| format!("Unable to reveal the new theme: {e}"))?;
            let snapshot = folder().list()?;
            Ok::<_, String>((created.id, snapshot))
        });
        self.generation += 1;
        self.loading = true;
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |c, cx| {
                if generation == c.generation {
                    c.loading = false;
                }
                match result {
                    Ok((id, snapshot)) => {
                        if generation == c.generation {
                            c.install(snapshot);
                        }
                        cx.notify();
                        cx.defer(move |cx| select(id, cx));
                    }
                    Err(error) => {
                        c.error = Some(error);
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }
    /// Built-ins, then installed themes with a theme for the mode.
    pub fn selectable(&self, dark: bool) -> Vec<(String, String)> {
        crate::theme::pack_choices()
            .map(|(id, name)| (id.to_owned(), name.to_owned()))
            .chain(
                self.installed
                    .iter()
                    .filter(|i| has_mode(i, dark))
                    .map(|i| (i.family.id.clone(), i.family.name.clone())),
            )
            .collect()
    }
    /// Whether the catalog knows the id at all (a known but unselectable id
    /// is not offered as "missing").
    pub fn contains(&self, id: &str) -> bool {
        crate::theme::pack_choices().any(|(known, _)| known == id)
            || self.installed.iter().any(|i| i.family.id == id)
    }
    pub fn effective(&self, requested: &str, dark: bool) -> String {
        let known = crate::theme::pack_choices().any(|(id, _)| id == requested)
            || self
                .installed
                .iter()
                .any(|i| i.family.id == requested && has_mode(i, dark));
        if known {
            requested.to_owned()
        } else {
            crate::theme::DEFAULT_PACK.to_owned()
        }
    }
    #[cfg(test)]
    fn with(snapshot: folder::Snapshot) -> Self {
        let mut catalog = Self::default();
        catalog.install(snapshot);
        catalog
    }
}

fn has_mode(installed: &Installed, dark: bool) -> bool {
    installed
        .family
        .theme(Appearance::from_dark(dark))
        .is_some()
}

/// A diagnostic as Settings says it: where in the file, then what.
pub fn describe(message: &Message) -> String {
    let key = |name: &str| format!("settings.appearance.themes.problem.{name}");
    let text = |name: &str, args: &[(&str, &str)]| {
        let args: Vec<(&str, Arg)> = args.iter().map(|(k, v)| (*k, Arg::from(*v))).collect();
        tf(&key(name), &args)
    };
    match message {
        Message::Theme(diagnostic) => {
            let what = match &diagnostic.problem {
                Problem::NotJson(detail) => text("notJson", &[("detail", detail)]),
                Problem::Required(_) => text("required", &[]),
                Problem::UnknownField => text("unknownField", &[]),
                Problem::UnknownKey => text("unknownKey", &[]),
                Problem::BadValue(kind, value) => {
                    let kind = match kind {
                        Kind::Color | Kind::ColorOrInherit => "color",
                        Kind::Length | Kind::LengthOrInherit => "length",
                        Kind::Number => "number",
                        Kind::Edges => "edges",
                        Kind::Text => "text",
                    };
                    let expected = crate::localization::t(&key(&format!("kind.{kind}")));
                    text("badValue", &[("value", value), ("kind", expected)])
                }
                Problem::BadAppearance(value) => text("badAppearance", &[("value", value)]),
                Problem::DuplicateAppearance => text("duplicateAppearance", &[]),
                Problem::UnknownInherits(id) => text("unknownInherits", &[("id", id)]),
                Problem::InheritsLoop(id) => text("inheritsLoop", &[("id", id)]),
            };
            if diagnostic.path.is_empty() {
                what
            } else {
                format!("{}: {what}", diagnostic.path)
            }
        }
        Message::Unreadable(detail) => text("unreadable", &[("detail", detail)]),
        Message::DuplicateId(id) => text("duplicateId", &[("id", id)]),
        Message::BuiltinId(id) => text("builtinId", &[("id", id)]),
        Message::Converted(file) => text("converted", &[("file", file), ("folder", folder::CSS_BACKUP)]),
        Message::NotConverted(detail) => text("notConverted", &[("detail", detail)]),
        Message::NameTaken(file) => text("nameTaken", &[("file", file)]),
    }
}

#[cfg(test)]
#[path = "sub_theme_catalog_tests.rs"]
mod component_tests;
