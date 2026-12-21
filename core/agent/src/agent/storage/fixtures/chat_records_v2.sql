-- Schema version 2 fixture for `agent-runtime/chats.sqlite`.
-- Used by the migration upgrade framework to verify every published schema
-- version upgrades cleanly to `LATEST_SCHEMA_VERSION` without losing data.

PRAGMA user_version = 2;

CREATE TABLE sessions (
    id TEXT PRIMARY KEY NOT NULL,
    workspace_root TEXT NOT NULL,
    provider_id TEXT NOT NULL,
    provider_session_id TEXT,
    title TEXT NOT NULL DEFAULT '',
    title_source TEXT NOT NULL DEFAULT 'placeholder',
    model TEXT,
    selection TEXT NOT NULL DEFAULT '{}',
    sandboxed INTEGER NOT NULL DEFAULT 0,
    source_scope_id TEXT,
    last_state TEXT NOT NULL DEFAULT 'idle',
    last_sequence INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    archived_at TEXT,
    deleted_at TEXT
);

CREATE INDEX idx_sessions_updated_at
    ON sessions (updated_at DESC);

CREATE INDEX idx_sessions_provider_session
    ON sessions (provider_id, provider_session_id);

CREATE TABLE events (
    session_id TEXT NOT NULL,
    sequence INTEGER NOT NULL,
    schema_version INTEGER NOT NULL,
    kind TEXT NOT NULL,
    turn_id TEXT,
    item_id TEXT,
    emitted_at TEXT NOT NULL,
    envelope TEXT NOT NULL,
    PRIMARY KEY (session_id, sequence),
    FOREIGN KEY (session_id) REFERENCES sessions (id) ON DELETE CASCADE
);

INSERT INTO sessions (
    id, workspace_root, provider_id, provider_session_id,
    title, title_source, model, selection, sandboxed, source_scope_id,
    last_state, last_sequence,
    created_at, updated_at, archived_at, deleted_at
) VALUES (
    'fixture-v1-session-1',
    '/workspace/fixture',
    'codex',
    'native-fixture-thread-1',
    'Inspect workspace files',
    'custom',
    'gpt-5',
    '{"selectedEffort":"high","selectedMode":"plan","modelBindingRevision":"binding-1","capabilityRevision":"caps-1"}',
    1,
    'codex-home-fixture',
    'completed',
    7,
    '2026-12-08T00:00:00.000Z',
    '2026-12-08T00:00:07.000Z',
    NULL,
    NULL
);

INSERT INTO events (session_id, sequence, schema_version, kind, turn_id, item_id, emitted_at, envelope) VALUES
(
    'fixture-v1-session-1', 1, 1, 'session.started', NULL, NULL,
    '2026-12-08T00:00:00.000Z',
    '{"schemaVersion":1,"sequence":1,"sessionId":"fixture-v1-session-1","runtimeId":"codex","provider":"codex","providerSessionId":"native-fixture-thread-1","turnId":null,"itemId":null,"emittedAt":"2026-12-08T00:00:00.000Z","type":"session.started","payload":{"title":"Inspect workspace files"}}'
),
(
    'fixture-v1-session-1', 2, 1, 'turn.started', 'turn-1', NULL,
    '2026-12-08T00:00:01.000Z',
    '{"schemaVersion":1,"sequence":2,"sessionId":"fixture-v1-session-1","runtimeId":"codex","provider":"codex","providerSessionId":"native-fixture-thread-1","turnId":"turn-1","itemId":null,"emittedAt":"2026-12-08T00:00:01.000Z","type":"turn.started","payload":{"status":"running","prompt":"List files in workspace"}}'
),
(
    'fixture-v1-session-1', 3, 1, 'tool.started', 'turn-1', 'cmd-1',
    '2026-12-08T00:00:02.000Z',
    '{"schemaVersion":1,"sequence":3,"sessionId":"fixture-v1-session-1","runtimeId":"codex","provider":"codex","providerSessionId":"native-fixture-thread-1","turnId":"turn-1","itemId":"cmd-1","emittedAt":"2026-12-08T00:00:02.000Z","type":"tool.started","payload":{"kind":"command","label":"ls","command":"ls","status":"running"}}'
),
(
    'fixture-v1-session-1', 4, 1, 'command.output.delta', 'turn-1', 'cmd-1',
    '2026-12-08T00:00:03.000Z',
    '{"schemaVersion":1,"sequence":5,"sessionId":"fixture-v1-session-1","runtimeId":"codex","provider":"codex","providerSessionId":"native-fixture-thread-1","turnId":"turn-1","itemId":"cmd-1","emittedAt":"2026-12-08T00:00:03.000Z","type":"command.output.delta","payload":{"delta":"README.md\nCargo.toml\n"}}'
),
(
    'fixture-v1-session-1', 5, 1, 'tool.completed', 'turn-1', 'cmd-1',
    '2026-12-08T00:00:04.000Z',
    '{"schemaVersion":1,"sequence":6,"sessionId":"fixture-v1-session-1","runtimeId":"codex","provider":"codex","providerSessionId":"native-fixture-thread-1","turnId":"turn-1","itemId":"cmd-1","emittedAt":"2026-12-08T00:00:04.000Z","type":"tool.completed","payload":{"kind":"command","label":"ls","command":"ls","status":"completed"}}'
),
(
    'fixture-v1-session-1', 6, 1, 'assistant.completed', 'turn-1', 'msg-1',
    '2026-12-08T00:00:06.000Z',
    '{"schemaVersion":1,"sequence":9,"sessionId":"fixture-v1-session-1","runtimeId":"codex","provider":"codex","providerSessionId":"native-fixture-thread-1","turnId":"turn-1","itemId":"msg-1","emittedAt":"2026-12-08T00:00:06.000Z","type":"assistant.completed","payload":{"text":"Found README.md and Cargo.toml."}}'
),
(
    'fixture-v1-session-1', 7, 1, 'turn.completed', 'turn-1', NULL,
    '2026-12-08T00:00:07.000Z',
    '{"schemaVersion":1,"sequence":10,"sessionId":"fixture-v1-session-1","runtimeId":"codex","provider":"codex","providerSessionId":"native-fixture-thread-1","turnId":"turn-1","itemId":null,"emittedAt":"2026-12-08T00:00:07.000Z","type":"turn.completed","payload":{"status":"completed","durationMs":6000}}'
);

CREATE TABLE chat_directory (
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
END;
