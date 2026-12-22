//! Host keys: trust on first use against a known_hosts file (the user's
//! `~/.ssh/known_hosts` in the app, the same file the system ssh uses).
//!
//! An unknown key fails the connect with [`HostKeyError::Unknown`] so the UI
//! can show the fingerprint and, on approval, [`trust_host_key`] records it.
//! A changed key is always refused. Host-key checking is never disabled.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};
use russh::keys::{Algorithm, HashAlg, PublicKey, known_hosts};

use crate::platform;

/// A host key the user has to decide on.
#[derive(Clone, Debug, PartialEq)]
pub struct HostKeyInfo {
    pub host: String,
    pub port: u16,
    pub server_name: String,
    pub algorithm: String,
    pub fingerprint: String,
    pub key: PublicKey,
}

#[derive(Clone, Debug, thiserror::Error)]
pub enum HostKeyError {
    #[error("{} has an unknown host key ({}).", .0.server_name, .0.fingerprint)]
    Unknown(HostKeyInfo),
    #[error(
        "The host key of {} changed ({}). Connection refused: check ~/.ssh/known_hosts.",
        .info.server_name, .info.fingerprint
    )]
    Changed {
        /// The key the server sent now.
        info: HostKeyInfo,
        /// The key known_hosts holds for it.
        saved: KnownKey,
    },
}

pub fn known_hosts_path() -> Result<PathBuf> {
    Ok(dirs::home_dir()
        .context("no home folder")?
        .join(".ssh")
        .join("known_hosts"))
}

/// Records an approved host key in the known_hosts file.
pub fn trust_host_key(info: &HostKeyInfo, path: &Path) -> Result<()> {
    if let Some(dir) = path.parent()
        && !dir.exists()
    {
        std::fs::create_dir_all(dir)?;
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    known_hosts::learn_known_hosts_path(&info.host, info.port, &info.key, path)?;
    Ok(())
}

/// Puts a new key in the place of the ones known_hosts holds for the host,
/// after the user confirmed the change. `ssh-keygen -R` removes the old ones:
/// it knows every form an entry takes (hashed names included) and keeps the
/// previous file as `known_hosts.old`.
pub fn replace_host_key(info: &HostKeyInfo, path: &Path) -> Result<()> {
    // ssh-keygen would put a file in the place of a symbolic link.
    let path = &path.canonicalize().context("cannot find known_hosts")?;
    let name = match info.port {
        22 => info.host.clone(),
        port => format!("[{}]:{port}", info.host),
    };
    let out = platform::output(
        Command::new("/usr/bin/ssh-keygen")
            .args(["-R", &name, "-f"])
            .arg(path),
    )
    .context("cannot run ssh-keygen")?;
    if !out.status.success() {
        bail!(
            "The saved key could not be removed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    trust_host_key(info, path)
}

/// A key known_hosts holds for a host, as people read it.
#[derive(Clone, Debug, PartialEq)]
pub struct KnownKey {
    /// `ssh-ed25519`, `ecdsa-sha2-nistp256`, ...
    pub algorithm: String,
    /// `SHA256:...`
    pub fingerprint: String,
}

/// The keys known_hosts holds for `host:port` (none if the file is missing).
/// Reads the file: keep it off async workers and out of render loops.
pub fn known_host_keys(path: &Path, host: &str, port: u16) -> Vec<KnownKey> {
    Known::load(path, host, port)
        .keys
        .iter()
        .map(KnownKey::from)
        .collect()
}

impl From<&PublicKey> for KnownKey {
    fn from(k: &PublicKey) -> Self {
        Self {
            algorithm: k.algorithm().to_string(),
            fingerprint: k.fingerprint(HashAlg::Sha256).to_string(),
        }
    }
}

/// What known_hosts holds for one host, read once per connect.
pub(crate) struct Known {
    keys: Vec<PublicKey>,
}

impl Known {
    /// Reads the file; a missing or unreadable file knows no keys.
    pub(crate) fn load(path: &Path, host: &str, port: u16) -> Self {
        let keys = known_hosts::known_host_keys_path(host, port, path)
            .map(|v| v.into_iter().map(|(_, k)| k).collect())
            .unwrap_or_default();
        Self { keys }
    }

    /// The host-key algorithms to offer: those already known first, or the
    /// server may pick another one and look like an unknown host.
    pub(crate) fn preferred(&self, defaults: &[Algorithm]) -> Option<Cow<'static, [Algorithm]>> {
        if self.keys.is_empty() {
            return None;
        }
        let mut algos: Vec<Algorithm> = Vec::new();
        for k in &self.keys {
            if !algos.contains(&k.algorithm()) {
                algos.push(k.algorithm());
            }
        }
        for a in defaults {
            if !algos.contains(a) {
                algos.push(a.clone());
            }
        }
        Some(Cow::Owned(algos))
    }

    /// `Ok` when the key is known; otherwise the decision the user faces.
    pub(crate) fn check(
        &self,
        host: &str,
        port: u16,
        server_name: &str,
        key: &PublicKey,
    ) -> Result<(), Box<HostKeyError>> {
        let same_algo: Vec<&PublicKey> = self
            .keys
            .iter()
            .filter(|k| k.algorithm() == key.algorithm())
            .collect();
        if same_algo.contains(&key) {
            return Ok(());
        }
        let info = HostKeyInfo {
            host: host.to_string(),
            port,
            server_name: server_name.to_string(),
            algorithm: key.algorithm().to_string(),
            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
            key: key.clone(),
        };
        Err(Box::new(match same_algo.first() {
            None => HostKeyError::Unknown(info),
            Some(&saved) => HostKeyError::Changed {
                info,
                saved: saved.into(),
            },
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIF6Nmp5mp2oNyPDEfEPJNX4htX8WlRG18lq5WH0+OMMv";
    const KEY_B: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGPJIucPOyGq+Ufeci2Nakz8XYRvUcf/+sxfmV7cxo84";

    fn known(lines: &str) -> (Known, PathBuf) {
        let path = std::env::temp_dir().join(format!("zish-kh-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, lines).unwrap();
        (Known::load(&path, "db.example", 2222), path)
    }

    #[test]
    fn accepts_a_known_key() {
        let (k, path) = known(&format!("[db.example]:2222 {KEY_A}\n"));
        let key = PublicKey::from_openssh(KEY_A).unwrap();
        assert!(k.check("db.example", 2222, "db", &key).is_ok());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn reports_unknown_and_changed_keys() {
        let (k, path) = known(&format!("[db.example]:2222 {KEY_A}\n"));
        let other = PublicKey::from_openssh(KEY_B).unwrap();
        let changed = k.check("db.example", 2222, "db", &other).unwrap_err();
        assert!(matches!(*changed, HostKeyError::Changed { .. }));
        let (empty, path2) = known("");
        let unknown = empty.check("db.example", 2222, "db", &other).unwrap_err();
        assert!(matches!(*unknown, HostKeyError::Unknown(_)));
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(path2).unwrap();
    }

    #[test]
    fn replaces_only_this_hosts_key() {
        let lines = format!("# mine\nother.example {KEY_A}\n[db.example]:2222 {KEY_A}\n");
        let (k, path) = known(&lines);
        let new = PublicKey::from_openssh(KEY_B).unwrap();
        let err = k.check("db.example", 2222, "db", &new).unwrap_err();
        let HostKeyError::Changed { info, saved } = *err else {
            panic!("the key changed");
        };
        assert_ne!(saved.fingerprint, info.fingerprint);
        replace_host_key(&info, &path).unwrap();
        let after = Known::load(&path, "db.example", 2222);
        assert!(after.check("db.example", 2222, "db", &new).is_ok());
        assert_eq!(after.keys.len(), 1);
        assert_eq!(known_host_keys(&path, "other.example", 22).len(), 1);
        std::fs::remove_file(path.with_extension("old")).ok();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn lists_known_keys() {
        let (_, path) = known(&format!("[db.example]:2222 {KEY_A}\n"));
        let keys = known_host_keys(&path, "db.example", 2222);
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].algorithm, "ssh-ed25519");
        assert!(keys[0].fingerprint.starts_with("SHA256:"));
        assert!(known_host_keys(&path, "other.example", 22).is_empty());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn prefers_known_algorithms() {
        let (k, path) = known(&format!("[db.example]:2222 {KEY_A}\n"));
        let pref = k
            .preferred(&[Algorithm::Rsa { hash: None }, Algorithm::Ed25519])
            .unwrap();
        assert_eq!(pref[0], Algorithm::Ed25519);
        assert_eq!(pref.len(), 2);
        std::fs::remove_file(path).unwrap();
    }
}
