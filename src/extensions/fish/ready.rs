//! Whether every command of a job can be run, found out before any of them starts: fish
//! expands and looks up each process of a job first (`populate_job_from_job_node`,
//! src/parse_execution.rs), so `touch f | nosuch` touches nothing and gives 127 alone.

use super::report::var;
use crate::ported::params::setsparam;

/// Ends the words of one command.
pub(super) const NEXT: &str = "\u{1f}";

/// Words that are no command when they come out of an expansion.
const KEYWORDS: &[&str] = &["!", "and", "begin", "builtin", "command", "else", "exec", "if", "not", "or", "time", "while"];

/// `__fish_ready DECORATION 'LINE COL LEN' WORD… NEXT …`: 0 in `__fish_rd` when all the commands
/// are there; else the first that is not has been reported, and `__fish_rd` is its status.
/// `$?` and `$pipestatus` stay as they are for the job.
fn run(argv: &[String]) -> i32 {
    let kept = super::builtins::keep_statuses();
    let mut failed = 0;
    for item in argv[1..].split(|w| w == NEXT) {
        let [decoration, at, words @ ..] = item else { continue };
        failed = check(decoration, at, words);
        if failed != 0 {
            break;
        }
    }
    setsparam("__fish_rd", &failed.to_string());
    kept
}

fn check(decoration: &str, at: &str, words: &[String]) -> i32 {
    let name = words.first().map_or("", String::as_str);
    let refuse = |why: &str| {
        let mut at = at.split(' ').map(|n| n.parse().unwrap_or(0));
        let (line, col, len) = (at.next().unwrap_or(0), at.next().unwrap_or(0), at.next().unwrap_or(0));
        super::report::located(why, line, col, len, &super::report::source_line(line));
        setsparam("__fish_xerr", "123");
        123
    };
    if name.is_empty() {
        return refuse("The expanded command was empty.");
    }
    if KEYWORDS.contains(&name) {
        return refuse("The expanded command is a keyword.");
    }
    let program_only = matches!(decoration, "command" | "exec");
    if decoration == "builtin" || !program_only && is_here(name) {
        return 0;
    }
    if name.contains('/') {
        use std::os::unix::fs::PermissionsExt;
        match std::fs::metadata(name) {
            // (a directory is a `cd` or an error of its own)
            Ok(m) if m.is_dir() || m.permissions().mode() & 0o111 != 0 => return 0,
            Err(e) if e.raw_os_error() == Some(libc::ENOENT) => {}
            other => {
                setsparam("__fish_at", at);
                let errno = other.err().and_then(|e| e.raw_os_error()).unwrap_or(libc::EACCES);
                return super::report::not_executable(errno, name, &words[1..]);
            }
        }
    } else if in_path(name) {
        return 0;
    }
    setsparam("__fish_at", at);
    setsparam("__fish_rd", "127");
    let autoload = if program_only { "" } else { "1" };
    crate::ported::exec::execstring(&format!("__fish_unready '{autoload}' {}", quoted(words)), 1, 0, "fish");
    var("__fish_rd").parse().unwrap_or(127)
}

/// The words as shell text.
pub(super) fn quoted(words: &[String]) -> String {
    words.iter().map(|w| format!("'{}'", w.replace('\'', "'\\''"))).collect::<Vec<_>>().join(" ")
}

/// A function or a builtin.
fn is_here(name: &str) -> bool {
    crate::ported::utils::getshfunc(name).is_some() || super::complete::FISH_BUILTINS.iter().any(|(b, _)| *b == name)
}

/// A file of the name in `$PATH`; one that cannot be run is an error of its own.
fn in_path(name: &str) -> bool {
    crate::ported::params::getaparam("path")
        .unwrap_or_default()
        .iter()
        .any(|dir| std::path::Path::new(if dir.is_empty() { "." } else { dir }).join(name).is_file())
}

pub(super) fn register_all() {
    crate::native_cmds::register("__fish_ready", run);
}
