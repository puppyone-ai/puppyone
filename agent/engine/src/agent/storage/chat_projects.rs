//! Server-only metadata. An assignment never edits sessions.workspace_root or provider bindings.
use crate::agent::contract::chat_directory::{ChatKey, ProjectEdit};
use crate::rusqlite::{self, Connection, Transaction, TransactionBehavior, params};
use std::path::Path;

pub struct ProjectData {
    pub revision: i64,
    pub groups: Vec<(String, String)>,
    pub rows: Vec<ProjectRow>,
}

pub struct ProjectRow {
    pub key: ChatKey,
    pub group: Option<String>,
    pub listed: bool,
    pub provider: Option<String>,
    pub title: Option<String>,
    pub updated: String,
}

pub(super) fn migrate(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.execute_batch(
        "CREATE TABLE chat_projects (id TEXT NOT NULL UNIQUE, name TEXT NOT NULL);
         ALTER TABLE chat_directory ADD COLUMN project TEXT;
         ALTER TABLE chat_directory ADD COLUMN sent INTEGER NOT NULL DEFAULT 0;
         CREATE TABLE project_clock (revision INTEGER NOT NULL);
         INSERT INTO project_clock VALUES(1);
         CREATE TRIGGER project_insert AFTER INSERT ON chat_directory BEGIN
             UPDATE project_clock SET revision=revision+1;
         END;
         CREATE TRIGGER project_update AFTER UPDATE ON chat_directory BEGIN
             UPDATE project_clock SET revision=revision+1;
         END;
         CREATE TRIGGER project_sent AFTER INSERT ON events WHEN NEW.kind IN ('user.message','turn.started') BEGIN
             UPDATE chat_directory SET sent=(SELECT revision+1 FROM project_clock)
             WHERE session_id=NEW.session_id AND workspace_root=(SELECT workspace_root FROM sessions WHERE id=NEW.session_id);
         END;
         CREATE INDEX project_session ON chat_directory(session_id);",
    )?;
    // The one-time, profile-local import is intentionally independent of UI startup.
    let Some(runtime) = tx
        .path()
        .map(Path::new)
        .and_then(Path::parent)
        .filter(|p| p.ends_with("agent-runtime"))
    else {
        return Ok(());
    };
    let hash = blake3::hash(b"__puppytwo_sidebar_library__").to_hex();
    let Some(saved) = runtime
        .parent()
        .and_then(|root| std::fs::read(root.join("workbench").join(format!("{hash}.json"))).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .filter(|v| matches!(v["version"].as_u64(), Some(2 | 3)))
    else {
        return Ok(());
    };
    let local = |v: &serde_json::Value| v.get("machine").is_none_or(|m| m == "local");
    for group in saved["spaces"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .filter(|g| local(g))
    {
        if let (Some(id), Some(name)) = (group["id"].as_str(), group["name"].as_str())
            && !id.is_empty()
            && !name.trim().is_empty()
        {
            tx.execute(
                "INSERT OR IGNORE INTO chat_projects VALUES(?1,?2)",
                params![id, name],
            )?;
        }
    }
    let home = crate::platform::paths::home_dir();
    for card in saved["cards"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| local(c))
    {
        for pane in card["chats"].as_array().into_iter().flatten() {
            if let Some(id) = pane["saved"]["Chat"]["thread"].as_str() {
                let root = pane["folder"].as_str().or_else(|| home.to_str());
                tx.execute("UPDATE chat_directory SET project=(SELECT id FROM chat_projects WHERE id=?3),sent=?4
                    WHERE workspace_root=?1 AND session_id=?2", params![root,id,card["space"].as_str(),pane["sent_order"].as_i64().unwrap_or(0)])?;
            }
        }
    }
    tx.execute_batch("UPDATE project_clock SET revision=MAX(revision,COALESCE((SELECT MAX(sent) FROM chat_directory),0));")
}

pub(super) fn revision(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("SELECT revision FROM project_clock", [], |r| r.get(0))
}

/// Authorization happens off the SQLite worker. Commit only against the exact
/// membership the Server checked. A stale update cannot recreate a deleted group.
pub(super) fn sync(
    conn: &mut Connection,
    expected: Option<i64>,
    edits: &[ProjectEdit],
) -> rusqlite::Result<Option<ProjectData>> {
    let tx = conn.transaction_with_behavior(if edits.is_empty() {
        TransactionBehavior::Deferred
    } else {
        TransactionBehavior::Immediate
    })?;
    if !edits.is_empty() {
        if Some(revision(&tx)?) != expected {
            return Ok(None);
        }
        for edit in edits {
            let changed = match edit {
                ProjectEdit::Create { id, name } => tx.execute("INSERT OR IGNORE INTO chat_projects VALUES(?1,?2)",params![id,name])?,
                ProjectEdit::Rename { id, name } => tx.execute("UPDATE chat_projects SET name=?2 WHERE id=?1",params![id,name])?,
                ProjectEdit::Remove { id } => {
                    tx.execute("UPDATE chat_directory SET project=NULL WHERE project=?1",[id])?;
                    tx.execute("DELETE FROM chat_projects WHERE id=?1", [id])?
                }
                ProjectEdit::Assign { session, project } => tx.execute(
                    "UPDATE chat_directory SET project=?2 WHERE session_id=?1 AND listed=1
                     AND (?2 IS NULL OR EXISTS(SELECT 1 FROM chat_projects WHERE id=?2))
                     AND (NOT EXISTS(SELECT 1 FROM sessions WHERE id=?1) OR EXISTS(SELECT 1 FROM sessions s WHERE s.id=?1 AND s.workspace_root=chat_directory.workspace_root AND s.deleted_at IS NULL AND s.archived_at IS NULL))",
                    params![session,project])?,
            };
            if changed != 1 {
                return Ok(None);
            }
        }
        tx.execute("UPDATE project_clock SET revision=revision+1", [])?;
    }
    let revision = revision(&tx)?;
    let groups = tx
        .prepare("SELECT id,name FROM chat_projects ORDER BY rowid DESC")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let rows = tx.prepare("SELECT d.workspace_root,d.session_id,d.project,
           d.listed AND s.archived_at IS NULL AND s.deleted_at IS NULL,
           s.provider_id,s.title,COALESCE(s.updated_at,'')
        FROM chat_directory d LEFT JOIN sessions s ON s.id=d.session_id AND s.workspace_root=d.workspace_root
        WHERE s.deleted_at IS NULL AND s.archived_at IS NULL
          AND (s.id IS NOT NULL OR NOT EXISTS(SELECT 1 FROM sessions WHERE id=d.session_id))
        ORDER BY d.sent DESC,s.created_at DESC,d.session_id")?
        .query_map([], |r| Ok(ProjectRow { key:(r.get(0)?,r.get(1)?),group:r.get(2)?,listed:r.get(3)?,provider:r.get(4)?,title:r.get(5)?,updated:r.get(6)? }))?.collect::<rusqlite::Result<_>>()?;
    tx.commit()?;
    Ok(Some(ProjectData {
        revision,
        groups,
        rows,
    }))
}
