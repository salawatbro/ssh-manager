//! A minimal `--flag value` / `--switch` parser for the temporary CLI.

use std::collections::HashMap;

use anyhow::{Result, anyhow, bail};

pub struct Flags {
    values: HashMap<String, String>,
    switches: Vec<String>,
    /// Arguments that are not flags, in order.
    pub positional: Vec<String>,
}

impl Flags {
    /// Parses `args`; a flag named in `switches` takes no value.
    pub fn parse(args: &[String], switches: &[&str]) -> Result<Self> {
        let mut f = Flags {
            values: HashMap::new(),
            switches: Vec::new(),
            positional: Vec::new(),
        };
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let Some(name) = a.strip_prefix("--") else {
                f.positional.push(a.clone());
                continue;
            };
            if switches.contains(&name) {
                f.switches.push(name.to_string());
                continue;
            }
            let value = it.next().ok_or_else(|| anyhow!("--{name} needs a value"))?;
            if f.values.insert(name.to_string(), value.clone()).is_some() {
                bail!("--{name} is given twice");
            }
        }
        Ok(f)
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    pub fn require(&self, name: &str) -> Result<&str> {
        self.get(name)
            .ok_or_else(|| anyhow!("--{name} is required"))
    }

    pub fn port(&self, name: &str) -> Result<Option<u16>> {
        self.get(name)
            .map(|v| {
                parse_port(v).ok_or_else(|| anyhow!("--{name}: {v:?} is not a port (1-65535)"))
            })
            .transpose()
    }

    pub fn has(&self, name: &str) -> bool {
        self.switches.iter().any(|s| s == name)
    }

    /// Fails on a flag the command does not know, so a typo is not ignored.
    pub fn only(&self, known: &[&str]) -> Result<()> {
        for name in self.values.keys().chain(self.switches.iter()) {
            if !known.contains(&name.as_str()) {
                bail!("unknown flag --{name}");
            }
        }
        Ok(())
    }
}

pub fn parse_port(v: &str) -> Option<u16> {
    v.parse::<u16>().ok().filter(|p| *p >= 1)
}

/// Splits `host:port`; a bracketed IPv6 host (`[::1]:22`) loses its brackets.
pub fn host_port(v: &str) -> Result<(String, u16)> {
    let (host, port) = v
        .rsplit_once(':')
        .ok_or_else(|| anyhow!("{v:?} is not HOST:PORT"))?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let port = parse_port(port).ok_or_else(|| anyhow!("{v:?} has no valid port"))?;
    if host.is_empty() {
        bail!("{v:?} has no host");
    }
    Ok((host.to_string(), port))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn parses_values_switches_and_positionals() {
        let f = Flags::parse(
            &args("db --host h --auto-start --port 2222"),
            &["auto-start"],
        )
        .unwrap();
        assert_eq!(f.get("host"), Some("h"));
        assert_eq!(f.port("port").unwrap(), Some(2222));
        assert!(f.has("auto-start"));
        assert_eq!(f.positional, ["db"]);
        assert!(f.only(&["host", "port", "auto-start"]).is_ok());
        assert!(f.only(&["host"]).is_err());
    }

    #[test]
    fn rejects_missing_values_and_repeats() {
        assert!(Flags::parse(&args("--host"), &[]).is_err());
        assert!(Flags::parse(&args("--host a --host b"), &[]).is_err());
    }

    #[test]
    fn rejects_bad_ports() {
        let f = Flags::parse(&args("--port 0"), &[]).unwrap();
        assert!(f.port("port").is_err());
        let f = Flags::parse(&args("--port x"), &[]).unwrap();
        assert!(f.port("port").is_err());
    }

    #[test]
    fn splits_host_port() {
        assert_eq!(
            host_port("db.local:5432").unwrap(),
            ("db.local".into(), 5432)
        );
        assert_eq!(host_port("[::1]:22").unwrap(), ("::1".into(), 22));
        assert!(host_port("nohost").is_err());
        assert!(host_port(":22").is_err());
        assert!(host_port("h:0").is_err());
    }
}
