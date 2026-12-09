//! Ordered open-document references and MRU, independent of the pane tree.
//! IDs are stable resource keys; neither these metadata nor a pane grants I/O.
use super::layout::{Direction, Layout, Placement};
use crate::workspace::contracts::ResourceId;

pub fn resource_key(resource: &ResourceId) -> String {
    let mut key = resource.storage.as_str().to_owned();
    for (index, component) in resource.path.as_path().components().enumerate() {
        if index > 0 {
            key.push('/');
        }
        for &byte in component.as_os_str().as_encoded_bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                key.push(byte as char);
            } else {
                use std::fmt::Write;
                let _ = write!(key, "%{byte:02X}");
            }
        }
    }
    key
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    pub id: String,
    pub label: String,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    pub editors: Vec<Input>,
    pub active: Option<String>,
    pub mru: Vec<String>,
}
impl Catalog {
    pub fn open(&mut self, input: Input) {
        let id = input.id.clone();
        if let Some(existing) = self.editors.iter_mut().find(|e| e.id == id) {
            *existing = input;
        } else {
            let index = self
                .editors
                .iter()
                .position(|e| Some(&e.id) == self.active.as_ref())
                .map_or(self.editors.len(), |i| i + 1);
            self.editors.insert(index, input);
        }
        self.activate(&id);
    }
    pub fn activate(&mut self, id: &str) {
        if !self.editors.iter().any(|e| e.id == id) {
            return;
        }
        self.active = Some(id.into());
        self.mru.retain(|e| e != id);
        self.mru.insert(0, id.into());
    }
    pub fn close(&mut self, id: &str) {
        let Some(index) = self.editors.iter().position(|e| e.id == id) else {
            return;
        };
        self.editors.remove(index);
        self.mru.retain(|e| e != id);
        if self.active.as_deref() == Some(id) {
            self.active = self.mru.first().cloned().or_else(|| {
                self.editors
                    .get(index.min(self.editors.len().saturating_sub(1)))
                    .map(|e| e.id.clone())
            });
            if let Some(id) = self.active.clone() {
                self.activate(&id);
            }
        }
    }
    pub fn move_before(&mut self, source: &str, target: &str) {
        if source == target || !self.editors.iter().any(|e| e.id == target) {
            return;
        }
        let Some(source) = self.editors.iter().position(|e| e.id == source) else {
            return;
        };
        let input = self.editors.remove(source);
        let index = self.editors.iter().position(|e| e.id == target).unwrap();
        self.editors.insert(index, input);
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workbench {
    pub catalog: Catalog,
    pub layout: Layout,
}
impl Workbench {
    /// A dropped document (`openDocumentAtPaneEdge`, `onOpenInPane`): an
    /// existing view takes the focus; an empty pane, or a drop outside every
    /// split card (`split` is `None`), shows it in `target`; otherwise
    /// `target` splits at the card's edge.
    pub fn open_dropped(
        &mut self,
        input: Input,
        target: &str,
        split: Option<(Direction, Placement)>,
    ) {
        let visible = self
            .layout
            .root
            .panes()
            .into_iter()
            .find(|(_, editor)| *editor == Some(input.id.as_str()))
            .map(|(id, _)| id.to_owned());
        if let Some(pane) = visible {
            self.catalog.open(input);
            self.focus(&pane);
            return;
        }
        let Some((_, editor)) = self
            .layout
            .root
            .panes()
            .into_iter()
            .find(|(id, _)| *id == target)
        else {
            return;
        };
        let empty = editor.is_none();
        let key = input.id.clone();
        self.catalog.open(input);
        match split {
            Some((direction, placement)) if !empty => {
                self.layout.split(target, direction, placement, Some(key))
            }
            _ => self.layout.assign(target, Some(key)),
        }
    }
    pub fn rebind(&mut self, from: &str, input: Input) {
        for existing in &mut self.catalog.editors {
            if existing.id == from {
                *existing = input.clone();
            }
        }
        if self.catalog.active.as_deref() == Some(from) {
            self.catalog.active = Some(input.id.clone());
        }
        for id in &mut self.catalog.mru {
            if id == from {
                *id = input.id.clone();
            }
        }
        self.layout.rebind_editor(from, &input.id);
    }
    pub fn open(&mut self, input: Input) {
        let id = input.id.clone();
        self.catalog.open(input);
        self.activate(&id);
    }
    pub fn activate(&mut self, id: &str) {
        if !self.catalog.editors.iter().any(|e| e.id == id) {
            return;
        }
        self.catalog.activate(id);
        let pane = self
            .layout
            .root
            .panes()
            .into_iter()
            .find(|(_, editor)| *editor == Some(id))
            .map(|(pane, _)| pane.to_owned());
        if let Some(pane) = pane {
            self.layout.focus(&pane);
        } else {
            self.layout
                .assign(&self.layout.active.clone(), Some(id.into()));
        }
    }
    pub fn focus(&mut self, pane: &str) {
        self.layout.focus(pane);
        if let Some(id) = self.layout.active_editor() {
            self.catalog.activate(id);
        }
    }
    pub fn close(&mut self, id: &str) {
        self.catalog.close(id);
        self.layout
            .remove_editor(id, self.catalog.active.as_deref());
        self.focus(&self.layout.active.clone());
    }
    pub fn close_pane(&mut self, pane: &str) {
        self.layout.close(pane);
        self.focus(&self.layout.active.clone());
    }
    /// Split the active pane after it (tests build layouts this way; the
    /// product splits by dropping onto a pane's split card).
    #[cfg(any(test, feature = "test-support"))]
    pub fn split(&mut self, direction: Direction) {
        self.layout.split(
            &self.layout.active.clone(),
            direction,
            Placement::Second,
            None,
        );
    }
}
