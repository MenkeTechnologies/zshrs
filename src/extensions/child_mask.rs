//! `child_block()` / `child_unblock()` around a pipeline without the two
//! `sigprocmask` calls, when no child exists to send SIGCHLD.
//!
//! !!! WARNING: RUST-ONLY HELPER — NO C COUNTERPART !!!
//!
//! C blocks SIGCHLD for the length of every `execpline` (c:Src/exec.c:1748,
//! 2017), so each builtin or function call costs two system calls. They only
//! matter once a child exists. [`enter`] therefore sets a thread-local flag
//! instead and the kernel's behaviour is reproduced here:
//!
//! * a SIGCHLD that arrives meanwhile is kept as one pending bit
//!   ([`defer_sigchld`], called first by `zhandler`) and delivered by
//!   [`leave`], where the kernel would have delivered it;
//! * [`make_real`] turns the flag into a kernel mask, handing a pending bit
//!   back to the kernel. It runs before every fork and external spawn, in
//!   `child_block` and in `signal_suspend`, so the waits keep C's
//!   block-check-suspend sequence and no system call made while a child runs
//!   sees an EINTR that the block used to prevent;
//! * while children exist, [`enter`] blocks for real.
//!
//! The cells are const-initialised and have no destructor: the signal handler
//! reads them on the thread it interrupted without allocating.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};

thread_local! {
    /// SIGCHLD is blocked by flag only.
    static DEFERRED: Cell<bool> = const { Cell::new(false) };
    /// A SIGCHLD arrived while `DEFERRED` was set.
    static PENDING: Cell<bool> = const { Cell::new(false) };
    /// SIGCHLD is in this thread's kernel mask (kept by `signal_block`,
    /// `signal_unblock` and `signal_setmask`).
    static KERNEL_BLOCKED: Cell<bool> = const { Cell::new(false) };
}

/// Pipelines left to run before asking the kernel for children again.
/// `NO_CHILDREN` means the last answer was "none" and nothing forked since.
static PROBE_IN: AtomicU32 = AtomicU32::new(0);
const NO_CHILDREN: u32 = u32::MAX;
/// A long-lived background job would otherwise cost a probe per pipeline.
const PROBE_INTERVAL: u32 = 32;

/// Record whether SIGCHLD is in the kernel mask.
#[inline]
pub fn note_kernel_mask(blocked: bool) {
    KERNEL_BLOCKED.with(|c| c.set(blocked));
}

/// Does this process have no children, running or unreaped?
fn childless() -> bool {
    match PROBE_IN.load(Ordering::Relaxed) {
        NO_CHILDREN => return true,
        0 => {}
        n => {
            PROBE_IN.store(n - 1, Ordering::Relaxed);
            return false;
        }
    }
    let none = unsafe {
        let mut info: libc::siginfo_t = std::mem::zeroed();
        libc::waitid(libc::P_ALL, 0, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) == -1
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ECHILD)
    };
    PROBE_IN.store(if none { NO_CHILDREN } else { PROBE_INTERVAL }, Ordering::Relaxed);
    none
}

/// `child_block()` at the start of a pipeline (c:Src/exec.c:1748).
pub fn enter() {
    if DEFERRED.with(|c| c.get()) || KERNEL_BLOCKED.with(|c| c.get()) {
        return;
    }
    if childless() {
        DEFERRED.with(|c| c.set(true));
    } else {
        crate::ported::signals_h::child_block();
    }
}

/// `child_unblock()` at the end of a pipeline (c:Src/exec.c:2017).
pub fn leave() {
    DEFERRED.with(|c| c.set(false));
    if KERNEL_BLOCKED.with(|c| c.get()) {
        crate::ported::signals_h::child_unblock();
    }
    if PENDING.with(|c| c.replace(false)) {
        crate::ported::signals::zhandler(libc::SIGCHLD);
    }
}

/// Called by `zhandler` before anything else: true when the signal is held
/// back, as a blocked one would be.
#[inline]
pub fn defer_sigchld() -> bool {
    let deferred = DEFERRED.with(|c| c.get());
    if deferred {
        PENDING.with(|c| c.set(true));
    }
    deferred
}

/// Replace a flag-only block with the kernel's.
pub fn make_real() {
    if !DEFERRED.with(|c| c.get()) {
        return;
    }
    let mask = crate::ported::signals::signal_mask(libc::SIGCHLD);
    let _ = crate::ported::signals::signal_block(&mask);
    DEFERRED.with(|c| c.set(false));
    if PENDING.with(|c| c.replace(false)) {
        unsafe { libc::pthread_kill(libc::pthread_self(), libc::SIGCHLD) };
    }
}

/// A child is about to be created.
pub fn before_fork() {
    PROBE_IN.store(0, Ordering::Relaxed);
    make_real();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kernel_blocks_sigchld() -> bool {
        unsafe {
            let mut cur: libc::sigset_t = std::mem::zeroed();
            libc::pthread_sigmask(libc::SIG_BLOCK, std::ptr::null(), &mut cur);
            libc::sigismember(&cur, libc::SIGCHLD) == 1
        }
    }

    /// Installs the shell's SIGCHLD handler for one test. Left installed, it
    /// would reap the children of every test that runs later in the process.
    struct HandlerInstalled(libc::sigaction);
    impl HandlerInstalled {
        fn new() -> Self {
            let mut old: libc::sigaction = unsafe { std::mem::zeroed() };
            unsafe { libc::sigaction(libc::SIGCHLD, std::ptr::null(), &mut old) };
            crate::ported::signals::install_handler(libc::SIGCHLD);
            Self(old)
        }
    }
    impl Drop for HandlerInstalled {
        fn drop(&mut self) {
            unsafe { libc::sigaction(libc::SIGCHLD, &self.0, std::ptr::null_mut()) };
        }
    }

    /// A SIGCHLD held back by the flag must still be pending after the switch
    /// to the kernel mask; losing it would hang `signal_suspend`.
    #[test]
    fn make_real_hands_a_deferred_sigchld_to_the_kernel() {
        let _g = crate::test_util::global_state_lock();
        // With the default disposition the kernel discards SIGCHLD instead of
        // keeping it pending; the shell always has the handler installed.
        let _h = HandlerInstalled::new();
        std::thread::spawn(|| {
            crate::ported::signals_h::child_unblock();
            DEFERRED.with(|c| c.set(true));
            assert!(defer_sigchld());
            assert!(!kernel_blocks_sigchld());
            make_real();
            assert!(kernel_blocks_sigchld());
            assert!(!defer_sigchld(), "the kernel mask has taken over");
            let pending = unsafe {
                let mut set: libc::sigset_t = std::mem::zeroed();
                libc::sigpending(&mut set);
                libc::sigismember(&set, libc::SIGCHLD) == 1
            };
            assert!(pending, "the deferred SIGCHLD was lost");
            // Consume it so it is not delivered when the mask is lifted.
            unsafe {
                let set = crate::ported::signals::signal_mask(libc::SIGCHLD);
                let mut sig = 0;
                libc::sigwait(&set, &mut sig);
            }
            leave();
            assert!(!kernel_blocks_sigchld());
        })
        .join()
        .unwrap();
    }

    /// A block the kernel already holds is lifted by `leave`, as
    /// `child_unblock` at the end of `execpline` lifts it.
    #[test]
    fn leave_lifts_a_kernel_block_taken_inside_the_pipeline() {
        let _g = crate::test_util::global_state_lock();
        std::thread::spawn(|| {
            crate::ported::signals_h::child_unblock();
            DEFERRED.with(|c| c.set(true));
            crate::ported::signals_h::child_block();
            assert!(kernel_blocks_sigchld());
            leave();
            assert!(!kernel_blocks_sigchld());
        })
        .join()
        .unwrap();
    }
}
