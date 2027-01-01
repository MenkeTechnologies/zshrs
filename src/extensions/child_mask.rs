//! Which `child_block()` / `child_unblock()` calls of a pipeline reach the kernel.
//!
//! !!! WARNING: RUST-ONLY HELPER — NO C COUNTERPART !!!
//!
//! C brackets every `execpline` with two `sigprocmask` calls (c:Src/exec.c:1748,
//! 2017). Most of them change nothing: an inner pipeline's unblock has already
//! lifted the outer one's block. This module remembers whether SIGCHLD is in the
//! calling thread's mask and makes only the calls that change it. The mask the
//! kernel holds is the same as with every call made.
//!
//! [`is_light`] names the exception: a statement that runs like C's
//! `execsimple` (c:Src/exec.c:1236), which takes no block at all.

use crate::extensions::zsh_ast::{ZshCommand, ZshPipe};
use crate::ported::signals_h::{child_block, child_unblock};
use crate::ported::zsh_h::{
    Hat, Inang, Inbrack, Inpar, Inparmath, Outang, OutangProc, Pound, Qtick, Quest, Star, Tick,
};
use std::cell::Cell;

thread_local! {
    /// Is SIGCHLD in this thread's mask? `None` until the shell first sets it:
    /// a new thread inherits whatever its creator had. Const-initialised, as
    /// the signal handler changes the mask too.
    static BLOCKED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Record a mask change. Called by `signal_block`, `signal_unblock` and
/// `signal_setmask`.
#[inline]
pub fn note(blocked: bool) {
    BLOCKED.with(|c| c.set(Some(blocked)));
}

/// `child_block()` at the start of a pipeline (c:Src/exec.c:1748).
#[inline]
pub fn enter() {
    if BLOCKED.with(|c| c.get()) != Some(true) {
        child_block();
    }
}

/// `child_unblock()` at the end of a pipeline (c:Src/exec.c:2017).
#[inline]
pub fn leave() {
    if BLOCKED.with(|c| c.get()) != Some(false) {
        child_unblock();
    }
}

/// Holds SIGCHLD while an external command is started and waited for, when the
/// statement running it took no block: `disable true; true` is light by its
/// text and still spawns a child.
pub struct Held(bool);

impl Held {
    /// Block SIGCHLD unless it already is.
    pub fn new() -> Self {
        let ours = BLOCKED.with(|c| c.get()) == Some(false);
        if ours {
            child_block();
        }
        Self(ours)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if self.0 {
            child_unblock();
        }
    }
}

/// Can `pipe` run without a block? Only a lone `:`, `true`, `false`, `[` or
/// `test` with no assignment, redirection, substitution or pattern: it creates
/// no job, child or thread and makes no call that SIGCHLD could interrupt.
pub fn is_light(pipe: &ZshPipe) -> bool {
    const EXPANDS: [char; 12] = [
        Tick, Qtick, Inpar, Inparmath, Inang, Outang, OutangProc, Star, Quest, Inbrack, Pound, Hat,
    ];
    let ZshCommand::Simple(simple) = &pipe.cmd else {
        return false;
    };
    let Some((name, args)) = simple.words.split_first() else {
        return false;
    };
    pipe.next.is_none()
        && simple.assigns.is_empty()
        && simple.redirs.is_empty()
        && matches!(crate::ported::lex::untokenize(name).as_str(), ":" | "true" | "false" | "[" | "test")
        && !args.iter().any(|w| w.contains(EXPANDS) || w.contains(['`', '(']))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kernel_blocks() -> bool {
        unsafe {
            let mut cur: libc::sigset_t = std::mem::zeroed();
            libc::pthread_sigmask(libc::SIG_BLOCK, std::ptr::null(), &mut cur);
            libc::sigismember(&cur, libc::SIGCHLD) == 1
        }
    }

    /// Nested pipelines, an external inside a light statement and a mask set by
    /// other shell code must leave the kernel's mask where C leaves it.
    #[test]
    fn the_kernel_mask_follows_every_transition() {
        std::thread::spawn(|| {
            enter();
            assert!(kernel_blocks());
            enter();
            leave();
            assert!(!kernel_blocks(), "an inner unblock lifts the outer block, as in C");
            leave();
            assert!(!kernel_blocks());
            {
                let _held = Held::new();
                assert!(kernel_blocks());
                let _inner = Held::new();
                drop(_inner);
                assert!(kernel_blocks(), "only the guard that blocked may unblock");
            }
            assert!(!kernel_blocks());
            let old = crate::ported::signals::signal_block(&crate::ported::signals::signal_mask(libc::SIGCHLD));
            leave();
            assert!(!kernel_blocks(), "a block taken elsewhere is seen");
            enter();
            crate::ported::signals::signal_setmask(&old);
            enter();
            assert!(kernel_blocks(), "signal_setmask is seen");
        })
        .join()
        .unwrap();
    }

    /// A thread started inside a pipeline inherits a block it has not recorded.
    #[test]
    fn an_inherited_block_is_lifted() {
        std::thread::spawn(|| {
            enter();
            std::thread::spawn(|| {
                assert!(kernel_blocks());
                leave();
                assert!(!kernel_blocks());
            })
            .join()
            .unwrap();
        })
        .join()
        .unwrap();
    }
}
