//! The file's own rules (`man ssh_config`): keywords and arguments, `Host`
//! blocks and their patterns, `Include`. Nothing in the file is ever run:
//! `Match` blocks, which may name a command, are skipped, except `Match all`.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

/// OpenSSH's own limit on files that include each other.
const MAX_DEPTH: usize = 16;

/// Options in the order they were read, each with the blocks it is in.
#[derive(Debug, Default)]
pub struct Config {
    options: Vec<Opt>,
    /// Every name a `Host` line gives in full, in the file's order.
    pub names: Vec<String>,
}

#[derive(Debug)]
struct Opt {
    /// All must match; an included file adds to the block that includes it.
    when: Vec<When>,
    /// Lower case.
    keyword: String,
    args: Vec<String>,
}

#[derive(Clone, Debug)]
enum When {
    /// A `Host` line's patterns.
    Host(Vec<String>),
    /// A `Match` line this app does not follow.
    Never,
}

impl When {
    fn matches(&self, name: &str) -> bool {
        match self {
            When::Never => false,
            When::Host(patterns) => {
                let hit = |p: &str| wildcard(&p.to_lowercase(), &name.to_lowercase());
                let refused = patterns.iter().filter_map(|p| p.strip_prefix('!')).any(hit);
                !refused && patterns.iter().any(|p| !p.starts_with('!') && hit(p))
            }
        }
    }
}

impl Config {
    /// Reads `path` and what it includes; `home` stands for `~`.
    pub fn read(path: &Path, home: &Path) -> Result<Self> {
        let text =
            std::fs::read(path).with_context(|| format!("Cannot read {}.", path.display()))?;
        let mut config = Self::default();
        config.add(&String::from_utf8_lossy(&text), &[], home, 0);
        Ok(config)
    }

    fn add(&mut self, text: &str, outer: &[When], home: &Path, depth: usize) {
        let mut when = outer.to_vec();
        for line in text.lines() {
            let Some((keyword, args)) = split(line) else {
                continue;
            };
            match keyword.as_str() {
                "host" => {
                    for name in &args {
                        let whole = !name.contains(['*', '?', '!']);
                        if whole
                            && outer.iter().all(|w| w.matches(name))
                            && !self.names.contains(name)
                        {
                            self.names.push(name.clone());
                        }
                    }
                    when = [outer, &[When::Host(args)]].concat();
                }
                "match" => {
                    when = outer.to_vec();
                    if !matches!(args.as_slice(), [all] if all.eq_ignore_ascii_case("all")) {
                        when.push(When::Never);
                    }
                }
                "include" if depth < MAX_DEPTH => {
                    for file in args.iter().flat_map(|a| included(a, home)) {
                        // As ssh does: a file that cannot be read is skipped.
                        if let Ok(text) = std::fs::read(&file) {
                            self.add(&String::from_utf8_lossy(&text), &when, home, depth + 1);
                        }
                    }
                }
                _ => self.options.push(Opt {
                    when: when.clone(),
                    keyword,
                    args,
                }),
            }
        }
    }

    /// The options that hold for a host, in order: the first of each
    /// keyword is the one that counts.
    pub fn options<'a>(&'a self, name: &'a str) -> impl Iterator<Item = (&'a str, &'a [String])> {
        self.options
            .iter()
            .filter(move |o| o.when.iter().all(|w| w.matches(name)))
            .map(|o| (o.keyword.as_str(), o.args.as_slice()))
    }
}

/// A line's keyword (lower case) and arguments: `Port 22`, `Port=22`,
/// `IdentityFile "~/my keys/id"`. `None` for a comment or an empty line.
fn split(line: &str) -> Option<(String, Vec<String>)> {
    let line = line.trim();
    if line.starts_with('#') {
        return None;
    }
    let end = line
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(line.len());
    let keyword = line[..end].to_lowercase();
    let rest = line[end..].trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest);

    let mut args = Vec::new();
    let mut current: Option<String> = None;
    let mut quoted = false;
    for c in rest.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                current.get_or_insert_default();
            }
            '#' if !quoted && current.is_none() => break,
            c if c.is_whitespace() && !quoted => args.extend(current.take()),
            c => current.get_or_insert_default().push(c),
        }
    }
    args.extend(current);
    (!keyword.is_empty() && !args.is_empty()).then_some((keyword, args))
}

/// The files an `Include` argument names, wildcards and all, in order.
fn included(arg: &str, home: &Path) -> Vec<PathBuf> {
    // An absolute `arg` takes the place of what it is joined to.
    let full = match arg.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => home.join(".ssh").join(arg),
    };
    let mut found = vec![PathBuf::new()];
    for part in full.components() {
        let name = part.as_os_str().to_string_lossy();
        if !name.contains(['*', '?']) {
            found.iter_mut().for_each(|p| p.push(part));
            continue;
        }
        found = found
            .iter()
            .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
            .filter(|e| {
                let file = e.file_name();
                let file = file.to_string_lossy();
                // Hidden files only when asked for, as in a shell.
                file.starts_with('.') == name.starts_with('.') && wildcard(&name, &file)
            })
            .map(|e| e.path())
            .collect();
        found.sort();
    }
    found
}

/// Whether `text` fits a pattern with `*` (anything) and `?` (one letter).
fn wildcard(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut i, mut j) = (0, 0);
    // Where to go back to: the last star, and the text it has taken so far.
    let mut star: Option<(usize, usize)> = None;
    while j < t.len() {
        if i < p.len() && p[i] == '*' {
            star = Some((i, j));
            i += 1;
        } else if i < p.len() && (p[i] == '?' || p[i] == t[j]) {
            i += 1;
            j += 1;
        } else if let Some((at, taken)) = star {
            star = Some((at, taken + 1));
            i = at + 1;
            j = taken + 1;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_split_as_ssh_splits_them() {
        let read = |l: &str| split(l).map(|(k, a)| (k, a.join("|")));
        let is = |k: &str, a: &str| Some((k.to_string(), a.to_string()));
        assert_eq!(
            read("  HostName  db.example.com "),
            is("hostname", "db.example.com")
        );
        assert_eq!(read("Port=2222"), is("port", "2222"));
        assert_eq!(read("Port = 2222 # odd"), is("port", "2222"));
        assert_eq!(read("Host a b#c"), is("host", "a|b#c"));
        assert_eq!(
            read(r#"IdentityFile "~/my keys/id""#),
            is("identityfile", "~/my keys/id")
        );
        for nothing in ["", "   ", "# Host x", "Port", "Port # none"] {
            assert_eq!(read(nothing), None, "{nothing:?}");
        }
    }

    #[test]
    fn wildcards() {
        for (p, t, fits) in [
            ("*", "", true),
            ("*.example.com", "db.example.com", true),
            ("*.example.com", "example.com", false),
            ("web-?", "web-1", true),
            ("web-?", "web-12", false),
            ("10.0.*.5", "10.0.1.5.5", true),
            ("a*b*c", "aXbYbZc", true),
            ("a*b*c", "aXbY", false),
        ] {
            assert_eq!(wildcard(p, t), fits, "{p} {t}");
        }
    }

    #[test]
    fn a_refused_pattern_wins() {
        let w = When::Host(vec!["*.lan".into(), "!nas.lan".into()]);
        assert!(w.matches("pi.lan") && w.matches("PI.LAN"));
        assert!(!w.matches("nas.lan") && !w.matches("pi"));
        assert!(!When::Host(vec!["!nas".into()]).matches("pi"));
    }
}
