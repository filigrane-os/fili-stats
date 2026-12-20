//! The few libc calls outside the kernel interfaces (net, traffic), behind safe functions.
use std::time::Duration;

/// The real user id
pub fn uid() -> u32 {
    // SAFETY: getuid has no precondition and cannot fail
    unsafe { libc::getuid() }
}

/// The broken-down local time of `t` (seconds since 1970)
pub fn local_tm(t: u64) -> libc::tm {
    let tt = libc::time_t::try_from(t).unwrap_or(libc::time_t::MAX);
    // SAFETY: an all-zero tm is a valid value (integers and a null zone pointer); localtime_r only writes into it
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&raw const tt, &raw mut tm);
        tm
    }
}

/// Whole seconds of a clock (`libc::CLOCK_*`)
pub fn clock_s(id: libc::clockid_t) -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: valid pointer to a local timespec
    unsafe { libc::clock_gettime(id, &raw mut ts) };
    u64::try_from(ts.tv_sec).unwrap_or(0)
}

/// A system setting (`libc::_SC_*`), at least 1
pub fn sysconf(name: libc::c_int) -> u64 {
    // SAFETY: sysconf has no precondition
    let v = unsafe { libc::sysconf(name) };
    u64::try_from(v).unwrap_or(0).max(1)
}

/// Sleeps for `d`; a signal ends the sleep early (nanosleep is never restarted, unlike `thread::sleep`)
pub fn sleep_until_signal(d: Duration) {
    let ts = libc::timespec {
        tv_sec: libc::time_t::try_from(d.as_secs()).unwrap_or(libc::time_t::MAX),
        // below 10^9: always fits
        tv_nsec: libc::c_long::from(d.subsec_nanos().cast_signed()),
    };
    // SAFETY: valid timespec; the remainder is not needed
    unsafe { libc::nanosleep(&raw const ts, std::ptr::null_mut()) };
}

/// Sends SIGUSR1 to `pid`
pub fn signal_usr1(pid: u32) {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return };
    // SAFETY: kill has no memory precondition; a stale pid gets an error, ignored
    unsafe { libc::kill(pid, libc::SIGUSR1) };
}

/// Default dispositions for SIGPIPE and SIGCHLD, for the command line
pub fn default_signals() {
    // SAFETY: default dispositions, called first thing in main, before any thread
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        libc::signal(libc::SIGCHLD, libc::SIG_DFL);
    }
}

/// The collector's process: large blocks go back to the system, `on_stop` for TERM/INT/HUP, `on_flush` for USR1, PIPE
/// and CHLD ignored, lowest priority
pub fn collector_process(on_stop: extern "C" fn(libc::c_int), on_flush: extern "C" fn(libc::c_int)) {
    // SAFETY: the handlers only store to atomics (async-signal-safe); nice and mallopt have no precondition
    unsafe {
        // Large blocks (the list of the sockets, every sample) go back to the system: by default glibc raises this limit once
        // one is freed, then keeps them in the heap for good
        libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024);
        for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::signal(s, on_stop as *const () as libc::sighandler_t);
        }
        libc::signal(libc::SIGUSR1, on_flush as *const () as libc::sighandler_t);
        libc::signal(libc::SIGPIPE, libc::SIG_IGN); // a niri socket that closes must not end the collector
        libc::signal(libc::SIGCHLD, libc::SIG_IGN); // `check` is never waited for
        libc::nice(19);
    }
}
