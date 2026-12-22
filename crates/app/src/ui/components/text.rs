use gpui::prelude::*;
use gpui::{Div, SharedString, div, px};

use crate::ui::palette::{Palette, hex};

/// Small grey text.
pub fn sub(p: &Palette, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(hex(p.muted))
        .child(text.into())
}

/// Text to copy or compare letter by letter: addresses, keys.
pub fn mono(text: impl Into<SharedString>) -> Div {
    div()
        .font_family("Menlo")
        .text_size(px(12.))
        .child(text.into())
}

/// Two lines that share the space left in a row: a label and a note.
pub fn two_lines(first: impl IntoElement, second: impl IntoElement) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(first)
        .child(second)
}

/// A key's fingerprint cut to its ends: `SHA256:3fK8…x2Tb`.
pub fn short_fingerprint(fingerprint: &str) -> String {
    let (kind, hash) = fingerprint.split_once(':').unwrap_or(("", fingerprint));
    // Base64 is ASCII; anything else is shown whole.
    if hash.len() <= 12 || !hash.is_ascii() {
        return fingerprint.to_string();
    }
    format!("{kind}:{}…{}", &hash[..4], &hash[hash.len() - 4..])
}

/// A key algorithm as people call it: `ssh-ed25519` → `ED25519`.
pub fn algorithm_name(algorithm: &str) -> String {
    let name = algorithm.strip_prefix("ssh-").unwrap_or(algorithm);
    name.split("-sha2-").next().unwrap_or(name).to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_read_short() {
        assert_eq!(
            short_fingerprint("SHA256:3fK8wQm2Lr7Yp0Zc5vNt1HbXeJ4uGs6aDkPq9wEx2Tb"),
            "SHA256:3fK8…x2Tb"
        );
        assert_eq!(short_fingerprint("SHA256:abc"), "SHA256:abc");
        assert_eq!(algorithm_name("ssh-ed25519"), "ED25519");
        assert_eq!(algorithm_name("ecdsa-sha2-nistp256"), "ECDSA");
        assert_eq!(algorithm_name("ssh-rsa"), "RSA");
    }
}
