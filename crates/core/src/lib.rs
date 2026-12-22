//! Zish: a local-first SSH tunnel manager for macOS.
//!
//! This crate is the backend: the domain ([`model`]), its SQLite database
//! ([`db`]), secrets in the Keychain ([`secret`], [`credentials`]), SSH
//! connections ([`ssh`]), the tunnels that run over them ([`tunnel`]) and a
//! look at the servers themselves ([`inspect`]).

pub mod clock;
pub mod credentials;
pub mod db;
pub mod inspect;
pub mod login_item;
pub mod loopback;
pub mod model;
pub mod owner;
mod platform;
pub mod ports;
pub mod secret;
pub mod socks;
pub mod ssh;
pub mod ssh_config;
pub mod tunnel;
pub mod wifi;

pub use platform::is_bundled;
