//! Only open the chosen destination. No catalog-wide probes, no workspace
//! activation, and no reuse of the explorer's selection during async browsing.
use super::*;
use crate::{
    features::settings::AdeFilesView,
    ui::components::ComputerIdentity,
    workspace::files_browser::{BrowserEntry, BrowserNav},
};

#[derive(Clone)]
pub(super) struct Place {
    pub identity: ComputerIdentity,
    pub title: String,
    pub target: Option<WorkspaceTarget>,
}

pub(super) struct Folder {
    pub ws: Arc<Workspace>,
    pub nav: BrowserNav,
    pub place: Place,
    pub children: Vec<BrowserEntry>,
}

pub(super) struct Picker {
    pub grid: bool,
    pub scroll: UniformListScrollHandle,
    pub focus: FocusHandle,
    pub places: Vec<Place>,
    pub current: Option<Folder>,
    pub pending: Option<Task<()>>,
    pub error: Option<&'static str>,
    pub local_only: bool,
    pub too_large: bool,
}

impl Picker {
    pub(super) fn blocked(&self, target: Option<&WorkspaceTarget>, source: &Workspace) -> bool {
        self.local_only
            && match target {
                None => source.local_root().is_none(),
                Some(target) => source.target().as_ref() != Some(target),
            }
    }

    pub fn new(
        machines: Vec<(Machine, String, ComputerIdentity)>,
        view: AdeFilesView,
        ws: &Arc<Workspace>,
        action: Action,
        too_large: bool,
        folder: bool,
        cx: &mut Context<Transfers>,
    ) -> Self {
        let mut places = Vec::new();
        let guarded = if folder {
            ws.can_move_folder_out()
        } else {
            ws.can_move_out()
        };
        let local_only = action == Action::Move && (!guarded || too_large);
        for (machine, title, identity) in machines {
            match machine {
                Machine::Local => {
                    places.push(Place {
                        title,
                        identity,
                        target: None,
                    });
                }
                Machine::Cloud(id) => {
                    let target = Some(WorkspaceTarget::Cloud(id));
                    places.push(Place {
                        title,
                        target,
                        identity,
                    });
                }
                Machine::Remote(device_id) => {
                    let Some(catalog) = computers::current(cx) else {
                        continue;
                    };
                    let Some(computer) = catalog.other_device(&device_id) else {
                        continue;
                    };
                    for folder in computer.shared_paths().filter(|f| f.access().write) {
                        let target = Some(WorkspaceTarget::Remote {
                            device_id: computer.id.clone(),
                            folder_id: folder.id.clone(),
                        });
                        places.push(Place {
                            title: format!("{} · {}", title, computer.path_label(folder)),
                            identity: identity.clone(),
                            target,
                        });
                    }
                }
            }
        }
        // A cached Cloud opening root contains entries only. Refresh the
        // source once on Move before deciding whether guarded removal exists.
        let pending =
            if local_only && !too_large && matches!(ws.target(), Some(WorkspaceTarget::Cloud(_))) {
                let source = ws.clone();
                Some(cx.spawn(async move |this, cx| {
                    let enabled = cx
                        .background_spawn(async move {
                            source.list(std::path::Path::new("")).is_ok()
                                && if folder {
                                    source.can_move_folder_out()
                                } else {
                                    source.can_move_out()
                                }
                        })
                        .await;
                    let _ = this.update(cx, |s, cx| {
                        if let Some(Panel {
                            stage: Stage::Choose(picker),
                            ..
                        }) = &mut s.transfer
                        {
                            picker.pending = None;
                            picker.local_only = !enabled;
                            cx.notify();
                        }
                    });
                }))
            } else {
                None
            };
        Self {
            places,
            grid: view == AdeFilesView::Grid,
            scroll: UniformListScrollHandle::new(),
            local_only,
            too_large,
            focus: cx.focus_handle(),
            current: None,
            pending,
            error: None,
        }
    }
}

type Listing = Result<(Arc<Workspace>, Vec<Node>)>;
type Load = Box<dyn FnOnce() -> Listing + Send>;

fn open_destination(target: WorkspaceTarget, cancel: Cancellation, cx: &App) -> Option<Load> {
    let (broker, binding) = account::broker_and_binding(cx)?;
    match target {
        WorkspaceTarget::Remote {
            device_id,
            folder_id,
        } => {
            let catalog = computers::current(cx)?;
            let (remote, name) = catalog.remote_folder_for(&device_id, Some(&folder_id))?;
            if !remote.writable {
                return None;
            }
            let servers = catalog.servers()?;
            let opened = device::Opened {
                api: binding.environment.api().to_owned(),
                account: binding.user.clone(),
                device: remote.device,
                folder: remote.folder,
                name,
                computer_name: remote.computer_name,
                writable: remote.writable,
            };
            Some(Box::new(move || device::open(servers, opened)))
        }
        WorkspaceTarget::Cloud(project_id) => Some(Box::new(move || {
            opening::prepare(
                broker,
                binding,
                Target::ProjectRoot { project_id },
                &cancel,
                false,
                |_| {},
            )
            .map_err(|_| Error::unsupported())?
            .into_parts()
        })),
        WorkspaceTarget::Local(_) => None,
    }
}

#[derive(Clone)]
pub(super) enum Navigate {
    Open(Place),
    Child(PathBuf),
    Back,
    Forward,
    Computers,
}

impl Transfers {
    #[cfg(test)]
    pub(in crate::app) fn test_destination(&self, folder: &str) -> Option<usize> {
        let Stage::Choose(picker) = &self.transfer.as_ref()?.stage else {
            return None;
        };
        if picker.pending.is_some() {
            return None;
        }
        if let Some(current) = &picker.current {
            return (current.nav.current == std::path::Path::new(folder)).then_some(0);
        }
        picker.places.iter().position(|p| {
            matches!(&p.target, Some(WorkspaceTarget::Remote { folder_id, .. }) if folder_id == folder)
        })
    }

    pub(super) fn navigate_transfer(&mut self, nav: Navigate, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.transfer else {
            return;
        };
        if !panel.active(self.session.read(cx), cx) {
            self.transfer_error(tr("ade.transfer.changed"), cx);
            return;
        }
        let Stage::Choose(picker) = &mut panel.stage else {
            return;
        };
        if picker.pending.is_some() {
            return;
        }
        picker.error = None;
        let (place, ws, history) = match nav {
            Navigate::Open(place) => {
                let target = place.target.clone();
                if picker.blocked(target.as_ref(), &panel.ws) {
                    return;
                }
                let Some(target) = target else {
                    self.pick_native(cx);
                    return;
                };
                let same = panel.ws.target().as_ref() == Some(&target);
                if !same {
                    let Some(load) = open_destination(target, panel.cancel.clone(), cx) else {
                        picker.error = Some(tr("ade.transfer.unavailable"));
                        cx.notify();
                        return;
                    };
                    picker.load(place, BrowserNav::default(), load, cx);
                    return;
                }
                (place, panel.ws.clone(), BrowserNav::default())
            }
            step => {
                let Some(cur) = &picker.current else { return };
                let mut history = cur.nav.clone();
                match step {
                    Navigate::Child(path) => {
                        if !history.go(path) {
                            return;
                        }
                    }
                    Navigate::Forward => {
                        if history.go_forward().is_none() {
                            return;
                        }
                    }
                    Navigate::Back if history.go_back().is_some() => {}
                    Navigate::Back | Navigate::Computers => {
                        picker.current = None;
                        picker.scroll = UniformListScrollHandle::new();
                        cx.notify();
                        return;
                    }
                    Navigate::Open(_) => unreachable!(),
                }
                (cur.place.clone(), cur.ws.clone(), history)
            }
        };
        let child = history.current.clone();
        picker.load(
            place,
            history,
            Box::new(move || {
                let nodes = ws.list(&child)?;
                Ok((ws, nodes))
            }),
            cx,
        );
    }
}

impl Picker {
    fn load(&mut self, place: Place, nav: BrowserNav, load: Load, cx: &mut Context<Transfers>) {
        self.pending = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let (ws, children) = load()?;
                    let caps = ws.capabilities();
                    if !caps.create || !caps.write {
                        return Err(Error::unsupported());
                    }
                    let children = children
                        .into_iter()
                        .filter(|node| node.folder)
                        .map(|node| BrowserEntry {
                            path: node.path,
                            name: node.name,
                            selector: String::new(),
                            folder: true,
                            folder_empty: node.empty.unwrap_or(false),
                            size_text: String::new(),
                            modified_ms: node.modified_ms,
                        })
                        .collect::<Vec<_>>();
                    Ok((ws, children))
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                let Some(panel) = &mut s.transfer else { return };
                if !panel.active(s.session.read(cx), cx) {
                    s.transfer_error(tr("ade.transfer.changed"), cx);
                    return;
                }
                let Stage::Choose(picker) = &mut panel.stage else {
                    return;
                };
                picker.pending = None;
                match result {
                    Ok((ws, children)) => {
                        picker.scroll = UniformListScrollHandle::new();
                        picker.current = Some(Folder {
                            ws,
                            nav,
                            place,
                            children,
                        })
                    }
                    Err(_) => picker.error = Some(tr("ade.transfer.unavailable")),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}
