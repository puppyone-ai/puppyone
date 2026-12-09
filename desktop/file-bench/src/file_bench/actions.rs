//! Every FileBench key binding, registered once at startup: the document
//! view's standard keymap, the CSV table, the PDF viewer, the document host,
//! and the keymaps of the editor extensions (Markdown and its add-ons, code).
//! Extensions otherwise register theirs with their first editor; binding them
//! up front lets the shortcut reference read the whole keymap.
use super::{
    engines::view::extension::ExtensionSet,
    viewers::{
        code::{extension::CodeExtension, language::Language},
        markdown::MarkdownExtension,
    },
};
use crate::typography::Scale;
use gpui::App;

pub fn bind_keys(cx: &mut App) {
    super::engines::view::bind_keys(cx);
    super::viewers::csv::bind_keys(cx);
    super::viewers::pdf::bind_keys(cx);
    super::host::bind_keys(cx);
    let mut extensions = ExtensionSet::with_core_plugins();
    extensions.add_extension(
        Box::new(MarkdownExtension::new(false, Scale::default())),
        cx,
    );
    extensions.add_extension(
        Box::new(CodeExtension::new(
            Language("plaintext"),
            false,
            false,
            Scale::default(),
        )),
        cx,
    );
}
