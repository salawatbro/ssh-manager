//! What the app changes on the Mac itself.

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use zish_core::login_item::{self, LoginItem};
use zish_core::loopback;
use zish_core::owner::{self, Answer, Method};
use zish_core::ssh_config::Home;
use zish_core::wifi;

use super::{Keychain, SecretStore};

/// What the state changes or reads on the Mac itself, so that tests can
/// stand in for it: they must not touch the user's Keychain, login items or
/// ~/.ssh, or ask for a password.
pub struct Machine {
    pub secrets: Box<dyn SecretStore>,
    /// Adds an address to this Mac ([`loopback::set_up`]). Blocks.
    pub set_up_address: AddressSetup,
    pub login: Box<dyn OpenAtLogin>,
    /// The Wi-Fi network's name ([`wifi::current`]). Blocks.
    pub wifi: LookAtWifi,
    pub owner: Arc<dyn Owner>,
    /// Where the user's `~/.ssh/config` is, and what it takes for granted.
    pub home: Home,
}

pub type LookAtWifi = Arc<dyn Fn() -> Option<String> + Send + Sync>;
pub type AddressSetup = Arc<dyn Fn(Ipv4Addr) -> Result<bool> + Send + Sync>;

/// The "Open at login" switch, which macOS keeps.
pub trait OpenAtLogin {
    fn status(&self) -> LoginItem;
    fn set(&self, on: bool) -> Result<()>;
    /// Shows where the user allows it.
    fn open_system_settings(&self);
}

impl Machine {
    pub fn system() -> Result<Self> {
        Ok(Self {
            secrets: Box::new(Keychain),
            set_up_address: Arc::new(loopback::set_up),
            login: Box::new(MacLogin),
            wifi: Arc::new(wifi::current),
            owner: Arc::new(MacOwner),
            home: Home::system()?,
        })
    }
}

/// The person at the Mac: who they are, and whether they are there.
pub trait Owner: Send + Sync {
    fn has_touch_id(&self) -> bool;
    /// Has macOS ask ([`owner::ask`]). Blocks.
    fn ask(&self, method: Method, reason: &str) -> Result<Answer>;
    /// How long nobody has touched the Mac.
    fn away_for(&self) -> Duration;
}

struct MacOwner;

impl Owner for MacOwner {
    fn has_touch_id(&self) -> bool {
        owner::has_touch_id()
    }
    fn ask(&self, method: Method, reason: &str) -> Result<Answer> {
        owner::ask(method, reason)
    }
    fn away_for(&self) -> Duration {
        owner::away_for()
    }
}

struct MacLogin;

impl OpenAtLogin for MacLogin {
    fn status(&self) -> LoginItem {
        login_item::status()
    }
    fn set(&self, on: bool) -> Result<()> {
        login_item::set(on)
    }
    fn open_system_settings(&self) {
        login_item::open_system_settings();
    }
}
