//! A temporary command-line front end for the tunnel backend, until the GPUI
//! interface lands: it adds, lists and removes servers and tunnels, and runs
//! tunnels in the foreground, printing their state.

mod args;
mod edit;

use std::io::{BufRead as _, Write as _};

use anyhow::{Result, bail};
use futures::StreamExt as _;
use zish_core::db::Db;
use zish_core::model::{TunnelId, TurnOn};
use zish_core::ssh::HostKeyError;
use zish_core::tunnel::{Env, Event, Manager, State};

const USAGE: &str = "usage (from the repository: `cargo cli COMMAND ...`):
  zish-cli list                      list servers and tunnels
  zish-cli run [TUNNEL...]           run tunnels (by id or name; none = the auto-start ones) until Ctrl-C

  zish-cli add-server --host HOST --user USER [--name NAME] [--port 22]
                    [--auth password|key|agent] [--key PATH] [--jump SERVER]
      password auth asks for the password; a key with a passphrase asks for it.
      Both go to the Keychain, never to the database.
  zish-cli add-tunnel --name NAME --server SERVER --type L|R|D --port PORT
                    [--bind 127.0.0.1] [--to HOST:PORT] [--auto-start] [--reconnect]
      L: localhost:PORT -> HOST:PORT as seen from the server
      R: the server's PORT -> HOST:PORT as seen from this Mac
      D: a SOCKS5 proxy on localhost:PORT (no --to)
  zish-cli remove-server SERVER      also removes its tunnels and Keychain secrets
  zish-cli remove-tunnel TUNNEL";

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("list") => list(),
        Some("run") => run_tunnels(&args[1..]),
        Some("add-server") => edit::add_server(&Db::open_default()?, &args[1..]),
        Some("add-tunnel") => edit::add_tunnel(&Db::open_default()?, &args[1..]),
        Some("remove-server") => edit::remove_server(&Db::open_default()?, &args[1..]),
        Some("remove-tunnel") => edit::remove_tunnel(&Db::open_default()?, &args[1..]),
        _ => {
            println!("{USAGE}");
            Ok(())
        }
    }
}

fn list() -> Result<()> {
    let db = Db::open_default()?;
    let servers = db.servers()?;
    println!("Servers:");
    for s in &servers {
        let via = s
            .jump_id
            .as_ref()
            .and_then(|j| servers.iter().find(|x| &x.id == j))
            .map(|j| format!(" via {}", j.display_name()))
            .unwrap_or_default();
        println!(
            "  {}  {}@{}:{}  [{}]{via}\n    id: {}",
            s.display_name(),
            s.user,
            s.host,
            s.port,
            s.auth_type.label(),
            s.id
        );
    }
    println!("Tunnels:");
    for f in db.tunnels()? {
        let server = servers
            .iter()
            .find(|s| s.id == f.server_id)
            .map(|s| s.display_name())
            .unwrap_or("?");
        let auto = match f.turn_on {
            TurnOn::Manually => "",
            TurnOn::WithMac => "  auto-start",
            TurnOn::ByWifi(_) => "  by Wi-Fi",
        };
        println!(
            "  {}  {}  {}  ({server}){auto}\n    id: {}",
            f.name,
            f.kind.label(),
            f.route(),
            f.id
        );
    }
    Ok(())
}

fn run_tunnels(wanted: &[String]) -> Result<()> {
    let db = Db::open_default()?;
    let tunnels = db.tunnels()?;
    let (mgr, mut events) = Manager::new(db, Env::system()?)?;
    let names = |id: TunnelId| {
        tunnels
            .iter()
            .find(|f| f.id == id)
            .map(|f| f.name.clone())
            .unwrap_or_default()
    };

    if wanted.is_empty() {
        mgr.auto_start()?;
    } else {
        for w in wanted {
            let Some(f) = tunnels.iter().find(|f| edit::is(f.id, &f.name, w)) else {
                bail!("no tunnel named {w:?} (see `cargo cli list`)");
            };
            mgr.start(f.id)?;
        }
    }

    futures::executor::block_on(async {
        while let Some(ev) = events.next().await {
            match ev {
                Event::Status(st) => {
                    let state = match st.state {
                        State::Starting => "starting",
                        State::Running => "running",
                        State::Retrying => "retrying",
                        State::Stopped => "stopped",
                        State::Error => "error",
                    };
                    println!("[{}] {state} {}", names(st.tunnel_id), st.detail);
                }
                Event::HostKey {
                    tunnel_id,
                    error: HostKeyError::Unknown(info),
                } => {
                    print!(
                        "{} ({}:{}) has an unknown host key\n  {} {}\nTrust it and add it to ~/.ssh/known_hosts? [y/N] ",
                        info.server_name, info.host, info.port, info.algorithm, info.fingerprint
                    );
                    let _ = std::io::stdout().flush();
                    let mut answer = String::new();
                    let _ = std::io::stdin().lock().read_line(&mut answer);
                    if answer.trim().eq_ignore_ascii_case("y")
                        && let Err(e) = mgr.trust_and_start(tunnel_id, &info)
                    {
                        println!("cannot trust the key: {e:#}");
                    }
                }
                // The state line that follows says what went wrong.
                Event::HostKey { .. } | Event::SignIn { .. } => {}
                Event::Code(ask) => {
                    print!("{} asks: {}: ", ask.server_name, ask.prompt);
                    let _ = std::io::stdout().flush();
                    let mut code = String::new();
                    let _ = std::io::stdin().lock().read_line(&mut code);
                    ask.answer(code.trim().to_string().into());
                }
            }
        }
    });
    Ok(())
}
