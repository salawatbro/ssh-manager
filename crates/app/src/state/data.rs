//! The saved servers, tunnels, groups and sets, as the window shows them. Read
//! again from the database after every edit (it is small).

use anyhow::Result;
use zish_core::db::Db;
use zish_core::model::{
    Group, GroupId, Server, ServerId, SetId, Tunnel, TunnelId, TunnelKind, TunnelSet,
};

#[derive(Default)]
pub struct Data {
    pub servers: Vec<Server>,
    pub tunnels: Vec<Tunnel>,
    pub groups: Vec<Group>,
    pub sets: Vec<TunnelSet>,
}

impl Data {
    pub fn load(db: &Db) -> Result<Self> {
        Ok(Self {
            servers: db.servers()?,
            tunnels: db.tunnels()?,
            groups: db.groups()?,
            sets: db.sets()?,
        })
    }

    pub fn server(&self, id: ServerId) -> Option<&Server> {
        self.servers.iter().find(|s| s.id == id)
    }

    pub fn tunnel(&self, id: TunnelId) -> Option<&Tunnel> {
        self.tunnels.iter().find(|t| t.id == id)
    }

    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    pub fn set(&self, id: SetId) -> Option<&TunnelSet> {
        self.sets.iter().find(|s| s.id == id)
    }

    pub fn server_name(&self, id: ServerId) -> &str {
        self.server(id).map_or("?", Server::display_name)
    }

    pub fn tunnels_of(&self, server: ServerId) -> impl Iterator<Item = &Tunnel> {
        self.tunnels.iter().filter(move |t| t.server_id == server)
    }

    /// The tunnel that opens a port of `server`; `host` is the port's host as
    /// the server sees it.
    pub fn tunnel_to(&self, server: ServerId, host: &str, port: u16) -> Option<&Tunnel> {
        let near = |h: &str| matches!(h, "localhost" | "127.0.0.1" | "::1");
        self.tunnels_of(server).find(|t| {
            t.kind == TunnelKind::Local
                && t.dest_port == port
                && (t.dest_host == host || near(&t.dest_host) && near(host))
        })
    }

    /// `name`, or `name 2`, `name 3`… when a tunnel already has it.
    pub fn free_tunnel_name(&self, name: &str) -> String {
        let taken = |n: &str| self.tunnels.iter().any(|t| t.name == n);
        if !taken(name) {
            return name.to_string();
        }
        (2..)
            .map(|i| format!("{name} {i}"))
            .find(|n| !taken(n))
            .expect("some number is free")
    }

    /// The tunnels that connect to a server or through it.
    pub fn tunnels_through(&self, server: ServerId) -> Vec<TunnelId> {
        let passes = |start: ServerId| {
            // A chain is short; the bound only stops a loop.
            std::iter::successors(Some(start), |s| self.server(*s)?.jump_id)
                .take(16)
                .any(|s| s == server)
        };
        self.tunnels
            .iter()
            .filter(|t| passes(t.server_id))
            .map(|t| t.id)
            .collect()
    }

    /// How many servers go through this one.
    pub fn jump_users(&self, server: ServerId) -> usize {
        self.servers
            .iter()
            .filter(|s| s.jump_id == Some(server))
            .count()
    }

    pub fn group_size(&self, group: GroupId) -> usize {
        self.tunnels
            .iter()
            .filter(|t| t.group_id == Some(group))
            .count()
    }

    /// Tunnels in sections: each group in order, then the ungrouped ones
    /// (titled "Other" when there are groups, untitled otherwise). Empty
    /// sections are left out.
    pub fn sections(&self, keep: impl Fn(&Tunnel) -> bool) -> Vec<(Option<&str>, Vec<&Tunnel>)> {
        let mut out = Vec::new();
        for g in &self.groups {
            let ts: Vec<_> = self
                .tunnels
                .iter()
                .filter(|t| t.group_id == Some(g.id) && keep(t))
                .collect();
            if !ts.is_empty() {
                out.push((Some(g.name.as_str()), ts));
            }
        }
        let rest: Vec<_> = self
            .tunnels
            .iter()
            .filter(|t| t.group_id.is_none_or(|g| self.group(g).is_none()) && keep(t))
            .collect();
        if !rest.is_empty() {
            let title = (!out.is_empty()).then_some("Other");
            out.push((title, rest));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use zish_core::model::{Color, Icon, TurnOn};

    use super::*;

    fn tunnel(id: i64, group: Option<i64>) -> Tunnel {
        Tunnel {
            id: TunnelId(id),
            server_id: ServerId(1),
            name: format!("t{id}"),
            kind: TunnelKind::Local,
            bind_addr: "127.0.0.1".into(),
            bind_port: 5432,
            dest_host: "localhost".into(),
            dest_port: 5432,
            turn_on: TurnOn::Manually,
            reconnect: true,
            group_id: group.map(GroupId),
            icon: Icon::Database,
            color: Color::Blue,
        }
    }

    #[test]
    fn suggests_a_free_name() {
        let data = Data {
            tunnels: vec![tunnel(1, None)],
            ..Data::default()
        };
        assert_eq!(data.free_tunnel_name("pg"), "pg");
        assert_eq!(data.free_tunnel_name("t1"), "t1 2");
    }

    #[test]
    fn finds_the_tunnel_to_a_port() {
        let data = Data {
            tunnels: vec![tunnel(1, None)],
            ..Data::default()
        };
        let to = |server, host, port| data.tunnel_to(ServerId(server), host, port).is_some();
        assert!(to(1, "localhost", 5432) && to(1, "127.0.0.1", 5432));
        assert!(!to(1, "10.0.4.2", 5432) && !to(1, "localhost", 5433) && !to(2, "localhost", 5432));
    }

    #[test]
    fn sections_follow_groups_then_the_rest() {
        let data = Data {
            servers: vec![],
            tunnels: vec![tunnel(1, None), tunnel(2, Some(2)), tunnel(3, Some(1))],
            groups: vec![
                Group {
                    id: GroupId(2),
                    name: "Work".into(),
                },
                Group {
                    id: GroupId(1),
                    name: "Personal".into(),
                },
            ],
            sets: vec![],
        };
        let s = data.sections(|_| true);
        let titles: Vec<_> = s.iter().map(|(t, _)| *t).collect();
        assert_eq!(titles, [Some("Work"), Some("Personal"), Some("Other")]);
        assert_eq!(s[0].1[0].id, TunnelId(2));
        let only_ungrouped = data.sections(|t| t.group_id.is_none());
        assert_eq!(only_ungrouped.len(), 1);
        let no_groups = Data {
            tunnels: vec![tunnel(1, None)],
            ..Data::default()
        };
        assert_eq!(no_groups.sections(|_| true)[0].0, None);
    }
}
