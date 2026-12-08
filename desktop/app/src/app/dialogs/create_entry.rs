//! `DesktopCreateEntryDialog` on the layer: the form makes the entry, and
//! the shell takes it into the Explorer and the editor
//! ([`DialogEvent::Created`]).
use super::*;
use crate::features::create_new::{CreateEvent, Entry};

impl DialogLayer {
    /// Opens the create form for `kind` in `parent`.
    pub fn create_entry(
        &mut self,
        workspace: Arc<Workspace>,
        parent: PathBuf,
        kind: Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = cx.new(|cx| CreateEntryDialog::new(workspace, parent, kind, window, cx));
        cx.subscribe(&form, |s, _, event, cx| {
            s.remove(|m| matches!(m, Modal::CreateEntry(_)), cx);
            match event {
                CreateEvent::Cancel => cx.emit(DialogEvent::Closed),
                CreateEvent::Created {
                    workspace,
                    parent,
                    path,
                    folder,
                    nodes,
                } => cx.emit(DialogEvent::Created {
                    workspace: workspace.clone(),
                    parent: parent.clone(),
                    path: path.clone(),
                    folder: *folder,
                    nodes: nodes.clone(),
                }),
            }
        })
        .detach();
        // The window cannot close while the form writes.
        cx.observe(&form, |_, _, cx| cx.notify()).detach();
        self.open(Modal::CreateEntry(form), cx);
    }
    /// Makes the next free `Untitled` file of `kind` in `parent` at once and
    /// hands it on like the form does, so it opens to be renamed later. If it
    /// cannot be made, the form opens instead and says why when submitted.
    pub fn create_untitled(
        &mut self,
        workspace: Arc<Workspace>,
        parent: PathBuf,
        kind: Entry,
        known_children: Option<Vec<Node>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.creating_untitled.is_some() {
            return;
        }
        self.creating_untitled = Some((parent.clone(), kind));
        cx.notify();
        let started = std::time::Instant::now();
        let remote = workspace.local_root().is_none();
        let kind_name = format!("{kind:?}");
        crate::platform::diagnostics::note(
            "[create-entry] start",
            &[
                ("kind", &kind_name),
                ("remote", if remote { "true" } else { "false" }),
            ],
        );
        let rx = crate::features::create_new::create_untitled_in(
            workspace.clone(),
            parent.clone(),
            kind,
            known_children,
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = rx.recv().await;
            let elapsed_ms = started.elapsed().as_millis().to_string();
            let _ = this.update_in(cx, |s, window, cx| {
                s.creating_untitled = None;
                match result {
                    Ok(Ok((path, nodes))) => {
                        crate::platform::diagnostics::note(
                            "[create-entry] created",
                            &[("kind", &kind_name), ("ms", &elapsed_ms)],
                        );
                        cx.emit(DialogEvent::Created {
                            workspace,
                            parent,
                            path,
                            folder: false,
                            nodes,
                        });
                    }
                    Ok(Err(error)) => {
                        crate::platform::diagnostics::note(
                            "[create-entry] fallback",
                            &[
                                ("kind", &kind_name),
                                ("ms", &elapsed_ms),
                                ("error", &error),
                            ],
                        );
                        s.create_entry(workspace, parent, kind, window, cx);
                    }
                    Err(_) => {
                        crate::platform::diagnostics::note(
                            "[create-entry] dropped",
                            &[("kind", &kind_name), ("ms", &elapsed_ms)],
                        );
                        s.create_entry(workspace, parent, kind, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    /// The `(parent, kind)` currently being created by [`DialogLayer::create_untitled`].
    pub fn creating_entry(&self) -> Option<(&std::path::Path, Entry)> {
        self.creating_untitled
            .as_ref()
            .map(|(parent, kind)| (parent.as_path(), *kind))
    }
    /// A new entry is being written: the window waits for it.
    pub fn creating(&self, cx: &App) -> bool {
        self.creating_untitled.is_some() || self.create_form().is_some_and(|f| f.read(cx).busy())
    }
}
