//! A server's login material, gathered before connecting: its password from
//! the Keychain, or its key file already parsed (with the passphrase from the
//! Keychain). ssh-agent servers need nothing here.
//!
//! [`Credentials::load`] blocks (it runs `/usr/bin/security` and may run a
//! key file's bcrypt KDF, which takes a fraction of a second): call it off
//! the async workers, as the tunnel manager does with `spawn_blocking`.

use std::sync::Arc;

use russh::keys::PrivateKey;
use zeroize::Zeroizing;

use crate::model::{AuthType, Server};
use crate::secret;
use crate::ssh::ConnectError;

/// Secrets are wiped from memory when this is dropped (`Zeroizing`; the
/// parsed key zeroizes itself).
#[derive(Default)]
pub struct Credentials {
    pub(crate) password: Option<Zeroizing<String>>,
    /// The parsed key for `key` auth.
    pub(crate) key: Option<Arc<PrivateKey>>,
}

impl Credentials {
    pub fn with_password(password: &str) -> Self {
        Self {
            password: Some(Zeroizing::new(password.to_string())),
            ..Self::default()
        }
    }

    /// Reads one server's secrets and key. Blocking.
    pub fn load(s: &Server) -> Result<Self, ConnectError> {
        let name = s.display_name();
        let keychain = |account: String| {
            secret::get(&account).map_err(|e| ConnectError::Config(format!("{e} ({name})")))
        };
        let mut c = Credentials::default();
        match s.auth_type {
            AuthType::Password => {
                c.password = Some(keychain(secret::password_account(s.id))?.ok_or_else(|| {
                    ConnectError::Auth(format!("No password is stored for {name}."))
                })?);
            }
            AuthType::Key => {
                let pass = keychain(secret::passphrase_account(s.id))?;
                let key =
                    russh::keys::load_secret_key(&s.key_path, pass.as_deref().map(String::as_str))
                        .map_err(|e| {
                            ConnectError::Config(format!(
                                "Cannot load the key {} for {name}: {e}",
                                s.key_path
                            ))
                        })?;
                c.key = Some(Arc::new(key));
            }
            AuthType::Agent => {}
        }
        Ok(c)
    }
}
