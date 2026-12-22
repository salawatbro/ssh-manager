-- Zish, first schema. Times are Unix seconds. Until the first release this
-- file is edited in place; from then on, applied migrations are never
-- edited: a change is a new numbered file (see migrate.rs, MIGRATIONS).
--
-- Icons and colours are stored by name without a CHECK: a name this build
-- does not know reads as the default, so adding one needs no migration.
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
    icon        TEXT NOT NULL DEFAULT 'server',
    color       TEXT NOT NULL DEFAULT 'indigo',
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);

-- Tunnels are shown in groups ("Work", "Personal"), in creation order.
CREATE TABLE groups (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    name        TEXT NOT NULL UNIQUE,
    created_at  INTEGER NOT NULL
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
    -- Deleting a group leaves its tunnels ungrouped.
    group_id    INTEGER REFERENCES groups (id) ON DELETE SET NULL,
    icon        TEXT NOT NULL DEFAULT 'plug',
    color       TEXT NOT NULL DEFAULT 'blue',
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);

-- What each tunnel carried, by day (20261222, in the Mac's time zone).
CREATE TABLE usage (
    tunnel_id   INTEGER NOT NULL REFERENCES tunnels (id) ON DELETE CASCADE,
    day         INTEGER NOT NULL,
    bytes       INTEGER NOT NULL,
    PRIMARY KEY (tunnel_id, day)
) WITHOUT ROWID;

CREATE INDEX tunnels_server_id ON tunnels (server_id);
CREATE INDEX tunnels_group_id ON tunnels (group_id);
CREATE INDEX servers_jump_id ON servers (jump_id);

-- One row of app-wide switches.
CREATE TABLE settings (
    id                  INTEGER PRIMARY KEY CHECK (id = 1),
    tunnels_auto_start  INTEGER NOT NULL DEFAULT 1 CHECK (tunnels_auto_start IN (0, 1)),
    tunnels_reconnect   INTEGER NOT NULL DEFAULT 1 CHECK (tunnels_reconnect IN (0, 1))
);

INSERT INTO settings (id) VALUES (1);
