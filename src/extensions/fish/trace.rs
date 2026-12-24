//! `$fish_trace` (fish's src/trace.rs): each command written to standard error as it is about
//! to run, its words expanded, after one `-` for each level it is deep.
//!
//! Only code translated once the name `fish_trace` has been seen, in a script or in the
//! environment, carries the calls: a shell that never traces pays nothing.

use std::cell::Cell;
use std::sync::OnceLock;

/// Between two processes of a pipeline in `__fish_trace -p`.
pub(super) const NEXT: &str = "\u{1e}|";
/// The process is a block.
pub(super) const BLOCK: &str = "\u{1e}{";
/// The process is a program, whatever else has its name (`command NAME`).
pub(super) const PROGRAM: &str = "\u{1e}!";

thread_local! {
    static NAMED: Cell<bool> = const { Cell::new(false) };
    static ASSIGNED: Cell<bool> = const { Cell::new(false) };
}

/// The standard error the shell started with: a redirected block does not take the trace.
static STDERR: OnceLock<i32> = OnceLock::new();

/// Note a source that names the variable.
pub(super) fn note(src: &str) {
    if src.contains("fish_trace") || std::env::var_os("fish_trace").is_some_and(|v| !v.is_empty()) {
        NAMED.with(|n| n.set(true));
        STDERR.get_or_init(|| unsafe { libc::fcntl(2, libc::F_DUPFD_CLOEXEC, 20) });
    }
}

pub(super) fn wanted() -> bool {
    NAMED.with(Cell::get)
}

fn on() -> bool {
    // (`fish_trace=1 cmd`: what was so before the assignment)
    let kept = |set: bool| if set { Some(super::report::var("__fish_to") == "1") } else { None };
    kept(ASSIGNED.with(Cell::take)).unwrap_or_else(is_set)
}

fn is_set() -> bool {
    let set = |name| crate::ported::params::getaparam(name).map_or_else(|| !super::report::var(name).is_empty(), |v| v.iter().any(|e| !e.is_empty()));
    super::report::var("__fish_tn").is_empty() && (set("fish_trace") || set("__fx_fish_trace"))
}

fn line(level: usize, words: &[String]) -> String {
    let mut out = "-".repeat(level) + ">";
    for w in words {
        out.push(' ');
        out.push_str(&super::complete::escape(w));
    }
    out.push('\n');
    out
}

/// The lines of a pipeline: in order, but the last process that is no program comes after the
/// others when it writes to one (`get_deferred_process`, src/exec.rs).
fn pipeline(level: usize, words: &[String]) -> String {
    let mut stages: Vec<(bool, String)> = words
        .split(|w| w == NEXT)
        .map(|stage| match stage {
            [mark] if mark == BLOCK => (true, line(level, &[])),
            [mark, words @ ..] if mark == PROGRAM => (false, line(level, words)),
            words => (words.first().is_some_and(|name| runs_here(name)), line(level, words)),
        })
        .collect();
    if let Some(at) = stages.iter().rposition(|(here, _)| *here).filter(|at| at + 1 < stages.len()) {
        let deferred = stages.remove(at);
        stages.push(deferred);
    }
    stages.into_iter().map(|(_, text)| text).collect()
}

/// A builtin or a function.
fn runs_here(name: &str) -> bool {
    super::complete::FISH_BUILTINS.iter().any(|(b, _)| *b == name) || crate::ported::utils::getshfunc(name).is_some()
}

/// `__fish_trace -o` keeps whether tracing is on, for the `__fish_trace DEPTH -a WORD…` of a
/// command with `NAME=value` in front, whose own line is one level less deep.
///
/// `__fish_trace [-p] DEPTH WORD…`: DEPTH counts from the function or file around it, which is
/// `__fish_td` deep. What the words call starts from `__fish_tl`. `$?` and `$pipestatus` stay.
fn run(argv: &[String]) -> i32 {
    if argv.get(1).is_some_and(|a| a == "-o") {
        crate::ported::params::setsparam("__fish_to", if is_set() { "1" } else { "" });
        return super::builtins::keep_statuses();
    }
    let (piped, args) = match &argv[1..] {
        [flag, rest @ ..] if flag == "-p" => (true, rest),
        rest => (false, rest),
    };
    let Some((depth, words)) = args.split_first() else { return 0 };
    let number = |s: &str| s.trim().parse::<usize>().unwrap_or(0);
    let level = number(depth) + number(&super::report::var("__fish_td"));
    crate::ported::params::setsparam("__fish_tl", &level.to_string());
    let assigned = words.first().is_some_and(|w| w == "-a") && !piped;
    ASSIGNED.with(|a| a.set(assigned));
    let (level, words) = if assigned { (level.saturating_sub(1), &words[1..]) } else { (level, words) };
    // (a line without words is a block's)
    let words = if words.first().is_some_and(|w| w == BLOCK) && !piped { &[] } else { words };
    if on() {
        let text = if piped { pipeline(level, words) } else { line(level, words) };
        let fd = STDERR.get().copied().filter(|fd| *fd >= 0).unwrap_or(2);
        let _ = crate::ported::utils::write_loop(fd, text.as_bytes());
    }
    super::builtins::keep_statuses()
}

pub(super) fn register_all() {
    crate::native_cmds::register("__fish_trace", |argv| run(argv));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_builtin_that_feeds_a_program_comes_last() {
        let words: Vec<String> = ["echo", "a b", NEXT, PROGRAM, "cat", NEXT, PROGRAM, "wc", "-l"].map(String::from).into();
        assert_eq!(pipeline(1, &words), "-> cat\n-> wc -l\n-> echo 'a b'\n");
        // the last process is a block: nothing is put off
        let words: Vec<String> = ["echo", NEXT, BLOCK].map(String::from).into();
        assert_eq!(pipeline(0, &words), "> echo\n>\n");
    }
}
