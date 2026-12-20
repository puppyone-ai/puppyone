//! Local sidebar membership changes shared by the Host and its desktop client.
pub type ChatKey = (String, String); // exact workspace root, opaque session id

#[derive(Debug)]
pub struct DirectoryEntry {
    pub key: ChatKey,
    pub listed: bool,
    pub record: Option<(String, String, String)>, // provider, title, updated_at
}

#[derive(Debug, Default)]
pub struct DirectoryChanges {
    pub revision: i64,
    pub entries: Vec<DirectoryEntry>,
}
