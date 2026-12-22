//! The servers in the user's `~/.ssh/config`, for importing. The file is
//! only read, never changed, and nothing in it is run: that is why this is
//! not left to `ssh -G`, which runs the commands of `Match exec`.
//!
//! `parse` knows the file's rules; this file turns what holds for each named
//! host into a [`Server`].

mod parse;

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use crate::model::{AuthType, Server, ServerId};
use crate::ssh::MAX_HOPS;
use parse::Config;

/// Hosts that take SSH only to move Git repositories.
const GIT_HOSTS: [&str; 6] = [
    "github.com",
    "ssh.github.com",
    "gitlab.com",
    "altssh.gitlab.com",
    "bitbucket.org",
    "ssh.dev.azure.com",
];
/// The keys ssh tries by itself, best first.
const DEFAULT_KEYS: [&str; 3] = ["id_ed25519", "id_ecdsa", "id_rsa"];

/// Whose configuration it is: what `~` and a missing `User` stand for.
#[derive(Clone, Debug)]
pub struct Home {
    pub dir: PathBuf,
    pub user: String,
}

impl Home {
    pub fn system() -> Result<Self> {
        let dir = dirs::home_dir().context("no home folder")?;
        let named = || Some(dir.file_name()?.to_string_lossy().into_owned());
        let user = std::env::var("USER").ok().filter(|u| !u.is_empty());
        Ok(Self {
            user: user.or_else(named).unwrap_or_default(),
            dir,
        })
    }

    /// `~/.ssh/config`.
    pub fn ssh_config(&self) -> PathBuf {
        self.dir.join(".ssh/config")
    }
}

/// A server of the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Not saved yet; its `jump_id` is empty, see `through`.
    pub server: Server,
    /// The jump host, as an index into the same list.
    pub through: Option<usize>,
    pub remark: Option<Remark>,
}

/// What sets a server apart from one to import as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remark {
    /// It only serves Git: it can be imported, but no tunnel will work.
    Git,
    /// It is reached through a command (`ProxyCommand`), which Zish does not
    /// run.
    ProxyCommand,
    /// Its jump hosts lead back to itself, or are too many.
    Loop,
}

impl Remark {
    /// Whether Zish cannot connect to such a server at all.
    pub fn refuses(self) -> bool {
        self != Remark::Git
    }
}

/// The servers a configuration names, in its order, then the jump hosts it
/// uses without naming them. Patterns (`Host *.example.com`) are applied but
/// are no servers themselves. Reads files; blocks for a moment.
pub fn read(path: &Path, home: &Home) -> Result<Vec<Found>> {
    let config = Config::read(path, &home.dir)?;
    let mut list = List {
        found: Vec::new(),
        config: &config,
        home,
    };
    let hosts: Vec<Host> = config.names.iter().map(|n| list.host(n)).collect();
    // All the names first: a jump host may be named after its users.
    list.found = hosts.iter().map(|h| h.found.clone()).collect();
    for (i, host) in hosts.iter().enumerate() {
        // `Host *` with a `ProxyJump` names the jump host as its own, which
        // can only mean "go straight there".
        list.found[i].through = list.last_hop(&host.jumps).filter(|j| *j != i);
    }
    list.follow_chains();
    Ok(list.found)
}

struct List<'a> {
    found: Vec<Found>,
    config: &'a Config,
    home: &'a Home,
}

/// A host as the file describes it, its jump hosts still as written.
struct Host {
    found: Found,
    jumps: Vec<String>,
}

impl List<'_> {
    fn host(&self, name: &str) -> Host {
        let mut address = None;
        let mut port = None;
        let mut user = None;
        let mut key = None;
        let mut proxy = None;
        for (keyword, args) in self.config.options(name) {
            let slot = match keyword {
                "hostname" => &mut address,
                "port" => &mut port,
                "user" => &mut user,
                "identityfile" => &mut key,
                // Whichever comes first turns the other off.
                "proxyjump" | "proxycommand" => &mut proxy,
                _ => continue,
            };
            slot.get_or_insert((keyword, args));
        }
        let first = |o: Option<(&str, &[String])>| Some(o?.1.first()?.clone());

        let host = first(address).map_or(name.to_string(), |h| {
            h.replace("%h", name).replace("%%", "%")
        });
        let user = first(user).unwrap_or_else(|| self.home.user.clone());
        let (jumps, command) = match proxy {
            Some(("proxyjump", args)) => (jump_hosts(&args.join("")), false),
            Some((_, args)) => match forwarding_host(args) {
                Some(jump) => (vec![jump], false),
                None => (Vec::new(), !is_none(&args[0])),
            },
            None => (Vec::new(), false),
        };
        let git = user == "git" || GIT_HOSTS.contains(&host.to_lowercase().as_str());
        let (auth_type, key_path) = self.login(first(key), &host, &user);
        let remark = match (command, git) {
            (true, _) => Some(Remark::ProxyCommand),
            (_, true) => Some(Remark::Git),
            _ => None,
        };
        Host {
            found: Found {
                server: Server {
                    id: ServerId::NEW,
                    name: name.to_string(),
                    host,
                    port: first(port).and_then(|p| p.parse().ok()).unwrap_or(22),
                    user,
                    auth_type,
                    key_path,
                    jump_id: None,
                    icon: Server::DEFAULT_ICON,
                    color: Server::DEFAULT_COLOR,
                },
                through: None,
                remark,
            },
            jumps,
        }
    }

    /// The key file the host names, or else the user's own default key, or
    /// the agent. (ssh would try them all; a saved server has one way.)
    fn login(&self, key: Option<String>, host: &str, user: &str) -> (AuthType, String) {
        let agent = (AuthType::Agent, String::new());
        let home = self.home.dir.to_string_lossy();
        if let Some(key) = key {
            let path = match key.strip_prefix("~/") {
                Some(rest) => format!("{home}/{rest}"),
                None => key,
            };
            let path = path
                .replace("%d", &home)
                .replace("%h", host)
                .replace("%r", user)
                .replace("%u", &self.home.user)
                .replace("%%", "%");
            // A public key only picks one of the agent's.
            return if is_none(&path) || path.ends_with(".pub") {
                agent
            } else {
                (AuthType::Key, path)
            };
        }
        DEFAULT_KEYS
            .iter()
            .map(|k| self.home.dir.join(".ssh").join(k))
            .find(|k| k.is_file())
            .map_or(agent, |k| (AuthType::Key, k.display().to_string()))
    }

    /// Finds the servers of a jump chain, adding those the file does not
    /// name; returns the last, which the host itself is reached through.
    fn last_hop(&mut self, jumps: &[String]) -> Option<usize> {
        let mut before = None;
        for jump in jumps {
            before = Some(self.hop(jump, before));
        }
        before
    }

    /// One hop as written (`[user@]host[:port]`), reached through `before`.
    fn hop(&mut self, text: &str, before: Option<usize>) -> usize {
        let (user, rest) = match text.rsplit_once('@') {
            Some((user, rest)) => (Some(user), rest),
            None => (None, text),
        };
        let (name, port) = host_and_port(rest);
        let mut host = self.host(name);
        let s = &mut host.found.server;
        if let Some(user) = user {
            s.user = user.to_string();
        }
        if let Some(port) = port {
            s.port = port;
        }
        let named = self.config.names.iter().position(|n| n == name);
        if let Some(i) = named {
            // The named server itself, unless this says something else.
            if before.is_none() && self.found[i].server.same_login(s) {
                return i;
            }
            s.name = text.to_string();
        }
        if let Some(b) = before {
            s.name = format!("{} through {}", s.name, self.found[b].server.name);
        }
        let same = |f: &Found| f.server == host.found.server && f.through == before;
        if let Some(i) = self.found.iter().position(same) {
            return i;
        }
        host.found.through = before;
        self.found.push(host.found);
        self.found.len() - 1
    }

    /// Marks the servers whose jump hosts cannot be used.
    fn follow_chains(&mut self) {
        for i in 0..self.found.len() {
            let mut next = self.found[i].through;
            for hop in 0.. {
                let Some(at) = next else { break };
                if hop == MAX_HOPS || at == i {
                    self.found[i].remark = Some(Remark::Loop);
                    break;
                }
                if self.found[at].remark == Some(Remark::ProxyCommand) {
                    self.found[i].remark = Some(Remark::ProxyCommand);
                    break;
                }
                next = self.found[at].through;
            }
        }
    }
}

fn is_none(value: &str) -> bool {
    value.eq_ignore_ascii_case("none")
}

/// `ProxyJump`'s hosts, first hop first.
fn jump_hosts(value: &str) -> Vec<String> {
    if is_none(value) {
        return Vec::new();
    }
    value
        .split(',')
        .map(|h| h.trim().trim_start_matches("ssh://").trim_end_matches('/'))
        .filter(|h| !h.is_empty())
        .map(str::to_string)
        .collect()
}

/// `host`, `host:22`, `[::1]:22` or a bare IPv6 address.
fn host_and_port(text: &str) -> (&str, Option<u16>) {
    if let Some((host, rest)) = text.strip_prefix('[').and_then(|t| t.split_once(']')) {
        return (host, rest.strip_prefix(':').and_then(|p| p.parse().ok()));
    }
    match text.split_once(':') {
        Some((host, port)) if !port.contains(':') => (host, port.parse().ok()),
        _ => (text, None),
    }
}

/// The jump host of `ssh -W %h:%p bastion`, the way it was written before
/// `ProxyJump`. `None` for any other command.
fn forwarding_host(args: &[String]) -> Option<String> {
    // The command may be one quoted argument.
    let line = args.join(" ");
    let mut words = line.split_whitespace();
    let ssh = words.next()?;
    if ssh != "ssh" && !ssh.ends_with("/ssh") {
        return None;
    }
    let (mut host, mut forwards) = (None, false);
    while let Some(word) = words.next() {
        match word {
            "-W" => forwards = words.next()? == "%h:%p",
            "-q" | "-x" | "-a" | "-T" => {}
            // Another option, or a command to run there.
            w if w.starts_with('-') || host.is_some() => return None,
            w => host = Some(w.to_string()),
        }
    }
    host.filter(|_| forwards)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(Home);

    impl Dir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("zish-config-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(dir.join(".ssh/conf.d")).unwrap();
            Self(Home {
                dir,
                user: "me".into(),
            })
        }
        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.0.dir.join(".ssh").join(name), text).unwrap();
        }
        fn read(&self) -> Vec<Found> {
            read(&self.0.ssh_config(), &self.0).unwrap()
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0.dir);
        }
    }

    fn found(config: &str) -> Vec<Found> {
        let dir = Dir::new();
        dir.write("config", config);
        dir.read()
    }

    /// `name user@host:port`, and the name of the jump host.
    fn short(list: &[Found]) -> Vec<String> {
        list.iter()
            .map(|f| {
                let s = &f.server;
                let via = f
                    .through
                    .map_or(String::new(), |t| format!(" < {}", list[t].server.name));
                format!("{} {}@{}:{}{via}", s.name, s.user, s.host, s.port)
            })
            .collect()
    }

    #[test]
    fn the_first_value_counts() {
        let list = found(
            "User early\n\
             Host staging web-1\n  HostName %h.example.com\n  Port 2222\n  User late\n\
             Host web-*\n  Port 22\n  IdentityFile ~/keys/web\n\
             Host *\n  Port 9\n",
        );
        assert_eq!(
            short(&list),
            [
                "staging early@staging.example.com:2222",
                "web-1 early@web-1.example.com:2222"
            ]
        );
        assert_eq!(list[0].server.auth_type, AuthType::Agent);
        assert_eq!(list[1].server.auth_type, AuthType::Key);
        assert!(list[1].server.key_path.ends_with("/keys/web"));
        assert!(list[1].server.key_path.starts_with('/'));
    }

    #[test]
    fn match_blocks_are_not_followed_and_nothing_runs() {
        let dir = Dir::new();
        let ran = dir.0.dir.join("ran");
        dir.write(
            "config",
            &format!(
                "Host a\n  Port 1\nMatch exec \"touch {}\"\n  User evil\nMatch all\n  User all\n",
                ran.display()
            ),
        );
        assert_eq!(short(&dir.read()), ["a all@a:1"]);
        assert!(!ran.exists());
    }

    #[test]
    fn included_files_belong_to_their_block() {
        let dir = Dir::new();
        dir.write(
            "config",
            "Include conf.d/*.conf missing\nHost own\n  Include extra\nHost last\n",
        );
        dir.write("conf.d/b.conf", "Host b\n  User bob\n");
        dir.write("conf.d/a.conf", "Host a\n  User ann\n");
        dir.write("conf.d/notes.txt", "Host no\n");
        dir.write("extra", "Port 77\nHost elsewhere\n  Port 1\n");
        // `elsewhere` is only named inside the block of `own`.
        assert_eq!(
            short(&dir.read()),
            [
                "a ann@a:22",
                "b bob@b:22",
                "own me@own:77",
                "last me@last:22"
            ]
        );
    }

    #[test]
    fn jump_hosts_are_found_or_added() {
        let list = found(
            "Host db\n  ProxyJump bastion\n\
             Host bastion\n  HostName 1.2.3.4\n  User ops\n\
             Host far\n  ProxyJump ops@gate.example.com:2200,bastion\n\
             Host old\n  ProxyCommand ssh -q -W %h:%p bastion\n\
             Host free\n  ProxyJump none\n\
             Host other\n  ProxyJump root@bastion\n\
             Host *\n  ProxyJump gw\nHost gw\n",
        );
        assert!(list.iter().all(|f| f.remark.is_none()));
        let short = short(&list);
        assert_eq!(short[0], "db me@db:22 < bastion");
        assert_eq!(short[1], "bastion ops@1.2.3.4:22 < gw");
        assert_eq!(short[2], "far me@far:22 < bastion through gate.example.com");
        assert_eq!(short[3], "old me@old:22 < bastion");
        assert_eq!(short[4], "free me@free:22");
        assert_eq!(short[5], "other me@other:22 < root@bastion");
        // `Host *` gives every host a jump host, but not `gw` itself.
        assert_eq!(short[6], "gw me@gw:22");
        assert!(short.contains(&"gate.example.com ops@gate.example.com:2200".to_string()));
        assert!(short.contains(
            &"bastion through gate.example.com ops@1.2.3.4:22 < gate.example.com".to_string()
        ));
    }

    #[test]
    fn what_cannot_be_imported_says_why() {
        let list = found(
            "Host github.com\n  IdentityFile ~/.ssh/gh\n\
             Host mygit\n  User git\n\
             Host aws\n  ProxyCommand aws ssm start-session --target %h\n\
             Host behind\n  ProxyJump aws\n\
             Host a\n  ProxyJump b\nHost b\n  ProxyJump a\n\
             Host fine\n  ProxyCommand none\n",
        );
        let remarks: Vec<_> = list.iter().map(|f| f.remark).collect();
        assert_eq!(
            remarks,
            [
                Some(Remark::Git),
                Some(Remark::Git),
                Some(Remark::ProxyCommand),
                Some(Remark::ProxyCommand),
                Some(Remark::Loop),
                Some(Remark::Loop),
                None
            ]
        );
    }

    #[test]
    fn the_default_key_is_used_when_there_is_one() {
        let dir = Dir::new();
        dir.write("config", "Host a\nHost b\n  IdentityFile ~/.ssh/work.pub\n");
        dir.write("id_rsa", "");
        let list = dir.read();
        assert!(list[0].server.key_path.ends_with("/.ssh/id_rsa"));
        assert_eq!(list[1].server.auth_type, AuthType::Agent);
    }

    /// `ssh -G` prints what ssh itself makes of a host.
    #[test]
    fn ssh_reads_the_same() {
        let dir = Dir::new();
        dir.write(
            "config",
            "Port 2200\n\
             Host alpha beta\n  HostName=%h.example.com\n  User \"ann\"\n\
             Host b* !beta\n  User bob\n  Port 22\n\
             Host bravo\n  User late # not this\n  ProxyJump ann@alpha:2222\n\
             Match all\n  User rest\n\
             Host gamma\n  ProxyJump none\n\
             Host *\n  Port 1\n  ProxyJump beta\n",
        );
        let list = dir.read();
        assert_eq!(list.len(), 5, "four names and ann@alpha:2222");
        for f in &list[..4] {
            let s = &f.server;
            let out = crate::platform::output(
                std::process::Command::new("/usr/bin/ssh")
                    .args(["-G", "-F"])
                    .arg(dir.0.ssh_config())
                    .arg(&s.name),
            )
            .unwrap();
            let out = String::from_utf8(out.stdout).unwrap();
            let value = |k: &str| {
                out.lines()
                    .find_map(|l| l.strip_prefix(k)?.strip_prefix(' '))
                    .unwrap_or("")
            };
            assert_eq!(value("hostname"), s.host, "{}", s.name);
            assert_eq!(value("port"), s.port.to_string(), "{}", s.name);
            assert_eq!(value("user"), s.user, "{}", s.name);
            let via = f.through.map_or("", |t| &list[t].server.name);
            // A host is never its own jump host here; ssh would only loop.
            if s.name != "beta" {
                assert_eq!(value("proxyjump"), via, "{}", s.name);
            }
        }
    }

    #[test]
    fn a_missing_file_is_an_error() {
        let dir = Dir::new();
        assert!(read(&dir.0.ssh_config(), &dir.0).is_err());
    }
}
