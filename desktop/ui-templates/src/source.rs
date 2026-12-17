//! Classify only published entry points. A helper module is ordinary Rust,
//! never a command, a dependency manifest or a native plugin.
pub use crate::signature::live_entry;
use std::path::Path;
#[derive(Default)]
pub struct Registry {
    modules: String,
    fields: String,
}
impl Registry {
    pub fn add(&mut self, name: &Path, source: &[u8]) -> Result<bool, String> {
        let Some(field) = live_entry(name, source)? else {
            return Ok(false);
        };
        self.register(name, field)
    }
    /// Do not run a recursive Rust syntax parser on the desktop's stack.
    /// Only the three paths shared with v3 need signature disambiguation.
    pub fn add_isolated(
        &mut self,
        name: &Path,
        source: &[u8],
        worker: impl FnOnce() -> Result<std::process::Command, String>,
    ) -> Result<bool, String> {
        let path = name
            .to_str()
            .ok_or("invalid source path")?
            .replace('\\', "/");
        let expected = match path.as_str() {
            "theme.rs" => "theme",
            "chat/layout.rs" => "chat",
            "chat/composer.rs" => "composer",
            _ => return self.add(name, source),
        };
        let field = crate::live::exchange(worker()?, "signature", source, path.as_bytes())?;
        if field.is_empty() {
            return Ok(false);
        }
        if field != expected.as_bytes() {
            return Err("invalid entry point".into());
        }
        self.register(name, expected)
    }
    fn register(&mut self, name: &Path, field: &str) -> Result<bool, String> {
        let entry = if field == "theme" { "theme" } else { "view" };
        let file = name
            .to_str()
            .ok_or("invalid source path")?
            .replace('\\', "/");
        self.modules
            .push_str(&format!("#[path=\"source/{file}\"] mod entry_{field};\n"));
        self.fields
            .push_str(&format!("{field}:entry_{field}::{entry},"));
        Ok(true)
    }
    pub fn finish(self) -> Option<String> {
        (!self.fields.is_empty()).then(|| {
            format!(
                "{}puppyone_ui::export_views!(puppyone_ui::Overrides{{{}..Default::default()}});\n",
                self.modules, self.fields
            )
        })
    }
}
