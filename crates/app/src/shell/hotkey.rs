//! The shortcut that opens the panel from any app.

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

pub struct Shortcut {
    /// `None` where macOS gives none (tests).
    manager: Option<GlobalHotKeyManager>,
    wanted: String,
    held: Option<HotKey>,
}

impl Shortcut {
    /// `on_press` runs inside the system's event handling: it must not call
    /// back into GPUI, only leave a message.
    pub fn new(on_press: impl Fn() + Send + Sync + 'static) -> Self {
        GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
            if ev.state == HotKeyState::Pressed {
                on_press();
            }
        }));
        Self {
            manager: GlobalHotKeyManager::new().ok(),
            wanted: String::new(),
            held: None,
        }
    }

    /// Asks macOS for these keys (`alt-cmd-t`, or none when empty) in the
    /// place of the ones before. `None` when they are the same; else whether
    /// another app already holds them.
    pub fn set(&mut self, keys: &str) -> Option<bool> {
        if self.wanted == keys {
            return None;
        }
        self.wanted = keys.to_string();
        let manager = self.manager.as_ref()?;
        if let Some(old) = self.held.take() {
            let _ = manager.unregister(old);
        }
        if keys.is_empty() {
            return Some(false);
        }
        self.held = parse(keys).filter(|k| manager.register(*k).is_ok());
        Some(self.held.is_none())
    }
}

fn parse(keys: &str) -> Option<HotKey> {
    keys.replace('-', "+").parse().ok()
}

#[cfg(test)]
mod tests {
    use global_hotkey::hotkey::{Code, Modifiers};

    use super::*;

    #[test]
    fn stored_keys_are_understood() {
        let (alt, cmd) = (Modifiers::ALT, Modifiers::META);
        assert_eq!(
            parse("alt-cmd-t"),
            Some(HotKey::new(Some(alt | cmd), Code::KeyT))
        );
        assert_eq!(parse("alt-f5"), Some(HotKey::new(Some(alt), Code::F5)));
        assert_eq!(
            parse("cmd-space"),
            Some(HotKey::new(Some(cmd), Code::Space))
        );
        assert_eq!(parse("cmd-1"), Some(HotKey::new(Some(cmd), Code::Digit1)));
    }
}
