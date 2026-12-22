//! Logging in with the server's auth method (password, key file or
//! ssh-agent), and the one-time code a server may ask for on top
//! ("keyboard-interactive").

use std::sync::Arc;
use std::time::Duration;

use futures::channel::oneshot;
use russh::client::{AuthResult, KeyboardInteractiveAuthResponse as Reply};
use russh::keys::PrivateKeyWithHashAlg;
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::AgentClient;
use russh::{MethodKind, MethodSet};
use zeroize::Zeroizing;

use super::{AuthError, AuthReason, ConnectError, Handle, within};
use crate::credentials::Credentials;
use crate::model::{AuthType, Server};

/// Asks the user for a one-time code: the server's name and its question.
/// Dropping the sender declines.
pub(crate) type AskCode =
    Arc<dyn Fn(String, String) -> oneshot::Receiver<Zeroizing<String>> + Send + Sync>;

/// How long the user has to type a code (OpenSSH servers hang up after two
/// minutes).
const CODE_TIMEOUT: Duration = Duration::from_secs(115);
/// A server's question is shown to the user, so it is kept short.
const MAX_PROMPT: usize = 200;

pub(crate) async fn authenticate(
    h: &mut Handle,
    s: &Server,
    c: &Credentials,
    ask: &AskCode,
) -> Result<(), ConnectError> {
    let first = within(s, async {
        Ok(match s.auth_type {
            AuthType::Password => {
                let pw = c
                    .password
                    .as_deref()
                    .ok_or_else(|| AuthError::new(s, AuthReason::NoPassword))?;
                h.authenticate_password(&s.user, pw.as_str()).await?
            }
            AuthType::Key => {
                let key = c.key.clone().ok_or_else(|| {
                    ConnectError::Config(format!("No key is loaded for {}.", s.display_name()))
                })?;
                let hash = h.best_supported_rsa_hash().await?.flatten();
                h.authenticate_publickey(&s.user, PrivateKeyWithHashAlg::new(key, hash))
                    .await?
            }
            AuthType::Agent => agent(h, s).await?,
        })
    })
    .await?;
    let (remaining, partial) = match first {
        AuthResult::Success => return Ok(()),
        AuthResult::Failure {
            remaining_methods,
            partial_success,
        } => (remaining_methods, partial_success),
    };
    if asks_questions(s.auth_type, &remaining, partial) {
        return interactive(h, s, c, ask).await;
    }
    let reason = match s.auth_type {
        _ if partial => AuthReason::Unsupported,
        AuthType::Password => AuthReason::WrongPassword,
        AuthType::Key => AuthReason::KeyRefused(s.key_path.clone()),
        AuthType::Agent => AuthReason::AgentRefused,
    };
    Err(AuthError::new(s, reason).into())
}

/// Whether to go on with the server's questions: as the second step of a
/// login, or because it takes passwords only that way. Not after a password
/// was refused outright: that would send the wrong one twice.
fn asks_questions(auth: AuthType, remaining: &MethodSet, partial: bool) -> bool {
    let offers = |m: MethodKind| remaining.contains(&m);
    offers(MethodKind::KeyboardInteractive)
        && (partial || (auth == AuthType::Password && !offers(MethodKind::Password)))
}

/// Answers the server's questions: the stored password where it asks for
/// one, the user for everything else.
async fn interactive(
    h: &mut Handle,
    s: &Server,
    c: &Credentials,
    ask: &AskCode,
) -> Result<(), ConnectError> {
    let mut password = c.password.clone();
    let mut asked = false;
    let mut reply = within(s, async {
        Ok(h.authenticate_keyboard_interactive_start(&s.user, None)
            .await?)
    })
    .await?;
    loop {
        let prompts = match reply {
            Reply::Success => return Ok(()),
            Reply::Failure { .. } => {
                let reason = if asked {
                    AuthReason::CodeRefused
                } else {
                    AuthReason::WrongPassword
                };
                return Err(AuthError::new(s, reason).into());
            }
            Reply::InfoRequest { prompts, .. } => prompts,
        };
        let mut answers = Vec::with_capacity(prompts.len());
        for p in prompts {
            let wants_password = !p.echo && p.prompt.to_lowercase().contains("password");
            // Once only: asked again, the stored one was wrong.
            if let Some(pw) = password.take_if(|_| wants_password) {
                answers.push(pw.to_string());
                continue;
            }
            asked = true;
            let answer = ask(s.display_name().to_string(), readable(&p.prompt));
            match tokio::time::timeout(CODE_TIMEOUT, answer).await {
                Ok(Ok(code)) => answers.push(code.to_string()),
                _ => return Err(AuthError::new(s, AuthReason::CodeRefused).into()),
            }
        }
        reply = within(s, async {
            Ok(h.authenticate_keyboard_interactive_respond(answers).await?)
        })
        .await?;
    }
}

/// A server's text, fit to show: one short line without control characters.
fn readable(prompt: &str) -> String {
    let line: String = prompt
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_PROMPT)
        .collect();
    line.trim().trim_end_matches(':').trim_end().to_string()
}

/// How many keys the running ssh-agent offers ("3 keys found").
pub async fn agent_key_count() -> anyhow::Result<usize> {
    let (_, ids) = agent_keys().await.map_err(anyhow::Error::msg)?;
    Ok(ids.len())
}

async fn agent_keys() -> Result<
    (
        AgentClient<impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin>,
        Vec<AgentIdentity>,
    ),
    String,
> {
    let mut agent = AgentClient::connect_env()
        .await
        .map_err(|_| "ssh-agent is not running. Start it or sign in another way.".to_string())?;
    let ids = agent
        .request_identities()
        .await
        .map_err(|e| format!("ssh-agent did not list its keys: {e}"))?;
    Ok((agent, ids))
}

async fn agent(h: &mut Handle, s: &Server) -> Result<AuthResult, ConnectError> {
    let (mut agent, ids) = agent_keys()
        .await
        .map_err(|why| AuthError::new(s, AuthReason::Agent(why)))?;
    let hash = h.best_supported_rsa_hash().await?.flatten();
    let mut last = AuthResult::Failure {
        remaining_methods: MethodSet::empty(),
        partial_success: false,
    };
    for id in ids {
        let AgentIdentity::PublicKey { key, .. } = id else {
            continue;
        };
        match h
            .authenticate_publickey_with(&s.user, key, hash, &mut agent)
            .await
        {
            Ok(r @ AuthResult::Success) => return Ok(r),
            // The key was accepted and the server wants a second step.
            Ok(
                r @ AuthResult::Failure {
                    partial_success: true,
                    ..
                },
            ) => return Ok(r),
            Ok(r) => last = r,
            // The agent declined to sign with this key: try the next one.
            Err(_) => continue,
        }
    }
    Ok(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_password_is_not_sent_twice() {
        let both = MethodSet::from(&[MethodKind::Password, MethodKind::KeyboardInteractive][..]);
        let only = MethodSet::from(&[MethodKind::KeyboardInteractive][..]);
        assert!(!asks_questions(AuthType::Password, &both, false));
        assert!(asks_questions(AuthType::Password, &only, false));
        assert!(asks_questions(AuthType::Key, &only, true));
        assert!(!asks_questions(AuthType::Key, &only, false));
    }

    #[test]
    fn prompts_are_made_readable() {
        assert_eq!(
            readable("(jump@host) \u{1b}[2JVerification code: "),
            "(jump@host)  [2JVerification code"
        );
        assert!(readable(&"x".repeat(5000)).len() <= MAX_PROMPT);
    }
}
