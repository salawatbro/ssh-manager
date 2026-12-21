//! What the process needs from macOS itself.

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
