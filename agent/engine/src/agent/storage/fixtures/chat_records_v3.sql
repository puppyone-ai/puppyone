-- Append to the frozen version 2 fixture. Existing conversations stay intact.
PRAGMA user_version = 3;
CREATE TABLE chat_projects (id TEXT NOT NULL UNIQUE, name TEXT NOT NULL);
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
CREATE INDEX project_session ON chat_directory(session_id);
