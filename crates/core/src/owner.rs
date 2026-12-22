//! Whether the Mac's owner is there: macOS asks for Touch ID or the Mac's
//! password in a window of its own (LocalAuthentication), and only says yes
//! or no. Zish never sees either.

use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Result, anyhow};
use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_foundation::{NSError, NSString};
use objc2_local_authentication::{LAContext, LAError, LAPolicy};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    TouchId,
    /// Touch ID where there is one, or the Mac's password.
    TouchIdOrPassword,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    /// The user closed the question.
    No,
    /// The Mac has no password, so there is nothing to ask for.
    NoPassword,
}

/// Whether Touch ID can be used right now.
pub fn has_touch_id() -> bool {
    // SAFETY: plain calls on a context of our own.
    unsafe { LAContext::new().canEvaluatePolicy_error(policy(Method::TouchId)) }.is_ok()
}

/// Has macOS ask. `reason` ends its sentence "Zish is trying to …". Blocks
/// until the user answers: keep it off the main thread.
pub fn ask(method: Method, reason: &str) -> Result<Answer> {
    let (tx, rx) = mpsc::channel();
    let reply = RcBlock::new(move |yes: Bool, error: *mut NSError| {
        // SAFETY: macOS passes a valid error or none.
        let error = unsafe { error.as_ref() };
        let answer = match error {
            _ if yes.as_bool() => Ok(Answer::Yes),
            None => Ok(Answer::No),
            Some(e) => answer(e),
        };
        let _ = tx.send(answer);
    });
    // SAFETY: a context of our own, which lives until the answer is here;
    // the reply only sends a message, from whatever thread it runs on.
    let context = unsafe {
        let context = LAContext::new();
        context.evaluatePolicy_localizedReason_reply(
            policy(method),
            &NSString::from_str(reason),
            &reply,
        );
        context
    };
    let answer = rx.recv().unwrap_or(Ok(Answer::No));
    drop(context);
    answer
}

fn policy(method: Method) -> LAPolicy {
    match method {
        Method::TouchId => LAPolicy::DeviceOwnerAuthenticationWithBiometrics,
        Method::TouchIdOrPassword => LAPolicy::DeviceOwnerAuthentication,
    }
}

fn answer(e: &NSError) -> Result<Answer> {
    match LAError(e.code()) {
        LAError::UserCancel
        | LAError::SystemCancel
        | LAError::AppCancel
        | LAError::UserFallback
        | LAError::AuthenticationFailed => Ok(Answer::No),
        LAError::PasscodeNotSet => Ok(Answer::NoPassword),
        _ => Err(anyhow!("{}", e.localizedDescription())),
    }
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
}

/// How long nobody has touched the Mac's keyboard, mouse or trackpad.
pub fn away_for() -> Duration {
    const THIS_LOGIN: i32 = 0;
    const ANY_INPUT: u32 = !0;
    // SAFETY: reads a counter; both arguments are constants it knows.
    let secs = unsafe { CGEventSourceSecondsSinceLastEventType(THIS_LOGIN, ANY_INPUT) };
    Duration::try_from_secs_f64(secs).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looking_asks_nothing() {
        let _ = has_touch_id();
        assert!(away_for() < Duration::from_secs(365 * 86_400));
    }
}
