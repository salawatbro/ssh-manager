//! Reads what `look.sh` prints: sections that start with `@name`, each in the
//! format of the command or file it comes from.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use super::{Container, CpuTicks, Disk, Port, Service, Snapshot, Usage};

/// `None` when the script did not run at all. Whatever a login prints before
/// it is skipped.
pub(super) fn snapshot(said: &str) -> Option<Snapshot> {
    let sections = sections(said);
    let lines = |name: &str| sections.get(name).map_or(&[][..], Vec::as_slice);
    let first = |name: &str| lines(name).first().copied();
    let system = first("system")?.trim().to_string();
    let containers = sections.contains_key("containers-read").then(|| {
        lines("containers")
            .iter()
            .filter_map(|l| container(l))
            .collect()
    });
    Some(Snapshot {
        system,
        cpu: None,
        cores: first("cores").and_then(|l| l.trim().parse().ok()),
        load: first("load").and_then(number),
        uptime: first("uptime")
            .and_then(number)
            .and_then(|s| Duration::try_from_secs_f64(s).ok()),
        memory: memory(lines("memory")),
        disks: disks(lines("disks")),
        ports: ports(lines("ports"), containers.as_deref().unwrap_or_default()),
        services: services(lines("services")),
        containers,
        ticks: first("cpu").and_then(ticks),
    })
}

fn sections(said: &str) -> HashMap<&str, Vec<&str>> {
    let mut found: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut now = None;
    for line in said.lines() {
        if let Some(name) = line.strip_prefix('@') {
            now = Some(name.trim());
            found.entry(name.trim()).or_default();
        } else if let Some(lines) = now.and_then(|name| found.get_mut(name)) {
            lines.push(line);
        }
    }
    found
}

/// The first word, as a number.
fn number(line: &str) -> Option<f64> {
    line.split_whitespace().next()?.parse().ok()
}

/// `/proc/stat`: `cpu user nice system idle iowait irq softirq steal …`. The
/// guests' time, which follows, is already in the user's.
fn ticks(line: &str) -> Option<CpuTicks> {
    let mut words = line.split_whitespace();
    if words.next() != Some("cpu") {
        return None;
    }
    let times: Vec<u64> = words.take(8).map_while(|w| w.parse().ok()).collect();
    let idle = times.get(3)? + times.get(4).unwrap_or(&0);
    let total = times.iter().sum();
    Some(CpuTicks {
        busy: total - idle,
        total,
    })
}

fn memory(lines: &[&str]) -> Option<Usage> {
    let sizes: HashMap<&str, u64> = lines
        .iter()
        .filter_map(|l| {
            let (name, size) = l.split_once(':')?;
            Some((name, number(size)? as u64 * 1024))
        })
        .collect();
    let total = *sizes.get("MemTotal")?;
    // Kernels before 3.14 do not say what is available.
    let free = sizes.get("MemAvailable").copied().or_else(|| {
        let parts = ["MemFree", "Buffers", "Cached"];
        parts.iter().map(|p| sizes.get(p).copied()).sum()
    })?;
    Some(Usage {
        used: total.saturating_sub(free),
        total,
    })
}

/// `df -kP`: `device blocks used available share mount`. As in `df`, a disk is
/// full when nothing is left for its users, whatever root keeps for itself.
fn disks(lines: &[&str]) -> Vec<Disk> {
    const NOT_DISKS: &[&str] = &["tmpfs", "devtmpfs", "udev", "shm", "none", "efivarfs"];
    const NOT_WORTH_IT: &[&str] = &[
        "/boot",
        "/snap",
        "/run",
        "/dev",
        "/sys",
        "/proc",
        "/var/lib/docker",
        "/System/Volumes",
    ];
    let mut seen: Vec<&str> = Vec::new();
    let mut found = Vec::new();
    for line in lines {
        let words: Vec<&str> = line.split_whitespace().collect();
        let [device, _, used, free, _, mount @ ..] = words.as_slice() else {
            continue;
        };
        let (Ok(used), Ok(free)) = (used.parse::<u64>(), free.parse::<u64>()) else {
            continue;
        };
        let mount = mount.join(" ");
        let inside = |dir: &&str| {
            mount
                .strip_prefix(*dir)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        if NOT_DISKS.contains(device)
            || device.starts_with("/dev/loop")
            || (*device == "overlay" && mount != "/")
            || NOT_WORTH_IT.iter().any(inside)
            || seen.contains(device)
            || used + free == 0
        {
            continue;
        }
        seen.push(device);
        found.push(Disk {
            mount,
            usage: Usage {
                used: used * 1024,
                total: (used + free) * 1024,
            },
        });
    }
    found
}

/// `ss -ltnp`, or `netstat -ltnp` where there is no `ss`. A listening server
/// has at least the port Zish came in by, so an empty list means neither
/// command worked.
fn ports(lines: &[&str], containers: &[Container]) -> Option<Vec<Port>> {
    let mut found: BTreeMap<u16, Port> = BTreeMap::new();
    for line in lines {
        let words: Vec<&str> = line.split_whitespace().collect();
        let (local, holder) = match words.as_slice() {
            ["LISTEN", _, _, local, _, who @ ..] => (*local, ss_program(&who.join(" "))),
            [tcp, _, _, local, _, "LISTEN", who @ ..] if tcp.starts_with("tcp") => {
                (*local, netstat_program(&who.join(" ")))
            }
            _ => continue,
        };
        let Some((address, number)) = local.rsplit_once(':') else {
            continue;
        };
        let Ok(number) = number.parse() else {
            continue;
        };
        // `[::]`, and `127.0.0.53%lo`.
        let address = address.trim_matches(['[', ']']);
        let address = address.split('%').next().unwrap_or(address);
        let port = found.entry(number).or_insert_with(|| Port {
            number,
            addresses: Default::default(),
            holder: None,
        });
        port.addresses.insert(address.to_string());
        port.holder = port.holder.take().or(holder);
    }
    // Docker's own proxy holds a container's port: the container says more.
    for c in containers {
        for port in &c.ports {
            if let Some(port) = found.get_mut(port) {
                port.holder = Some(c.name.clone());
            }
        }
    }
    (!found.is_empty()).then(|| found.into_values().collect())
}

/// `users:(("postgres",pid=812,fd=5),…)`.
fn ss_program(who: &str) -> Option<String> {
    let name = who.split('"').nth(1)?;
    (!name.is_empty()).then(|| name.to_string())
}

/// `812/postgres`, `1090/nginx: master`, or `-`.
fn netstat_program(who: &str) -> Option<String> {
    let (_, name) = who.split_once('/')?;
    let name = name.split([':', ' ']).next()?;
    (!name.is_empty()).then(|| name.to_string())
}

/// `systemctl list-units`: `unit load active sub description`. A server with
/// systemd always runs some, so an empty list means it has none to ask.
fn services(lines: &[&str]) -> Option<Vec<Service>> {
    let mut found: Vec<Service> = lines
        .iter()
        .filter_map(|line| {
            let words: Vec<&str> = line
                .trim_start_matches(['●', ' '])
                .split_whitespace()
                .collect();
            let [unit, _, active, _, about @ ..] = words.as_slice() else {
                return None;
            };
            Some(Service {
                name: unit.strip_suffix(".service")?.to_string(),
                about: about.join(" "),
                failed: *active == "failed",
            })
        })
        .collect();
    found.sort_by(|a, b| (!a.failed, &a.name).cmp(&(!b.failed, &b.name)));
    (!found.is_empty()).then_some(found)
}

fn container(line: &str) -> Option<Container> {
    let mut parts = line.splitn(3, '|');
    Some(Container {
        name: parts.next().filter(|n| !n.is_empty())?.to_string(),
        status: parts.next()?.to_string(),
        ports: published(parts.next().unwrap_or_default()),
    })
}

/// `0.0.0.0:8080->80/tcp, [::]:8080->80/tcp, 0.0.0.0:3000-3002->3000-3002/tcp,
/// 5432/tcp`: the ports on the server's side, without those only other
/// containers reach.
fn published(ports: &str) -> Vec<u16> {
    let mut found: Vec<u16> = ports
        .split(", ")
        .filter(|p| p.ends_with("/tcp"))
        .filter_map(|p| p.split_once("->")?.0.rsplit_once(':'))
        .filter_map(|(_, range)| {
            let (from, to) = range.split_once('-').unwrap_or((range, range));
            Some(from.parse::<u16>().ok()?..=to.parse::<u16>().ok()?)
        })
        .flatten()
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const UBUNTU: &str = r#"Welcome to db-01!
@system
Linux
@cpu
cpu  1000 0 500 8000 500 0 0 0 0 0
@cores
4
@load
0.42 0.35 0.30 1/312 4242
@uptime
1050000.12 4000000.00
@memory
MemTotal:        8000000 kB
MemFree:          500000 kB
MemAvailable:    5000000 kB
Buffers:          100000 kB
@ports
State  Recv-Q Send-Q Local Address:Port  Peer Address:Port Process
LISTEN 0      244        127.0.0.1:5432       0.0.0.0:*    users:(("postgres",pid=812,fd=5))
LISTEN 0      128          0.0.0.0:22         0.0.0.0:*
LISTEN 0      4096   127.0.0.53%lo:53         0.0.0.0:*
LISTEN 0      4096         0.0.0.0:8080       0.0.0.0:*    users:(("docker-proxy",pid=9,fd=4))
LISTEN 0      128             [::]:22            [::]:*
LISTEN 0      511                *:3000             *:*
LISTEN 0      511         10.0.4.2:6379       0.0.0.0:*
@services
cron.service      loaded active running Regular background program processing daemon
backup.service    loaded failed failed  Nightly backup
postgresql@16-main.service loaded active running PostgreSQL Cluster 16-main
@disks
Filesystem     1024-blocks     Used Available Capacity Mounted on
tmpfs               800000     1000    799000       1% /run
/dev/vda1         80000000 60000000  15000000      80% /
/dev/vda15          106858     6186    100673       6% /boot/efi
/dev/loop0           65536    65536         0     100% /snap/core20/1
/dev/vdb1        100000000 10000000  90000000      10% /mnt/my data
/dev/vdb1        100000000 10000000  90000000      10% /srv/again
overlay           80000000 60000000  15000000      80% /var/lib/docker/overlay2/x/merged
@containers
web|Up 3 days (healthy)|0.0.0.0:8080->80/tcp, [::]:8080->80/tcp, 9000/tcp
jobs|Restarting (1) 4 seconds ago|
@containers-read
@end
"#;

    #[test]
    fn reads_a_linux_server() {
        let s = snapshot(UBUNTU).unwrap();
        assert_eq!((s.system.as_str(), s.cores), ("Linux", Some(4)));
        assert_eq!(s.load, Some(0.42));
        assert_eq!(s.uptime.unwrap().as_secs(), 1_050_000);
        assert_eq!(
            s.memory,
            Some(Usage {
                used: 3_000_000 * 1024,
                total: 8_000_000 * 1024
            })
        );
        let disks: Vec<_> = s
            .disks
            .iter()
            .map(|d| (d.mount.as_str(), d.usage.share()))
            .collect();
        assert_eq!(disks, [("/", 0.8), ("/mnt/my data", 0.1)]);
        let services = s.services.unwrap();
        assert_eq!(services[0].name, "backup");
        assert!(services[0].failed && !services[1].failed);
        assert_eq!(services[2].about, "PostgreSQL Cluster 16-main");
        let containers = s.containers.unwrap();
        assert_eq!(containers[0].ports, [8080]);
        assert!(!containers[0].is_in_trouble() && containers[1].is_in_trouble());
    }

    #[test]
    fn ports_say_who_holds_them_and_how_to_reach_them() {
        let ports = snapshot(UBUNTU).unwrap().ports.unwrap();
        let read: Vec<_> = ports
            .iter()
            .map(|p| (p.number, p.host(), p.is_public(), p.holder.as_deref()))
            .collect();
        assert_eq!(
            read,
            [
                (22, "localhost", true, None),
                (53, "127.0.0.53", false, None),
                (3000, "localhost", true, None),
                (5432, "localhost", false, Some("postgres")),
                (6379, "10.0.4.2", false, None),
                (8080, "localhost", true, Some("web")),
            ]
        );
    }

    #[test]
    fn netstat_does_where_there_is_no_ss() {
        let said = "@system\nLinux\n@ports\n\
            Active Internet connections (only servers)\n\
            Proto Recv-Q Send-Q Local Address  Foreign Address State  PID/Program name\n\
            tcp   0      0      0.0.0.0:80     0.0.0.0:*       LISTEN 7/nginx: master pro\n\
            tcp   0      0      :::22          :::*            LISTEN -\n@end\n";
        let ports = snapshot(said).unwrap().ports.unwrap();
        assert_eq!(ports[0].number, 22);
        assert!(ports[0].is_public());
        assert_eq!(ports[1].holder.as_deref(), Some("nginx"));
    }

    #[test]
    fn what_a_server_does_not_say_stays_unknown() {
        let said = "@system\nDarwin\n@cpu\n@ports\n@services\n@containers\n@end\n";
        let s = snapshot(said).unwrap();
        assert_eq!(s.system, "Darwin");
        assert_eq!((s.memory, s.cores, s.ticks), (None, None, None));
        assert_eq!((s.ports, s.services, s.containers), (None, None, None));
        assert_eq!(snapshot("This account is currently not available.\n"), None);
        // Docker answered: it just runs nothing.
        let none = "@system\nLinux\n@containers\n@containers-read\n";
        assert_eq!(snapshot(none).unwrap().containers, Some(Vec::new()));
    }

    #[test]
    fn the_processor_is_busy_between_two_looks() {
        let of = |line| ticks(line).unwrap();
        let old = of("cpu  1000 0 500 8000 500 0 0 0 0 0");
        let new = of("cpu  1030 0 520 8140 510 0 0 0 0 0");
        assert_eq!(new.busy_since(old), Some(0.25));
        assert_eq!(old.busy_since(old), None);
        // The server started again in between.
        assert_eq!(old.busy_since(new), None);
    }

    #[test]
    fn published_ports() {
        assert_eq!(
            published("0.0.0.0:3000-3002->3000-3002/tcp, 0.0.0.0:53->53/udp, 5432/tcp"),
            [3000, 3001, 3002]
        );
        assert!(published("").is_empty());
    }
}
