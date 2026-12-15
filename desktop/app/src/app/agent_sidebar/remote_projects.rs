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
        let Some(host) = crate::features::hosts::current(cx).and_then(|c| c.other_device(device))
        else {
            return;
        };
        let s = self.sessions.read(cx);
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
            self.open_menu(MenuTarget::RemoteMachine(device.to_owned()), at, cx);
        }
    }

    pub(super) fn remote_project_title(
        &self,
        machine: &model::MachineDescriptor,
        cx: &App,
    ) -> SharedString {
        if let Machine::Remote(device) = &machine.machine
            && let Some(folder) = self.sessions.read(cx).selected_remote_folder(device)
            && let Some((_, name)) = crate::features::hosts::current(cx)
                .and_then(|catalog| catalog.remote_folder_for(device, Some(&folder)))
        {
            return format!("{} · {name}", machine.display_name).into();
        }
        machine.display_name.clone()
    }

    pub(super) fn project_menu(
        &self,
        mut menu: Menu,
        device: &str,
        sessions: &Sessions,
        cx: &Context<Self>,
    ) -> Option<Menu> {
        let authority = crate::app::cloud_authority::account_key(cx)?;
        let catalog = crate::features::hosts::current(cx)?;
        let host = catalog.other_device(device)?;
        let generation = sessions.context().generation();
        let selected = sessions.selected_remote_folder(device);
        let mut projects: Vec<_> = host.readable_projects().collect();
        if projects.is_empty() {
            return None;
        }
        projects.sort_by_cached_key(|p| (p.name.to_lowercase(), p.id.clone()));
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
                MenuItem::new(project.name.clone())
                    .selector(format!("agent-sidebar-project-{device}-{folder}"))
                    .product_icon(ProductIcon::Folder)
                    .detail(access)
                    .selected(selected.as_deref() == Some(&folder))
                    .on_click(move |_, cx| {
                        let _ = weak.update(cx, |s, cx| {
                            s.menu = None;
                            cx.emit(AgentSidebarEvent::OpenRemoteProject {
                                device: device.clone(),
                                folder: folder.clone(),
                                authority: authority.clone(),
                                generation,
                            });
                            cx.notify();
                        });
                    }),
            );
        }
        Some(menu)
    }
}
