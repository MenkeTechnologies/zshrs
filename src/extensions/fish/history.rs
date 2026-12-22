//! `history search` as fish prints it (src/history/history.rs `search`).

use crate::ported::hist::{addhistnum, curhist, gethistent, hist_ring};
use crate::ported::zsh_h::{GETHIST_UPWARD, HIST_FOREIGN};
use std::io::Write;
use std::sync::atomic::Ordering;

/// `__fish_history_search MODE FLAGS MAX FORMAT TERM…`, newest first.
///
/// MODE is `exact`, `prefix` or `contains`. FLAGS are letters: `C` case-sensitive, `R`
/// oldest first, `z` NUL after each command, `t` FORMAT (strftime) before it, `c` in colour.
/// MAX is empty for all of them.
pub fn run(args: &[String]) -> i32 {
    let [mode, flags, max, format, terms @ ..] = args else { return 2 };
    let flag = |c: char| flags.contains(c);
    let items = items();
    let mut found: Vec<&(String, i64)> = Vec::new();
    if terms.is_empty() {
        found.extend(&items);
    }
    for term in terms {
        if term.is_empty() {
            eprint!("Searching for the empty string isn't allowed");
            return 1;
        }
        let fold = |s: &str| if flag('C') { s.to_string() } else { s.to_lowercase() };
        let term = fold(term);
        found.extend(items.iter().filter(|(text, _)| matches(mode, &term, &fold(text))));
    }
    // (a negative count is a huge one to fish)
    if let Ok(max) = max.parse::<usize>() {
        found.truncate(max);
    }
    if flag('R') {
        found.reverse();
    }
    let mut out = std::io::stdout().lock();
    for (text, time) in found {
        let stamp = if flag('t') { strftime(format, *time) } else { String::new() };
        let text = if flag('c') { super::highlight::colorize(text) } else { text.clone() };
        if write!(out, "{stamp}{text}{}", if flag('z') { '\0' } else { '\n' }).is_err() {
            break;
        }
    }
    let _ = out.flush();
    0
}

/// The commands and their times, newest first, each only where it was last used. Those
/// `history append` recorded in a shell with no history list of its own come first.
fn items() -> Vec<(String, i64)> {
    crate::history_lazy::page_older_until(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let appended = crate::ported::params::getaparam("__fish_hist_app").unwrap_or_default();
    let mut items: Vec<(String, i64)> = appended.into_iter().rev().map(|c| (c, now)).collect();
    // (the command being run is not listed, as in `$history`)
    let newest = addhistnum(curhist.load(Ordering::SeqCst), -1, HIST_FOREIGN as i32);
    if let Some(start) = gethistent(newest, GETHIST_UPWARD) {
        let ring = hist_ring.lock().unwrap();
        items.extend(ring.iter().skip_while(|h| h.histnum > start).map(|h| (h.node.nam.clone(), h.stim)));
    }
    let mut seen = std::collections::HashSet::new();
    items.retain(|(text, _)| seen.insert(text.clone()));
    items
}

/// `HistoryItem::matches_search`: the prefix and contains searches take `*` wildcards.
fn matches(mode: &str, term: &str, text: &str) -> bool {
    if mode == "exact" {
        return term == text;
    }
    let mut parts = vec![String::new()];
    let mut chars = term.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if matches!(chars.peek(), Some('*' | '\\')) => parts.last_mut().unwrap().extend(chars.next()),
            '*' => parts.push(String::new()),
            c => parts.last_mut().unwrap().push(c),
        }
    }
    let mut rest = text;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 && mode == "prefix" {
            match rest.strip_prefix(part.as_str()) {
                Some(r) => rest = r,
                None => return false,
            }
        } else {
            match rest.find(part.as_str()) {
                Some(at) => rest = &rest[at + part.len()..],
                None => return false,
            }
        }
    }
    true
}

/// `time` in the local time zone; nothing when it takes over 100 bytes, as in fish.
fn strftime(format: &str, time: i64) -> String {
    let Ok(format) = std::ffi::CString::new(format) else { return String::new() };
    let mut buf = [0_u8; 100];
    // SAFETY: `tm` is filled by localtime_r before use, and strftime writes at most the
    // buffer's length.
    let len = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let time = time as libc::time_t;
        if libc::localtime_r(&time, &mut tm).is_null() {
            return String::new();
        }
        libc::strftime(buf.as_mut_ptr().cast(), buf.len(), format.as_ptr(), &tm)
    };
    String::from_utf8_lossy(&buf[..len]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn searches_match_as_fish_does() {
        assert!(matches("contains", "b*d", "abcde"));
        assert!(!matches("contains", "d*b", "abcde"));
        assert!(matches("prefix", "a*e", "abcdef"));
        assert!(!matches("prefix", "b", "abc"));
        assert!(matches("contains", r"a\*b", "xa*by"));
        assert!(!matches("contains", r"a\*b", "xa-by"));
        assert!(!matches("exact", "a*", "ab"));
    }
}
