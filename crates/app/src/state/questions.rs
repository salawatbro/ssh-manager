//! What the tunnels wait for the user to decide or fill in. Questions are
//! shown one at a time; tunnels stuck on the same thing (one server's
//! password, one host key) share a question, and its answer starts them all.

use zish_core::model::TunnelId;
use zish_core::ssh::{AuthError, HostKeyError, HostKeyInfo};
use zish_core::tunnel::CodeRequest;

// A handful of these exist at most, one of them on screen: not worth a Box.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum Ask {
    /// An unknown or changed host key.
    HostKey(HostKeyError),
    /// The server refused the login.
    SignIn(AuthError),
    /// The server wants a one-time code; a login is waiting for it.
    Code(CodeRequest),
}

#[derive(Clone, Debug)]
pub struct Question {
    pub id: u64,
    pub ask: Ask,
    /// The tunnels the answer is for; none for a connection test.
    pub tunnels: Vec<TunnelId>,
}

#[derive(Default)]
pub struct Questions {
    last_id: u64,
    list: Vec<Question>,
}

impl Questions {
    pub fn add(&mut self, ask: Ask, tunnel: Option<TunnelId>) {
        if let Some(q) = self.list.iter_mut().find(|q| same(&q.ask, &ask)) {
            q.ask = ask;
            q.tunnels.extend(tunnel.filter(|t| !q.tunnels.contains(t)));
            return;
        }
        self.last_id += 1;
        self.list.push(Question {
            id: self.last_id,
            ask,
            tunnels: tunnel.into_iter().collect(),
        });
    }

    /// The one to show.
    pub fn first(&self) -> Option<&Question> {
        self.list.first()
    }

    pub fn get(&self, id: u64) -> Option<&Question> {
        self.list.iter().find(|q| q.id == id)
    }

    /// Whether a tunnel's login waits for a one-time code right now.
    pub fn waits_for_code(&self, tunnel: TunnelId) -> bool {
        self.list
            .iter()
            .any(|q| matches!(q.ask, Ask::Code(_)) && q.tunnels.contains(&tunnel))
    }

    /// Whether a tunnel has an open question.
    pub fn asked_by(&self, tunnel: TunnelId) -> bool {
        self.list.iter().any(|q| q.tunnels.contains(&tunnel))
    }

    /// Takes a question off the list, answered or dismissed.
    pub fn take(&mut self, id: u64) -> Option<Question> {
        let i = self.list.iter().position(|q| q.id == id)?;
        Some(self.list.remove(i))
    }

    /// A tunnel no longer waits (it was turned off, started again, or
    /// deleted): questions only it asked go away.
    pub fn settle(&mut self, tunnel: TunnelId) {
        self.list.retain_mut(|q| {
            let asked = q.tunnels.contains(&tunnel);
            q.tunnels.retain(|t| *t != tunnel);
            !(asked && q.tunnels.is_empty())
        });
    }

    /// Drops codes whose login gave up waiting.
    pub fn prune(&mut self) -> bool {
        let before = self.list.len();
        self.list
            .retain(|q| !matches!(&q.ask, Ask::Code(c) if !c.is_waiting()));
        self.list.len() != before
    }
}

fn key_of(e: &HostKeyError) -> &HostKeyInfo {
    match e {
        HostKeyError::Unknown(info) | HostKeyError::Changed { info, .. } => info,
    }
}

/// Whether one answer settles both. Codes are used once, so never shared.
fn same(a: &Ask, b: &Ask) -> bool {
    match (a, b) {
        (Ask::HostKey(a), Ask::HostKey(b)) => key_of(a) == key_of(b),
        (Ask::SignIn(a), Ask::SignIn(b)) => a.server_id == b.server_id,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use zish_core::model::ServerId;
    use zish_core::ssh::AuthReason;

    use super::*;

    fn sign_in(server: i64) -> Ask {
        Ask::SignIn(AuthError {
            server_id: ServerId(server),
            server_name: "s".into(),
            user: "u".into(),
            reason: AuthReason::WrongPassword,
        })
    }

    #[test]
    fn tunnels_of_one_server_share_a_question() {
        let mut q = Questions::default();
        q.add(sign_in(1), Some(TunnelId(1)));
        q.add(sign_in(1), Some(TunnelId(2)));
        q.add(sign_in(1), Some(TunnelId(2)));
        q.add(sign_in(2), Some(TunnelId(3)));
        let first = q.first().unwrap().clone();
        assert_eq!(first.tunnels, [TunnelId(1), TunnelId(2)]);

        q.settle(TunnelId(1));
        assert!(q.get(first.id).is_some(), "tunnel 2 still waits");
        q.settle(TunnelId(2));
        assert!(q.get(first.id).is_none());
        let id = q.first().unwrap().id;
        assert_eq!(q.take(id).unwrap().tunnels, [TunnelId(3)]);
        assert!(q.first().is_none());
    }
}
