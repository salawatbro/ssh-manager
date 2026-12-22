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
use crate::ssh::{AuthError, AuthReason, ConnectError};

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
        match s.auth_type {
            AuthType::Password => {
                let password = keychain(secret::password_account(s.id))?
                    .ok_or_else(|| ConnectError::from(AuthError::new(s, AuthReason::NoPassword)))?;
                Ok(Self {
                    password: Some(password),
                    key: None,
                })
            }
            AuthType::Key => {
                let pass = keychain(secret::passphrase_account(s.id))?;
                key_file(s, pass.as_deref().map(String::as_str))
            }
            AuthType::Agent => Ok(Self::default()),
        }
    }

    /// A server's login material from what the user just typed (a password,
    /// or a key's passphrase), before anything is stored: for "Test
    /// Connection" in a form. Blocking (a key file's KDF).
    pub fn entered(s: &Server, secret: &str) -> Result<Self, ConnectError> {
        match s.auth_type {
            AuthType::Password => Ok(Self::with_password(secret)),
            AuthType::Key => key_file(s, Some(secret).filter(|p| !p.is_empty())),
            AuthType::Agent => Ok(Self::default()),
        }
    }
}

fn key_file(s: &Server, passphrase: Option<&str>) -> Result<Credentials, ConnectError> {
    let key = russh::keys::load_secret_key(&s.key_path, passphrase).map_err(|e| {
        let (path, name) = (&s.key_path, s.display_name());
        ConnectError::Config(match e {
            russh::keys::Error::KeyIsEncrypted => {
                format!("The key {path} has a passphrase. Enter it in the server {name}.")
            }
            e => format!("Cannot load the key {path} for {name}: {e}"),
        })
    })?;
    Ok(Credentials {
        password: None,
        key: Some(Arc::new(key)),
    })
}
