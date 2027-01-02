//! The launcher and an open chat share the picker and the same explicit,
//! chat computer list. Inline file tokens stay in the prompt.
use super::*;
use crate::features::chat_session::{AgentTheme, computers::Pick, prompt_content, prompt_document};

impl AgentBenchLauncher {
    pub(super) fn computer_controls(
        &self,
        slot: LauncherSlot,
        theme: &AgentTheme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use crate::features::chat_session::computers::ComputerAction;
        let page = self.pages.get(&slot)?;
        let field = page.input.clone()?;
        page.computer
            .bar(None)
            .render(theme, cx, move |this, action, window, cx| {
                let draft = &mut this.page_mut(slot, cx).computer;
                match action {
                    ComputerAction::Open(id) => {
                        draft.change();
                        draft.show_peer(Some(id));
                    }
                    ComputerAction::Remove(selected) => draft.remove(&selected.device),
                    ComputerAction::Retry | ComputerAction::ToggleScope => return,
                }
                field.focus_handle(cx).focus(window, cx);
                cx.notify();
            })
    }

    pub(super) fn with_computer_picker(
        &self,
        editor: AnyElement,
        slot: LauncherSlot,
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
        if !page.computer.menu_open() {
            return editor;
        }
        let text = input.read(cx).current_text(cx);
        let picker = page.computer.picker(
            (&text, &[]),
            input.clone(),
            local,
            theme,
            cx,
            move |this, action, window, cx| {
                this.clear_notice(slot);
                let Some(page) = this.pages.get_mut(&slot) else {
                    return;
                };
                match action {
                    Pick::Highlight(i) => page.computer.highlight(i),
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
                    Pick::Dismiss => page.computer.dismiss(&input.read(cx).current_text(cx)),
                    Pick::Choose(choice) => {
                        let (mut text, mut files) = prompt_document(input.read(cx), cx);
                        if local && page.computer.choose(choice, &mut text, &mut files, cx) {
                            let content = prompt_content(&text, &files);
                            let caret = page.computer.caret_after_choice(&text);
                            input.update(cx, |field, cx| {
                                field.set_content(content, window, cx);
                                field.place_caret(caret, cx);
                            });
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
