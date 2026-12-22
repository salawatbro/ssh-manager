//! "Test Connection": running one and saying how it went. The server panel
//! and the server form share it; a look at a server fails in the same words.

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
    pub fn of(result: Result<Duration, ConnectError>) -> Self {
        match result {
            Ok(took) => TestState::Passed(took),
            Err(e) => TestState::Failed(Failure::of(&e)),
        }
    }
}

impl Failure {
    pub fn of(error: &ConnectError) -> Self {
        let failed = |title: &str, detail: String, sign_in| Failure {
            title: title.into(),
            detail,
            sign_in,
        };
        match error {
            ConnectError::Network(why) => failed(
                "Could not reach the server",
                format!("{why} Check the address and your network."),
                false,
            ),
            ConnectError::Auth(e) => {
                let title = match e.reason {
                    AuthReason::WrongPassword => "Wrong password",
                    AuthReason::CodeRefused => "Wrong code",
                    _ => "Could not sign in",
                };
                failed(title, e.to_string(), true)
            }
            ConnectError::HostKey(_) => failed(
                "Not connected",
                "Decide on the server’s key, then try again.".into(),
                false,
            ),
            ConnectError::Config(why) => failed("Check the settings", why.clone(), true),
        }
    }
}
