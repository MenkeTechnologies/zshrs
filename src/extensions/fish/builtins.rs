//! fish builtins that are plain commands (they read arguments and stdin and write
//! stdout, with no access to the caller's variables): `string`, `math`, `count`,
//! `contains`. Registered as native commands when `--fish` is selected, so they
//! dispatch in-process like `cat` does.
//!
//! Behaviour is checked against fish 4.10: option spellings, output formats, exit
//! statuses. Regular expressions use `fancy-regex` (PCRE-style syntax, lookaround
//! and backreferences included), which is what fish's `-r` takes.

use std::collections::HashMap;
use std::io::{BufRead, Read, Write};

/// Register every fish command in the native-command table.
pub fn register_all() {
    for name in ["string", "math", "count", "contains", "path", "random", "__fish_builtin_realpath", "__fish_printf", "__fish_uvar_load", "__fish_uvar_write", "__fish_history_delete", "__fish_inherited", "__fish_rusage", "__fish_test", "__fish_ret", "__fish_ret_pipeline", "set_color", "__fish_escape_var", "__fish_uvar_list", "__fish_colorize", "__fish_indent", "__fish_key", "__fish_path_changed", "__fish_getopt", "__fish_history_search", "__fish_function_header"] {
        crate::native_cmds::register(name, move |argv| run(argv));
    }
    for name in super::jobs::COMMANDS {
        crate::native_cmds::register(name, move |argv| super::jobs::run(argv));
    }
    super::jobs::init();
}

/// Set when a command's output could not be written (its reader is gone).
thread_local! {
    static WRITE_FAILED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The manual page a `-h` or `--help` asks for, given first or after a subcommand.
fn help_page(argv: &[String]) -> Option<String> {
    let help = |i: usize| argv.get(i).is_some_and(|a| a == "-h" || a == "--help");
    let name = match argv[0].as_str() {
        "__fish_builtin_realpath" => "realpath",
        n @ ("string" | "path" | "math" | "random" | "contains" | "set_color") => n,
        _ => return None,
    };
    if help(1) {
        return Some(name.to_string());
    }
    let sub = argv.get(1).filter(|s| s.bytes().all(|b| b.is_ascii_lowercase()))?;
    (matches!(name, "string" | "path") && help(2)).then(|| if name == "string" { format!("string-{sub}") } else { name.to_string() })
}

/// Entry point: `argv[0]` names the command.
pub fn run(argv: &[String]) -> i32 {
    WRITE_FAILED.set(false);
    if let Some(page) = help_page(argv) {
        let _ = crate::ported::exec::execute_script_zsh_pipeline(&format!("__fish_print_help {page}"));
        return 0;
    }
    let rc = run_command(argv);
    if rc == 0 && WRITE_FAILED.replace(false) { 1 } else { rc }
}

thread_local! {
    /// The statuses `__fish_ret_pipeline A B …` asked `$pipestatus` to be, taken by the shell when
    /// it records the command's status (ported/jobs.rs, after `pipestats[0] = lastval`).
    static PIPESTATUS_REPLAY: std::cell::RefCell<Option<Vec<i32>>> = const { std::cell::RefCell::new(None) };
}

/// The `$pipestatus` a `__fish_ret_pipeline A B …` just asked for, once.
pub fn take_pipestatus_replay() -> Option<Vec<i32>> {
    PIPESTATUS_REPLAY.with(|r| r.borrow_mut().take())
}

/// The status to return for a command that leaves `$?` and `$pipestatus` as they are.
pub(super) fn keep_statuses() -> i32 {
    let status = crate::ported::builtin::LASTVAL.load(std::sync::atomic::Ordering::Relaxed);
    let all: Vec<i32> = crate::ported::params::getaparam("pipestatus").unwrap_or_default().iter().filter_map(|s| s.parse().ok()).collect();
    if !all.is_empty() {
        PIPESTATUS_REPLAY.with(|r| *r.borrow_mut() = Some(all));
    }
    status
}

fn run_command(argv: &[String]) -> i32 {
    let args = &argv[1..];
    match argv[0].as_str() {
        "string" => string(args),
        "math" => super::math::run(args),
        "count" => count(args),
        "__fish_test" => super::test::run(args),
        "random" => super::random::run(args),
        "__fish_history_search" => super::history::run(args),
        "__fish_getopt" => super::getopt::for_function(args),
        "path" => super::path::run(args),
        "__fish_function_header" => super::function::run(args),
        "__fish_builtin_realpath" => super::path::realpath_command(args),
        // the translation's way of setting `$?` (a function's `return`): native, as it runs
        // around nearly every command
        "__fish_ret" => args.first().and_then(|s| s.trim().parse().ok()).unwrap_or(0),
        // `__fish_ret_pipeline A B …`: a pipeline's statuses put back, `$pipestatus` becomes
        // them and the last is `$?` (what a substitution's prologue hands its body)
        "__fish_ret_pipeline" => {
            // (`-s STATUS` first: `$?` is that one)
            let (status, args) = match args {
                [flag, s, rest @ ..] if flag == "-s" => (s.trim().parse().ok(), rest),
                _ => (None, args),
            };
            let st: Vec<i32> = args.iter().map(|s| s.trim().parse().unwrap_or(0)).collect();
            if st.len() > 1 || status.is_some() && !st.is_empty() {
                PIPESTATUS_REPLAY.with(|r| *r.borrow_mut() = Some(st.clone()));
            }
            status.or(st.last().copied()).unwrap_or(0)
        }
        "set_color" => super::set_color::run(argv),
        "__fish_uvar_list" => uvar_list(args),
        "__fish_colorize" => super::highlight::run(argv),
        "__fish_indent" => super::indent::run(argv),
        "__fish_key" => super::key::run(argv),
        "__fish_path_changed" => super::complete::function_path_changed(),
        "__fish_escape_var" => {
            crate::ported::params::setsparam("__fish_ev", &escape_variable(args));
            0
        }
        "contains" => contains(args),
        "__fish_printf" => printf(args),
        "__fish_uvar_load" => uvar_load(),
        "__fish_history_delete" => history_delete(args),
        "__fish_rusage" => {
            // user and system microseconds of this shell, then of its waited-for children
            let t = |who| {
                let mut u: libc::rusage = unsafe { std::mem::zeroed() };
                unsafe { libc::getrusage(who, &mut u) };
                let us = |v: libc::timeval| v.tv_sec as i64 * 1_000_000 + v.tv_usec as i64;
                (us(u.ru_utime), us(u.ru_stime))
            };
            let (su, ss) = t(libc::RUSAGE_SELF);
            let (cu, cs) = t(libc::RUSAGE_CHILDREN);
            println!("{su} {ss} {cu} {cs}");
            0
        }
        "__fish_inherited" => match args.first().and_then(|n| super::inherited_value(n)) {
            Some(v) => {
                println!("{v}");
                0
            }
            None => 1,
        },
        "__fish_uvar_write" => uvar_write(args),
        _ => 127,
    }
}

fn err(cmd: &str, msg: &str) -> i32 {
    eprintln!("{cmd}: {msg}");
    2
}

/// Parsed options of one invocation.
#[derive(Default)]
struct Opts {
    flags: Vec<char>,
    vals: HashMap<char, String>,
    rest: Vec<String>,
}

impl Opts {
    fn has(&self, c: char) -> bool {
        self.flags.contains(&c)
    }
    fn val(&self, c: char) -> Option<&str> {
        self.vals.get(&c).map(String::as_str)
    }
    fn num(&self, c: char) -> Option<i64> {
        self.val(c).and_then(|v| v.trim_start().parse().ok())
    }
}

/// The strings to work on: operands, or stdin lines when there are none.
pub(super) fn inputs(operands: &[String], null_sep: bool) -> Vec<String> {
    if !operands.is_empty() {
        return operands.to_vec();
    }
    if null_sep {
        let mut out = Vec::new();
        let mut buf = Vec::new();
        let _ = std::io::stdin().lock().read_to_end(&mut buf);
        for chunk in buf.split(|&b| b == 0).filter(|c| !c.is_empty()) {
            out.push(String::from_utf8_lossy(chunk).into_owned());
        }
        return out;
    }
    stdin_lines().collect()
}

/// fd 0, left open when dropped.
struct FdZero;

impl Read for FdZero {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        // SAFETY: `buf` is a valid writable slice of the length passed.
        match unsafe { libc::read(0, buf.as_mut_ptr().cast(), buf.len()) } {
            n if n < 0 => Err(std::io::Error::last_os_error()),
            n => Ok(n as usize),
        }
    }
}

/// The lines of stdin, each read when it is asked for: a quiet command that has
/// its answer stops reading, so `yes | string match -q y` ends.
fn stdin_lines() -> impl Iterator<Item = String> {
    STDIN_SHAPE.with(|s| s.set(Some((0, false))));
    // Not `std::io::stdin()`: its buffer belongs to the process, and what an early
    // stop leaves in it would be the next command's input.
    let mut input = std::io::BufReader::new(FdZero);
    let mut count = 0;
    std::iter::from_fn(move || {
        let mut line = Vec::new();
        if input.read_until(b'\n', &mut line).unwrap_or(0) == 0 {
            return None;
        }
        let terminated = line.last() == Some(&b'\n');
        if terminated {
            line.pop();
        }
        count += 1;
        STDIN_SHAPE.with(|s| s.set(Some((count, !terminated))));
        Some(String::from_utf8_lossy(&line).into_owned())
    })
}

/// `path` reads its operands from stdin when it has none, and takes NUL as the separator
/// when asked (`-z`) or when the input contains a NUL, newline otherwise.
pub(super) fn inputs_detecting_nul(forced: bool) -> Vec<String> {
    let mut buf = Vec::new();
    let _ = std::io::stdin().lock().read_to_end(&mut buf);
    let sep = if forced || buf.contains(&0) { 0u8 } else { b'\n' };
    let mut items: Vec<&[u8]> = buf.split(|&b| b == sep).collect();
    if items.last().is_some_and(|l| l.is_empty()) {
        items.pop();
    }
    items.iter().map(|i| String::from_utf8_lossy(i).into_owned()).collect()
}

thread_local! {
    /// What the last read of stdin saw: the number of lines and whether the final one lacked
    /// its newline. `None` when stdin was not read.
    static STDIN_SHAPE: std::cell::Cell<Option<(usize, bool)>> = const { std::cell::Cell::new(None) };
}

/// fish's `string`, `count`, `math` and `path` take their input from stdin only when their
/// own stdin is redirected: not first in the pipeline, or a `<` of their own (exec.rs
/// `get_performer_for_builtin`, builtins/shared/misc.rs `Arguments::new`). The translator
/// marks such a command with `__fish_stdin=1`; otherwise stdin is not read at all, even
/// with no operands, so `(count)` with a pipe for stdin does not wait on it.
pub(super) fn stdin_redirected() -> bool {
    crate::ported::params::getsparam("__fish_stdin").as_deref() == Some("1")
}

/// The strings a `string` subcommand works on. fish reads them from stdin when the
/// command's stdin is redirected and from the operands otherwise, never both and
/// regardless of whether there are operands (builtins/shared/misc.rs `Arguments::new`).
fn string_inputs(operands: &[String]) -> Box<dyn Iterator<Item = String> + '_> {
    if stdin_redirected() {
        Box::new(stdin_lines())
    } else {
        Box::new(operands.iter().cloned())
    }
}

pub(super) struct Out {
    quiet: bool,
    buf: Vec<u8>,
    nul: bool,
}

impl Out {
    pub(super) fn new(quiet: bool, nul: bool) -> Self {
        Out {
            quiet,
            buf: Vec::new(),
            nul,
        }
    }
    pub(super) fn line(&mut self, s: &str) {
        self.line_bytes(s.as_bytes());
    }
    fn line_bytes(&mut self, s: &[u8]) {
        if !self.quiet {
            self.buf.extend_from_slice(s);
            self.buf.push(if self.nul { 0 } else { b'\n' });
        }
    }
    /// fish ends the output of an item that came from an unterminated stdin line the same way.
    fn drop_final_newline(&mut self) {
        if self.buf.last() == Some(&b'\n') {
            self.buf.pop();
        }
    }
    pub(super) fn flush(self) {
        // a reader that has gone is an error of this command (status 1), not a SIGPIPE death
        let old = unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
        let mut so = std::io::stdout().lock();
        if so.write_all(&self.buf).and_then(|_| so.flush()).is_err() {
            WRITE_FAILED.set(true);
        }
        unsafe { libc::signal(libc::SIGPIPE, old) };
    }
}

// ---- string ----------------------------------------------------------------------

fn string(args: &[String]) -> i32 {
    STDIN_SHAPE.with(|s| s.set(None));
    let Some(sub) = args.first() else {
        super::report::usage("string", "missing subcommand");
        return 2;
    };
    let rest = &args[1..];
    let o = match string_options(sub, rest) {
        Ok(o) => o,
        Err(status) => return status,
    };
    // with stdin redirected, operands beyond the subcommand's own leading ones (the
    // separator, pattern, count…) are an error (string.rs `run_impl`, TOO_MANY_ARGUMENTS)
    let strin = stdin_redirected();
    let leading = match sub.as_str() {
        "split" | "join" | "match" => 1,
        "replace" => 2,
        "repeat" if o.val('n').is_none() && o.val('m').is_none() => 1,
        _ => 0,
    };
    if strin && o.rest.len() > leading {
        return err(&format!("string {sub}"), "too many arguments");
    }
    let quiet = o.has('q');
    let mut out = Out::new(quiet, o.has('z') && matches!(sub.as_str(), "split0" | "join0"));
    let status = match sub.as_str() {
        "length" => {
            let mut any = false;
            for s in string_inputs(&o.rest) {
                if quiet && any {
                    break;
                }
                if !o.has('V') {
                    let n = s.chars().count();
                    any |= n > 0;
                    out.line(&n.to_string());
                    continue;
                }
                // length.rs -V: a width per line, the widest stretch between carriage
                // returns, escape sequences taking none
                for line in s.split('\n') {
                    let n = line.split('\r').map(|r| width_without_escapes(&r.chars().collect::<Vec<_>>(), 0)).max().unwrap_or(0);
                    any |= n > 0;
                    out.line(&n.to_string());
                }
            }
            i32::from(!any)
        }
        "upper" | "lower" => {
            // (transform.rs: the status counts the arguments the case change altered)
            let up = sub == "upper";
            let mut changed = 0usize;
            for s in string_inputs(&o.rest) {
                let t = if up { s.to_uppercase() } else { s.to_lowercase() };
                changed += usize::from(t != s);
                out.line(&t);
                if quiet && changed > 0 {
                    break;
                }
            }
            i32::from(changed == 0)
        }
        "sub" => str_sub(&o, &mut out),
        "pad" => str_pad(&o, &mut out),
        "trim" => str_trim(&o, &mut out),
        "repeat" => str_repeat(&o, &mut out),
        "join" | "join0" => {
            let (sep, items): (String, Vec<String>) = if sub == "join" {
                match o.rest.split_first() {
                    Some((s, r)) => (s.clone(), string_inputs(r).collect::<Vec<_>>()),
                    None => return err("string join", "missing argument"),
                }
            } else {
                ("\0".into(), string_inputs(&o.rest).collect())
            };
            let items: Vec<String> = if o.has('n') { items.into_iter().filter(|s| !s.is_empty()).collect() } else { items };
            let joined = items.join(&sep);
            if sub == "join0" {
                if !quiet && !items.is_empty() {
                    let mut so = std::io::stdout().lock();
                    let _ = so.write_all(joined.as_bytes());
                    let _ = so.write_all(b"\0");
                }
            } else if !items.is_empty() {
                // (join.rs: no arguments, no line)
                out.line(&joined);
            }
            i32::from(items.len() < 2)
        }
        "split" | "split0" => str_split(&o, &mut out, sub == "split0"),
        "collect" if strin => {
            // stdin is one value, written back without a newline; trailing newlines go
            // unless -N keeps them
            let mut buf = String::new();
            let _ = std::io::stdin().lock().read_to_string(&mut buf);
            let kept = if o.has('N') { buf.as_str() } else { buf.trim_end_matches('\n') };
            if !quiet {
                let mut so = std::io::stdout().lock();
                let _ = so.write_all(kept.as_bytes());
                // -a: nothing came in, so an empty line goes out (collect.rs)
                if o.has('a') && kept.is_empty() {
                    let _ = so.write_all(b"\n");
                }
            }
            i32::from(kept.is_empty())
        }
        "collect" => {
            // collect.rs: each operand loses its trailing newlines (unless -N) and ends
            // its own line; the status says whether any character was written
            let mut appended = 0usize;
            for s in &o.rest {
                let kept = if o.has('N') { s.as_str() } else { s.trim_end_matches('\n') };
                out.line(kept);
                appended += kept.len();
            }
            if o.has('a') && appended == 0 {
                out.line("");
            }
            i32::from(appended == 0)
        }
        "match" => str_match(&o, &mut out),
        "replace" => str_replace(&o, &mut out),
        "escape" => {
            // (escape.rs: status 1 when there was nothing to escape)
            let style = o.val('s').unwrap_or("script");
            let mut any = false;
            for s in string_inputs(&o.rest) {
                out.line(&if style == "script" && o.has('n') { super::complete::escape_for_insert(&s) } else { escape(&s, style) });
                any = true;
            }
            i32::from(!any)
        }
        "unescape" => {
            // (unescape.rs: an argument that does not decode is skipped; status 1 when
            // none did)
            let style = o.val('s').unwrap_or("script");
            let mut any = false;
            for s in string_inputs(&o.rest) {
                let u = if style == "script" { unescape_script(&s) } else { unescape(&s, style).map(String::into_bytes) };
                if let Some(u) = u {
                    out.line_bytes(&u);
                    any = true;
                }
            }
            i32::from(!any)
        }
        "shorten" => str_shorten(&o, &mut out),
        _ => 2,
    };
    if let Some((lines, unterminated)) = STDIN_SHAPE.with(|s| s.take()) {
        let mirrors = matches!(sub.as_str(), "upper" | "lower" | "trim" | "escape" | "unescape" | "collect" | "replace" | "sub" | "pad" | "join" | "repeat");
        if unterminated && mirrors {
            out.drop_final_newline();
        }
        // pad loses every newline when the last line lacked one
        if unterminated && sub == "pad" {
            out.buf.retain(|&b| b != b'\n');
        }
        // nothing came in, so nothing goes out
        if lines == 0 && matches!(sub.as_str(), "collect" | "join" | "join0") {
            return status;
        }
    }
    out.flush();
    status
}

/// The options of `string SUB`; the status of an error, which is reported.
fn string_options(sub: &str, args: &[String]) -> Result<Opts, i32> {
    use super::string_args::{parse, Refusal};
    match parse(sub, args) {
        Ok((options, rest)) => Ok(Opts { flags: options.iter().map(|(c, _)| *c).collect(), vals: options.into_iter().collect(), rest }),
        Err(Refusal::Plain(msg)) => Err(err(&format!("string {sub}"), &msg)),
        Err(Refusal::Usage(msg)) => {
            if msg.ends_with("option requires an argument") {
                return Err(err(&format!("string {sub}"), &msg));
            }
            super::report::usage_of("string", &format!("string {sub}"), &msg);
            Err(2)
        }
        Err(Refusal::NoSuchCommand) => {
            super::report::usage_of("string", &format!("string {sub}"), "invalid subcommand");
            Err(2)
        }
    }
}

fn str_sub(o: &Opts, out: &mut Out) -> i32 {
    let mut any = false;
    for s in string_inputs(&o.rest) {
        let chars: Vec<char> = s.chars().collect();
        let n = chars.len() as i64;
        let start = match o.num('s') {
            Some(s) if s < 0 => (n + s + 1).max(1),
            Some(s) => s.max(1),
            None => 1,
        };
        let end = match (o.num('e'), o.num('l')) {
            (Some(e), _) if e < 0 => (n + e).max(0),
            (Some(e), _) => e.min(n),
            (None, Some(l)) => (start - 1 + l).min(n),
            (None, None) => n,
        };
        let piece: String = if start > end || start > n {
            String::new()
        } else {
            chars[(start - 1) as usize..end as usize].iter().collect()
        };
        out.line(&piece);
        any = true;
    }
    i32::from(!any)
}

fn str_pad(o: &Opts, out: &mut Out) -> i32 {
    // (pad.rs: widths on the screen, escape sequences taking none; a wide character leaves
    // a remainder of spaces)
    let items: Vec<(String, usize)> = string_inputs(&o.rest)
        .map(|s| {
            let width = width_without_escapes(&s.chars().collect::<Vec<_>>(), 0);
            (s, width)
        })
        .collect();
    let fill = o.val('c').and_then(|c| c.chars().next()).unwrap_or(' ');
    let one = visible_char_width(fill).max(1) as usize;
    let width = items.iter().map(|(_, w)| *w).max().unwrap_or(0).max(o.num('w').unwrap_or(0) as usize);
    for (s, w) in &items {
        let total = width - w;
        // -C splits the padding, the odd column on the side -r does not name
        let (left, right) = match (o.has('r'), o.has('C')) {
            (false, false) => (total, 0),
            (true, false) => (0, total),
            (false, true) => (total - total / 2, total / 2),
            (true, true) => (total / 2, total - total / 2),
        };
        let chars = |w: usize| fill.to_string().repeat(w / one);
        let spaces = |w: usize| " ".repeat(w % one);
        out.line(&format!("{}{}{s}{}{}", chars(left), spaces(left), spaces(right), chars(right)));
    }
    0
}

fn str_trim(o: &Opts, out: &mut Out) -> i32 {
    let set: Vec<char> = o.val('c').map_or(vec![' ', '\t', '\n', '\r', '\x0c', '\x0b'], |c| c.chars().collect());
    let (left, right) = (o.has('l') || !o.has('r'), o.has('r') || !o.has('l'));
    let mut trimmed = false;
    for s in string_inputs(&o.rest) {
        if o.has('q') && trimmed {
            break;
        }
        let mut t: &str = &s;
        if left {
            t = t.trim_start_matches(|c| set.contains(&c));
        }
        if right {
            t = t.trim_end_matches(|c| set.contains(&c));
        }
        trimmed |= t.len() != s.len();
        out.line(t);
    }
    i32::from(!trimmed)
}

fn str_repeat(o: &Opts, out: &mut Out) -> i32 {
    // repeat.rs: the count is `-n`, or the first operand when neither -n nor -m is given;
    // `-m` caps the output at that many characters and with no count repeats up to it
    let parse = |v: &str, what: &str| v.trim_start().parse::<i64>().ok().filter(|n| *n >= 0).map(|n| n as usize).ok_or(format!("Invalid {what} value '{v}'"));
    let (mut count, mut max) = (0usize, 0usize);
    let mut operands: &[String] = &o.rest;
    if o.val('n').is_none() && o.val('m').is_none() {
        let Some((first, rest)) = o.rest.split_first() else {
            return err("string repeat", "missing argument");
        };
        match parse(first, "count") {
            Ok(n) => count = n,
            Err(e) => return err("string repeat", &e),
        }
        operands = rest;
    }
    if let Some(v) = o.val('n') {
        match parse(v, "count") {
            Ok(n) => count = n,
            Err(e) => return err("string repeat", &e),
        }
    }
    if let Some(v) = o.val('m') {
        match parse(v, "max") {
            Ok(n) => max = n,
            Err(e) => return err("string repeat", &e),
        }
    }
    if max == 0 && count == 0 {
        return 1;
    }
    let mut all_empty = true;
    let mut first = true;
    for s in string_inputs(operands) {
        if s.is_empty() {
            continue;
        }
        all_empty = false;
        if o.has('q') {
            return 0;
        }
        if !first {
            out.buf.push(b'\n');
        }
        first = false;
        let len = s.chars().count();
        let total = if max == 0 || (count > 0 && len.saturating_mul(count) < max) { len.saturating_mul(count) } else { max };
        let piece: String = s.chars().cycle().take(total).collect();
        out.buf.extend_from_slice(piece.as_bytes());
    }
    // no newline at all when every string was empty
    if !o.has('q') && !o.has('N') && !all_empty {
        out.buf.push(b'\n');
    }
    i32::from(all_empty)
}

/// `string split -f` fields: comma-separated one-based numbers and `a-b` spans, a span
/// running backwards when `a > b` (split.rs `Fields::try_from`). Zero-based indices.
pub(super) fn split_fields(spec: &str) -> Result<Vec<usize>, String> {
    let mut indices = Vec::new();
    for f in spec.split(',') {
        let num = |s: &str| s.trim_start().parse::<i64>().map_err(|_| format!("{spec}: invalid integer"));
        match f.split('-').collect::<Vec<_>>()[..] {
            [a, b] => {
                let (a, b) = (num(a)?, num(b)?);
                if a <= 0 || b <= 0 {
                    return Err(format!("Invalid range value for field '{spec}'"));
                }
                let (a, b) = (a as usize, b as usize);
                if a <= b {
                    indices.extend(a - 1..b);
                } else {
                    indices.extend((b - 1..a).rev());
                }
            }
            _ => match num(f)? {
                n @ 1.. => indices.push(n as usize - 1),
                _ => return Err(format!("Invalid fields value '{spec}'")),
            },
        }
    }
    Ok(indices)
}

fn str_split(o: &Opts, out: &mut Out, nul: bool) -> i32 {
    let (sep, items) = if nul {
        // fish reads split0's stdin whole (`SplitBehavior::Never`) and splits it on NUL
        let items = if stdin_redirected() {
            let mut buf = Vec::new();
            let _ = std::io::stdin().lock().read_to_end(&mut buf);
            if buf.is_empty() { Vec::new() } else { vec![String::from_utf8_lossy(&buf).into_owned()] }
        } else {
            o.rest.clone()
        };
        ("\0".to_string(), items)
    } else {
        match o.rest.split_first() {
            Some((s, r)) => (s.clone(), string_inputs(r).collect::<Vec<_>>()),
            None => return err("string split", "missing argument"),
        }
    };
    let fields = match o.val('f').map(split_fields).transpose() {
        Ok(f) => f.unwrap_or_default(),
        Err(e) => return err(&format!("string split{}", if nul { "0" } else { "" }), &e),
    };
    let max = o.num('m').map_or(usize::MAX, |m| m.max(0) as usize);
    let (mut split_count, arg_count) = (0usize, items.len());
    let mut all_splits: Vec<Vec<String>> = Vec::new();
    for s in items {
        let mut parts: Vec<String> = if sep.is_empty() {
            // an empty separator splits between characters; `-m N` stops after N of them
            let chars: Vec<char> = s.chars().collect();
            let cut = max.min(chars.len());
            let mut v: Vec<String> = if o.has('r') {
                let keep = chars.len() - cut;
                let mut v = vec![chars[..keep].iter().collect::<String>()];
                v.extend(chars[keep..].iter().map(|c| c.to_string()));
                v
            } else {
                let mut v: Vec<String> = chars[..cut].iter().map(|c| c.to_string()).collect();
                v.push(chars[cut..].iter().collect());
                v
            };
            v.retain(|p| !p.is_empty() || chars.is_empty());
            v
        } else if o.has('r') {
            let mut v: Vec<String> = s.rsplitn(max.saturating_add(1), sep.as_str()).map(str::to_string).collect();
            v.reverse();
            v
        } else {
            s.splitn(max.saturating_add(1), sep.as_str()).map(str::to_string).collect()
        };
        if o.has('n') {
            parts.retain(|p| !p.is_empty());
        }
        // -q is done as soon as one argument split
        if o.has('q') && parts.len() > 1 {
            return 0;
        }
        split_count += parts.len();
        all_splits.push(parts);
    }
    for mut parts in all_splits {
        // split0 ignores a trailing NUL: `a\0b\0` is two elements, `a\0\0` is `a` and ``
        if nul && parts.last().is_some_and(String::is_empty) {
            parts.pop();
        }
        if fields.is_empty() {
            for p in &parts {
                out.line(p);
            }
            continue;
        }
        // an argument that lacks one of the fields ends the command with status 1, the
        // arguments before it printed (split.rs: unless --allow-empty)
        if !o.has('a') && fields.iter().any(|&f| f >= parts.len()) {
            return 1;
        }
        for p in fields.iter().filter_map(|&f| parts.get(f)) {
            out.line(p);
        }
    }
    // something was split when there are more pieces than arguments
    i32::from(split_count <= arg_count)
}

fn compile(cmd: &str, pattern: &str, icase: bool) -> Result<fancy_regex::Regex, String> {
    let p = if icase { format!("(?i){pattern}") } else { pattern.to_string() };
    fancy_regex::Regex::new(&p).map_err(|e| super::string_args::pattern_error(cmd, pattern, &e.to_string()))
}

/// fish glob: `*` matches any run, `?` is literal.
fn glob_regex(pat: &str, icase: bool, anchored: bool) -> fancy_regex::Regex {
    let mut re = String::new();
    if anchored {
        re.push('^');
    }
    for c in pat.chars() {
        match c {
            '*' => re.push_str(".*"),
            c => re.push_str(&fancy_regex::escape(&c.to_string())),
        }
    }
    if anchored {
        re.push('$');
    }
    compile("string match", &format!("(?s){re}"), icase).unwrap_or_else(|_| fancy_regex::Regex::new("^$").unwrap())
}

fn str_match(o: &Opts, out: &mut Out) -> i32 {
    let Some((pat, items)) = o.rest.split_first() else {
        return err("string match", "missing argument");
    };
    let items = string_inputs(items);
    let icase = o.has('i');
    let regex = o.has('r');
    let re = if regex {
        match compile("string match", pat, icase) {
            Ok(r) => r,
            Err(e) => return err("string match", &e),
        }
    } else {
        glob_regex(pat, icase, !o.has('e'))
    };
    // fish sets a variable for each named group (`(?<name>…)`) from the first
    // argument that matched, every match of it with --all (an empty element
    // where the group did not take part), and to no elements when nothing did
    let names: Vec<String> = if regex { re.capture_names().flatten().map(str::to_string).collect() } else { Vec::new() };
    let mut first_caps: Option<Vec<Vec<String>>> = None;
    let mut matched = 0usize;
    for s in items {
        let s = s.as_str();
        let mut hit = false;
        let caps_iter: Vec<fancy_regex::Captures> = if o.has('a') && regex {
            re.captures_iter(s).flatten().collect()
        } else {
            re.captures(s).ok().flatten().into_iter().collect()
        };
        if !names.is_empty() && first_caps.is_none() && !o.has('v') && !caps_iter.is_empty() {
            first_caps = Some(
                names
                    .iter()
                    .map(|n| {
                        caps_iter
                            .iter()
                            .filter_map(|c| match c.name(n) {
                                Some(m) => Some(m.as_str().to_string()),
                                None => o.has('a').then(String::new),
                            })
                            .collect()
                    })
                    .collect(),
            );
        }
        for caps in caps_iter {
            hit = true;
            let whole = caps.get(0).unwrap();
            if o.has('v') {
                continue;
            }
            if regex {
                // fish `report_match`: `-e` prints the argument, then the groups
                // from 1 (from 0 otherwise, minus 0 with -g); a group that took no
                // part prints nothing; `-n` gives each one's index and length
                if o.has('e') {
                    out.line(s);
                }
                let first = usize::from(o.has('e') || o.has('g'));
                for m in (first..caps.len()).filter_map(|k| caps.get(k)) {
                    if o.has('n') {
                        let start = s[..m.start()].chars().count() + 1;
                        out.line(&format!("{start} {}", m.as_str().chars().count()));
                    } else {
                        out.line(m.as_str());
                    }
                }
                continue;
            }
            if o.has('n') {
                let start = s[..whole.start()].chars().count() + 1;
                out.line(&format!("{} {}", start, whole.as_str().chars().count()));
                continue;
            }
            out.line(s);
        }
        if o.has('v') && !hit {
            if o.has('n') {
                out.line(&format!("1 {}", s.chars().count()));
            } else {
                out.line(s);
            }
            matched += 1;
        } else if hit && !o.has('v') {
            matched += 1;
        }
        if o.has('q') && matched > 0 || o.num('m').is_some_and(|m| matched as i64 >= m) {
            break;
        }
    }
    let vals = first_caps.unwrap_or_else(|| vec![Vec::new(); names.len()]);
    // a group whose name the translated code holds under another zsh name (a
    // `set -l` local) arrives in `__fish_capmap` as `name=zshname …`
    let map = crate::ported::params::getsparam("__fish_capmap").unwrap_or_default();
    let target = |name: &str| {
        map.split(' ')
            .find_map(|e| e.strip_prefix(name).and_then(|r| r.strip_prefix('=')))
            .map_or_else(|| super::emit::zname(name), str::to_string)
    };
    for (name, v) in names.iter().zip(vals) {
        crate::ported::params::setaparam(&target(name), v);
    }
    i32::from(matched == 0)
}

/// The replacement string of `string replace -r`, as PCRE2's extended substitution reads
/// it: `$1`, `${1}`, `${name}`, `$$`, `\n \t \r \e \a \f \xHH \x{H..}`, `\\` and the case
/// operators `\U \L \u \l \E`. A backslash before any other letter or digit, or at the end,
/// is an error.
fn expand_replacement(rep: &str, caps: &fancy_regex::Captures, names: &[&str]) -> Result<String, String> {
    #[derive(Clone, Copy, PartialEq)]
    enum Case {
        None,
        Upper,
        Lower,
    }
    let mut out = String::new();
    let mut mode = Case::None;
    let mut once: Option<Case> = None;
    let mut push = |out: &mut String, text: &str, mode: Case, once: &mut Option<Case>| {
        for c in text.chars() {
            let m = once.take().unwrap_or(mode);
            match m {
                Case::Upper => out.extend(c.to_uppercase()),
                Case::Lower => out.extend(c.to_lowercase()),
                Case::None => out.push(c),
            }
        }
    };
    let bad = || "Regular expression substitute error: bad escape sequence in replacement string".to_string();
    // (pcre2_substitute: PCRE2_ERROR_BADREPLACEMENT, PCRE2_ERROR_NOSUBSTRING)
    let invalid = || "Regular expression substitute error: invalid replacement string".to_string();
    let unknown = || "Regular expression substitute error: unknown substring".to_string();
    let chars: Vec<char> = rep.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '$' => {
                if chars.get(i + 1) == Some(&'$') {
                    push(&mut out, "$", mode, &mut once);
                    i += 2;
                    continue;
                }
                // a group number is digits only (`$2_` is group 2, then `_`), a name is
                // letters, digits and `_`; `${…}` holds either
                let braced = chars.get(i + 1) == Some(&'{');
                let start = i + 1 + usize::from(braced);
                let mut j = start;
                let digits = chars.get(j).is_some_and(char::is_ascii_digit);
                while j < chars.len() && (if digits { chars[j].is_ascii_digit() } else { chars[j].is_alphanumeric() || chars[j] == '_' }) {
                    j += 1;
                }
                let name: String = chars[start..j].iter().collect();
                if name.is_empty() || (braced && chars.get(j) != Some(&'}')) {
                    return Err(invalid());
                }
                let m = if digits {
                    match name.parse::<usize>() {
                        Ok(n) if n < caps.len() => caps.get(n),
                        _ => return Err(unknown()),
                    }
                } else if names.iter().any(|n| *n == name) {
                    caps.name(&name)
                } else {
                    return Err(unknown());
                };
                // (an existing group that took no part is empty: SUBSTITUTE_UNSET_EMPTY)
                push(&mut out, m.map_or("", |m| m.as_str()), mode, &mut once);
                i = j + usize::from(braced);
            }
            '\\' => {
                let Some(&e) = chars.get(i + 1) else { return Err(bad()) };
                i += 2;
                let lit = match e {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    'e' => '\x1b',
                    'a' => '\x07',
                    'f' => '\x0c',
                    'U' => {
                        mode = Case::Upper;
                        continue;
                    }
                    'L' => {
                        mode = Case::Lower;
                        continue;
                    }
                    'E' => {
                        mode = Case::None;
                        continue;
                    }
                    'u' => {
                        once = Some(Case::Upper);
                        continue;
                    }
                    'l' => {
                        once = Some(Case::Lower);
                        continue;
                    }
                    'x' => {
                        let (digits, next) = if chars.get(i) == Some(&'{') {
                            match chars[i + 1..].iter().position(|&c| c == '}') {
                                Some(p) => (chars[i + 1..i + 1 + p].iter().collect::<String>(), i + 2 + p),
                                None => return Err(bad()),
                            }
                        } else {
                            let mut j = i;
                            while j < chars.len() && j < i + 2 && chars[j].is_ascii_hexdigit() {
                                j += 1;
                            }
                            (chars[i..j].iter().collect(), j)
                        };
                        i = next;
                        match u32::from_str_radix(&digits, 16).ok().and_then(char::from_u32) {
                            Some(c) => c,
                            None if digits.is_empty() => '\0',
                            None => return Err(bad()),
                        }
                    }
                    c if c.is_ascii_alphanumeric() => return Err(bad()),
                    c => c,
                };
                push(&mut out, &lit.to_string(), mode, &mut once);
            }
            c => {
                push(&mut out, &c.to_string(), mode, &mut once);
                i += 1;
            }
        }
    }
    Ok(out)
}

/// `string replace` without `-r` (replace.rs `StringReplacer::Literal`). With `-i` fish
/// lowercases the pattern and searches a lowercased copy of the argument, and the text
/// before each match comes from that copy: `string replace -i o X Hello` is `hellX`.
/// Only the rest after the last match is the argument's own. Character offsets.
fn replace_literal(arg: &str, pattern: &str, rep: &str, icase: bool, all: bool) -> Option<String> {
    let (pattern, subject) = if icase { (pattern.to_lowercase(), arg.to_lowercase()) } else { (pattern.to_string(), arg.to_string()) };
    let pat: Vec<char> = pattern.chars().collect();
    let sub: Vec<char> = subject.chars().collect();
    let mut result = String::new();
    let mut offset = 0;
    while let Some(idx) = sub[offset..].windows(pat.len()).position(|w| w == pat.as_slice()) {
        result.extend(&sub[offset..offset + idx]);
        result.push_str(rep);
        offset += idx + pat.len();
        if !all {
            break;
        }
    }
    if offset == 0 {
        return None;
    }
    result.extend(arg.chars().skip(offset));
    Some(result)
}

fn str_replace(o: &Opts, out: &mut Out) -> i32 {
    let (Some(pat), Some(rep)) = (o.rest.first(), o.rest.get(1)) else {
        return err("string replace", if o.rest.is_empty() { "missing argument" } else { "expected 2 arguments; got 1" });
    };
    let max_matches = o.num('m').map(|n| n as usize);
    let items = string_inputs(o.rest.get(2..).unwrap_or_default());
    let icase = o.has('i');
    let re = if o.has('r') {
        match compile("string replace", pat, icase) {
            Ok(r) => Some(r),
            Err(e) => return err("string replace", &e),
        }
    } else {
        None
    };
    let names: Vec<&str> = re.as_ref().map_or(Vec::new(), |r| r.capture_names().flatten().collect());
    // the retry after an empty match: anchored where the search started, not empty there
    let retry = re.as_ref().and_then(|_| {
        let p = if icase { format!("(?i)\\G(?:{pat})") } else { format!("\\G(?:{pat})") };
        fancy_regex::RegexBuilder::new(&p).find_not_empty(true).build().ok()
    });
    let mut replace_count = 0usize;
    for s in items {
        let s = s.as_str();
        let replaced = match &re {
            // an empty literal pattern replaces nothing
            None if pat.is_empty() => None,
            None => replace_literal(s, pat, rep, icase, o.has('a')),
            Some(re) => match pcre2_substitute(re, retry.as_ref(), s, o.has('a'), |caps| expand_replacement(rep, caps, &names)) {
                Ok(r) => r,
                // the arguments before this one stay printed
                Err(e) => return err("string replace", &e),
            },
        };
        replace_count += usize::from(replaced.is_some());
        match replaced {
            Some(r) => out.line(&r),
            None if !o.has('f') => out.line(s),
            None => {}
        }
        if (o.has('q') && replace_count > 0) || max_matches == Some(replace_count) {
            return 0;
        }
    }
    i32::from(replace_count == 0)
}

/// `pcre2_substitute` (pcre2_substitute.c, the global loop), which fish's `replace -r`
/// calls through `Regex::replace{,_all}` (string/replace.rs `StringReplacer::replace`).
/// After an empty match that did not start past the search point, the next search is
/// anchored there and may not be empty (`PCRE2_NOTEMPTY_ATSTART | PCRE2_ANCHORED`, the
/// `retry` regex); when that fails one character is copied and the search goes on. An
/// empty match right after a non-empty one counts, and so does one at the end of the
/// subject: `string replace -ra '' L one` is `LoLnLeL`, `replace -ra 'x*' - xa` is `--a-`.
/// `None` when nothing matched.
fn pcre2_substitute(
    re: &fancy_regex::Regex,
    retry: Option<&fancy_regex::Regex>,
    s: &str,
    global: bool,
    mut expand: impl FnMut(&fancy_regex::Captures) -> Result<String, String>,
) -> Result<Option<String>, String> {
    let mut result = String::new();
    let mut subs = 0usize;
    let mut start = 0;
    let mut anchored = false;
    // the previous match and the offset its search started from (`ovecsave`)
    let mut save: Option<(usize, usize, usize)> = None;
    loop {
        let found = if anchored { retry.and_then(|r| r.captures_from_pos(s, start).ok().flatten()) } else { re.captures_from_pos(s, start).ok().flatten() };
        let Some(caps) = found else {
            if !anchored || start >= s.len() {
                break;
            }
            // advance one character, copying it
            let next = start + s[start..].chars().next().map_or(1, char::len_utf8);
            result.push_str(&s[start..next]);
            start = next;
            anchored = false;
            continue;
        };
        let m = caps.get(0).unwrap();
        if let Some((s0, e0, from)) = save.filter(|&(s0, e0, _)| (s0, e0) == (m.start(), m.end())) {
            // the same empty match found again from its own end: retry anchored there
            if m.start() == m.end() && from != start {
                save = Some((s0, e0, start));
                anchored = true;
                continue;
            }
            return Err("Regular expression substitute error: internal error - duplicate substitution match".into());
        }
        subs += 1;
        result.push_str(&s[start..m.start()]);
        result.push_str(&expand(&caps)?);
        save = Some((m.start(), m.end(), start));
        anchored = m.start() == m.end() && m.start() <= start;
        start = m.end();
        if !global {
            break;
        }
    }
    result.push_str(&s[start..]);
    Ok((subs > 0).then_some(result))
}

/// A character's terminal width as fish counts it (wcstringutil `fish_wcwidth_visible` over
/// fallback `fish_wcwidth`): backspace is -1, other non-printing characters 0, VS16 1,
/// VS15 and the Fitzpatrick modifiers 0.
fn visible_char_width(c: char) -> isize {
    match c {
        '\x08' => -1,
        '\u{FE0F}' => 1,
        '\u{FE0E}' | '\u{1F3FB}'..='\u{1F3FF}' => 0,
        c => unicode_width::UnicodeWidthChar::width(c).unwrap_or(0) as isize,
    }
}

/// wstr `char_at`: the character at `i`, NUL just past the end.
fn char_at(s: &[char], i: usize) -> char {
    s.get(i).copied().unwrap_or('\0')
}

/// The length of the terminal escape sequence that starts `code`, if it is one
/// (screen.rs `escape_code_length`): a screen-name `\ek…\e\\`, an OSC `\e]…` ended by BEL
/// or `\e\\`, a three-character `\e[` + `@`..`_`, a CSI `\e[…` up to its final character,
/// or a two-character `\e` + `@`..`_`.
fn escape_code_length(code: &[char]) -> Option<usize> {
    if char_at(code, 0) != '\x1b' {
        return None;
    }
    // is_screen_name_escape_seq (its tmux test compares the whole code, ESC included, with
    // `Ptmux;`, so only `\ek` gets past it)
    let screen_name = || {
        if char_at(code, 1) != 'k' {
            return None;
        }
        let end = code[2..].windows(2).position(|w| w == ['\x1b', '\\']);
        Some(end.map_or(2, |p| 2 + p + 2))
    };
    let osc = || {
        if char_at(code, 1) != ']' {
            return None;
        }
        (2..code.len()).find(|&i| code[i] == '\x07' || (code[i] == '\\' && code[i - 1] == '\x1b')).map(|i| i + 1)
    };
    let three_byte = || (char_at(code, 1) == '[' && ('@'..='_').contains(&char_at(code, 2))).then_some(3);
    let csi = || {
        if char_at(code, 1) != '[' {
            return None;
        }
        let mut cursor = 2;
        while cursor < code.len() {
            let c = code[cursor];
            if !c.is_ascii() {
                break;
            }
            cursor += 1;
            if ('@'..'~').contains(&c) {
                break;
            }
        }
        Some(cursor)
    };
    let two_byte = || ('@'..='_').contains(&char_at(code, 1)).then_some(2);
    screen_name().or_else(osc).or_else(three_byte).or_else(csi).or_else(two_byte)
}

/// string.rs `width_without_escapes`: the width of `s[start..]` on its own line (a
/// backspace cannot take it below 0), less the width of the escape sequences in it.
fn width_without_escapes(s: &[char], start: usize) -> usize {
    let mut width = s[start..].iter().fold(0isize, |w, &c| {
        let cw = visible_char_width(c);
        if cw > 0 || w > 0 { w + cw } else { w }
    });
    let mut pos = start;
    while let Some(off) = s[pos..].iter().position(|&c| c == '\x1b') {
        pos += off;
        match escape_code_length(&s[pos..]) {
            Some(len) => {
                width -= s[pos..pos + len].iter().map(|&c| visible_char_width(c)).sum::<isize>();
                // (the code may hold a second escape, `\e(B\e[m`)
                pos += len - 1;
            }
            None => pos += 1,
        }
    }
    width.max(0) as usize
}

/// shorten.rs: each line is cut to `-m` columns (default: the narrowest non-empty line),
/// the ellipsis counting toward the width and dropped when it alone is wider than that.
/// `-m 0` shortens nothing. Escape sequences take no width and are kept whole.
fn str_shorten(o: &Opts, out: &mut Out) -> i32 {
    let ell: Vec<char> = o.val('c').unwrap_or("…").chars().collect();
    let max = o.num('m').map(|n| n as usize);
    let items: Vec<String> = string_inputs(&o.rest).collect();
    if max == Some(0) {
        for s in &items {
            out.line(s);
        }
        return 0;
    }
    let mut lines: Vec<Vec<char>> = Vec::new();
    let mut min_width = usize::MAX;
    for s in &items {
        let mut splits: Vec<&str> = s.split('\n').collect();
        if o.has('N') {
            // the first line (the last with -l), the ellipsis appended
            let pick = if o.has('l') { splits.pop() } else { Some(splits.remove(0)) };
            splits = pick.into_iter().collect();
        }
        for line in splits {
            let mut l: Vec<char> = line.chars().collect();
            if o.has('N') {
                l.extend(&ell);
            }
            let w = width_without_escapes(&l, 0);
            if w > 0 && w < min_width {
                min_width = w;
            }
            lines.push(l);
        }
    }
    let ourmax = max.unwrap_or(min_width);
    let ell_width = width_without_escapes(&ell, 0);
    let (ell, ell_width) = if ell_width > ourmax { (Vec::new(), 0) } else { (ell, ell_width) };
    // the escape sequences starting at `pos`, back to back
    let skip_escapes = |l: &[char], pos: usize| {
        let mut total = 0;
        while char_at(l, pos + total) == '\x1b' {
            let Some(len) = escape_code_length(&l[pos + total..]) else { break };
            total += len;
        }
        total
    };
    let mut nsub = 0usize;
    for line in lines {
        if o.has('l') {
            // keep the end: the first position from which the rest fits
            let mut pos = 0;
            while pos < line.len() {
                let w = width_without_escapes(&line, pos);
                if (w <= ourmax && pos == 0) || w + ell_width <= ourmax {
                    break;
                }
                pos += skip_escapes(&line, pos).max(1);
            }
            if o.has('q') {
                if pos != 0 {
                    return 0;
                }
                continue;
            }
            if pos == 0 {
                out.line(&line.iter().collect::<String>());
            } else {
                nsub += 1;
                out.line(&ell.iter().chain(line.get(pos..).unwrap_or_default()).collect::<String>());
            }
            continue;
        }
        // keep the start: as many characters as fit with the ellipsis, or all of them
        let (mut pos, mut width) = (0usize, 0usize);
        while width <= ourmax && pos < line.len() {
            pos += skip_escapes(&line, pos);
            if pos >= line.len() {
                break;
            }
            let w = visible_char_width(char_at(&line, pos));
            if w <= 0 || width + w as usize + ell_width <= ourmax {
                width = width.saturating_add_signed(w);
                pos += 1;
            } else {
                // at the limit: does the whole line fit?
                let mut width2 = width + w as usize;
                let mut pos2 = pos + 1;
                while pos2 < line.len() {
                    pos2 += skip_escapes(&line, pos2);
                    if pos2 >= line.len() {
                        break;
                    }
                    width2 = width2.saturating_add_signed(visible_char_width(char_at(&line, pos2)));
                    pos2 += 1;
                }
                if width2 <= ourmax {
                    pos = pos2;
                }
                break;
            }
        }
        if o.has('q') {
            if pos != line.len() {
                return 0;
            }
            continue;
        }
        if pos == line.len() {
            out.line(&line.iter().collect::<String>());
            continue;
        }
        nsub += 1;
        out.line(&line[..pos.min(line.len())].iter().chain(&ell).collect::<String>());
    }
    i32::from(nsub == 0)
}

/// fish `escape_string_var`: `_` doubles, any other byte that is no letter or digit is
/// `_XX`. One `_` closes a run of those, and a hex digit right after a run is encoded too,
/// since it would read as part of it.
fn escape_var(s: &str) -> String {
    let mut out = String::new();
    let mut in_hex = false;
    for b in s.bytes() {
        let plain = b.is_ascii_alphanumeric() && !(in_hex && matches!(b, b'0'..=b'9' | b'A'..=b'F'));
        if !plain && b != b'_' {
            out.push_str(&format!("_{b:02X}"));
            in_hex = true;
            continue;
        }
        if std::mem::take(&mut in_hex) {
            out.push('_');
        }
        out.push_str(if b == b'_' { "_" } else { "" });
        out.push(b as char);
    }
    if in_hex {
        out.push('_');
    }
    out
}

/// fish `escape_string_pcre2`: the characters PCRE2 gives a meaning to, and a newline as `\n`.
fn escape_regex(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '.' | '^' | '$' | '*' | '+' | '(' | ')' | '?' | '[' | ']' | '{' | '}' | '\\' | '|' | '-' => out.extend(['\\', c]),
            _ => out.push(c),
        }
    }
    out
}

pub(super) fn escape(s: &str, style: &str) -> String {
    match style {
        "url" => s
            .bytes()
            .map(|b| match b {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => (b as char).to_string(),
                b => format!("%{b:02X}"),
            })
            .collect(),
        "var" => escape_var(s),
        "regex" => escape_regex(s),
        // fish `escape_string` in the script style, as everywhere fish quotes a word
        _ => super::complete::escape(s),
    }
}

/// `string unescape`; `None` when the argument does not decode (fish_common
/// `unescape_string`): a `%` / `_` escape without its hex digits, a non-ASCII character in
/// the url and var styles, a malformed escape in the script style (`unescape_script`).
pub(super) fn unescape(s: &str, style: &str) -> Option<String> {
    let c: Vec<char> = s.chars().collect();
    let hex = |i: usize| c.get(i).and_then(|d| d.to_digit(16));
    match style {
        "url" => {
            let mut out = Vec::new();
            let mut i = 0;
            while i < c.len() {
                if c[i] > '\x7f' {
                    return None;
                }
                if c[i] == '%' {
                    if c.get(i + 1) == Some(&'%') {
                        out.push(b'%');
                        i += 1;
                    } else {
                        out.push((hex(i + 1)? * 16 + hex(i + 2)?) as u8);
                        i += 2;
                    }
                } else {
                    out.push(c[i] as u8);
                }
                i += 1;
            }
            Some(String::from_utf8_lossy(&out).into_owned())
        }
        "var" => {
            let mut out = Vec::new();
            let mut prev_hex = false;
            let mut i = 0;
            while i < c.len() {
                if c[i] > '\x7f' {
                    return None;
                }
                if c[i] == '_' {
                    match c.get(i + 1) {
                        None if prev_hex => break,
                        None => return None,
                        Some('_') => {
                            out.push(b'_');
                            i += 1;
                        }
                        Some(d) if d.is_ascii_digit() || ('A'..='F').contains(d) => {
                            out.push((hex(i + 1)? * 16 + hex(i + 2)?) as u8);
                            i += 2;
                            prev_hex = true;
                        }
                        // a lone `_` only separates for readability
                        Some(_) => {}
                    }
                } else {
                    out.push(c[i] as u8);
                }
                i += 1;
            }
            Some(String::from_utf8_lossy(&out).into_owned())
        }
        _ => unescape_script(s).map(|b| String::from_utf8_lossy(&b).into_owned()),
    }
}

/// fish_common `unescape_string_internal` with no flags, the script style of
/// `string unescape`. Unquoted, a backslash starts an escape (`unescape_one`); quotes are
/// dropped and switch modes. In single quotes only `\\` and `\'` escape, in double quotes
/// `\\`, `\$`, `\"` and backslash-newline. A backslash at the end is an error, an unclosed
/// quote is not. Bytes, since `\xHH` writes a raw byte.
fn unescape_script(s: &str) -> Option<Vec<u8>> {
    #[derive(PartialEq)]
    enum Mode {
        Unquoted,
        Single,
        Double,
    }
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let push = |out: &mut Vec<u8>, ch: char| out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
    let mut mode = Mode::Unquoted;
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        let next = char_at(&c, i + 1);
        match mode {
            Mode::Unquoted => match ch {
                '\\' => i += unescape_one(&c[i..], &mut out)? - 1,
                '\'' => mode = Mode::Single,
                '"' => mode = Mode::Double,
                ch => push(&mut out, ch),
            },
            Mode::Single => match (ch, next) {
                ('\\', '\\' | '\'') => {
                    push(&mut out, next);
                    i += 1;
                }
                ('\\', '\0') => return None,
                ('\'', _) => mode = Mode::Unquoted,
                (ch, _) => push(&mut out, ch),
            },
            Mode::Double => match (ch, next) {
                ('"', _) => mode = Mode::Unquoted,
                ('\\', '\0') => return None,
                ('\\', '\\' | '$' | '"') => {
                    push(&mut out, next);
                    i += 1;
                }
                // a backslash-newline is swallowed
                ('\\', '\n') => i += 1,
                (ch, _) => push(&mut out, ch),
            },
        }
        i += 1;
    }
    Some(out)
}

/// fish_common `unescape_one`: the escape at the start of `code` (a backslash), appended
/// to `out`; the number of characters it took, `None` when it is malformed. `\0`–`\777`
/// octal up to 0x7f, `\xHH`/`\XHH` a raw byte, `\uHHHH`, `\UHHHHHHHH` up to U+10FFFF, `\cX`,
/// the letter escapes, backslash-newline nothing, anything else itself. A character fish
/// reserves for its own use is an error.
fn unescape_one(code: &[char], out: &mut Vec<u8>) -> Option<usize> {
    let mut pos = 1;
    loop {
        let c = char_at(code, pos);
        pos += 1;
        let ch = match c {
            // a backslash at the end
            '\0' => return None,
            '0'..='7' | 'u' | 'U' | 'x' | 'X' => {
                let (base, chars, max, byte) = match c {
                    'u' => (16, 4, 0xFFFF, false),
                    'U' => (16, 8, 0x10FFFF, false),
                    'x' | 'X' => (16, 2, 0xFF, true),
                    _ => {
                        pos -= 1;
                        (8, 3, 0x7F, false)
                    }
                };
                let mut res: u64 = 0;
                for n in 0..chars {
                    let Some(d) = char_at(code, pos).to_digit(base) else {
                        if n == 0 {
                            return None;
                        }
                        break;
                    };
                    res = res * u64::from(base) + u64::from(d);
                    pos += 1;
                }
                if res > max {
                    return None;
                }
                if byte {
                    out.push(res as u8);
                    // adjacent byte escapes make one multibyte character together
                    if char_at(code, pos) == '\\' && matches!(char_at(code, pos + 1), 'x' | 'X') {
                        pos += 1;
                        continue;
                    }
                    return Some(pos);
                }
                char::from_u32(res as u32).unwrap_or('\u{FFFD}')
            }
            'a' => '\x07',
            'b' => '\x08',
            'c' => {
                let x = char_at(code, pos) as u32;
                pos += 1;
                if !(u32::from('@')..0x7f).contains(&x) {
                    return None;
                }
                char::from_u32(x % 32).unwrap()
            }
            'e' => '\x1b',
            'f' => '\x0c',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'v' => '\x0b',
            '\n' => return Some(pos),
            c => c,
        };
        // fish_reserved_codepoint
        if ('\u{FDD0}'..'\u{FDF0}').contains(&ch) || ('\u{F500}'..'\u{F700}').contains(&ch) {
            return None;
        }
        out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
        return Some(pos);
    }
}

// ---- printf ----------------------------------------------------------------------

/// `snprintf` with one argument, for the numeric conversions.
fn c_format<T>(spec: &str, v: T, width_hint: usize) -> String {
    let Ok(cspec) = std::ffi::CString::new(spec) else { return String::new() };
    let mut buf = vec![0u8; width_hint + 80];
    // SAFETY: `cspec` is a valid format with exactly one conversion taking a `T`, and the
    // buffer length is passed to snprintf.
    let n = unsafe { libc::snprintf(buf.as_mut_ptr().cast(), buf.len(), cspec.as_ptr(), v) };
    if n < 0 {
        return String::new();
    }
    buf.truncate((n as usize).min(buf.len() - 1));
    String::from_utf8_lossy(&buf).into_owned()
}

/// An integer argument as printf reads it: decimal, `0x` hex, leading-0 octal, or `'c` for
/// a character's code. Anything left over, or no number at all, is reported and counted
/// as a failure, while the value read so far is still used. An empty argument is 0.
fn printf_int(arg: &str, failed: &mut bool) -> i64 {
    // an empty argument is silently 0 (printf.rs `verify_numeric`)
    if arg.is_empty() {
        return 0;
    }
    if let Some(rest) = arg.strip_prefix(['\'', '"']) {
        return rest.chars().next().map_or(0, |c| c as i64);
    }
    let Ok(c) = std::ffi::CString::new(arg) else { return 0 };
    let mut end: *mut libc::c_char = std::ptr::null_mut();
    // SAFETY: `c` is NUL terminated and `end` receives a pointer into it.
    let v = unsafe { libc::strtoll(c.as_ptr(), &mut end, 0) };
    let used = (end as usize).saturating_sub(c.as_ptr() as usize);
    if used == 0 {
        eprintln!("{arg}: expected a numeric value");
        *failed = true;
        NO_NUMBER.with(|n| n.set(true));
    } else if used < arg.len() {
        eprintln!("{arg}: value not completely converted (can't convert '{}')", &arg[used..]);
        *failed = true;
    }
    v
}

thread_local! {
    /// Set when a numeric conversion got an argument with no number in it; fish stops
    /// printing there.
    static NO_NUMBER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn printf_float(arg: &str, failed: &mut bool) -> f64 {
    if arg.is_empty() {
        return 0.0;
    }
    if let Some(rest) = arg.strip_prefix(['\'', '"']) {
        return rest.chars().next().map_or(0.0, |c| c as u32 as f64);
    }
    let Ok(c) = std::ffi::CString::new(arg) else { return 0.0 };
    let mut end: *mut libc::c_char = std::ptr::null_mut();
    // SAFETY: as in `printf_int`.
    let v = unsafe { libc::strtod(c.as_ptr(), &mut end) };
    let used = (end as usize).saturating_sub(c.as_ptr() as usize);
    if used == 0 {
        eprintln!("{arg}: expected a numeric value");
        *failed = true;
        NO_NUMBER.with(|n| n.set(true));
    } else if used < arg.len() {
        eprintln!("{arg}: value not completely converted (can't convert '{}')", &arg[used..]);
        *failed = true;
    }
    v
}

/// Backslash escapes of a format or `%b` argument. Returns false after `\c`, which ends
/// all output, and the error for a `\x`, `\u` or `\U` with no hex digit after it, which
/// ends `printf` there (printf.rs `print_esc` → `fatal_error`).
fn printf_escapes(s: &str, out: &mut Vec<u8>, percent_b: bool) -> Result<bool, &'static str> {
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] != '\\' || i + 1 >= b.len() {
            let mut buf = [0u8; 4];
            out.extend_from_slice(b[i].encode_utf8(&mut buf).as_bytes());
            i += 1;
            continue;
        }
        i += 1;
        let c = b[i];
        i += 1;
        match c {
            'a' => out.push(7),
            'b' => out.push(8),
            'f' => out.push(12),
            'n' => out.push(b'\n'),
            'r' => out.push(b'\r'),
            't' => out.push(b'\t'),
            'v' => out.push(11),
            'e' => out.push(27),
            '\\' => out.push(b'\\'),
            'c' => return Ok(false),
            '0'..='7' => {
                // up to three octal digits (`%b` also takes a leading 0)
                let mut v = c.to_digit(8).unwrap_or(0);
                let mut n = 1;
                let max = if percent_b && c == '0' { 4 } else { 3 };
                while n < max && i < b.len() && b[i].is_digit(8) {
                    v = v * 8 + b[i].to_digit(8).unwrap_or(0);
                    i += 1;
                    n += 1;
                }
                out.push(v as u8);
            }
            'x' | 'u' | 'U' => {
                let max = match c {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let mut v = 0u32;
                let mut n = 0;
                while n < max && i < b.len() && b[i].is_ascii_hexdigit() {
                    v = v * 16 + b[i].to_digit(16).unwrap_or(0);
                    i += 1;
                    n += 1;
                }
                if n == 0 {
                    return Err(if c == 'x' {
                        "missing hexadecimal number in escape"
                    } else {
                        "Missing hexadecimal number in Unicode escape"
                    });
                } else if c == 'x' {
                    out.push(v as u8);
                } else if let Some(ch) = char::from_u32(v) {
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
            }
            other => {
                out.push(b'\\');
                let mut buf = [0u8; 4];
                out.extend_from_slice(other.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    Ok(true)
}

fn pad(text: &str, width: usize, left: bool) -> String {
    let n = text.chars().count();
    if n >= width {
        return text.to_string();
    }
    let fill = " ".repeat(width - n);
    if left { format!("{text}{fill}") } else { format!("{fill}{text}") }
}

fn printf(args: &[String]) -> i32 {
    let Some(fmt) = args.first() else {
        return 2;
    };
    let mut next = 1usize;
    let mut failed = false;
    let mut out: Vec<u8> = Vec::new();
    'passes: loop {
        let start = next;
        let f: Vec<char> = fmt.chars().collect();
        let mut i = 0;
        while i < f.len() {
            if f[i] == '\\' {
                // collect the escape and let the shared decoder read it
                let mut j = i + 1;
                if j < f.len() {
                    j += 1;
                    if matches!(f[j - 1], '0'..='7') {
                        while j < f.len() && j < i + 4 && f[j].is_digit(8) {
                            j += 1;
                        }
                    } else if matches!(f[j - 1], 'x' | 'u' | 'U') {
                        let max = match f[j - 1] { 'x' => 2, 'u' => 4, _ => 8 };
                        let mut n = 0;
                        while j < f.len() && n < max && f[j].is_ascii_hexdigit() {
                            j += 1;
                            n += 1;
                        }
                    }
                }
                let piece: String = f[i..j.min(f.len())].iter().collect();
                match printf_escapes(&piece, &mut out, false) {
                    Ok(true) => {}
                    Ok(false) => break 'passes,
                    Err(msg) => return printf_fatal(&out, msg),
                }
                i = j;
                continue;
            }
            if f[i] != '%' {
                let mut buf = [0u8; 4];
                out.extend_from_slice(f[i].encode_utf8(&mut buf).as_bytes());
                i += 1;
                continue;
            }
            let spec_start = i;
            i += 1;
            if f.get(i) == Some(&'%') {
                out.push(b'%');
                i += 1;
                continue;
            }
            let mut flags = String::new();
            while i < f.len() && "-+ #0'".contains(f[i]) {
                flags.push(f[i]);
                i += 1;
            }
            let mut take = |next: &mut usize, failed: &mut bool| -> i64 {
                let v = args.get(*next).map_or(0, |a| printf_int(a, failed));
                *next += 1;
                v
            };
            let mut width = String::new();
            if f.get(i) == Some(&'*') {
                let w = take(&mut next, &mut failed);
                if w < 0 {
                    flags.push('-');
                }
                width = w.abs().to_string();
                i += 1;
            } else {
                while i < f.len() && f[i].is_ascii_digit() {
                    width.push(f[i]);
                    i += 1;
                }
            }
            let mut prec: Option<String> = None;
            if f.get(i) == Some(&'.') {
                i += 1;
                let mut p = String::new();
                if f.get(i) == Some(&'*') {
                    p = take(&mut next, &mut failed).max(0).to_string();
                    i += 1;
                } else {
                    while i < f.len() && f[i].is_ascii_digit() {
                        p.push(f[i]);
                        i += 1;
                    }
                }
                prec = Some(p);
            }
            while i < f.len() && "hlLjzt".contains(f[i]) {
                i += 1;
            }
            let Some(&conv) = f.get(i) else {
                eprintln!("{}: invalid conversion specification", f[spec_start..].iter().collect::<String>());
                failed = true;
                break 'passes;
            };
            i += 1;
            let wnum: usize = width.parse().unwrap_or(0);
            let spec_tail = format!(
                "{flags}{width}{}",
                prec.as_ref().map_or(String::new(), |p| format!(".{p}"))
            );
            match conv {
                'd' | 'i' => {
                    let v = args.get(next).map_or(0, |a| printf_int(a, &mut failed));
                    next += 1;
                    if NO_NUMBER.with(|n| n.replace(false)) {
                        break 'passes;
                    }
                    out.extend_from_slice(c_format(&format!("%{spec_tail}lld"), v, wnum).as_bytes());
                }
                'u' | 'o' | 'x' | 'X' | 'c' if conv != 'c' => {
                    let v = args.get(next).map_or(0, |a| printf_int(a, &mut failed));
                    next += 1;
                    if NO_NUMBER.with(|n| n.replace(false)) {
                        break 'passes;
                    }
                    out.extend_from_slice(c_format(&format!("%{spec_tail}ll{conv}"), v as u64, wnum).as_bytes());
                }
                'f' | 'F' | 'e' | 'E' | 'g' | 'G' | 'a' | 'A' => {
                    let v = args.get(next).map_or(0.0, |a| printf_float(a, &mut failed));
                    next += 1;
                    if NO_NUMBER.with(|n| n.replace(false)) {
                        break 'passes;
                    }
                    out.extend_from_slice(c_format(&format!("%{spec_tail}{conv}"), v, wnum).as_bytes());
                }
                's' => {
                    let a = args.get(next).cloned().unwrap_or_default();
                    next += 1;
                    let a = match prec.as_deref().and_then(|p| p.parse::<usize>().ok()) {
                        Some(p) => a.chars().take(p).collect(),
                        None => a,
                    };
                    out.extend_from_slice(pad(&a, wnum, flags.contains('-')).as_bytes());
                }
                'c' => {
                    let a = args.get(next).cloned().unwrap_or_default();
                    next += 1;
                    // an empty or missing argument is a NUL (printf.rs: `argument.char_at(0)`)
                    let c = a.chars().next().unwrap_or('\0').to_string();
                    out.extend_from_slice(pad(&c, wnum, flags.contains('-')).as_bytes());
                }
                'b' => {
                    let a = args.get(next).cloned().unwrap_or_default();
                    next += 1;
                    let mut tmp = Vec::new();
                    let go_on = match printf_escapes(&a, &mut tmp, true) {
                        Ok(go_on) => go_on,
                        // (what the argument gave before the bad escape is written too)
                        Err(msg) => {
                            out.extend_from_slice(&tmp);
                            return printf_fatal(&out, msg);
                        }
                    };
                    let text = String::from_utf8_lossy(&tmp).into_owned();
                    out.extend_from_slice(pad(&text, wnum, flags.contains('-')).as_bytes());
                    if !go_on {
                        break 'passes;
                    }
                }
                other => {
                    eprintln!("{}: invalid conversion specification", f[spec_start..i].iter().collect::<String>());
                    let _ = other;
                    failed = true;
                    break 'passes;
                }
            }
        }
        // the format is reused while arguments remain and the last pass used some
        if next >= args.len() || next == start {
            break;
        }
    }
    let mut so = std::io::stdout().lock();
    let _ = so.write_all(&out);
    let _ = so.flush();
    i32::from(failed)
}

/// The output so far, then the error that ends `printf` (status 1).
fn printf_fatal(out: &[u8], msg: &str) -> i32 {
    let mut so = std::io::stdout().lock();
    let _ = so.write_all(out);
    let _ = so.flush();
    eprintln!("{msg}");
    1
}

// ---- universal variables ----------------------------------------------------------

/// fish's universal-variable file: `$XDG_CONFIG_HOME/fish/fish_variables`.
pub fn uvar_path() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
        .unwrap_or_default();
    base.join("fish").join("fish_variables")
}

/// A value as `fish_variables` spells it: letters, digits, `_` and `/` as they are,
/// everything else as `\xHH`, `\uHHHH` or `\UHHHHHHHH`.
fn uvar_encode(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '/' {
            out.push(c);
        } else if (c as u32) < 0x80 {
            out.push_str(&format!("\\x{:02x}", c as u32));
        } else if (c as u32) < 0x10000 {
            out.push_str(&format!("\\u{:04x}", c as u32));
        } else {
            out.push_str(&format!("\\U{:08x}", c as u32));
        }
    }
    out
}

fn uvar_decode(s: &str) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != '\\' || i + 1 >= b.len() {
            out.push(b[i]);
            i += 1;
            continue;
        }
        let (digits, kind) = match b[i + 1] {
            'x' => (2, 'x'),
            'u' => (4, 'u'),
            'U' => (8, 'U'),
            'n' => {
                out.push('\n');
                i += 2;
                continue;
            }
            c => {
                out.push(c);
                i += 2;
                continue;
            }
        };
        let hex: String = b[i + 2..].iter().take(digits).collect();
        match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
            Some(c) => out.push(c),
            None => out.push_str(&format!("\\{kind}{hex}")),
        }
        i += 2 + hex.chars().count();
    }
    out
}

/// Read the file and define each variable in the running shell: a list is a zsh array, an
/// exported one is tied to its exported scalar like `set -x` does.
fn uvar_load() -> i32 {
    // `-f` is fish's --no-config, under which fish neither reads nor writes the
    // universal variables: `set -U` sets the variable for this shell only
    if !crate::ported::zsh_h::isset(crate::ported::zsh_h::RCS) {
        return 0;
    }
    let Ok(text) = std::fs::read_to_string(uvar_path()) else { return 0 };
    let q = super::emit::squote;
    let mut code = String::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("SETUVAR ") else { continue };
        let mut export = false;
        let mut rest = rest;
        while let Some(flag) = rest.strip_prefix("--") {
            let (f, tail) = flag.split_once(' ').unwrap_or((flag, ""));
            export |= f == "export";
            rest = tail;
        }
        let Some((name, value)) = rest.split_once(':') else { continue };
        let items: Vec<String> = if value == "\\x1d" || value.is_empty() {
            Vec::new()
        } else {
            value.split("\\x1e").map(uvar_decode).collect()
        };
        let z = super::emit::zname(name);
        let list = items.iter().map(|v| q(v)).collect::<Vec<_>>().join(" ");
        if export {
            let tied = format!("__fx_{name}");
            let sep = if name.ends_with("PATH") { ':' } else { ' ' };
            code.push_str(&format!(
                "if (( ! ${{+{tied}}} )); then __fish_free {name}; builtin unset {name} 2>/dev/null; typeset -gxT {name} {tied} '{sep}'; fi; {tied}=({list})\n"
            ));
            super::emit::note_exported(name);
        } else {
            code.push_str(&format!("typeset -ga {z}=({list})\n"));
        }
    }
    if !code.is_empty() {
        let _ = crate::ported::exec::execute_script_zsh_pipeline(&code);
    }
    0
}

/// `set -U` (`__fish_uvar_list [-n] [-x] [-L]`): the universal variables, from the
/// file, as fish's `set` lists any scope (builtins/set.rs `list`): sorted, the value
/// escaped (`expand_escape_variable`) and cut to 60 characters and `…` when it is over
/// 64, unless `-L`; `-n` names only, `-x` the exported ones only.
fn uvar_list(args: &[String]) -> i32 {
    // `-f` is fish's --no-config, under which fish neither reads nor writes the
    // universal variables: `set -U` sets the variable for this shell only
    if !crate::ported::zsh_h::isset(crate::ported::zsh_h::RCS) {
        return 0;
    }
    let has = |f: &str| args.iter().any(|a| a == f);
    let (names_only, exported_only, long) = (has("-n"), has("-x"), has("-L"));
    let text = std::fs::read_to_string(uvar_path()).unwrap_or_default();
    let mut vars: Vec<(String, Vec<String>)> = Vec::new();
    for line in text.lines() {
        let Some(mut rest) = line.strip_prefix("SETUVAR ") else { continue };
        let mut export = false;
        while let Some(flag) = rest.strip_prefix("--") {
            let (f, tail) = flag.split_once(' ').unwrap_or((flag, ""));
            export |= f == "export";
            rest = tail;
        }
        let Some((name, value)) = rest.split_once(':') else { continue };
        if exported_only && !export {
            continue;
        }
        let items = if value == "\\x1d" || value.is_empty() { Vec::new() } else { value.split("\\x1e").map(uvar_decode).collect() };
        vars.push((name.to_string(), items));
    }
    vars.sort();
    let mut out = String::new();
    for (name, items) in vars {
        out.push_str(&name);
        if !names_only && !(items.is_empty() || items.len() == 1 && items[0].is_empty()) {
            let mut val: Vec<char> = escape_variable(&items).chars().collect();
            let shorten = !long && val.len() > 64;
            if shorten {
                val.truncate(60);
            }
            out.push(' ');
            out.extend(val);
            if shorten {
                out.push('…');
            }
        }
        out.push('\n');
    }
    print!("{out}");
    0
}

/// `__fish_uvar_write [--export] NAME VALUE…` sets a variable in the file, `-e NAME` removes it.
/// The file is rewritten whole, keeping every other line, and replaced atomically.
fn uvar_write(args: &[String]) -> i32 {
    // `-f` is fish's --no-config, under which fish neither reads nor writes the
    // universal variables: `set -U` sets the variable for this shell only
    if !crate::ported::zsh_h::isset(crate::ported::zsh_h::RCS) {
        return 0;
    }
    let (erase, export, rest) = match args.first().map(String::as_str) {
        Some("-e") => (true, false, &args[1..]),
        Some("--export") => (false, true, &args[1..]),
        _ => (false, false, args),
    };
    let Some((name, values)) = rest.split_first() else { return 1 };
    // the shell's names for tied/special variables back to fish's
    let name = match name.as_str() {
        "path" => "PATH",
        "cdpath" => "CDPATH",
        "manpath" => "MANPATH",
        n => n.strip_prefix("_fish_v_").unwrap_or(n),
    };
    let file = uvar_path();
    let old = std::fs::read_to_string(&file).unwrap_or_default();
    let mut lines: Vec<String> = old.lines().map(str::to_string).collect();
    if lines.is_empty() {
        lines.push("# This file contains fish universal variable definitions.".into());
        lines.push("# VERSION: 3.0".into());
    }
    let is_ours = |l: &String| {
        l.strip_prefix("SETUVAR ").is_some_and(|r| {
            let r = r.trim_start_matches("--export ").trim_start_matches("--path ");
            r.split(':').next() == Some(name)
        })
    };
    let had = lines.iter().any(is_ours);
    if erase && !had {
        return 0; // nothing to remove: leave the file (which may not exist) alone
    }
    lines.retain(|l| !is_ours(l));
    if !erase {
        let value = if values.is_empty() {
            "\\x1d".to_string()
        } else {
            values.iter().map(|v| uvar_encode(v)).collect::<Vec<_>>().join("\\x1e")
        };
        lines.push(format!("SETUVAR {}{name}:{value}", if export { "--export " } else { "" }));
    }
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = file.with_extension(format!("tmp{}", std::process::id()));
    let ok = std::fs::write(&tmp, lines.join("\n") + "\n").is_ok() && std::fs::rename(&tmp, &file).is_ok();
    if !ok {
        let _ = std::fs::remove_file(&tmp);
    }
    i32::from(!ok)
}

// ---- history ---------------------------------------------------------------------

/// `__fish_history_delete --exact|--prefix|--contains TERM` / `--all`: remove matching
/// commands from the persistent history (sqlite index and text file).
fn history_delete(args: &[String]) -> i32 {
    let Some(mode) = args.first() else { return 1 };
    let term = args.get(1).cloned().unwrap_or_default();
    let Ok(engine) = crate::history::HistoryEngine::new() else { return 1 };
    let drop: Box<dyn Fn(&str) -> bool> = match mode.as_str() {
        "--all" => Box::new(|_| true),
        "--exact" => Box::new(move |c| c == term),
        "--prefix" => Box::new(move |c| c.starts_with(&term)),
        _ => Box::new(move |c| c.contains(&term)),
    };
    i32::from(engine.forget(&*drop).is_err())
}

// ---- path ------------------------------------------------------------------------

// ---- count / contains ------------------------------------------------------------

/// count.rs: the arguments, plus the lines of a redirected stdin that end in a newline
/// (`echo a | count x y` is 3).
fn count(args: &[String]) -> i32 {
    let mut n = args.len();
    if stdin_redirected() {
        let mut buf = Vec::new();
        let _ = std::io::stdin().lock().read_to_end(&mut buf);
        n += buf.iter().filter(|&&b| b == b'\n').count();
    }
    println!("{n}");
    i32::from(n == 0)
}

fn contains(args: &[String]) -> i32 {
    let (mut index, mut help) = (false, false);
    let parsed = super::getopt::getopt(args, "hi", &[("help", 'h', false), ("index", 'i', false)], false, |c, _, _| {
        if c == 'h' { help = true } else { index = true }
        Ok(!help)
    });
    let operands = match parsed {
        Ok(o) => o,
        Err(e) => return err("contains", &e),
    };
    if help {
        let _ = crate::ported::exec::execute_script_zsh_pipeline("__fish_print_help contains");
        return 0;
    }
    let Some((needle, hay)) = operands.split_first() else {
        eprintln!("contains: Key not specified");
        return 1;
    };
    match hay.iter().position(|h| h == needle) {
        Some(p) => {
            if index {
                println!("{}", p + 1);
            }
            0
        }
        None => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sub_positions_follow_fish() {
        let sub = |s: &str, a: &[&str]| {
            let args: Vec<String> = a.iter().map(|x| x.to_string()).chain([s.to_string()]).collect();
            let o = string_options("sub", &args).unwrap();
            let mut out = Out::new(false, false);
            str_sub(&o, &mut out);
            String::from_utf8(out.buf).unwrap()
        };
        assert_eq!(sub("abcdef", &["-s", "2", "-l", "3"]), "bcd\n");
        assert_eq!(sub("abcdef", &["-s", "2", "-e", "4"]), "bcd\n");
        assert_eq!(sub("abcdef", &["-s", "-3"]), "def\n");
        assert_eq!(sub("abcdef", &["-e", "-2"]), "abcd\n");
    }

    #[test]
    fn escape_round_trip_and_styles() {
        assert_eq!(escape("a b", "script"), "'a b'");
        assert_eq!(escape("a b/", "url"), "a%20b/");
        assert_eq!(unescape("a%20b", "url").as_deref(), Some("a b"));
        assert_eq!(unescape("%zz", "url"), None);
        // measured on fish 4.10
        for (plain, var) in [("  a", "_20_20_a"), (" 1", "_20_31_"), ("\u{e9}_b", "_C3_A9___b"), ("a_", "a__")] {
            assert_eq!(escape(plain, "var"), var);
            assert_eq!(unescape(var, "var").as_deref(), Some(plain));
        }
        assert_eq!(escape("-n#&~\n]", "regex"), "\\-n#&~\\n\\]");
    }
}

/// Length of the token at the start of `s`: a run of word characters, else one character.
fn next_token_len(s: &str) -> usize {
    let word = s.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.')).unwrap_or(s.len());
    if word > 0 { word } else { s.chars().next().map_or(0, char::len_utf8) }
}

/// fish `expand_escape_variable` (expand.rs:229): a variable's elements as `set`
/// lists them, each in single quotes when there are several or it has a space and
/// it holds no control character fish will not quote (`is_quotable`), else escaped.
/// `__fish_escape_var ELEMENT…` leaves it in `$__fish_ev`.
fn escape_variable(elems: &[String]) -> String {
    let quotable = |s: &str| !s.chars().any(|c| "\n\t\r\x08\x1B".contains(c));
    let mut out = String::new();
    for el in elems {
        if !out.is_empty() {
            out.push(' ');
        }
        if (elems.len() > 1 || el.contains(' ')) && quotable(el) {
            out.push('\'');
            out.push_str(el);
            out.push('\'');
        } else {
            out.push_str(&super::complete::escape(el));
        }
    }
    out
}
