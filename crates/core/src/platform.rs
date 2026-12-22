//! What the process needs from macOS itself.

use std::io;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Mutex, PoisonError};

use objc2_foundation::NSBundle;

/// Held while a child process is being started; see [`spawn`].
static SPAWNING: Mutex<()> = Mutex::new(());

/// Starts a child process. Every child of Zish starts here, not with
/// `Command::spawn` or `Command::output`: until it has become the new program,
/// a child holds a copy of every open file, close-on-exec ones included. A
/// listener closed in that moment (about 1 ms, more on a busy Mac) keeps its
/// port, and a tunnel that restarts would find it in use.
/// [`wait_for_spawns`] is the other half.
pub(crate) fn spawn(command: &mut Command) -> io::Result<Child> {
    let _spawning = SPAWNING.lock().unwrap_or_else(PoisonError::into_inner);
    // Returns once the child runs the new program, its copies closed.
    command.spawn()
}

/// `Command::output`, through [`spawn`].
pub(crate) fn output(command: &mut Command) -> io::Result<Output> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    spawn(command)?.wait_with_output()
}

/// Returns once no child started before this call holds copies of our files:
/// what we closed by now is really closed. Later children never had them.
pub(crate) fn wait_for_spawns() {
    drop(SPAWNING.lock().unwrap_or_else(PoisonError::into_inner));
}

/// Whether this is the app from its bundle, not a bare binary (`cargo app`).
/// Login items and notifications exist only for a bundle; asking macOS for
/// them without one throws.
pub fn is_bundled() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

/// Raises the soft open-file limit as far as the hard limit (and macOS's
/// `OPEN_MAX`) allow. A GUI app starts with a soft limit of 256, which a
/// browser behind a SOCKS tunnel can use up. Failure is harmless: the old
/// limit stays.
pub(crate) fn raise_open_file_limit() {
    const MACOS_OPEN_MAX: libc::rlim_t = 10_240;
    // SAFETY: getrlimit/setrlimit only read and write the struct passed.
    unsafe {
        let mut lim = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) != 0 {
            return;
        }
        let want = lim.rlim_max.min(MACOS_OPEN_MAX);
        if lim.rlim_cur < want {
            lim.rlim_cur = want;
            let _ = libc::setrlimit(libc::RLIMIT_NOFILE, &lim);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Without the wait, about one bind in ten fails here.
    #[test]
    fn a_closed_listener_frees_its_port_while_children_start() {
        let done = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    assert!(output(&mut Command::new("/usr/bin/true")).is_ok());
                }
            });
            let busy = (0..300)
                .filter(|_| {
                    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
                    let addr = listener.local_addr().unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(1));
                    drop(listener);
                    wait_for_spawns();
                    TcpListener::bind(addr).is_err()
                })
                .count();
            done.store(true, Ordering::Relaxed);
            assert_eq!(busy, 0, "ports still held after closing");
        });
    }

    #[test]
    fn raises_the_open_file_limit() {
        raise_open_file_limit();
        let mut lim = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: as in raise_open_file_limit.
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) }, 0);
        assert!(lim.rlim_cur >= 256.min(lim.rlim_max));
    }
}
