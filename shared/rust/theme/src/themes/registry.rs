//! The themes the app knows: the built-in families, in their menu order,
//! and the ones in installed style packages.
use crate::{
    file::{Appearance, Diagnostic, Family, Problem, ThemeEntry},
    resolve::{self, Resolved},
};
use std::sync::OnceLock;

/// The family every theme ultimately builds on.
pub const NEUTRAL: &str = "default.neutral";

/// How many `inherits` steps a theme may take.
const MAX_INHERITS: usize = 4;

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
            let families = super::builtin::families();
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
#[path = "../../../../../tests/regression/ui/unit/po_theme/themes/registry.rs"]
mod unit_tests;
