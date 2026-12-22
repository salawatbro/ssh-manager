# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

**Zish** is a local-first SSH **tunnel** manager for macOS, written in Rust, and
versioned from 0.1.0. It replaces the old Go/Wails Zish (2.x, on `main`) but
shares nothing with it: its own identity, database and Keychain items, and no
import of the old app's data. It manages
saved `-L` / `-R` / SOCKS5 tunnels over the user's saved servers. Everything is
local — no accounts, no telemetry.

Status on this branch (`rust-tunnels`): the backend is done; the GPUI app has
its first phase (main window, servers, first run, add/edit sheets, host-key
questions, light and dark), the menu-bar panel, the Settings window, the import from `~/.ssh/config`, sets, notifications, the history, Wi-Fi rules and the lock: all that was
planned for 0.1.0, and since then the check of a tunnel's far end and the look
at a server (not in the design canvas). Left is releasing it, without a Developer ID for now. The UI follows the design canvas ("Zish Tunnels — Rust + GPUI
design"). A small CLI (`list`, `run`, `add-server`, `add-tunnel`, `remove-server`,
`remove-tunnel`) runs the same backend without the app. It works on the real data folder.

## Layout: a Cargo workspace

- `crates/core` (`zish-core`) — the backend library; everything below lives
  here. Its integration tests are `crates/core/tests/tunnels.rs`.
- `crates/cli` (`zish-cli`, binary `zish-cli`) — the CLI; it stays, by decision.
- `crates/app` (`zish-app`, binary `zish`) — the GPUI app, a thin `main` over a
  library, in its own crate so the core builds and tests without GPUI's tree.

## Commands

The toolchain is rustup from Homebrew (keg-only): run with
`export PATH=/opt/homebrew/opt/rustup/bin:$PATH` if `cargo` is not found.

- **The gate** — run before considering any change done:
  `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
- The CLI: `cargo cli list`, `cargo cli run TUNNEL` (an alias in `.cargo/config.toml`).
- The app: `cargo app`. It opens the real data folder and Keychain.
- The app bundle: `build/bundle.sh` (`--debug` for a quick one) makes
  `target/Zish.app`, signed ad hoc. Notifications, Wi-Fi rules and "Open at login" need it:
  a bare binary has none (`zish_core::is_bundled`).
- The disk image: `build/dmg.sh` makes `target/Zish-<version>-<arch>.dmg` from
  the bundle. It is not notarized (there is no Developer ID), so another Mac
  has to allow it once.
- The app's window tests (`crates/app/tests/window.rs`) draw the real window
  headless and click through it; nothing appears on screen. To look at the
  result: `ZISH_SHOTS=/some/folder cargo test -p zish-app --test window`
  writes a PNG of every screen. Check these after any visual change.
- One test: `cargo test -p zish-core --lib socks` / `cargo test -p zish-core --test tunnels local_forward`.
- `tunnels.rs` runs an in-process russh SSH server on 127.0.0.1. Its tests must
  not start child processes themselves (see `platform`). Its `#[ignore]`d benchmarks:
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
  `Group`, `TunnelSet` (tunnels turned on and off together), `Icon`, `Color`, `Settings`, `Appearance`, and the validation rules. Ids are typed: `ServerId(i64)`
  and `TunnelId(i64)` (`Copy`; one cannot be passed for the other). An unsaved
  record carries `ServerId::NEW` / `TunnelId::NEW` (0); `create_*` returns the
  id the database assigned.
- `db` — a folder; `rusqlite` (bundled SQLite) at
  `~/Library/Application Support/Zish/zish.db`. `mod.rs` opens it (pragmas,
  0600/0700 permissions); `servers`, `tunnels`, `groups`, `sets` (with `set_tunnels`), `settings`, `events` (each tunnel's history), `usage` (bytes per
  tunnel and day) each hold one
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
  `direct-tcpip`), `auth` (password, key, ssh-agent, then the
  server's own questions: the stored password where it asks for one, a
  one-time code from the user for anything else), `hostkey` (TOFU against
  `~/.ssh/known_hosts`, read once per hop: an unknown key fails the connect
  with `HostKeyError::Unknown` for the user to decide; a changed key is
  refused). Failures are a typed `ConnectError` (`Network` = retry; `HostKey`,
  `Auth` (an `AuthError` that says whose login failed and why), `Config` = stop
  and tell the user), classified where they happen.
  Channels get a 16 MiB receive window (`CHANNEL_WINDOW`): with russh's 2 MiB a
  50 ms link downloaded at 19 MiB/s, with 16 MiB at ~157 MiB/s.
- `tunnel` — a folder: `mod.rs` is the `Manager` API; `status` (`State`,
  `Status`, `Event`, the generation-guarded board), `supervise` (a tunnel's
  life and backoff), `run` (one attempt: bind, connect, serve), `serve` (one
  connection per tunnel kind), `far_end` (does anything answer where the tunnel
  goes: `Status::far_end`), `pipe` (the counting copy).
  **The far end is not polled while it answers**: each question is an empty
  connection, and MySQL blocks a host after enough of them. It is asked when the
  tunnel comes up, every ten seconds while nothing answers, and on "Check";
  otherwise the tunnel's real connections tell.
  `Manager` owns a 2-worker tokio runtime; one supervised task per
  running tunnel owns its listener, its SSH connection and a `JoinSet` with
  every connection it serves (`-R` ones arrive from the SSH handler over a
  channel), so `stop` (abort) leaves nothing behind. Each run has a
  **generation**: statuses of stale runs are dropped, and the status map and
  the event go out under one lock. Each tunnel has a **lease** (async mutex)
  held for a run's whole life, so a restart binds only after older runs have
  dropped their listener. Reconnects with backoff (1 s, doubling up to the
  `longest_wait` setting; reset after a run that worked) when the tunnel's
  `reconnect` is on.
  Raises the open-file soft limit at start (`platform`). State changes go out as `Event`s on
  a `futures` mpsc channel, and so does what the user has to answer (`HostKey`,
  `SignIn`, `Code`; a login waits for a code through its `CodeRequest`). A
  status names its `Problem`, so the UI never reads the detail text; `statuses()` adds live byte counts.
- `inspect` — a look at a server, without an agent: every 5 seconds
  `look.sh` goes to the server's `sh` over stdin (the login shell may be fish),
  and `parse` reads its answer into a `Snapshot`: processor, memory, disks, open
  ports, services, containers. **The script only reads**: it writes, installs and
  `sudo`s nothing. What a server does not tell is `None`, never zero; Linux tells
  the most. `Manager::inspect` keeps one connection open until its receiver is
  dropped.
- `loopback` — addresses of this Mac alone besides `127.0.0.1` (`127.1.1.9`), so
  a production tunnel is out of `localhost`'s reach. macOS has only `127.0.0.1`
  until root adds another to `lo0`, and forgets it at a restart: `set_up` asks
  for the administrator's password (osascript), adds the address and leaves a
  LaunchDaemon `uz.salawat.zish.loopback.<address>` that runs `/sbin/ifconfig`
  at start. Only parsed `Ipv4Addr`s go into those commands. A tunnel on a
  missing address fails with `Problem::NoAddress`.
- `ssh_config` — a folder; reads the servers of `~/.ssh/config` for importing,
  never writes it. `parse` has the file's rules (first value wins, `Host`
  patterns, `Include`), `mod.rs` turns each named host into a `Found` server
  with its jump host. It is our own reader and not `ssh -G` because that runs
  the commands of `Match exec`: **nothing in the file may be run**, so `Match`
  blocks are skipped. A test compares it with `ssh -G`. What Zish cannot do
  (`ProxyCommand`) is listed with a `Remark`, not left out.
- `owner` — has macOS ask for Touch ID or the Mac's password
  (LocalAuthentication); Zish only hears yes or no. Also how long nobody touched
  the Mac.
- `wifi` — the name of the network the Mac is on. macOS says it only to an app
  that may use the location.
- `clock` — moments (Unix seconds) in the Mac's time zone.
- `login_item` — "Open at login" (`SMAppService`, macOS 13+). macOS keeps the
  switch, so it is read, never stored. It needs an app bundle: under
  `cargo app` it is `Unavailable`. `opened_at_login` tells the shell to open no
  window.
- `platform` — what the process needs from macOS: the open-file limit, and
  starting child processes. **Start every child through `platform::spawn` or
  `platform::output`**, never `Command` directly: between fork and exec a child
  holds a copy of every open file, close-on-exec or not, so a listener closed
  just then keeps its port. `run` calls `wait_for_spawns` before it binds;
  without that a restarted tunnel now and then reported its own port as busy.
- `ports` (is a local port free, the next free one), `socks` (SOCKS5 server
  handshake).

## Architecture (`crates/app/src`)

Layers, each using only the ones below it:

- `shell` — the app around the views: the menu-bar item (`status_item`), macOS
  notifications (`notifications`) and the Location permission (`location`), the only files with AppKit code and `unsafe`, the system-wide shortcuts of the
  panel and the sets (`hotkey`), opening and closing the windows, the
  menus, quitting. The tunnels belong to `AppState`, which lives here and not in
  a window: closing the main window leaves them on, as does ⌘Q (`KeepInMenuBar`; `Quit`, ⌥⌘Q, is the real one), and Zish then has no Dock
  icon (activation policy `Accessory`) unless the user set "Show in the Dock". Views reach the shell through the
  actions in `actions.rs`, sent with `Window::dispatch_action`: `App::dispatch_action`
  loses them inside a click (`clippy.toml` refuses it). A click on the item, or the shortcut, arrives inside AppKit's event
  handling, so it only sends a message; calling GPUI from there would re-enter
  it.
- `ui` — views. They render from `AppState` and call its actions; they do no
  I/O and keep only view state (selection, form drafts). `MainWindow` is the
  window; each screen (`sidebar`, `tunnels/`, `servers/`, `first_run`) adds its
  own `impl MainWindow` block. `sheets/` holds the forms (`TunnelForm`,
  `ServerForm`, views of their own) and the questions, all opened as dialogs.
  `Panel` is the window under the menu-bar item; its size is computed from the
  number of tunnels (`Panel::size`), so change the constants with the layout.
  `SettingsWindow` is a window too, as high as its tab (`Tab::height`); it saves
  each change at once and shows only settings that work, so a feature brings its
  own with it.
  `recorder` asks for a shortcut, in Settings and in the set's form.
  Every state of a tunnel is worded in one place, `describe::Health`.
  Shared widgets live in `components/`, words in `describe`, numbers in
  `format`, colours in `palette`, icons (SVG paths from the design) in `icons`.
- `state` — `AppState`, the one entity that owns the `Manager` and is the
  single source of truth. It re-reads the database after each edit, applies the
  manager's `Event`s, and samples traffic once a second. What tunnels wait for
  the user to answer is its `questions` list: one is shown at a time, tunnels
  stuck on the same server share one. `data`, `status`, `traffic`, `questions`
  and `secrets` need no GPUI and have unit tests. `Machine` is
  what the app changes on the Mac (Keychain, login item, loopback addresses, Touch ID) or reads there (`~/.ssh/config`),
  with stand-ins in tests: **no test may touch the user's
  Keychain** or login items.
  `sets` also lists every shortcut the app wants (`shortcuts()`); the shell asks
  macOS for them and reports those it refused.
  `alerts` decides what is worth a notification: an error at once, a lost
  connection only after ten seconds of trying. The shell takes `AppState::alerts`,
  words them with `describe` and says nothing while the user looks at the window.
  `lock` is the lock: closed at the start, after the Mac was left alone, and when
  it sleeps. It guards the windows, it does not encrypt the database. The shell
  then **replaces the window's whole root** with `LockScreen` (`follow_lock`) and
  closes the others: never draw the lock over content that is still there.
  `wifi` follows the Wi-Fi rules (`TurnOn::ByWifi`): a rule acts when the network
  changes to one that is different to it, so what the user switches in between
  stays; no network counts only after ten seconds, as a Mac waking up has none.
  `history` turns changes of state into history lines: an outage is one line and
  its end another, however many tries it took.
  `inspected` is the server being looked at, one at a time: it starts when the
  user asks, and `MainWindow` stops it when that server's panel leaves the screen.
  `import` holds which servers are picked: jump hosts come and go with the
  servers that need them.
- `zish_core`.

Things to know:

- `gpui_platform` needs `font-kit` (or no text renders) and `runtime_shaders`
  (or building needs full Xcode's `metal`).
- Colours of gpui-component's controls are set in `palette::apply_theme`;
  changing the mode reloads its theme, so always go through that function.
- A card does not clip its rows to its round corners: fill a row with
  `row_fill`.
- A running tunnel restarts on save only when `Tunnel::same_route` says so;
  a rename or a switch must not drop its connections.

## Conventions & invariants

### Identity (do not change: installs depend on these)

Bundle id and Keychain service `uz.salawat.zish`, data folder `Zish`, database
file `zish.db`, executable `zish`. Changing any of them orphans users' data or
Keychain secrets. None of them may reuse a name of the old Go app (`uz.salawat.sshmgr`,
`SSHManager`, `sshmgr`): it may be installed on the same Mac.

### Database

- An applied migration is never edited, though nothing is released yet: real
  databases exist since `0001`. A schema change is a new
  file in `db/migrations/`, appended to `MIGRATIONS`. A database from a newer Zish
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
  It can be replaced only after the user confirms twice, and `ssh-keygen -R`
  does the removal: russh's line numbers skip comments, so do not edit
  known_hosts by them.
- One-time codes and "don't save" passwords live in memory only.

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
`build/darwin/icons.icns` from `build/appicon.svg` (the 16 and 32 px pictures
are simpler drawings from the design). `ui::icons` has the same drawing for use
inside the app;
`tray_template.png` (36 px, from
`tray_template.svg`) is the menu-bar glyph, compiled into the app;
there is intentionally no `Assets.car` and no `CFBundleIconName`.
