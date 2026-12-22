//! What the menus, the shortcuts and the menu-bar panel can ask of the app
//! as a whole. [`crate::shell`] handles them.

gpui::actions!(
    zish,
    [
        /// Shows the main window, opening it again if it was closed.
        OpenZish,
        OpenSettings,
        /// Asks macOS again whether notifications are allowed.
        CheckNotifications,
        /// Has macOS ask whether Zish may know the Wi-Fi network's name, or
        /// shows where to allow it.
        AllowLocation,
        /// Locks Zish, if the user wants a lock.
        LockZish,
        /// Closes the window in front; the tunnels stay on.
        CloseWindow,
        /// Closes every window; Zish stays in the menu bar and the tunnels on.
        KeepInMenuBar,
        /// Turns every tunnel off and quits.
        Quit,
        HideZish,
    ]
);
