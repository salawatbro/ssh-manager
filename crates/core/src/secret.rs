//! Secrets in the macOS Keychain, through the Security framework: generic
//! passwords under the service [`SERVICE`], one account per secret.
//!
//! Values are stored as they are (UTF-8 text). Secrets never touch the
//! database and are never logged; every copy read here is [`Zeroizing`], so it
//! is wiped on drop.
//!
//! These calls can block: a locked Keychain shows its unlock prompt and waits
//! for the user. Call them off async workers (the tunnel manager reads them
//! inside `spawn_blocking`).

use anyhow::{Result, anyhow, bail};
use security_framework::passwords;
use security_framework_sys::base::errSecItemNotFound;
use zeroize::Zeroizing;

use crate::model::ServerId;

/// The Keychain service. An identity invariant: secrets stored under it would
/// be orphaned if it changed.
pub const SERVICE: &str = "uz.salawat.zish";
/// A generous cap: a password or a passphrase, never a file.
const MAX_SECRET_BYTES: usize = 4096;

pub fn password_account(server_id: ServerId) -> String {
    server_id.to_string()
}

pub fn passphrase_account(server_id: ServerId) -> String {
    format!("{server_id}:passphrase")
}

/// Reads a secret; `Ok(None)` when none is stored.
pub fn get(account: &str) -> Result<Option<Zeroizing<String>>> {
    match passwords::get_generic_password(SERVICE, account) {
        Ok(bytes) => {
            let bytes = Zeroizing::new(bytes);
            let text =
                std::str::from_utf8(&bytes).map_err(|_| anyhow!("A stored secret is not text."))?;
            Ok(Some(Zeroizing::new(text.to_string())))
        }
        Err(e) if e.code() == errSecItemNotFound => Ok(None),
        Err(e) => Err(anyhow!("The Keychain refused to read a secret: {e}")),
    }
}

/// Stores (or replaces) a secret.
pub fn set(account: &str, secret: &str) -> Result<()> {
    if secret.len() > MAX_SECRET_BYTES {
        bail!("The secret is too long for the Keychain.");
    }
    passwords::set_generic_password(SERVICE, account, secret.as_bytes())
        .map_err(|e| anyhow!("The Keychain refused to store the secret: {e}"))
}

/// Deletes a secret; a missing one is not an error.
pub fn delete(account: &str) -> Result<()> {
    match passwords::delete_generic_password(SERVICE, account) {
        Ok(()) => Ok(()),
        Err(e) if e.code() == errSecItemNotFound => Ok(()),
        Err(e) => Err(anyhow!("The Keychain refused to delete a secret: {e}")),
    }
}

/// Removes a server's password and passphrase.
pub fn delete_server(server_id: ServerId) -> Result<()> {
    delete(&password_account(server_id))?;
    delete(&passphrase_account(server_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_names() {
        assert_eq!(password_account(ServerId(7)), "7");
        assert_eq!(passphrase_account(ServerId(7)), "7:passphrase");
    }

    /// Writes to the login Keychain (and cleans up), so it does not run by
    /// default: `cargo test -p zish-core --lib keychain -- --ignored`.
    #[test]
    #[ignore = "touches the user's Keychain"]
    fn keychain_round_trip() {
        let account = format!("zish-test-{}", uuid::Uuid::new_v4());
        assert!(get(&account).unwrap().is_none());
        set(&account, "pässword 1").unwrap();
        assert_eq!(
            get(&account).unwrap().as_deref().map(String::as_str),
            Some("pässword 1")
        );
        set(&account, "second").unwrap();
        assert_eq!(
            get(&account).unwrap().as_deref().map(String::as_str),
            Some("second")
        );
        delete(&account).unwrap();
        assert!(get(&account).unwrap().is_none());
        delete(&account).unwrap();
    }
}
