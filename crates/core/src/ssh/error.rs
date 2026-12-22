//! Why a connection failed, classified where it happens, so the tunnel
//! manager can tell a network hiccup (retry) from a problem the user has to
//! fix (stop and say so).

use super::hostkey::HostKeyError;
use crate::model::{Server, ServerId};

/// A login that did not work: whose, and why.
#[derive(Clone, Debug, thiserror::Error)]
#[error("{}", self.message())]
pub struct AuthError {
    pub server_id: ServerId,
    pub server_name: String,
    pub user: String,
    pub reason: AuthReason,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AuthReason {
    /// No password is stored for a password login.
    NoPassword,
    WrongPassword,
    /// The key file was refused (its path).
    KeyRefused(String),
    /// None of ssh-agent's keys was accepted.
    AgentRefused,
    /// ssh-agent cannot be used (not running, failing).
    Agent(String),
    /// The one-time code was wrong, or none was typed in time.
    CodeRefused,
    /// The server wants a step Zish does not know.
    Unsupported,
}

impl AuthError {
    pub(crate) fn new(s: &Server, reason: AuthReason) -> Self {
        Self {
            server_id: s.id,
            server_name: s.display_name().to_string(),
            user: s.user.clone(),
            reason,
        }
    }

    fn message(&self) -> String {
        let (server, user) = (&self.server_name, &self.user);
        match &self.reason {
            AuthReason::NoPassword => format!("No password is stored for {server}."),
            AuthReason::WrongPassword => {
                format!("{server} did not accept the password for {user}.")
            }
            AuthReason::KeyRefused(path) => {
                format!("{server} did not accept the key {path} for {user}.")
            }
            AuthReason::AgentRefused => {
                format!("{server} did not accept any ssh-agent key for {user}.")
            }
            AuthReason::Agent(why) => why.clone(),
            AuthReason::CodeRefused => format!("{server} did not accept the code."),
            AuthReason::Unsupported => {
                format!("{server} wants a login step that Zish does not support.")
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    /// The network failed: unreachable, timed out, reset mid-handshake or
    /// mid-login. Worth retrying.
    #[error("{0}")]
    Network(String),
    /// The server's host key needs the user's decision, or changed. Boxed:
    /// it carries the key, and every `Result` of the connect path would
    /// otherwise be that large.
    #[error(transparent)]
    HostKey(Box<HostKeyError>),
    /// The server rejected the login, or a secret it needs is not stored.
    #[error(transparent)]
    Auth(AuthError),
    /// The saved setup is wrong: a missing jump host, an unreadable key file,
    /// a port the server refuses to forward.
    #[error("{0}")]
    Config(String),
}

impl ConnectError {
    pub fn is_retryable(&self) -> bool {
        matches!(self, ConnectError::Network(_))
    }
}

impl From<AuthError> for ConnectError {
    fn from(e: AuthError) -> Self {
        ConnectError::Auth(e)
    }
}

impl From<HostKeyError> for ConnectError {
    fn from(e: HostKeyError) -> Self {
        ConnectError::HostKey(Box::new(e))
    }
}

/// russh fails with an error only when the transport breaks: a rejected
/// login comes back as `Ok(AuthResult::Failure)`, not as an `Err`.
impl From<russh::Error> for ConnectError {
    fn from(e: russh::Error) -> Self {
        ConnectError::Network(format!("The connection failed: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_network_failures_are_retried() {
        assert!(ConnectError::from(russh::Error::Disconnect).is_retryable());
        assert!(!ConnectError::Config("no".into()).is_retryable());
    }
}
