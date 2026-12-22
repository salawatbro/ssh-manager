//! The CLI's add / remove commands for servers and tunnels.

use std::path::Path;

use anyhow::{Context as _, Result, anyhow, bail};
use zish_core::db::Db;
use zish_core::model::{AuthType, Server, ServerId, Tunnel, TunnelId, TunnelKind, TurnOn};
use zish_core::secret;

use crate::args::{Flags, host_port};

pub fn add_server(db: &Db, args: &[String]) -> Result<()> {
    let f = Flags::parse(args, &[])?;
    f.only(&["name", "host", "port", "user", "auth", "key", "jump"])?;
    let host = f.require("host")?.to_string();
    let user = f.require("user")?.to_string();
    let name = f.get("name").unwrap_or(&host).to_string();
    let key_path = f.get("key").map(expand_home).transpose()?;
    let auth = match (f.get("auth"), &key_path) {
        (Some("password"), _) => AuthType::Password,
        (Some("key"), _) | (None, Some(_)) => AuthType::Key,
        (Some("agent"), _) => AuthType::Agent,
        (None, None) => AuthType::Password,
        (Some(other), _) => bail!("--auth must be password, key or agent, not {other:?}"),
    };
    let servers = db.servers()?;
    if servers.iter().any(|s| s.name == name) {
        bail!("a server named {name:?} already exists");
    }
    let jump_id = f
        .get("jump")
        .map(|j| find_server(&servers, j).map(|s| s.id))
        .transpose()?;

    let mut server = Server {
        id: ServerId::NEW,
        name,
        host,
        port: f.port("port")?.unwrap_or(22),
        user,
        auth_type: auth,
        key_path: key_path.unwrap_or_default(),
        jump_id,
        icon: Server::DEFAULT_ICON,
        color: Server::DEFAULT_COLOR,
    };
    server.validate()?;
    // Ask for the secret before writing anything, so a cancelled prompt
    // leaves no half-made server behind. Its Keychain account needs the id,
    // which the database assigns on insert.
    let (account, value): (fn(ServerId) -> String, Option<String>) = match auth {
        AuthType::Password => {
            let pw = rpassword::prompt_password(format!(
                "Password for {}@{}: ",
                server.user, server.host
            ))?;
            if pw.is_empty() {
                bail!("an empty password was not stored");
            }
            (secret::password_account, Some(pw))
        }
        AuthType::Key => (
            secret::passphrase_account,
            key_passphrase(&server.key_path)?,
        ),
        AuthType::Agent => (secret::password_account, None),
    };

    server.id = db.create_server(&server)?;
    if let Some(value) = value
        && let Err(e) = secret::set(&account(server.id), &value)
    {
        let _ = db.delete_server(server.id);
        return Err(e);
    }
    println!(
        "Added server {} ({}@{}:{}, {})",
        server.name,
        server.user,
        server.host,
        server.port,
        auth.label()
    );
    Ok(())
}

/// Checks the key file and asks for its passphrase only if it has one.
fn key_passphrase(path: &str) -> Result<Option<String>> {
    if !Path::new(path).is_file() {
        bail!("key file not found: {path}");
    }
    if russh::keys::load_secret_key(path, None).is_ok() {
        return Ok(None);
    }
    let pass = rpassword::prompt_password(format!("Passphrase for {path}: "))?;
    russh::keys::load_secret_key(path, Some(&pass))
        .map_err(|e| anyhow!("cannot open {path} with it: {e}"))?;
    Ok(Some(pass))
}

pub fn add_tunnel(db: &Db, args: &[String]) -> Result<()> {
    let f = Flags::parse(args, &["auto-start", "reconnect"])?;
    f.only(&[
        "name",
        "server",
        "type",
        "bind",
        "port",
        "to",
        "auto-start",
        "reconnect",
    ])?;
    let name = f.require("name")?.to_string();
    let kind = match f.require("type")?.to_ascii_uppercase().as_str() {
        "L" | "LOCAL" => TunnelKind::Local,
        "R" | "REMOTE" => TunnelKind::Remote,
        "D" | "SOCKS" | "DYNAMIC" => TunnelKind::Socks,
        other => bail!("--type must be L, R or D, not {other:?}"),
    };
    let servers = db.servers()?;
    let server = find_server(&servers, f.require("server")?)?;
    if db.tunnels()?.iter().any(|t| t.name == name) {
        bail!("a tunnel named {name:?} already exists");
    }
    let (dest_host, dest_port) = match (kind, f.get("to")) {
        (TunnelKind::Socks, Some(_)) => bail!("a SOCKS tunnel (D) has no --to"),
        (TunnelKind::Socks, None) => (String::new(), 0),
        (_, Some(to)) => host_port(to)?,
        (_, None) => bail!("--to HOST:PORT is required"),
    };
    let fwd = Tunnel {
        id: TunnelId::NEW,
        server_id: server.id,
        name,
        kind,
        bind_addr: f.get("bind").unwrap_or("127.0.0.1").to_string(),
        bind_port: f
            .port("port")?
            .ok_or_else(|| anyhow!("--port is required"))?,
        dest_host,
        dest_port,
        turn_on: if f.has("auto-start") {
            TurnOn::WithMac
        } else {
            TurnOn::Manually
        },
        reconnect: f.has("reconnect"),
        group_id: None,
        icon: Tunnel::DEFAULT_ICON,
        color: Tunnel::DEFAULT_COLOR,
    };
    db.create_tunnel(&fwd)?;
    println!(
        "Added tunnel {} ({}) via {}",
        fwd.name,
        fwd.route(),
        server.display_name()
    );
    Ok(())
}

pub fn remove_server(db: &Db, args: &[String]) -> Result<()> {
    let [wanted] = args else {
        bail!("usage: zish-cli remove-server SERVER")
    };
    let servers = db.servers()?;
    let server = find_server(&servers, wanted)?;
    db.delete_server(server.id)?;
    secret::delete_server(server.id)
        .context("the server is gone but its Keychain secrets are not")?;
    println!("Removed server {} and its tunnels", server.display_name());
    Ok(())
}

pub fn remove_tunnel(db: &Db, args: &[String]) -> Result<()> {
    let [wanted] = args else {
        bail!("usage: zish-cli remove-tunnel TUNNEL")
    };
    let tunnels = db.tunnels()?;
    let fwd = find_one(
        tunnels.iter().filter(|t| is(t.id, &t.name, wanted)),
        "tunnel",
        wanted,
    )?;
    db.delete_tunnel(fwd.id)?;
    println!("Removed tunnel {}", fwd.name);
    Ok(())
}

fn find_server<'a>(servers: &'a [Server], wanted: &str) -> Result<&'a Server> {
    find_one(
        servers.iter().filter(|s| is(s.id, &s.name, wanted)),
        "server",
        wanted,
    )
}

/// Whether `wanted` (from the command line) is this id or this name.
pub fn is(id: impl std::fmt::Display, name: &str, wanted: &str) -> bool {
    name == wanted || id.to_string() == wanted
}

fn find_one<'a, T>(
    mut matches: impl Iterator<Item = &'a T>,
    what: &str,
    wanted: &str,
) -> Result<&'a T> {
    let first = matches
        .next()
        .ok_or_else(|| anyhow!("no {what} named {wanted:?} (see `cargo cli list`)"))?;
    if matches.next().is_some() {
        bail!("more than one {what} is named {wanted:?}; use its id");
    }
    Ok(first)
}

fn expand_home(p: &str) -> Result<String> {
    match p.strip_prefix("~/") {
        Some(rest) => Ok(dirs::home_dir()
            .context("no home folder")?
            .join(rest)
            .to_string_lossy()
            .into_owned()),
        None => Ok(p.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_by_name_or_id() {
        assert!(is(TunnelId(7), "pg", "pg"));
        assert!(is(TunnelId(7), "pg", "7"));
        assert!(!is(TunnelId(7), "pg", "8"));
    }
}
