//! Importing servers from an ssh configuration: which ones, and in what
//! order they are saved.

use std::path::PathBuf;

use anyhow::{Result, bail};
use gpui::Context;
use zish_core::model::{Color, Server, ServerId};
use zish_core::ssh_config::{self, Found, Remark};

use super::{AppState, Data};

/// The tiles of imported servers, in turn, to tell them apart at a glance.
const COLORS: [Color; 7] = [
    Color::Blue,
    Color::Purple,
    Color::Green,
    Color::Orange,
    Color::Teal,
    Color::Pink,
    Color::Indigo,
];

/// The servers of a file, and those the user picked.
#[derive(Clone, Debug)]
pub struct Import {
    /// The file as people write it (`~/.ssh/config`).
    pub file: String,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub server: Server,
    /// The row of its jump host.
    pub through: Option<usize>,
    pub remark: Option<Remark>,
    /// The same server, if Zish already has it.
    pub saved: Option<ServerId>,
    pub picked: bool,
}

impl Row {
    pub fn can_be_picked(&self) -> bool {
        self.saved.is_none() && !self.remark.is_some_and(Remark::refuses)
    }
}

impl Import {
    /// Everything that is new starts picked, except what only serves Git.
    pub fn new(file: String, found: Vec<Found>, data: &Data) -> Self {
        let saved = |s: &Server| {
            data.servers
                .iter()
                .find(|o| {
                    o.host.eq_ignore_ascii_case(&s.host) && (o.port, &o.user) == (s.port, &s.user)
                })
                .map(|o| (o.id, o.icon, o.color))
        };
        let mut colors = COLORS.iter().cycle();
        let mut names: Vec<String> = data.servers.iter().map(|s| s.name.clone()).collect();
        let rows = found
            .into_iter()
            .map(|f| {
                let mut server = f.server;
                let same = saved(&server);
                match same {
                    Some((_, icon, color)) => (server.icon, server.color) = (icon, color),
                    None => {
                        server.color = *colors.next().expect("a cycle never ends");
                        server.name = free_name(&server.name, &names);
                        names.push(server.name.clone());
                    }
                }
                let mut row = Row {
                    server,
                    through: f.through,
                    remark: f.remark,
                    saved: same.map(|(id, ..)| id),
                    picked: false,
                };
                row.picked = row.can_be_picked() && row.remark.is_none();
                row
            })
            .collect();
        let mut import = Self { file, rows };
        for i in 0..import.rows.len() {
            if import.rows[i].picked {
                import.pick(i);
            }
        }
        import
    }

    pub fn picked(&self) -> usize {
        self.rows.iter().filter(|r| r.picked).count()
    }

    /// Picks a server or drops it. A server needs its jump hosts: they come
    /// with it, and it goes with them.
    pub fn toggle(&mut self, row: usize) {
        if self.rows[row].picked {
            self.drop(row);
        } else if self.rows[row].can_be_picked() {
            self.pick(row);
        }
    }

    fn pick(&mut self, row: usize) {
        for i in self.chain(row) {
            self.rows[i].picked = self.rows[i].can_be_picked();
        }
    }

    fn drop(&mut self, row: usize) {
        for i in 0..self.rows.len() {
            if self.chain(i).contains(&row) {
                self.rows[i].picked = false;
            }
        }
    }

    /// A row and the jump hosts it needs from this list, up to one that is
    /// saved already.
    fn chain(&self, row: usize) -> Vec<usize> {
        let mut chain = vec![row];
        let mut at = row;
        while self.rows[at].saved.is_none()
            && let Some(next) = self.rows[at].through
            && !chain.contains(&next)
        {
            chain.push(next);
            at = next;
        }
        chain
    }

    /// The picked servers, jump hosts before those that need them, each with
    /// its jump host's place in this list if it is new too.
    fn plan(&self) -> Vec<(Server, Option<usize>)> {
        let mut order: Vec<usize> = Vec::new();
        for i in (0..self.rows.len()).filter(|i| self.rows[*i].picked) {
            for hop in self.chain(i).into_iter().rev() {
                if self.rows[hop].picked && !order.contains(&hop) {
                    order.push(hop);
                }
            }
        }
        order
            .iter()
            .map(|&i| {
                let row = &self.rows[i];
                let jump_id = row.through.and_then(|t| self.rows[t].saved);
                let new = row.through.and_then(|t| order.iter().position(|o| *o == t));
                let server = Server {
                    jump_id,
                    ..row.server.clone()
                };
                (server, new)
            })
            .collect()
    }
}

/// `name`, or `name 2`, `name 3`… when it is taken.
fn free_name(name: &str, taken: &[String]) -> String {
    let is_free = |n: &String| !taken.contains(n);
    std::iter::once(name.to_string())
        .chain((2..).map(|i| format!("{name} {i}")))
        .find(is_free)
        .expect("some number is free")
}

impl AppState {
    /// The servers of an ssh configuration; the user's own without a path.
    pub fn read_ssh_config(&self, path: Option<PathBuf>) -> Result<Import> {
        let home = &self.machine.home;
        let path = path.unwrap_or_else(|| home.ssh_config());
        let file = match path.strip_prefix(&home.dir) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => path.display().to_string(),
        };
        if !path.exists() {
            bail!("There is no {file} on this Mac.");
        }
        let found = ssh_config::read(&path, home)?;
        Ok(Import::new(file, found, &self.data))
    }

    /// How many servers the user's own configuration offered when Zish
    /// started without any.
    pub fn importable(&self) -> usize {
        self.importable
    }

    /// Saves the picked servers: all of them or none.
    pub fn import_servers(
        &mut self,
        import: &Import,
        cx: &mut Context<Self>,
    ) -> Result<Vec<ServerId>> {
        let ids = self.manager.db(|db| db.create_servers(&import.plan()))?;
        self.reload(cx)?;
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use zish_core::model::{AuthType, Icon};

    use super::*;

    fn server(name: &str, id: i64) -> Server {
        Server {
            id: ServerId(id),
            name: name.into(),
            host: format!("{name}.example.com"),
            port: 22,
            user: "me".into(),
            auth_type: AuthType::Agent,
            key_path: String::new(),
            jump_id: None,
            icon: Icon::Home,
            color: Color::Red,
        }
    }

    fn found(name: &str, through: Option<usize>, remark: Option<Remark>) -> Found {
        Found {
            server: server(name, 0),
            through,
            remark,
        }
    }

    fn import(found: Vec<Found>, saved: Vec<Server>) -> Import {
        let data = Data {
            servers: saved,
            ..Data::default()
        };
        Import::new("config".into(), found, &data)
    }

    fn picked(i: &Import) -> Vec<bool> {
        i.rows.iter().map(|r| r.picked).collect()
    }

    #[test]
    fn what_is_new_and_useful_starts_picked() {
        let i = import(
            vec![
                found("a", None, None),
                found("git", None, Some(Remark::Git)),
                found("aws", None, Some(Remark::ProxyCommand)),
                found("nas", None, None),
            ],
            vec![server("nas", 7)],
        );
        assert_eq!(picked(&i), [true, false, false, false]);
        assert_eq!(i.rows[3].saved, Some(ServerId(7)));
        assert_eq!(i.rows[3].server.color, Color::Red, "as it is in Zish");
        assert!(i.rows[1].can_be_picked() && !i.rows[2].can_be_picked());
    }

    #[test]
    fn jump_hosts_come_and_go_with_their_servers() {
        // far → mid → gate, and near → gate
        let mut i = import(
            vec![
                found("far", Some(1), None),
                found("mid", Some(2), None),
                found("gate", None, None),
                found("near", Some(2), None),
            ],
            vec![],
        );
        i.toggle(1);
        assert_eq!(picked(&i), [false, false, true, true]);
        i.toggle(2);
        assert_eq!(picked(&i), [false; 4]);
        i.toggle(0);
        assert_eq!(picked(&i), [true, true, true, false]);

        let plan = i.plan();
        let read: Vec<_> = plan.iter().map(|(s, t)| (s.name.as_str(), *t)).collect();
        assert_eq!(read, [("gate", None), ("mid", Some(0)), ("far", Some(1))]);
    }

    #[test]
    fn a_saved_jump_host_is_used_and_a_taken_name_changed() {
        let mut taken = server("db", 3);
        taken.host = "elsewhere".into();
        let i = import(
            vec![found("db", Some(1), None), found("gate", None, None)],
            vec![server("gate", 5), taken],
        );
        let plan = i.plan();
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].0.name, "db 2");
        assert_eq!((plan[0].0.jump_id, plan[0].1), (Some(ServerId(5)), None));
    }
}
