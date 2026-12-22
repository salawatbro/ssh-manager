-- What happened to each tunnel. Kinds are names from the model's EventKind;
-- `detail` is what the kind needs to be told (a port, a set's name).
CREATE TABLE events (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    tunnel_id  INTEGER NOT NULL REFERENCES tunnels (id) ON DELETE CASCADE,
    at         INTEGER NOT NULL,
    kind       TEXT NOT NULL,
    detail     TEXT NOT NULL DEFAULT ''
);

CREATE INDEX events_tunnel_id_at ON events (tunnel_id, at);

-- Days; 0 keeps everything.
ALTER TABLE settings ADD COLUMN keep_history INTEGER NOT NULL DEFAULT 30
    CHECK (keep_history >= 0);
