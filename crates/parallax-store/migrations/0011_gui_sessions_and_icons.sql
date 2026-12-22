-- Opaque API id and browser label on admin sessions, plus per-peer GUI device icons.
-- Existing pre-0011 sessions (which have no opaque id) are cleared so every
-- active session is visible and individually revocable in Settings.
-- Peer icons are presentation-only GUI state keyed by peers.id so they
-- cascade-delete when a peer is removed and travel with backups (changing an
-- icon updates the backup contents checksum).

ALTER TABLE gui_sessions ADD COLUMN id TEXT;
ALTER TABLE gui_sessions ADD COLUMN device TEXT;
DELETE FROM gui_sessions;
CREATE UNIQUE INDEX idx_gui_sessions_id ON gui_sessions (id);

CREATE TABLE gui_peer_icons (
    peer_id INTEGER PRIMARY KEY REFERENCES peers (id) ON DELETE CASCADE,
    icon TEXT NOT NULL
);
