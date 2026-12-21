# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

**Zish** is a local-first SSH **tunnel** manager for macOS, written in Rust, and
versioned from 0.1.0. It replaces the old Go/Wails Zish (2.x, on `main`) but
shares nothing with it: its own identity, database and Keychain items, and no
import of the old app's data. It manages
saved `-L` / `-R` / SOCKS5 tunnels over the user's saved servers. Everything is
local — no accounts, no telemetry.

Status on this branch (`rust-tunnels`): the backend is done and tested; the GPUI
interface is **not started on purpose** — it waits for the UI/UX design. A
temporary CLI (`list`, `run`, `add-server`, `add-tunnel`, `remove-server`,
`remove-tunnel`) tries the backend against real servers until then. It works on
the real data folder.

## Layout: a Cargo workspace

- `crates/core` (`zish-core`) — the backend library; everything below lives
  here. Its integration tests are `crates/core/tests/tunnels.rs`.
- `crates/cli` (`zish-cli`, binary `zish-cli`) — the temporary CLI.
- The GPUI app goes in its own crate (e.g. `crates/app`) whose binary is named
  `zish` (see invariants), so the core builds and tests without GPUI's tree.

## Commands

The toolchain is rustup from Homebrew (keg-only): run with
`export PATH=/opt/homebrew/opt/rustup/bin:$PATH` if `cargo` is not found.

- **The gate** — run before considering any change done:
  `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
- The CLI: `cargo cli list`, `cargo cli run TUNNEL` (an alias in `.cargo/config.toml`).
- One test: `cargo test -p zish-core --lib socks` / `cargo test -p zish-core --test tunnels local_forward`.
- `tunnels.rs` runs an in-process russh SSH server on 127.0.0.1 and needs
  `ssh-keygen` on `PATH` (it is on every Mac). Its `#[ignore]`d benchmarks:
  `cargo test --release -p zish-core --test tunnels throughput -- --ignored --nocapture`
  (loopback, and download over a simulated 50 ms RTT).
- `secret`'s Keychain round trip is `#[ignore]`d because it writes to the
  login Keychain (and cleans up): `cargo test -p zish-core --lib keychain -- --ignored`.
- Dev builds compile dependencies at opt-level 3 (`[profile.dev.package."*"]`):
  russh's crypto unoptimized made a debug tunnel ~9x slower. Keep it.

## Architecture (`crates/core/src`)

One module per concern; split a file when it starts holding a second one.

- `model` — the domain, no I/O: `Server`, `Tunnel` (and its `route()`),
  `AuthType` (password, key, agent), `TunnelKind` (local, remote, socks),
  `TunnelSettings`, and the validation rules. Ids are typed: `ServerId(i64)`
  and `TunnelId(i64)` (`Copy`; one cannot be passed for the other). An unsaved
  record carries `ServerId::NEW` / `TunnelId::NEW` (0); `create_*` returns the
  id the database assigned.
- `db` — a folder; `rusqlite` (bundled SQLite) at
  `~/Library/Application Support/Zish/zish.db`. `mod.rs` opens it (pragmas,
  0600/0700 permissions); `servers`, `tunnels`, `settings` each hold one
  table's queries as an `impl Db` block (callers see `db.servers()`,
  `db.create_tunnel(..)`); `sql` converts ids, ports and constraint errors;
  `migrate` applies the numbered migrations in `db/migrations/` (listed in
  `MIGRATIONS`): `PRAGMA user_version` counts the applied ones, opening applies
  the rest, each in a transaction. Ids are `INTEGER PRIMARY KEY AUTOINCREMENT`:
  never reused, because a server's id names its Keychain items. The schema
  enforces what it can: unique names, `CHECK`s on kinds and ports, `ON DELETE
  CASCADE` for a server's tunnels, `ON DELETE RESTRICT` for a jump host. Times
  are Unix seconds.
- `secret` — the Keychain through the Security framework (`security-framework`):
  generic passwords under the service `uz.salawat.zish`, stored as plain UTF-8.
  Calls can block on an unlock prompt: keep them off async workers.
- `credentials` — a server's login material, gathered before connecting:
  the password from the Keychain, or the key file already parsed (its
  passphrase from the Keychain). Blocking: always
  called through `spawn_blocking`. Secrets are `Zeroizing`.
- `ssh` — russh client: the jump chain (`jump_id`, hop by hop through
  `direct-tcpip`), `auth` (password, key, ssh-agent; two-factor codes are not
  supported, a server asking for one fails with a clear `Auth` error), `hostkey` (TOFU against
  `~/.ssh/known_hosts`, read once per hop: an unknown key fails the connect
  with `HostKeyError::Unknown` for the user to decide; a changed key is
  refused). Failures are a typed `ConnectError` (`Network` = retry; `HostKey`,
  `Auth`, `Config` = stop and tell the user), classified where they happen.
  Channels get a 16 MiB receive window (`CHANNEL_WINDOW`): with russh's 2 MiB a
  50 ms link downloaded at 19 MiB/s, with 16 MiB at ~157 MiB/s.
- `tunnel` — a folder: `mod.rs` is the `Manager` API; `status` (`State`,
  `Status`, `Event`, the generation-guarded board), `supervise` (a tunnel's
  life and backoff), `run` (one attempt: bind, connect, serve), `serve` (one
  connection per tunnel kind), `pipe` (the counting copy).
  `Manager` owns a 2-worker tokio runtime; one supervised task per
  running tunnel owns its listener, its SSH connection and a `JoinSet` with
  every connection it serves (`-R` ones arrive from the SSH handler over a
  channel), so `stop` (abort) leaves nothing behind. Each run has a
  **generation**: statuses of stale runs are dropped, and the status map and
  the event go out under one lock. Each tunnel has a **lease** (async mutex)
  held for a run's whole life, so a restart binds only after older runs have
  dropped their listener. Reconnects with backoff (1 s … 60 s, reset after a
  run that worked) when both the tunnel's and the global `reconnect` are on.
  Raises the open-file soft limit at start (`platform`). State changes go out as `Event`s on
  a `futures` mpsc channel; `statuses()` adds live byte counts.
- `socks` (SOCKS5 server handshake).

For the coming GPUI UI: call `Manager` methods from the UI thread (they don't
block on the network), consume `Event`s in a `cx.spawn` loop, and poll
`statuses()` for traffic. GPUI 0.3 boots through `gpui_platform::application()`;
`gpui-component` 1.1 builds here without full Xcode (no `metal` tool needed).

## Conventions & invariants

### Identity (do not change: installs depend on these)

Bundle id and Keychain service `uz.salawat.zish`, data folder `Zish`, database
file `zish.db`, executable `zish`. Changing any of them orphans users' data or
Keychain secrets. None of them may reuse a name of the old Go app (`uz.salawat.sshmgr`,
`SSHManager`, `sshmgr`): it may be installed on the same Mac.

### Database

- An applied migration is never edited. A schema change is a new file in
  `db/migrations/`, appended to `MIGRATIONS`. A database from a newer Zish
  (higher `user_version`) is refused, not guessed at.
- Migrations only go forward; there are no down migrations. A downgraded app
  could not run them anyway (the down SQL ships with the newer binary), so a
  newer schema is refused instead.
- The runner is our own `db::migrate` (~25 lines), by decision: it uses the
  same `user_version` scheme as `rusqlite_migration`, so switching later keeps
  existing databases working (that crate and `refinery` only support rusqlite
  ≤ 0.43 at the time of writing).
- Validate in `model` before writing; let the schema's constraints back it up.

### Secrets

- Keychain accounts: `<serverID>` (password), `<serverID>:passphrase`.
- Secrets never touch the database or exports and are never logged or printed.
  Copies in memory are `Zeroizing`.

### Security

- Host-key checking is never disabled; a changed key is never accepted silently.

### Code and commits

- **Code comments are always in English** — identifiers, comments, and in-code
  docs stay English regardless of the conversation language.
- **Commits** use Conventional Commits with a scope (`feat(tunnels):`,
  `fix(ssh):`, `docs(app):`, `release:`). Commit messages are written in English
  and carry **no AI attribution** — no `Co-Authored-By: Claude`, no
  "Generated with Claude Code" trailers or session links.
- **Grilling asks via `AskUserQuestion`.** When grilling (`/grilling`,
  `/grill-me`, `/grill-with-docs`, or grilling inside another skill), ask the
  round's questions through the `AskUserQuestion` tool instead of plain chat
  text. The tool takes at most 4 questions per call, so split a larger round.

### Build assets

The app version lives in the root `Cargo.toml` (`[workspace.package]`);
`build/darwin/Info.plist` repeats it and must be kept in line. The macOS icon is icns-only:
`build/darwin/icons.icns` from `build/appicon.png` (source `build/appicon.svg`);
there is intentionally no `Assets.car` and no `CFBundleIconName`.
