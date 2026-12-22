//! The launcher and an open chat share the picker and the same explicit,
//! per-turn computer choice. Inline file tokens stay in the prompt.
use super::*;
use crate::features::chat_session::{AgentTheme, computers::Pick, prompt_content, prompt_document};

impl AgentBenchLauncher {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn with_computer_picker(
        &self,
        editor: AnyElement,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        local: bool,
        theme: &AgentTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(page) = self.pages.get(&slot) else {
            return editor;
        };
        let Some(input) = page.input.clone() else {
            return editor;
        };
        if !page.computer.needs_document(input.read(cx).text()) {
            return editor;
        }
        let (text, files) = prompt_document(input.read(cx), cx);
        let picker = page.computer.picker(
            &text,
            &files,
            local,
            theme,
            cx,
            move |this, action, window, cx| {
                this.clear_notice(slot);
                let Some(page) = this.pages.get_mut(&slot) else {
                    return;
                };
                let (mut text, mut files) = prompt_document(input.read(cx), cx);
                match action {
                    Pick::Peer(peer) => page.computer.show_peer(peer),
                    Pick::Browse(root) => {
                        page.computer.browse(
                            root,
                            window,
                            cx,
                            move |this, source, file, window, cx| {
                                if !this
                                    .pages
                                    .get(&slot)
                                    .is_some_and(|page| page.computer.browsing(source))
                                {
                                    return;
                                }
                                this.attach_computer_file(slot, file, window, cx);
                            },
                        );
                    }
                    Pick::Attach => {
                        page.computer.close_menu();
                        this.pick_external_files(slot, group, tab, window, cx);
                    }
                    Pick::Dismiss => page.computer.dismiss(&text, &files),
                    Pick::Choose(choice) => {
                        if local && page.computer.choose(choice, &mut text, &mut files, cx) {
                            let content = prompt_content(&text, &files);
                            input.update(cx, |field, cx| field.set_content(content, window, cx));
                        } else {
                            this.set_notice(
                                slot,
                                crate::localization::t("agent.computer.unavailable"),
                                cx,
                            );
                        }
                    }
                }
                input.focus_handle(cx).focus(window, cx);
                cx.notify();
            },
        );
        page.computer.wrap(editor, picker, true)
    }
}
