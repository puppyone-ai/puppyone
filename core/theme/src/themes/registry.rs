//! The themes the app knows: the built-in families, in their menu order,
//! and the ones installed in the user's themes folder.
use crate::{
    file::{self, Appearance, Diagnostic, Family, Problem, ThemeEntry},
    resolve::{self, Resolved},
};
use std::sync::OnceLock;

/// The family every theme ultimately builds on.
pub const NEUTRAL: &str = "default.neutral";

/// How many `inherits` steps a theme may take.
const MAX_INHERITS: usize = 4;

const BUILTIN: [&str; 5] = [
    include_str!("../../../../assets/themes/builtin/default-neutral.json"),
    include_str!("../../../../assets/themes/builtin/default-warm.json"),
    include_str!("../../../../assets/themes/builtin/default-graphite.json"),
    include_str!("../../../../assets/themes/builtin/default-github.json"),
    include_str!("../../../../assets/themes/builtin/default-newspaper.json"),
];

/// Built-in and installed theme families.
#[derive(Clone, Debug)]
pub struct Registry {
    families: Vec<Family>,
    builtin: usize,
}

impl Registry {
    /// The built-in families alone.
    pub fn builtin() -> &'static Registry {
        static BUILTINS: OnceLock<Registry> = OnceLock::new();
        BUILTINS.get_or_init(|| {
            let families: Vec<Family> = BUILTIN
                .iter()
                .map(|text| file::parse(text).expect("a built-in theme reads").0)
                .collect();
            Registry {
                builtin: families.len(),
                families,
            }
        })
    }

    /// The built-in families and `installed` after them. An installed
    /// family may not take a built-in id.
    pub fn with_installed(installed: Vec<Family>) -> Registry {
        let mut registry = Self::builtin().clone();
        for family in installed {
            if registry.family(&family.id).is_none() {
                registry.families.push(family);
            }
        }
        registry
    }

    /// Every family, built-in ones first in menu order.
    pub fn families(&self) -> &[Family] {
        &self.families
    }

    /// The built-in families, in menu order.
    pub fn builtins(&self) -> &[Family] {
        &self.families[..self.builtin]
    }

    pub fn family(&self, id: &str) -> Option<&Family> {
        self.families.iter().find(|f| f.id == id)
    }

    /// Family `id` in `appearance`. An unknown id, or a family without
    /// that appearance, paints Neutral; a broken `inherits` is skipped and
    /// reported.
    pub fn resolve(&self, id: &str, appearance: Appearance) -> (Resolved, Vec<Diagnostic>) {
        let neutral = self
            .family(NEUTRAL)
            .and_then(|f| f.theme(appearance))
            .expect("Neutral has both appearances");
        let mut diagnostics = Vec::new();
        let mut chain: Vec<&ThemeEntry> = Vec::new();
        let mut seen = vec![NEUTRAL.to_owned()];
        let mut next = self.family(id).filter(|_| id != NEUTRAL);
        // The family whose `inherits` led to `next`.
        let mut child: Option<&Family> = None;
        while let Some(family) = next {
            let Some(theme) = family.theme(appearance) else {
                if let Some(child) = child {
                    diagnostics.push(problem(
                        id,
                        child,
                        appearance,
                        Problem::UnknownInherits(family.id.clone()),
                    ));
                }
                break;
            };
            seen.push(family.id.clone());
            chain.push(theme);
            next = match theme.inherits.as_deref() {
                None => None,
                Some(parent) if parent == NEUTRAL => None,
                Some(parent) if seen.iter().any(|s| s == parent) || chain.len() > MAX_INHERITS => {
                    diagnostics.push(problem(
                        id,
                        family,
                        appearance,
                        Problem::InheritsLoop(parent.to_owned()),
                    ));
                    None
                }
                Some(parent) => {
                    let found = self.family(parent);
                    if found.is_none() {
                        diagnostics.push(problem(
                            id,
                            family,
                            appearance,
                            Problem::UnknownInherits(parent.to_owned()),
                        ));
                    }
                    found
                }
            };
            child = Some(family);
        }
        let layers: Vec<&ThemeEntry> = std::iter::once(neutral)
            .chain(chain.into_iter().rev())
            .collect();
        (resolve::resolve_all(&layers, appearance).0, diagnostics)
    }
}

impl Registry {
    /// What goes wrong when family `id` paints, in each appearance it has
    /// (a broken `inherits` anywhere along its chain), each problem once.
    pub fn problems(&self, id: &str) -> Vec<Diagnostic> {
        let mut out: Vec<Diagnostic> = Vec::new();
        let Some(family) = self.family(id) else {
            return out;
        };
        for theme in &family.themes {
            for diagnostic in self.resolve(id, theme.appearance).1 {
                if !out.contains(&diagnostic) {
                    out.push(diagnostic);
                }
            }
        }
        out
    }
}

/// A broken `inherits` of `family`'s theme for `appearance`, as a place in
/// the file of `id` (another family's file is named by its id).
fn problem(id: &str, family: &Family, appearance: Appearance, problem: Problem) -> Diagnostic {
    let index = family
        .themes
        .iter()
        .position(|t| t.appearance == appearance)
        .unwrap_or_default();
    let here = format!("themes[{index}].inherits");
    Diagnostic {
        path: if family.id == id {
            here
        } else {
            format!("{} {here}", family.id)
        },
        problem,
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::color::Color;

    #[test]
    fn every_built_in_theme_gives_every_key_a_colour() {
        let registry = Registry::builtin();
        assert_eq!(
            registry
                .builtins()
                .iter()
                .map(|f| f.id.as_str())
                .collect::<Vec<_>>(),
            [
                "default.neutral",
                "default.warm",
                "default.graphite",
                "default.github",
                "default.newspaper"
            ]
        );
        for text in BUILTIN {
            let (family, diagnostics) = file::parse(text).unwrap();
            assert!(diagnostics.is_empty(), "{}: {diagnostics:?}", family.id);
        }
        for family in registry.builtins() {
            for appearance in [Appearance::Light, Appearance::Dark] {
                let neutral = registry.family(NEUTRAL).unwrap().theme(appearance).unwrap();
                let own = family.theme(appearance).expect("both appearances");
                let (_, missing) = resolve::resolve_all(&[neutral, own], appearance);
                assert!(
                    missing.is_empty(),
                    "{} {}: {missing:?}",
                    family.id,
                    appearance.name()
                );
            }
        }
    }

    fn family(json: &str) -> Family {
        file::parse(json).unwrap().0
    }

    #[test]
    fn a_theme_builds_on_what_it_inherits_and_derives_the_rest_from_its_own_colours() {
        let registry = Registry::with_installed(vec![
            family(
                r##"{"id": "user.base", "name": "Base", "themes": [{"appearance": "dark", "inherits": "default.warm", "style": {"surface.chrome": "#102030"}}]}"##,
            ),
            family(
                r##"{"id": "user.top", "name": "Top", "themes": [{"appearance": "dark", "inherits": "user.base", "style": {"text": "#ffffff"}}]}"##,
            ),
        ]);
        let warm = registry.resolve("default.warm", Appearance::Dark).0.style;
        let (top, diagnostics) = registry.resolve("user.top", Appearance::Dark);
        let top = top.style;
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(top.text, Color::parse_hex("#ffffff").unwrap());
        assert_eq!(top.surface_chrome, Color::parse_hex("#102030").unwrap());
        // Warm states its own sidebar: inherited as a value.
        assert_eq!(top.sidebar, warm.sidebar);
        // Nobody states the shell divider: it follows the new text colour.
        assert_eq!(
            top.shell_divider,
            Color::mix(top.text, 0.10, Color::TRANSPARENT, 0.90)
        );
        // Neutral's own colours fill everything else.
        assert_eq!(top.danger, warm.danger);
    }

    #[test]
    fn broken_inheritance_is_reported_and_skipped() {
        let registry = Registry::with_installed(vec![
            family(
                r##"{"id": "user.a", "name": "A", "themes": [{"appearance": "light", "inherits": "user.b", "style": {"text": "#010101"}}]}"##,
            ),
            family(
                r##"{"id": "user.b", "name": "B", "themes": [{"appearance": "light", "inherits": "user.a"}]}"##,
            ),
            family(
                r##"{"id": "user.c", "name": "C", "themes": [{"appearance": "light", "inherits": "user.nope"}]}"##,
            ),
            family(r##"{"id": "default.warm", "name": "Fake", "themes": []}"##),
        ]);
        let (a, diagnostics) = registry.resolve("user.a", Appearance::Light);
        assert_eq!(a.style.text, Color::parse_hex("#010101").unwrap());
        assert!(matches!(
            diagnostics[..],
            [Diagnostic {
                problem: Problem::InheritsLoop(_),
                ..
            }]
        ));
        let (_, diagnostics) = registry.resolve("user.c", Appearance::Light);
        assert!(matches!(
            diagnostics[..],
            [Diagnostic {
                problem: Problem::UnknownInherits(_),
                ..
            }]
        ));
        // A built-in id cannot be taken over.
        assert_eq!(registry.family("default.warm").unwrap().name, "Warm");
        // No dark theme: Neutral's.
        let (dark, _) = registry.resolve("user.a", Appearance::Dark);
        assert_eq!(dark, registry.resolve(NEUTRAL, Appearance::Dark).0);
        // What Settings lists for a family: each problem once.
        assert_eq!(
            registry.problems("user.c"),
            [Diagnostic {
                path: "themes[0].inherits".into(),
                problem: Problem::UnknownInherits("user.nope".into()),
            }]
        );
        assert!(registry.problems("default.warm").is_empty());
        assert!(registry.problems("user.missing").is_empty());
    }
}
