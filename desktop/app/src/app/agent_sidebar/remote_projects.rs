//! Device tiles, section headings and template slots all use the same choice.
//! Opening a picker is not navigation. Until a project is chosen the window
//! keeps its old binding and never creates an Agent on the user's behalf.
use super::*;

impl AgentSidebar {
    pub(super) fn choose_remote_project(
        &mut self,
        device: &str,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.customizing = None;
        self.menu = None;
        let Some(catalog) = crate::features::computers::current(cx) else {
            return;
        };
        let Some(host) = catalog.other_device(device) else {
            return;
        };
        let s = self.sessions.read(cx);
        if !catalog.reachable(host, cx) || host.readable_projects().next().is_none() {
            if let Some(authority) = crate::app::cloud_authority::account_key(cx) {
                cx.emit(AgentSidebarEvent::SelectRemoteMachine {
                    device: device.to_owned(),
                    authority,
                    generation: s.context().generation(),
                });
            }
            return;
        }
        let remembered = s.selected_remote_folder(device);
        let already_here = s.active_machine() == Machine::remote(device);
        let direct = host.entry_project(remembered.as_deref());
        if let Some(project) = direct
            && !(already_here && host.readable_projects().nth(1).is_some())
            && let Some(authority) = crate::app::cloud_authority::account_key(cx)
        {
            cx.emit(AgentSidebarEvent::OpenRemoteProject {
                device: device.to_owned(),
                folder: project.id.clone(),
                authority,
                generation: s.context().generation(),
            });
        } else if host.readable_projects().next().is_some() {
            self.show_remote_projects(device, at, cx);
        }
    }

    pub(in crate::app) fn show_remote_projects(
        &mut self,
        device: &str,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.open_menu(MenuTarget::RemoteProjects(device.to_owned()), at, cx);
    }

    /// The same folders, for the files on the right. The chat stays.
    pub(in crate::app) fn show_shared_folders(
        &mut self,
        device: &str,
        open: Option<String>,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let device = device.to_owned();
        self.open_menu(MenuTarget::SharedFolders { device, open }, at, cx);
    }

    pub(super) fn project_menu(
        &self,
        mut menu: Menu,
        device: &str,
        selected: Option<String>,
        files: bool,
        cx: &Context<Self>,
    ) -> Option<Menu> {
        let authority = crate::app::cloud_authority::account_key(cx)?;
        let catalog = crate::features::computers::current(cx)?;
        let host = catalog
            .other_device(device)
            .filter(|d| catalog.reachable(d, cx))?;
        let generation = self.sessions.read(cx).context().generation();
        let mut projects: Vec<_> = host.readable_projects().collect();
        projects.sort_by_cached_key(|p| (!p.is_home, p.name.to_lowercase(), p.id.clone()));
        menu = menu
            .w(px(286.))
            .item(MenuItem::new(catalog.device_label(host)).fact(true));
        for project in projects {
            let device = device.to_owned();
            let folder = project.id.clone();
            let weak = cx.weak_entity();
            let authority = authority.clone();
            let access = if project.agent() {
                tr("hosts.agent.filesAndAgent")
            } else if project.writable() {
                tr("hosts.catalog.editable")
            } else {
                tr("hosts.catalog.readOnly")
            };
            menu = menu.item(
                MenuItem::new(host.path_label(project))
                    .selector(format!("agent-sidebar-project-{device}-{folder}"))
                    .product_icon(ProductIcon::Folder)
                    .detail(access)
                    .selected(selected.as_deref() == Some(&folder))
                    .on_click(move |_, cx| {
                        let _ = weak.update(cx, |s, cx| {
                            s.menu = None;
                            let (device, folder) = (device.clone(), folder.clone());
                            let authority = authority.clone();
                            cx.emit(if files {
                                AgentSidebarEvent::OpenSharedFolder {
                                    device,
                                    folder,
                                    authority,
                                }
                            } else {
                                AgentSidebarEvent::OpenRemoteProject {
                                    device,
                                    folder,
                                    authority,
                                    generation,
                                }
                            });
                            cx.notify();
                        });
                    }),
            );
        }
        Some(menu)
    }
}
