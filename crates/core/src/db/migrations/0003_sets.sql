-- A set turns several tunnels on or off together. They are shown in the
-- order they were made. A tunnel can be in any number of sets.
CREATE TABLE sets (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    name              TEXT NOT NULL UNIQUE,
    -- The keys that turn it on or off from anywhere; empty for none.
    shortcut          TEXT NOT NULL DEFAULT '',
    in_menu_bar       INTEGER NOT NULL DEFAULT 1 CHECK (in_menu_bar IN (0, 1)),
    -- Whether turning it on turns every other tunnel off.
    turns_others_off  INTEGER NOT NULL DEFAULT 0 CHECK (turns_others_off IN (0, 1)),
    created_at        INTEGER NOT NULL
);

CREATE TABLE set_tunnels (
    set_id     INTEGER NOT NULL REFERENCES sets (id) ON DELETE CASCADE,
    tunnel_id  INTEGER NOT NULL REFERENCES tunnels (id) ON DELETE CASCADE,
    PRIMARY KEY (set_id, tunnel_id)
) WITHOUT ROWID;

CREATE INDEX set_tunnels_tunnel_id ON set_tunnels (tunnel_id);
