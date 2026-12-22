//! "Test Connection": running one and saying how it went. The server panel
//! and the server form share it.

use std::time::Duration;

use zish_core::ssh::{AuthReason, ConnectError};

pub enum TestState {
    Running,
    Passed(Duration),
    Failed(Failure),
}

/// Why a test failed: a headline, and what to do about it.
pub struct Failure {
    pub title: String,
    pub detail: String,
    /// The login was refused: the server's settings are the place to go.
    pub sign_in: bool,
}

impl TestState {
    /// `None` when the server's host key has to be decided on first.
    pub fn of(result: Result<Duration, ConnectError>) -> Self {
        let failed = |title: &str, detail: String, sign_in| {
            TestState::Failed(Failure {
                title: title.into(),
                detail,
                sign_in,
            })
        };
        match result {
            Ok(took) => TestState::Passed(took),
            Err(ConnectError::Network(why)) => failed(
                "Could not reach the server",
                format!("{why} Check the address and your network."),
                false,
            ),
            Err(ConnectError::Auth(e)) => {
                let title = match e.reason {
                    AuthReason::WrongPassword => "Wrong password",
                    AuthReason::CodeRefused => "Wrong code",
                    _ => "Could not sign in",
                };
                failed(title, e.to_string(), true)
            }
            Err(ConnectError::HostKey(_)) => failed(
                "Not connected",
                "Decide on the server’s key, then test again.".into(),
                false,
            ),
            Err(ConnectError::Config(why)) => failed("Check the settings", why, true),
        }
    }
}
