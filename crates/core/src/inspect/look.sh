# What Zish reads from a server, with what the server already has. It only
# looks: nothing here writes, installs or asks for more rights. `mod.rs` feeds
# it to `sh`, so it must stay plain POSIX sh; `parse.rs` reads the answer.
# In braces, so that nothing runs until all of it has arrived.
{
export LC_ALL=C PATH="$PATH:/usr/sbin:/sbin"
echo '@system'; uname -s
echo '@cpu'; head -n 1 /proc/stat
echo '@cores'; getconf _NPROCESSORS_ONLN
echo '@load'; cat /proc/loadavg
echo '@uptime'; cat /proc/uptime
echo '@memory'; cat /proc/meminfo
echo '@ports'; ss -ltnp || netstat -ltnp
echo '@services'; systemctl list-units --type=service --state=running,failed --no-legend --plain --no-pager
echo '@disks'; df -kPl || df -kP
echo '@containers'
if command -v docker >/dev/null; then set -- docker; else set -- podman; fi
"$1" ps --format '{{.Names}}|{{.Status}}|{{.Ports}}' && echo '@containers-read'
echo '@end'
} </dev/null 2>/dev/null
