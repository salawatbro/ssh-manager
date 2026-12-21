//! Why a connection failed, classified where it happens, so the tunnel
//! manager can tell a network hiccup (retry) from a problem the user has to
//! fix (stop and say so).

use super::hostkey::HostKeyError;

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
    #[error("{0}")]
    Auth(String),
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
        assert!(!ConnectError::Auth("no".into()).is_retryable());
        assert!(!ConnectError::Config("no".into()).is_retryable());
    }
}
