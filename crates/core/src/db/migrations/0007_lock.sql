-- The lock: whether there is one, and when it closes. Nothing secret is
-- here: macOS itself asks for Touch ID or the Mac's password.
ALTER TABLE settings ADD COLUMN lock INTEGER NOT NULL DEFAULT 0
    CHECK (lock IN (0, 1));
-- Minutes without a key pressed or the mouse moved; 0 for never.
ALTER TABLE settings ADD COLUMN lock_after INTEGER NOT NULL DEFAULT 15
    CHECK (lock_after >= 0);
ALTER TABLE settings ADD COLUMN lock_on_sleep INTEGER NOT NULL DEFAULT 1
    CHECK (lock_on_sleep IN (0, 1));
ALTER TABLE settings ADD COLUMN lock_keeps_tunnels INTEGER NOT NULL DEFAULT 1
    CHECK (lock_keeps_tunnels IN (0, 1));
