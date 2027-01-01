//! Direct read and write of an ordinary scalar parameter.
//!
//! !!! RUST-ONLY HELPER — NO C COUNTERPART !!!
//!
//! C resolves `$x` and `x=v` with one hash lookup that yields a `Param`; the
//! node's flags and `gsu` then say whether anything special applies. The ported
//! accessors answer the same questions with separate table lookups by name, so
//! a plain `x` paid for every one of them. These two functions look the node up
//! once and act only when it can have no special behaviour. Any other case
//! returns "not handled" and the caller runs the full ported path, which stays
//! the single place where special parameters are implemented.

use crate::ported::params::paramtab;
use crate::ported::zsh_h::{isset, param, ALLEXPORT, AUTONAMEDIRS, EXECOPT, PM_LOCAL, WARNNESTEDVAR};

/// Lowercase names the ported accessors answer by NAME, whatever the node's
/// flags say, and which are in none of the module parameter tables.
const ANSWERED_BY_NAME: &[&str] = &["argv", "epochtime", "histchars", "pipestatus", "prompt", "status"];

/// Could `name` be an ordinary user parameter? Every parameter the shell
/// treats by name is either free of lowercase letters or in one of the tables
/// checked here. A user's `MAX=1` is refused as well: it only loses the
/// shortcut.
fn may_be_plain(name: &str) -> bool {
    use crate::ported::modules::parameter::{PARTAB, PARTAB_ARRAY};
    static RESERVED: std::sync::LazyLock<crate::fast_hash::FastMap<&'static str, ()>> =
        std::sync::LazyLock::new(|| {
            PARTAB
                .iter()
                .map(|e| e.name)
                .chain(PARTAB_ARRAY.iter().map(|e| e.name))
                .chain(crate::vm_helper::AUTOLOAD_PARAMS.iter().map(|(p, _)| *p))
                .chain(ANSWERED_BY_NAME.iter().copied())
                .map(|n| (n, ()))
                .collect()
        });
    name.bytes().any(|b| b.is_ascii_lowercase())
        && !crate::dash_mode::bash_mode()
        && !crate::dash_mode::posix_faithful()
        && !RESERVED.contains_key(name)
}

/// A set scalar with no attribute, hook, padding, tie or environment entry.
/// `private` parameters carry `PM_HIDE | PM_SPECIAL`, namerefs `PM_NAMEREF`,
/// autoload stubs `PM_AUTOLOAD`: every one of them fails the flags test.
fn is_plain(pm: &param) -> bool {
    pm.node.flags as u32 & !PM_LOCAL == 0 && pm.gsu_s.is_none() && pm.env.is_none() && pm.u_arr.is_none()
}

/// The value of `name` when it is a plain, non-empty scalar.
pub fn read(name: &str) -> Option<String> {
    if !may_be_plain(name) {
        return None;
    }
    let tab = paramtab().read().ok()?;
    let pm = tab.get(name).filter(|pm| is_plain(pm))?;
    pm.u_str.as_ref().filter(|s| !s.is_empty()).cloned()
}

/// Store `val` in `name` when it already exists as a plain scalar. `false`
/// means nothing was done.
pub fn store(name: &str, val: &str) -> bool {
    // A trap that ran while the table is locked would block on it.
    crate::ported::signals_h::queue_signals();
    let stored = store_locked(name, val);
    crate::ported::signals_h::unqueue_signals();
    stored
}

fn store_locked(name: &str, val: &str) -> bool {
    if !may_be_plain(name)
        || !isset(EXECOPT)
        || isset(ALLEXPORT)
        || isset(AUTONAMEDIRS)
        || isset(WARNNESTEDVAR)
        || crate::provenance::active()
    {
        return false;
    }
    let Ok(mut tab) = paramtab().write() else {
        return false;
    };
    let Some(slot) = tab
        .get_mut(name)
        .filter(|pm| is_plain(pm))
        .and_then(|pm| pm.u_str.as_mut())
    else {
        return false;
    };
    slot.clear();
    slot.push_str(val);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ported::params::{getsparam, setsparam, unsetparam};
    use crate::ported::zsh_h::{PM_EXPORTED, PM_INTEGER, PM_READONLY, PM_UNSET, PM_UPPER};

    /// Any attribute must send both directions to the full path: a store that
    /// ignored PM_READONLY or PM_UPPER would silently corrupt the parameter.
    #[test]
    fn attributes_disable_the_shortcut() {
        let _g = crate::test_util::global_state_lock();
        setsparam("plain_param_t", "old");
        assert_eq!(read("plain_param_t").as_deref(), Some("old"));
        assert!(store("plain_param_t", "new"));
        assert_eq!(getsparam("plain_param_t").as_deref(), Some("new"));
        for flag in [PM_READONLY, PM_UPPER, PM_INTEGER, PM_UNSET, PM_EXPORTED] {
            paramtab().write().unwrap().get_mut("plain_param_t").unwrap().node.flags = flag as i32;
            assert_eq!(read("plain_param_t"), None, "read with flag {flag:#x}");
            assert!(!store("plain_param_t", "bad"), "store with flag {flag:#x}");
        }
        paramtab().write().unwrap().get_mut("plain_param_t").unwrap().node.flags = 0;
        assert_eq!(getsparam("plain_param_t").as_deref(), Some("new"));
        unsetparam("plain_param_t");
    }

    /// Names the shell answers itself stay on the full path even when a plain
    /// node of that name exists (`local aliases=x`).
    #[test]
    fn reserved_names_are_refused() {
        for n in ["aliases", "functions", "pipestatus", "status", "RANDOM", "_", "1"] {
            assert!(!may_be_plain(n), "{n}");
        }
    }
}
