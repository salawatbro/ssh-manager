//! The shortcuts that work from any app: the panel's and the sets'.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::state::Target;

pub struct Shortcuts {
    /// `None` where macOS gives none (tests).
    manager: Option<GlobalHotKeyManager>,
    wanted: Vec<(Target, String)>,
    held: Vec<HotKey>,
    /// What each held shortcut does, by its id: the handler looks here.
    targets: Arc<Mutex<HashMap<u32, Target>>>,
}

impl Shortcuts {
    /// `on_press` runs inside the system's event handling: it must not call
    /// back into GPUI, only leave a message.
    pub fn new(on_press: impl Fn(Target) + Send + Sync + 'static) -> Self {
        let targets: Arc<Mutex<HashMap<u32, Target>>> = Arc::default();
        GlobalHotKeyEvent::set_event_handler(Some({
            let targets = targets.clone();
            move |ev: GlobalHotKeyEvent| {
                if ev.state != HotKeyState::Pressed {
                    return;
                }
                let targets = targets.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(target) = targets.get(&ev.id) {
                    on_press(*target);
                }
            }
        }));
        Self {
            manager: GlobalHotKeyManager::new().ok(),
            wanted: Vec::new(),
            held: Vec::new(),
            targets,
        }
    }

    /// Asks macOS for these shortcuts (`alt-cmd-t`) in the place of the ones
    /// before. `None` when they are the same; else those it refused, because
    /// another app holds the keys.
    pub fn hold(&mut self, wanted: Vec<(Target, String)>) -> Option<Vec<Target>> {
        if self.wanted == wanted {
            return None;
        }
        self.wanted = wanted;
        let manager = self.manager.as_ref()?;
        for old in self.held.drain(..) {
            let _ = manager.unregister(old);
        }
        let mut targets = self.targets.lock().unwrap_or_else(PoisonError::into_inner);
        targets.clear();
        let mut refused = Vec::new();
        for (target, keys) in &self.wanted {
            match parse(keys).filter(|k| manager.register(*k).is_ok()) {
                Some(key) => {
                    targets.insert(key.id(), *target);
                    self.held.push(key);
                }
                None => refused.push(*target),
            }
        }
        Some(refused)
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
