//! Addresses of this Mac alone, other than `127.0.0.1`: a tunnel to
//! production can live at `127.1.1.9`, where nothing that says `localhost`
//! reaches it by accident.
//!
//! macOS answers only at `127.0.0.1` until another address of `127.0.0.0/8`
//! is added to the loopback interface. That takes an administrator and is
//! forgotten at every restart, so [`set_up`] adds the address and leaves a
//! LaunchDaemon that adds it again when the Mac starts. The daemon runs
//! `/sbin/ifconfig` with fixed arguments: nothing a user can write to is ever
//! run as root.

use std::net::{Ipv4Addr, TcpListener};
use std::process::Command;

use anyhow::{Context as _, Result, bail};

use crate::platform;

/// The daemon's label, before the address. An identity invariant: it names
/// files on users' Macs.
const LABEL: &str = "uz.salawat.zish.loopback";
/// AppleScript's "User canceled."
const CANCELLED: &str = "(-128)";

/// An address of this Mac alone, as typed: `localhost` or `127.x.y.z`.
pub fn parse(text: &str) -> Option<Ipv4Addr> {
    match text.trim() {
        "localhost" => Some(Ipv4Addr::LOCALHOST),
        other => other.parse().ok().filter(Ipv4Addr::is_loopback),
    }
}

/// Whether this Mac answers at the address.
pub fn is_set_up(addr: Ipv4Addr) -> bool {
    TcpListener::bind((addr, 0)).is_ok()
}

/// Adds the address to this Mac, now and at every start. macOS asks for an
/// administrator's password; `Ok(false)` when the user cancels. Blocks until
/// they answer.
pub fn set_up(addr: Ipv4Addr) -> Result<bool> {
    if !addr.is_loopback() {
        bail!("{addr} is not an address of this Mac alone.");
    }
    if is_set_up(addr) {
        return Ok(true);
    }
    // The commands go in as an argument, so nothing needs AppleScript quoting.
    let mut ask = Command::new("/usr/bin/osascript");
    ask.args([
            "-e",
            "on run argv",
            "-e",
            "do shell script (item 1 of argv) with prompt (item 2 of argv) with administrator privileges",
            "-e",
            "end run",
        ])
        .arg(commands(addr))
        .arg(format!(
            "Zish wants to add the address {addr} to this Mac, for your tunnel."
        ));
    let out = platform::output(&mut ask).context("cannot ask for the administrator's password")?;
    if out.status.success() {
        if !is_set_up(addr) {
            bail!("macOS did not add the address {addr}.");
        }
        return Ok(true);
    }
    let why = String::from_utf8_lossy(&out.stderr);
    if why.contains(CANCELLED) {
        return Ok(false);
    }
    bail!("The address {addr} could not be added: {}", why.trim());
}

/// What the administrator runs: an address is four numbers, so it needs no
/// quoting.
fn commands(addr: Ipv4Addr) -> String {
    let file = format!("/Library/LaunchDaemons/{LABEL}.{addr}.plist");
    format!(
        "set -e; /sbin/ifconfig lo0 alias {addr} netmask 255.255.255.255; \
         /usr/bin/printf '%s' '{}' > {file}; \
         /usr/sbin/chown root:wheel {file}; /bin/chmod 644 {file}",
        daemon(addr)
    )
}

fn daemon(addr: Ipv4Addr) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}.{addr}</string>
	<key>ProgramArguments</key>
	<array>
		<string>/sbin/ifconfig</string>
		<string>lo0</string>
		<string>alias</string>
		<string>{addr}</string>
		<string>netmask</string>
		<string>255.255.255.255</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::process::Stdio;

    use super::*;

    #[test]
    fn only_addresses_of_this_mac() {
        assert_eq!(parse(" localhost "), Some(Ipv4Addr::LOCALHOST));
        assert_eq!(parse("127.1.1.9"), Some(Ipv4Addr::new(127, 1, 1, 9)));
        for bad in [
            "0.0.0.0",
            "192.168.1.5",
            "127.1.1",
            "prod",
            "127.1.1.9; id",
            "",
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_usual_address_is_there() {
        assert!(is_set_up(Ipv4Addr::LOCALHOST));
        // Nothing to add, so nobody is asked.
        assert!(set_up(Ipv4Addr::LOCALHOST).unwrap());
        assert!(set_up(Ipv4Addr::new(10, 0, 0, 1)).is_err());
    }

    /// Feeds `input` to a system tool that checks it.
    fn accepts(tool: &str, args: &[&str], input: &str) -> bool {
        let mut child = platform::spawn(
            Command::new(tool)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null()),
        )
        .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait().unwrap().success()
    }

    #[test]
    fn the_commands_and_the_daemon_are_well_formed() {
        let addr = Ipv4Addr::new(127, 1, 1, 9);
        // The plist goes to the shell between single quotes.
        assert!(!daemon(addr).contains('\''));
        assert!(accepts("/usr/bin/plutil", &["-lint", "-"], &daemon(addr)));
        assert!(accepts("/bin/sh", &["-n"], &commands(addr)));
    }
}
