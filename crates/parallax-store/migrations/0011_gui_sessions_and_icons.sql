-- Opaque API id and browser label on admin sessions, plus per-peer GUI device icons.
-- Sessions remain ephemeral (excluded from backups, cleared on restore).
-- Peer icons are presentation-only GUI state keyed by peers.id so they survive
-- peer renames, cascade-delete when a peer is removed, and travel with backups
-- (changing an icon updates the backup contents checksum).

ALTER TABLE gui_sessions ADD COLUMN id TEXT;
ALTER TABLE gui_sessions ADD COLUMN device TEXT;
CREATE UNIQUE INDEX idx_gui_sessions_id ON gui_sessions (id);

CREATE TABLE gui_peer_icons (
    peer_id INTEGER PRIMARY KEY REFERENCES peers (id) ON DELETE CASCADE,
    icon TEXT NOT NULL
);
