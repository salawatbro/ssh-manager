//! A shortcut as the settings keep it: modifiers and a key, joined by
//! dashes (`alt-cmd-t`).

use gpui::Keystroke;

/// The stored form of the keys the user pressed. `None` for what cannot be a
/// shortcut: a key without ⌘, ⌥ or ⌃ would be taken from every app's typing.
pub fn from_keystroke(k: &Keystroke) -> Option<String> {
    let m = &k.modifiers;
    if !(m.platform || m.alt || m.control) || !is_key(&k.key) {
        return None;
    }
    let mut parts = Vec::new();
    for (held, name) in [
        (m.control, "ctrl"),
        (m.alt, "alt"),
        (m.shift, "shift"),
        (m.platform, "cmd"),
    ] {
        if held {
            parts.push(name);
        }
    }
    parts.push(&k.key);
    Some(parts.join("-"))
}

/// Letters, digits, function keys and the space bar.
fn is_key(key: &str) -> bool {
    let function = key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok());
    matches!(key.as_bytes(), [c] if c.is_ascii_alphanumeric())
        || function.is_some_and(|n| (1..=12).contains(&n))
        || key == "space"
}

/// How macOS writes it: `⌥⌘T`.
pub fn label(stored: &str) -> String {
    stored
        .split('-')
        .map(|part| match part {
            "ctrl" => "⌃".to_string(),
            "alt" => "⌥".to_string(),
            "shift" => "⇧".to_string(),
            "cmd" => "⌘".to_string(),
            "space" => "Space".to_string(),
            key => key.to_uppercase(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_kept_and_shown() {
        let read = |s: &'static str| from_keystroke(&Keystroke::parse(s).unwrap());
        assert_eq!(read("cmd-alt-t").as_deref(), Some("alt-cmd-t"));
        assert_eq!(
            read("ctrl-shift-space").as_deref(),
            Some("ctrl-shift-space")
        );
        assert_eq!(read("alt-f5").as_deref(), Some("alt-f5"));
        for refused in ["t", "shift-t", "cmd-enter", "cmd-f13"] {
            assert_eq!(read(refused), None, "{refused}");
        }
        assert_eq!(label("alt-cmd-t"), "⌥⌘T");
        assert_eq!(label("ctrl-shift-space"), "⌃⇧Space");
    }
}
