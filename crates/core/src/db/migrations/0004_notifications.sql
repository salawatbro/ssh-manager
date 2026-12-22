-- What macOS notifications are sent for. Whether they are allowed at all is
-- macOS's to know.
ALTER TABLE settings ADD COLUMN notify_stopped INTEGER NOT NULL DEFAULT 1
    CHECK (notify_stopped IN (0, 1));
ALTER TABLE settings ADD COLUMN notify_back INTEGER NOT NULL DEFAULT 1
    CHECK (notify_back IN (0, 1));
ALTER TABLE settings ADD COLUMN notify_sound INTEGER NOT NULL DEFAULT 0
    CHECK (notify_sound IN (0, 1));
