//! Only open the chosen destination. No catalog-wide probes, no workspace
//! activation, and no reuse of the explorer's selection during async browsing.
use super::*;

#[derive(Clone)]
pub(super) struct Place {
    pub title: String,
    pub target: Option<WorkspaceTarget>,
}

pub(super) struct Folder {
    pub ws: Arc<Workspace>,
    pub path: PathBuf,
    pub title: String,
    pub children: Vec<Node>,
}

pub(super) struct Picker {
    pub focus: FocusHandle,
    pub places: Vec<Place>,
    pub current: Option<Folder>,
    pub pending: Option<Task<()>>,
    pub error: Option<&'static str>,
    pub local_only: bool,
    cancel: Cancellation,
}

impl Drop for Picker {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Picker {
    pub fn new(
        machines: Vec<(Machine, String)>,
        ws: &Workspace,
        action: Action,
        too_large: bool,
        cx: &mut App,
    ) -> Self {
        let current = ws.target();
        let mut places = Vec::new();
        let local_only = action == Action::Move && (!ws.can_move_out() || too_large);
        for (machine, title) in machines {
            match machine {
                Machine::Local => {
                    if !local_only || ws.local_root().is_some() {
                        places.push(Place {
                            title,
                            target: None,
                        });
                    }
                }
                Machine::Cloud(id) => {
                    let target = Some(WorkspaceTarget::Cloud(id));
                    if !local_only || target == current {
                        places.push(Place { title, target });
                    }
                }
                Machine::Remote(device_id) => {
                    let Some(catalog) = hosts::current(cx) else {
                        continue;
                    };
                    let Some(host) = catalog.other_device(&device_id) else {
                        continue;
                    };
                    for folder in host.shared_paths().filter(|f| f.access().write) {
                        let target = Some(WorkspaceTarget::Remote {
                            device_id: host.id.clone(),
                            folder_id: folder.id.clone(),
                        });
                        if !local_only || target == current {
                            places.push(Place {
                                title: format!("{} · {}", title, host.path_label(folder)),
                                target,
                            });
                        }
                    }
                }
            }
        }
        Self {
            places,
            local_only,
            focus: cx.focus_handle(),
            current: None,
            pending: None,
            error: None,
            cancel: Cancellation::default(),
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
            let catalog = hosts::current(cx)?;
            let (remote, name) = catalog.remote_folder_for(&device_id, Some(&folder_id))?;
            if !remote.writable {
                return None;
            }
            let hosts = catalog.hosts()?;
            let opened = device::Opened {
                api: binding.environment.api().to_owned(),
                account: binding.user.clone(),
                device: remote.device,
                folder: remote.folder,
                name,
                host: remote.host,
                writable: remote.writable,
            };
            Some(Box::new(move || device::open(hosts, opened)))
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
}

impl Transfers {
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
        let (title, ws, path) = match nav {
            Navigate::Open(Place { title, target }) => {
                let Some(target) = target else {
                    self.pick_native(cx);
                    return;
                };
                let same = panel.ws.target().as_ref() == Some(&target);
                if !same {
                    let Some(load) = open_destination(target, picker.cancel.clone(), cx) else {
                        picker.error = Some(tr("ade.transfer.unavailable"));
                        cx.notify();
                        return;
                    };
                    picker.load(title, PathBuf::new(), load, cx);
                    return;
                }
                (title, panel.ws.clone(), PathBuf::new())
            }
            Navigate::Child(path) => {
                let Some(cur) = &picker.current else { return };
                (cur.title.clone(), cur.ws.clone(), path)
            }
            Navigate::Back => {
                let Some(cur) = &picker.current else { return };
                let Some(parent) = cur.path.parent() else {
                    picker.current = None;
                    cx.notify();
                    return;
                };
                (cur.title.clone(), cur.ws.clone(), parent.to_owned())
            }
        };
        let child = path.clone();
        picker.load(
            title,
            path,
            Box::new(move || {
                let nodes = ws.list(&child)?;
                Ok((ws, nodes))
            }),
            cx,
        );
    }
}

impl Picker {
    fn load(&mut self, title: String, path: PathBuf, load: Load, cx: &mut Context<Transfers>) {
        self.pending = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let (ws, mut children) = load()?;
                    let caps = ws.capabilities();
                    if !caps.create || !caps.write {
                        return Err(Error::unsupported());
                    }
                    children.retain(|n| n.folder);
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
                        picker.current = Some(Folder {
                            ws,
                            path,
                            title,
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
