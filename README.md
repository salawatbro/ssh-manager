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
- **Interface: not started.** It will be built with GPUI once the design is
  ready. Until then a small CLI runs the backend.

## Trying it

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

The workspace has `crates/core` (the backend) and `crates/cli` (the temporary
command line). See `CLAUDE.md` for the architecture and its rules.
