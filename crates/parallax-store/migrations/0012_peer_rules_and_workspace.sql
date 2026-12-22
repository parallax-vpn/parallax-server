-- Direct per-peer rules (ADR 0020) and GUI topology workspace persistence
-- (peer color/tags, saved filter views, and saved layouts).
--
-- Direct peer rules mirror `grant_rules` and `grant_rule_ports` so peers can
-- hold rules without creating synthetic shared grants. GUI metadata and
-- workspace tables are presentation-only state stored in `parallax.db` so they
-- travel with backups without cluttering `parallax.toml` or triggering applies.

CREATE TABLE peer_rules (
    peer_id INTEGER NOT NULL REFERENCES peers (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (
        kind IN ('all_networks', 'network', 'host', 'service', 'internet', 'public_dns', 'gui')
    ),
    network_id INTEGER REFERENCES networks (id),
    service_id INTEGER REFERENCES services (id),
    host TEXT,
    PRIMARY KEY (peer_id, position)
);

CREATE TABLE peer_rule_ports (
    peer_id INTEGER NOT NULL,
    rule_position INTEGER NOT NULL,
    position INTEGER NOT NULL,
    ports TEXT NOT NULL,
    PRIMARY KEY (peer_id, rule_position, position),
    FOREIGN KEY (peer_id, rule_position)
        REFERENCES peer_rules (peer_id, position) ON DELETE CASCADE
);

CREATE TABLE gui_peer_meta (
    peer_id INTEGER PRIMARY KEY REFERENCES peers (id) ON DELETE CASCADE,
    color TEXT
);

CREATE TABLE gui_peer_tags (
    peer_id INTEGER NOT NULL REFERENCES peers (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    tag TEXT NOT NULL,
    PRIMARY KEY (peer_id, position),
    UNIQUE (peer_id, tag)
);

CREATE TABLE gui_topology_views (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    filter_json TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE gui_topology_layouts (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    orientation TEXT NOT NULL CHECK (orientation IN ('vertical', 'horizontal')),
    positions_json TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
