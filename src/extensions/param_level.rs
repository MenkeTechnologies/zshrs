//! Upper bound on the `level` of every node in `paramtab`.
//!
//! !!! WARNING: RUST-ONLY HELPER — NO C COUNTERPART !!!
//!
//! `endparamscope` walks the whole parameter table on each function return
//! (c:Src/params.c:5869). While this bound is not above the level being
//! returned to, the walk cannot find anything and is skipped.

use std::sync::atomic::{AtomicI32, Ordering};

static BOUND: AtomicI32 = AtomicI32::new(0);

/// Returns `level` unchanged after raising the bound to it. Every assignment
/// to `param.level` that can exceed 0 goes through here; the debug assertion
/// in `endparamscope` catches one that does not.
#[inline]
pub fn note(level: i32) -> i32 {
    BOUND.fetch_max(level, Ordering::Relaxed);
    level
}

/// May a parameter above `level` exist?
#[inline]
pub fn may_exceed(level: i32) -> bool {
    BOUND.load(Ordering::Relaxed) > level
}

/// A walk found no parameter above `level`.
pub fn lower_to(level: i32) {
    BOUND.store(level, Ordering::Relaxed);
}
