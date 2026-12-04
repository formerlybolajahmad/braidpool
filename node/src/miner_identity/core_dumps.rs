use std::io;

/// Stop this process from writing core dumps, so a crash does not copy the miner secret to disk.
///
/// On Unix this sets the `RLIMIT_CORE` soft and hard limits to 0, which cannot be raised again
/// for the life of the process. On Linux it also marks the process non-dumpable
/// (`PR_SET_DUMPABLE`), which additionally stops other processes running as the same user from
/// attaching a debugger or reading `/proc/<pid>/mem`. On other platforms it does nothing.
///
/// # Errors
/// Returns the operating system error if either call fails.
#[cfg(unix)]
pub fn disable_core_dumps() -> io::Result<()> {
    let limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `limit` is a fully initialised `rlimit` that lives for the duration of the call,
    // and `setrlimit` only reads through the pointer.
    if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &limit) } != 0 {
        return Err(io::Error::last_os_error());
    }
    #[cfg(target_os = "linux")]
    {
        // `prctl` is variadic and the kernel reads every argument as an `unsigned long`, so each
        // one is passed at that width; a narrower integer could leave its upper bits undefined.
        let (dumpable, unused): (libc::c_ulong, libc::c_ulong) = (0, 0);
        // SAFETY: PR_SET_DUMPABLE takes plain integers and dereferences no pointers.
        if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, dumpable, unused, unused, unused) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Does nothing on platforms without Unix core dump limits.
///
/// # Errors
/// Never fails.
#[cfg(not(unix))]
pub fn disable_core_dumps() -> io::Result<()> {
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn core_dump_limit_is_zero_afterwards() {
        disable_core_dumps().unwrap();
        let mut limit = libc::rlimit {
            rlim_cur: 1,
            rlim_max: 1,
        };
        // SAFETY: `limit` is a valid, writable `rlimit` for the duration of the call.
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_CORE, &mut limit) }, 0);
        assert_eq!((limit.rlim_cur, limit.rlim_max), (0, 0));
        // Calling it again is harmless.
        disable_core_dumps().unwrap();
    }
}
