//! Add devices without disturbing the chat or the current inspection target.
//! The dialog owns discovery until the person chooses to open the picture.
mod illustration;
mod view;
use crate::app::{
    DialogKey, Shell, cloud_authority, right_sidebar::PhonePreview, sessions::Machine,
};
use crate::{
    features::{computers, flags, settings::Page},
    localization::t as tr,
    ui::components::ComputerIdentity,
};
use gpui::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Stage {
    Kinds,
    Mac,
    Control,
    Screen,
    Restart,
    Finding,
    Waiting,
    Ambiguous,
    Verify,
    Lost,
    Busy,
    Interrupted,
    Ready,
}

struct Mac {
    name: SharedString,
    identity: ComputerIdentity,
    unavailable: Option<&'static str>,
}

struct Setup {
    stage: Stage,
    macs: Vec<Mac>,
    preview: Option<Entity<PhonePreview>>,
    focus: FocusHandle,
    already_added: bool,
    observer: Option<Subscription>,
}

enum Exit {
    Close,
    Cloud,
    Own,
    Phone,
}
impl EventEmitter<Exit> for Setup {}

pub(in crate::app) fn present(
    shell: &Shell,
    initial: Stage,
    w: &mut Window,
    cx: &mut Context<Shell>,
) {
    let side = shell.sidebar.read(cx);
    if shell.modal(cx) || !shell.is_agent_view(cx) || !side.supports_local_phone(cx) {
        return;
    }
    let already_added = side.has_local_phone(cx);
    let mut macs = Vec::new();
    for computer in shell.agent.sidebar.read(cx).computers(cx) {
        let unavailable = match computer.machine {
            Machine::Local => None,
            Machine::Remote(id) => {
                let Some(device) = computers::current(cx).and_then(|c| c.other_device(&id)) else {
                    continue;
                };
                if !matches!(device.platform.as_str(), "darwin" | "macos") {
                    continue;
                }
                // Personal-computer sharing does not expose a remote mirror.
                Some(if computer.offline {
                    "hosts.catalog.offline"
                } else {
                    "ade.setup.onThatMac"
                })
            }
            Machine::Cloud(_) => continue,
        };
        macs.push(Mac {
            name: computer.title,
            identity: computer.identity,
            unavailable,
        });
    }
    macs.sort_by_key(|m| m.unavailable.is_some());
    let owner = cloud_authority::account_key(cx);
    let host = cx.entity();
    let setup = cx.new(|cx| {
        let authority = owner.clone();
        cx.observe(&host, move |_, shell, cx| {
            let s = shell.read(cx);
            if authority != cloud_authority::account_key(cx)
                || !s.is_agent_view(cx)
                || !s.sidebar.read(cx).supports_local_phone(cx)
            {
                cx.emit(Exit::Close);
            }
        })
        .detach();
        let mut s = Setup {
            stage: initial,
            macs,
            preview: None,
            already_added,
            focus: cx.focus_handle(),
            observer: None,
        };
        if initial == Stage::Finding {
            s.connect(cx);
        } else if initial == Stage::Mac {
            s.choose_phone(cx);
        }
        s
    });
    cx.subscribe_in(&setup, w, move |s, setup, action: &Exit, w, cx| {
        if !s
            .dialogs
            .update(cx, |dialogs, cx| dialogs.close(DialogKey::AddDevice, cx))
        {
            return;
        }
        s.frame.focus.focus(w, cx);
        let current = owner == cloud_authority::account_key(cx);
        let phone =
            matches!(action, Exit::Phone) && current && s.sidebar.read(cx).supports_local_phone(cx);
        if let Some(preview) = setup.update(cx, |setup, cx| setup.release(phone, cx)) {
            s.sidebar
                .update(cx, |side, cx| side.show_paired_phone(preview, cx));
        } else if current {
            match action {
                Exit::Cloud => s.open_new_cloud_machine(w, cx),
                Exit::Own if flags::personal_computers_available(cx) => {
                    s.open_settings(Page::OtherComputers, w, cx)
                }
                Exit::Phone if phone && s.sidebar.read(cx).has_local_phone(cx) => {
                    s.sidebar.update(cx, |side, cx| side.open_phone(cx))
                }
                _ => {}
            }
        }
        cx.notify();
    })
    .detach();
    let weak = setup.downgrade();
    shell.dialogs.update(cx, |layer, cx| {
        layer.open_owned(
            DialogKey::AddDevice,
            move |_, _, _| setup.clone().into_any_element(),
            move |_, cx| {
                let _ = weak.update(cx, |_, cx| cx.emit(Exit::Close));
            },
            cx,
        );
    });
    cx.notify();
}

impl Setup {
    fn choose_phone(&mut self, cx: &mut Context<Self>) {
        if self.already_added {
            cx.emit(Exit::Phone);
        } else if self.macs.len() == 1 && self.macs[0].unavailable.is_none() {
            self.connect(cx);
        } else {
            self.stage = Stage::Mac;
            cx.notify();
        }
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        if self.preview.is_some() || !self.macs.first().is_some_and(|m| m.unavailable.is_none()) {
            return;
        }
        let preview = cx.new(PhonePreview::guided);
        self.stage = preview.read(cx).setup_state();
        self.observer = Some(cx.observe(&preview, |s, source, cx| {
            let step = source.read(cx).setup_state();
            if s.stage != step {
                s.stage = step;
                cx.notify();
            }
        }));
        self.preview = Some(preview);
        cx.notify();
    }

    fn release(&mut self, open: bool, cx: &mut Context<Self>) -> Option<Entity<PhonePreview>> {
        self.observer = None;
        let preview = self.preview.take()?;
        if open && preview.update(cx, |p, cx| p.finish_setup(cx)) {
            return Some(preview);
        }
        preview.update(cx, |p, cx| p.stop(cx));
        None
    }

    fn back_to(&mut self, stage: Stage, cx: &mut Context<Self>) {
        self.release(false, cx);
        self.stage = stage;
        cx.notify();
    }
}
