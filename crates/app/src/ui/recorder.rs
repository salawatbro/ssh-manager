//! Recording a shortcut: the next keys pressed, wherever the focus is.

use gpui::{Context, Subscription, Window};

use crate::state::shortcut;

/// What the user answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recorded {
    /// The stored form (`alt-cmd-t`), or empty for no shortcut.
    Keys(String),
    Cancelled,
}

/// What to say while it listens.
pub const HOW: &str = "With ⌘, ⌥ or ⌃. Delete for none, Esc to cancel";

/// Takes the next keys before anything else hears of them (⌘W would close
/// the window) and hands them to `done`, once. It listens until then, or
/// until the subscription is dropped: `done` has to drop it.
pub fn record<V: 'static>(
    cx: &mut Context<V>,
    done: impl Fn(&mut V, Recorded, &mut Window, &mut Context<V>) + 'static,
) -> Subscription {
    let view = cx.weak_entity();
    cx.intercept_keystrokes(move |ev, window, cx| {
        cx.stop_propagation();
        let plain = !ev.keystroke.modifiers.modified();
        let answer = match ev.keystroke.key.as_str() {
            "escape" => Recorded::Cancelled,
            "backspace" | "delete" if plain => Recorded::Keys(String::new()),
            _ => match shortcut::from_keystroke(&ev.keystroke) {
                Some(keys) => Recorded::Keys(keys),
                // Not a shortcut: keep listening.
                None => return,
            },
        };
        let _ = view.update(cx, |view, cx| done(view, answer, window, cx));
    })
}

/// A shortcut button's words.
pub fn button_label(keys: &str, recording: bool, none: &str) -> String {
    match keys {
        _ if recording => "Press the keys…".to_string(),
        "" => none.to_string(),
        keys => shortcut::label(keys),
    }
}
