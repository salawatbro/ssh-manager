//! SQLite persistence: `~/Library/Application Support/Zish/zish.db`.
//!
//! - this file: [`Db`], opening the file (pragmas, permissions) and the data
//!   folder;
//! - `migrate`: the numbered schema migrations and `PRAGMA user_version`;
//! - `servers`, `tunnels`, `groups`, `sets`, `settings`, `usage`: each table's queries, as `impl Db`
//!   blocks, so callers just see `db.servers()`, `db.create_tunnel(..)`;
//! - `sql`: conversions between SQL values and the model's types.

mod groups;
mod migrate;
mod servers;
mod sets;
mod settings;
mod sql;
mod tunnels;
mod usage;

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result};
use rusqlite::Connection;

pub use usage::today;

/// The data folder. An identity invariant: the user's data is found here.
const APP_FOLDER: &str = "Zish";
const DB_FILE: &str = "zish.db";

/// `~/Library/Application Support/Zish`.
pub fn data_dir() -> Result<PathBuf> {
    let base = dirs::data_dir().context("no Application Support folder")?;
    Ok(base.join(APP_FOLDER))
}

/// The time stamps' unit: Unix seconds.
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub struct Db {
    conn: Connection,
}

impl Db {
    /// Opens (or creates) the app's database in the data folder.
    pub fn open_default() -> Result<Self> {
        let dir = data_dir()?;
        std::fs::create_dir_all(&dir).context("cannot create the data folder")?;
        set_mode(&dir, 0o700);
        Self::open(&dir.join(DB_FILE))
    }

    pub fn open(path: &Path) -> Result<Self> {
        let conn =
            Connection::open(path).with_context(|| format!("cannot open {}", path.display()))?;
        let db = Self::init(conn)?;
        for suffix in ["", "-wal", "-shm"] {
            let mut p = path.as_os_str().to_owned();
            p.push(suffix);
            set_mode(Path::new(&p), 0o600);
        }
        Ok(db)
    }

    #[cfg(test)]
    pub(crate) fn open_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000; \
             PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;",
        )?;
        migrate::migrate(&mut conn)?;
        Ok(Self { conn })
    }
}

fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    if path.exists() {
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
}

/// Unsaved records for the tests of this module's tables.
#[cfg(test)]
mod fixtures {
    use crate::model::{AuthType, Server, ServerId, Tunnel, TunnelId, TunnelKind};

    pub fn server(name: &str) -> Server {
        Server {
            id: ServerId::NEW,
            name: name.into(),
            host: "10.0.0.5".into(),
            port: 22,
            user: "root".into(),
            auth_type: AuthType::Agent,
            key_path: String::new(),
            jump_id: None,
            icon: Server::DEFAULT_ICON,
            color: Server::DEFAULT_COLOR,
        }
    }

    pub fn tunnel(name: &str, server_id: ServerId) -> Tunnel {
        Tunnel {
            id: TunnelId::NEW,
            server_id,
            name: name.into(),
            kind: TunnelKind::Local,
            bind_addr: "127.0.0.1".into(),
            bind_port: 15432,
            dest_host: "localhost".into(),
            dest_port: 5432,
            auto_start: true,
            reconnect: false,
            group_id: None,
            icon: Tunnel::DEFAULT_ICON,
            color: Tunnel::DEFAULT_COLOR,
        }
    }
}
