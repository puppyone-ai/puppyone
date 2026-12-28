mod create_entry_dialog;
mod native_create_entry;
use po_client::application::create_new::{create_entry_draft, create_entry_menu_registry};

pub use create_entry_dialog::{CreateEntryDialog, CreateEvent};
pub use create_entry_menu_registry::{Entry, MenuSettings, Placement};
pub use native_create_entry::create_untitled_in;
