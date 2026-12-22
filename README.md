# Zish (work in progress)

A local-first SSH **tunnel** manager for macOS, rewritten in Rust. Everything
stays on your machine — no account, no telemetry, no network calls other than
the SSH connections you start.

This is a new app, versioned from 0.1.0. It replaces the old Go/Wails Zish
(2.x, on `main`) and keeps only its tunnels, but shares nothing with it: it
does not read the old app's data, and both can be installed side by side. Its data lives in `~/Library/Application Support/Zish`, its secrets in
the Keychain under `uz.salawat.zish`.

## Status

- **Backend: done.** Local (`-L`), remote (`-R`) and SOCKS5 (`-D`) tunnels,
  jump hosts, password / key file / ssh-agent auth, host-key trust on first use through `~/.ssh/known_hosts`,
  reconnect with backoff, auto-start, traffic counters.
  A running tunnel also says whether anything answers at its other end.
- **App: first phase.** A native GPUI window: tunnels in groups with live
  state and traffic, servers, add/edit sheets, host-key questions, light and
  dark. A tunnel can have an address of its own on this Mac
  (`127.1.1.9` instead of `localhost`). A panel in the menu bar turns tunnels
  on and off, and opens from anywhere with ⌥⌘T; closing the window or ⌘Q leaves them
  running, and ⌥⌘Q quits completely. Sets turn several tunnels on
  or off together. Servers can be
  imported from `~/.ssh/config`. Settings: appearance, open at login, the Dock, the shortcut,
  reconnecting. A notification says when a tunnel stops working and when it is
  back, and each tunnel keeps a history of both. A
  tunnel can follow the Wi-Fi: on only on some networks, or on all but some.
  Zish can look at a server over SSH, with nothing installed there: processor,
  memory, disks, services, containers and open ports, each a click away from a
  tunnel. Linux servers tell the most.
  Zish can lock itself and ask for Touch ID or the Mac's password.
  Needs macOS 13.
- A small command line runs the same backend and data.

## Installing

Needs macOS 13 and a Mac with Apple silicon. Open the `.dmg` and drag Zish to
Applications.

Zish is not signed with an Apple Developer ID, so macOS stops it the first
time: open it once, close the warning, then choose **Open Anyway** in System
Settings → Privacy & Security. After each update macOS may ask again for that,
for the Keychain and for the permissions you gave: it takes every build for a
new app.

## Trying it

```bash
cargo app
```

That runs the bare program. Notifications, Wi-Fi rules and "Open at login" need the app
itself, which this builds into `target/Zish.app`:

```bash
build/bundle.sh
```

And this makes the `.dmg`:

```bash
build/dmg.sh
```

Or from the command line:

```bash
cargo cli add-server --name db --host db.example.com --user deploy
```

```bash
cargo cli add-tunnel --name pg --server db --type L --port 15432 --to localhost:5432
```

```bash
cargo cli run pg
```

`add-server` asks for the password (or a key's passphrase) and stores it in the
Keychain. `run` with no names starts the tunnels marked auto-start, prints their
state and asks before trusting an unknown host key. Ctrl-C stops them.
`cargo cli` alone prints every command.

## Development

```bash
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

The workspace has `crates/core` (the backend), `crates/app` (the GPUI app) and
`crates/cli` (the command line). See `CLAUDE.md` for the architecture and its rules.
