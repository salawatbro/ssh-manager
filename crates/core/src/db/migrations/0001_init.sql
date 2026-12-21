-- Zish, first schema. Applied migrations are never edited: a change is a
-- new numbered file (see db.rs, MIGRATIONS). Times are Unix seconds.
--
-- Ids are AUTOINCREMENT, so an id is never handed out twice: a server's id
-- names its Keychain items, and a deleted server's leftovers must never
-- become a new server's.

CREATE TABLE servers (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    name        TEXT NOT NULL UNIQUE,
    host        TEXT NOT NULL,
    port        INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535),
    user        TEXT NOT NULL,
    auth        TEXT NOT NULL CHECK (auth IN ('password', 'key', 'agent')),
    key_path    TEXT NOT NULL DEFAULT '',
    -- A server still used as a jump host cannot be deleted.
    jump_id     INTEGER REFERENCES servers (id) ON DELETE RESTRICT,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);

CREATE TABLE tunnels (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    server_id   INTEGER NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    name        TEXT NOT NULL UNIQUE,
    kind        TEXT NOT NULL CHECK (kind IN ('local', 'remote', 'socks')),
    bind_addr   TEXT NOT NULL,
    bind_port   INTEGER NOT NULL CHECK (bind_port BETWEEN 1 AND 65535),
    -- Empty and 0 for a SOCKS tunnel.
    dest_host   TEXT NOT NULL DEFAULT '',
    dest_port   INTEGER NOT NULL DEFAULT 0 CHECK (dest_port BETWEEN 0 AND 65535),
    auto_start  INTEGER NOT NULL DEFAULT 0 CHECK (auto_start IN (0, 1)),
    reconnect   INTEGER NOT NULL DEFAULT 0 CHECK (reconnect IN (0, 1)),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);

CREATE INDEX tunnels_server_id ON tunnels (server_id);
CREATE INDEX servers_jump_id ON servers (jump_id);

-- One row of app-wide switches.
CREATE TABLE settings (
    id                  INTEGER PRIMARY KEY CHECK (id = 1),
    tunnels_auto_start  INTEGER NOT NULL DEFAULT 1 CHECK (tunnels_auto_start IN (0, 1)),
    tunnels_reconnect   INTEGER NOT NULL DEFAULT 1 CHECK (tunnels_reconnect IN (0, 1))
);

INSERT INTO settings (id) VALUES (1);
