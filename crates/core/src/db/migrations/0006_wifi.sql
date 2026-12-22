-- When a tunnel turns on: by hand, with the app, or by the Wi-Fi network the
-- Mac is on ('only_on' or 'except_on' the networks of tunnel_networks).
ALTER TABLE tunnels ADD COLUMN turn_on TEXT NOT NULL DEFAULT 'manually'
    CHECK (turn_on IN ('manually', 'with_mac', 'only_on', 'except_on'));
UPDATE tunnels SET turn_on = 'with_mac' WHERE auto_start = 1;
ALTER TABLE tunnels DROP COLUMN auto_start;

CREATE TABLE tunnel_networks (
    tunnel_id  INTEGER NOT NULL REFERENCES tunnels (id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    PRIMARY KEY (tunnel_id, name)
) WITHOUT ROWID;

ALTER TABLE settings ADD COLUMN notify_wifi INTEGER NOT NULL DEFAULT 0
    CHECK (notify_wifi IN (0, 1));
