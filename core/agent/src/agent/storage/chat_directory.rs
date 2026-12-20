//! Host-owned sidebar membership. The local profile is the owner. A row can
//! outlive the record (or refer to an old catalog-only conversation). Keep
//! tombstones so an old receipt cannot put a dismissed thread back on screen.
use crate::rusqlite::{self, Connection, Transaction, TransactionBehavior, params};
use serde_json::Value;
use std::{collections::HashSet, path::Path};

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

pub(super) fn migrate(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    // Replace the last change for each key. Clients only need the final value
    // after their cursor, never a log of prompts or every streamed token.
    tx.execute_batch(
        "CREATE TABLE chat_directory (
            revision INTEGER PRIMARY KEY AUTOINCREMENT,
            workspace_root TEXT NOT NULL,
            session_id TEXT NOT NULL,
            listed INTEGER NOT NULL CHECK (listed IN (0,1)),
            UNIQUE(workspace_root,session_id)
        );
        INSERT INTO chat_directory(workspace_root,session_id,listed)
            SELECT workspace_root,id,1 FROM sessions;
        CREATE TRIGGER directory_created AFTER INSERT ON sessions BEGIN
            INSERT INTO chat_directory(workspace_root,session_id,listed)
            VALUES(NEW.workspace_root,NEW.id,1)
            ON CONFLICT(workspace_root,session_id) DO UPDATE SET
                revision=excluded.revision;
        END;
        CREATE TRIGGER directory_changed AFTER UPDATE OF title,archived_at,deleted_at ON sessions
        WHEN OLD.title IS NOT NEW.title OR OLD.archived_at IS NOT NEW.archived_at
            OR OLD.deleted_at IS NOT NEW.deleted_at BEGIN
            INSERT INTO chat_directory(workspace_root,session_id,listed)
            VALUES(NEW.workspace_root,NEW.id,1)
            ON CONFLICT(workspace_root,session_id) DO UPDATE SET
                revision=excluded.revision;
        END;
        CREATE TRIGGER directory_resumed AFTER INSERT ON events
        WHEN NEW.kind IN ('user.message','turn.started') BEGIN
            INSERT INTO chat_directory(workspace_root,session_id,listed)
            SELECT workspace_root,id,1 FROM sessions WHERE id=NEW.session_id
            ON CONFLICT(workspace_root,session_id) DO UPDATE SET
                listed=1, revision=excluded.revision WHERE listed=0;
        END;
        CREATE TRIGGER directory_purged AFTER DELETE ON sessions BEGIN
            INSERT INTO chat_directory(workspace_root,session_id,listed)
            VALUES(OLD.workspace_root,OLD.id,0)
            ON CONFLICT(workspace_root,session_id) DO UPDATE SET
                listed=0, revision=excluded.revision;
        END;",
    )?;
    if let Some(runtime) = tx.path().map(Path::new).and_then(Path::parent)
        && runtime.ends_with("agent-runtime")
        && let Some(saved) = legacy_sidebar(runtime)
    {
        let keys = tx
            .prepare("SELECT workspace_root,id FROM sessions")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<ChatKey>>>()?;
        for key in keys {
            if !saved.contains(&key) {
                set_listed(tx, &key, false)?;
            }
        }
        if let Some(catalog) = read_json(&runtime.join("conversations.json"))
            && let Some(records) = catalog["records"].as_array()
        {
            for record in records {
                if record["availability"] == "available"
                    && record["archivedAt"].is_null()
                    && let (Some(root), Some(id)) = (
                        record["workspaceRoot"].as_str(),
                        record["sessionId"].as_str(),
                    )
                {
                    let key = (root.to_owned(), id.to_owned());
                    set_listed(tx, &key, saved.contains(&key))?;
                }
            }
        }
    }
    Ok(())
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

// Frozen v2/v3 import only. Do not read arbitrary workbench files, infer
// membership from a partial import, or consult the layout again after upgrade.
fn legacy_sidebar(runtime: &Path) -> Option<HashSet<ChatKey>> {
    let hash = blake3::hash(b"__puppytwo_sidebar_library__").to_hex();
    let value = read_json(
        &runtime
            .parent()?
            .join("workbench")
            .join(format!("{hash}.json")),
    )?;
    if !matches!(value["version"].as_u64(), Some(2 | 3)) {
        return None;
    }
    let home = crate::platform::paths::home_dir();
    let mut saved = HashSet::new();
    for card in value["cards"].as_array()? {
        if card.get("machine").is_some_and(|m| m != "local") {
            continue;
        }
        for pane in card["chats"].as_array()? {
            if let Some(id) = pane["saved"]["Chat"]["thread"]
                .as_str()
                .filter(|s| !s.is_empty())
            {
                let root = match &pane["folder"] {
                    Value::Null => home.to_str()?,
                    folder => folder.as_str()?,
                };
                saved.insert((root.to_owned(), id.to_owned()));
            }
        }
    }
    Some(saved)
}

fn set_listed(tx: &Transaction<'_>, (root, id): &ChatKey, listed: bool) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO chat_directory(workspace_root,session_id,listed)
         VALUES(?1,?2,?3) ON CONFLICT(workspace_root,session_id)
         DO UPDATE SET listed=excluded.listed, revision=excluded.revision
         WHERE listed<>excluded.listed",
        params![root, id, listed],
    )?;
    Ok(())
}

pub(super) fn history_only(conn: &Connection, root: &str) -> rusqlite::Result<HashSet<String>> {
    let mut stmt = conn.prepare(
        "SELECT d.session_id FROM chat_directory d
         LEFT JOIN sessions s ON s.id=d.session_id AND s.workspace_root=d.workspace_root
         WHERE d.workspace_root=?1 AND (d.listed=0 OR s.archived_at IS NOT NULL OR s.deleted_at IS NOT NULL)"
    )?;
    stmt.query_map([root], |row| row.get(0))?.collect()
}

/// All-workspace reads are for the local owner. Channel 1 obtains only the
/// authorized root's membership, never the absolute roots or other IDs.
pub(super) fn sync(
    conn: &mut Connection,
    edits: &[(ChatKey, bool)],
    after: i64,
    workspace: Option<&str>,
) -> rusqlite::Result<DirectoryChanges> {
    let tx = conn.transaction_with_behavior(if edits.is_empty() {
        TransactionBehavior::Deferred
    } else {
        TransactionBehavior::Immediate
    })?;
    for (key, listed) in edits {
        set_listed(&tx, key, *listed)?;
    }
    let mut changes = DirectoryChanges {
        revision: after,
        entries: Vec::new(),
    };
    {
        let mut stmt = tx.prepare(
            "SELECT d.revision,d.workspace_root,d.session_id,
                    d.listed AND s.archived_at IS NULL AND s.deleted_at IS NULL,
                    s.provider_id,s.title,s.updated_at
             FROM chat_directory d LEFT JOIN sessions s
                ON d.session_id=s.id AND d.workspace_root=s.workspace_root
             WHERE d.revision>?1 AND (?2 IS NULL OR d.workspace_root=?2)
             ORDER BY d.revision",
        )?;
        let mut rows = stmt.query(params![after, workspace])?;
        while let Some(row) = rows.next()? {
            changes.revision = row.get(0)?;
            changes.entries.push(DirectoryEntry {
                key: (row.get(1)?, row.get(2)?),
                listed: row.get(3)?,
                record: match row.get(4)? {
                    Some(provider) => Some((provider, row.get(5)?, row.get(6)?)),
                    None => None,
                },
            });
        }
    }
    tx.commit()?;
    Ok(changes)
}
