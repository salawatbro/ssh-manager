-- What the Settings window holds. "Open at login" is not here: macOS keeps
-- it, and the user can change it in System Settings.

-- Both were app-wide switches over every tunnel that no screen offered. The
-- second becomes what a new tunnel starts with.
ALTER TABLE settings DROP COLUMN tunnels_auto_start;
ALTER TABLE settings RENAME COLUMN tunnels_reconnect TO new_tunnels_reconnect;

-- 'auto', 'light' or 'dark'; an unknown name reads as 'auto'.
ALTER TABLE settings ADD COLUMN appearance TEXT NOT NULL DEFAULT 'auto';
ALTER TABLE settings ADD COLUMN show_in_dock INTEGER NOT NULL DEFAULT 0
    CHECK (show_in_dock IN (0, 1));
-- The keys that open the menu-bar panel from anywhere; empty for none.
ALTER TABLE settings ADD COLUMN panel_shortcut TEXT NOT NULL DEFAULT 'alt-cmd-t';
ALTER TABLE settings ADD COLUMN suggest_port INTEGER NOT NULL DEFAULT 1
    CHECK (suggest_port IN (0, 1));
-- The longest pause between two tries to reconnect, in seconds.
ALTER TABLE settings ADD COLUMN longest_wait INTEGER NOT NULL DEFAULT 60
    CHECK (longest_wait > 0);
