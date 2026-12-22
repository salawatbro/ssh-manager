//! Where the secrets typed in forms go: the Keychain in the app, memory in
//! tests, so that no test ever touches the user's Keychain.

use anyhow::Result;
use zish_core::model::{AuthType, ServerId};
use zish_core::secret;

/// A place that keeps secrets by account name.
pub trait SecretStore {
    fn set(&self, account: &str, value: &str) -> Result<()>;
    /// Deleting a missing secret is not an error.
    fn delete(&self, account: &str) -> Result<()>;
}

/// The user's login Keychain.
pub struct Keychain;

impl SecretStore for Keychain {
    fn set(&self, account: &str, value: &str) -> Result<()> {
        secret::set(account, value)
    }

    fn delete(&self, account: &str) -> Result<()> {
        secret::delete(account)
    }
}

/// Stores what was typed for a server's sign-in method, and removes the
/// secrets that method does not use. Nothing typed keeps what is stored.
pub(super) fn save(
    store: &dyn SecretStore,
    id: ServerId,
    auth: AuthType,
    typed: Option<&str>,
) -> Result<()> {
    let (password, passphrase) = (secret::password_account(id), secret::passphrase_account(id));
    let used = match auth {
        AuthType::Password => Some(&password),
        AuthType::Key => Some(&passphrase),
        AuthType::Agent => None,
    };
    if let (Some(account), Some(value)) = (used, typed.filter(|v| !v.is_empty())) {
        store.set(account, value)?;
    }
    for account in [&password, &passphrase] {
        if Some(account) != used {
            store.delete(account)?;
        }
    }
    Ok(())
}

/// Stores a server's password typed again after the old one was refused.
pub(super) fn save_password(store: &dyn SecretStore, id: ServerId, password: &str) -> Result<()> {
    store.set(&secret::password_account(id), password)
}

/// Removes everything stored for a server.
pub(super) fn forget(store: &dyn SecretStore, id: ServerId) -> Result<()> {
    store.delete(&secret::password_account(id))?;
    store.delete(&secret::passphrase_account(id))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;

    #[derive(Default)]
    struct Memory(RefCell<BTreeMap<String, String>>);

    impl SecretStore for Memory {
        fn set(&self, account: &str, value: &str) -> Result<()> {
            self.0.borrow_mut().insert(account.into(), value.into());
            Ok(())
        }

        fn delete(&self, account: &str) -> Result<()> {
            self.0.borrow_mut().remove(account);
            Ok(())
        }
    }

    #[test]
    fn keeps_only_what_the_sign_in_method_uses() {
        let m = Memory::default();
        let accounts = || m.0.borrow().keys().cloned().collect::<Vec<_>>();
        save(&m, ServerId(7), AuthType::Password, Some("pw")).unwrap();
        assert_eq!(accounts(), ["7"]);
        // An edit with nothing typed keeps the stored password.
        save(&m, ServerId(7), AuthType::Password, None).unwrap();
        assert_eq!(m.0.borrow()["7"], "pw");
        save(&m, ServerId(7), AuthType::Key, Some("phrase")).unwrap();
        assert_eq!(accounts(), ["7:passphrase"]);
        save(&m, ServerId(7), AuthType::Agent, None).unwrap();
        assert!(accounts().is_empty());
    }
}
