//! Logging in with the server's auth method: password, key file or
//! ssh-agent. Two-factor codes are not supported.

use russh::client::AuthResult;
use russh::keys::PrivateKeyWithHashAlg;
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::AgentClient;

use super::{ConnectError, Handle};
use crate::credentials::Credentials;
use crate::model::{AuthType, Server};

pub(crate) async fn authenticate(
    h: &mut Handle,
    s: &Server,
    c: &Credentials,
) -> Result<(), ConnectError> {
    let name = s.display_name();
    let first = match s.auth_type {
        AuthType::Password => {
            let pw = c
                .password
                .as_deref()
                .ok_or_else(|| ConnectError::Auth(format!("No password is stored for {name}.")))?;
            h.authenticate_password(&s.user, pw.as_str()).await?
        }
        AuthType::Key => {
            let key = c
                .key
                .clone()
                .ok_or_else(|| ConnectError::Config(format!("No key is loaded for {name}.")))?;
            let hash = h.best_supported_rsa_hash().await?.flatten();
            h.authenticate_publickey(&s.user, PrivateKeyWithHashAlg::new(key, hash))
                .await?
        }
        AuthType::Agent => agent(h, &s.user).await?,
    };
    let partial = match first {
        AuthResult::Success => return Ok(()),
        AuthResult::Failure {
            partial_success, ..
        } => partial_success,
    };
    if partial {
        return Err(ConnectError::Auth(format!(
            "{name} wants another authentication step (a 2FA code?), which Zish does not support."
        )));
    }
    Err(ConnectError::Auth(format!(
        "{name} rejected the login of {}.",
        s.user
    )))
}

async fn agent(h: &mut Handle, user: &str) -> Result<AuthResult, ConnectError> {
    let mut agent = AgentClient::connect_env().await.map_err(|_| {
        ConnectError::Auth(
            "ssh-agent is not running. Start it or choose another auth method.".into(),
        )
    })?;
    let ids = agent
        .request_identities()
        .await
        .map_err(|e| ConnectError::Auth(format!("ssh-agent did not list its keys: {e}")))?;
    let hash = h.best_supported_rsa_hash().await?.flatten();
    let mut last = AuthResult::Failure {
        remaining_methods: russh::MethodSet::empty(),
        partial_success: false,
    };
    for id in ids {
        let AgentIdentity::PublicKey { key, .. } = id else {
            continue;
        };
        match h
            .authenticate_publickey_with(user, key, hash, &mut agent)
            .await
        {
            Ok(r @ AuthResult::Success) => return Ok(r),
            Ok(r) => last = r,
            // The agent declined to sign with this key: try the next one.
            Err(_) => continue,
        }
    }
    Ok(last)
}
