//! fish's located error messages, for the `--fish` drop-in.
//!
//! !!! RUST-ONLY: zsh has no counterpart. The spec is fish's own code
//! (vendor/fish): `Parser::get_backtrace` and `stack_trace` (parser.rs),
//! `ParseError::describe_with_prefix` (parse_constants.rs) and the block
//! descriptions of `append_block_description_to_stack_trace`.
//!
//! An error names where it happened: `fish: ` or `FILE (line N): ` and the text,
//! then the source line with a caret under the offending part, then one entry
//! per function call, command substitution and sourced file it happened in.
//! The translated code keeps what that needs at run time:
//! - `__fish_bt`: the blocks, innermost first and `␝`-separated, each
//!   `KIND␞FILE␞LINE[␞NAME[␞ARG…]]`
//!   where FILE and LINE are where the block was entered;
//! - `__fish_file`: the file the running code came from (empty for `-c`, an
//!   interactive line or `eval`), local to a function or a sourced file;
//! - `__fish_at`: `LINE COL LEN` of the command being run, set while its words
//!   expand;
//! - `__fish_srcfn` / `__fish_src`: the function, or the text (a command
//!   substitution's, an `eval`'s), the running code was parsed from.

use unicode_width::UnicodeWidthChar;

const SEP: char = '\x1e';

/// `__fish_error wildcard LINE COL LEN TEXT`, `__fish_error switch COUNT LINE COL LEN TEXT`, `__fish_error cmdsub STATUS LINE
/// COL LEN TEXT`, `__fish_error unknown NAME`, `__fish_error trace`.
fn run(argv: &[String]) -> i32 {
    let num = |i: usize| argv.get(i).and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
    let arg = |i: usize| argv.get(i).cloned().unwrap_or_default();
    let out = match arg(1).as_str() {
        "wildcard" => {
            let (line, col, len, text) = (num(2), num(3), num(4), arg(5));
            let word: String = text.chars().skip(col).take(len).collect();
            backtrace(
                &format!("No matches for wildcard '{word}'. See `help language#wildcards-globbing`."),
                line,
                col,
                len,
                &text,
            )
        }
        // `switch` whose subject is more than one value (parse_execution.rs
        // `run_switch_statement`; the message ends in a newline, so a blank line
        // comes before the source line)
        "switch" => backtrace(&format!("switch: Expected at most one argument, got {}\n", num(2)), num(3), num(4), num(5), &arg(6)),
        // the first thing the function being entered does is call itself
        "recursion" => {
            let msg = format!("The function '{}' calls itself immediately, which would result in an infinite loop.", arg(2));
            backtrace(&msg, num(3), num(4), num(5), &arg(6))
        }
        // `at LINE COL LEN TEXT MESSAGE`: a message where it says
        "at" => backtrace(&arg(6), num(2), num(3), num(4), &arg(5)),
        // `redir OP LINE COL LEN TEXT '' TARGET…`: is what a redirection's target expanded
        // to one it can use? (parse_execution.rs `determine_redirections`)
        "redir" => {
            let msg = match argv.get(8..) {
                Some([one]) => super::emit::redir_refusal(&arg(2), one),
                _ => Some("Invalid redirection target: ".to_string()),
            };
            let Some(msg) = msg else { return 0 };
            shell_stderr(&backtrace(&msg, num(3), num(4), num(5), &arg(6)));
            if arg(2) == "<" && arg(6).chars().skip(num(4)).take(2).eq("<(".chars()) {
                shell_stderr("If you wish to use process substitution, consider the psub command, see: `help cmds/psub`\n");
            }
            return 2;
        }
        // a completion's `-a` list, which the completer runs as an argument of
        // `__fish_cl_words` (complete.rs `ShellEval::args`): fish expands it with
        // no command around it, so a substitution failing there reports only its
        // own error, not the command it was an argument of
        "cmdsub" if arg(6).starts_with("__fish_cl_words ") => return 0,
        // (a bad index has been reported where it is: expand.rs `index`)
        "cmdsub" if arg(3) == "reported" => return 0,
        "usage" => {
            usage(&arg(2), &arg(3));
            return 2;
        }
        "cmdsub" => {
            // expand.rs:933-977: the message for the substitution's status
            let msg = match num(2) {
                124 => "Unmatched wildcard",
                127 => "Unknown command",
                121 => "Invalid arguments",
                123 => "Commandname was invalid",
                126 => "Command not executable",
                _ => "Unknown error while evaluating command substitution",
            };
            backtrace(msg, num(3), num(4), num(5), &arg(6))
        }
        // fish_command_not_found's message (__fish_default_command_not_found_handler),
        // then the error with no text that points at the command (parse_execution.rs
        // `handle_command_not_found`)
        "unknown" => {
            let at = var("__fish_at");
            let mut at = at.split(' ').map(|n| n.parse::<usize>().unwrap_or(0));
            let (line, col, len) = (at.next().unwrap_or(0), at.next().unwrap_or(0), at.next().unwrap_or(0));
            format!(
                "fish: Unknown command: {}\n{}",
                super::complete::escape(&arg(2)),
                backtrace("", line, col, len, &source_line(line))
            )
        }
        // `status print-stack-trace`, on stdout
        "trace" => {
            print!("{}", stack_trace());
            return 0;
        }
        _ => return 2,
    };
    shell_stderr(&out);
    0
}

/// What fish says of a redirection whose file would not open (`append_from_specs`,
/// src/io.rs): for a missing one, the part of the path that is.
pub fn redirect_failed(err: &std::io::Error, target: &str) {
    let mut out = format!("warning: An error occurred while redirecting file '{target}'\n");
    match err.raw_os_error() {
        Some(libc::ENOENT | libc::ENOTDIR) => {
            let mut path = std::path::Path::new(target);
            while !path.as_os_str().is_empty() {
                let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(std::path::Path::new(if target.starts_with('/') { "/" } else { "." }));
                if let Ok(md) = std::fs::metadata(parent) {
                    out.push_str(&if md.is_dir() {
                        format!("warning: Path '{}' does not exist\n", path.display())
                    } else {
                        format!("warning: Path '{}' is not a directory\n", parent.display())
                    });
                    break;
                }
                path = parent;
            }
        }
        // SAFETY: strerror returns a valid string for any number
        Some(n) => out.push_str(&format!("open: {}\n", unsafe { std::ffi::CStr::from_ptr(libc::strerror(n)) }.to_string_lossy())),
        None => {}
    }
    shell_stderr(&out);
}

/// The target of `<?` and `>?`, which carry a mark: `None` when the file `>?` would write
/// is there already, `/dev/null` for a file `<?` cannot open.
pub fn try_target(target: &str, writes: bool) -> Option<String> {
    if !writes {
        return Some(if std::fs::File::open(target).is_ok() { target } else { "/dev/null" }.to_string());
    }
    match std::fs::OpenOptions::new().write(true).create_new(true).open(target) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            shell_stderr(&format!("warning: The file '{target}' already exists\n"));
            None
        }
        _ => Some(target.to_string()),
    }
}

/// A command that is there and cannot run (parse_execution.rs `handle_command_not_found`),
/// or that the system refused to run (`exec_external_command`): fish's status for it.
pub fn not_executable(errno: i32, cmd: &str) -> i32 {
    if errno == libc::ENOEXEC {
        eprintln!("exec: Failed to execute process '{cmd}':");
        eprintln!("exec: The file is marked as an executable but could not be run by the operating system.");
        return 126;
    }
    let msg = if errno == libc::ENOTDIR {
        format!("Unknown command. A component of '{cmd}' is not a directory.")
    } else if errno == libc::ENOENT {
        shell_stderr(&{
            let (line, col, len) = at();
            format!("fish: Unknown command: {}\n{}", super::complete::escape(cmd), backtrace("", line, col, len, &source_line(line)))
        });
        return 127;
    } else {
        format!("Unknown command. '{cmd}' exists but is not an executable file.")
    };
    let (line, col, len) = at();
    shell_stderr(&backtrace(&msg, line, col, len, &source_line(line)));
    126
}

/// Where the command being run is (`__fish_at`).
fn at() -> (usize, usize, usize) {
    let at = var("__fish_at");
    let mut at = at.split(' ').map(|n| n.parse::<usize>().unwrap_or(0));
    (at.next().unwrap_or(0), at.next().unwrap_or(0), at.next().unwrap_or(0))
}

/// An error about the source text at `line`, `col`.
pub(super) fn located(msg: &str, line: usize, col: usize, len: usize, text: &str) {
    shell_stderr(&backtrace(msg, line, col, len, text));
}

/// A builtin's usage error.
pub(super) fn usage(cmd: &str, msg: &str) {
    usage_of(cmd, cmd, msg);
}

/// The same for a subcommand: `name` is what the message starts with, `cmd` what
/// the help hint names.
pub(super) fn usage_of(cmd: &str, name: &str, msg: &str) {
    eprint!("{name}: {msg}\n\n{}", trailer(cmd));
}

/// The shell's own standard error, kept when the shell starts (close-on-exec, so no
/// command inherits it).
static SHELL_STDERR: std::sync::OnceLock<i32> = std::sync::OnceLock::new();

/// Write an error report where fish writes one: to the shell's standard error, which
/// the redirections of the command or block it happened in do not move
/// (`nosuch 2>/dev/null` still says "Unknown command").
pub(super) fn shell_stderr(text: &str) {
    use std::io::Write;
    match SHELL_STDERR.get() {
        Some(&fd) if fd >= 0 => {
            // SAFETY: `fd` was duplicated at startup and is never closed; the File is
            // forgotten so dropping it does not close the descriptor
            let mut f = std::mem::ManuallyDrop::new(unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(fd) });
            let _ = f.write_all(text.as_bytes());
        }
        _ => eprint!("{text}"),
    }
}

pub(super) fn var(name: &str) -> String {
    crate::ported::params::getsparam(name).unwrap_or_default()
}

/// `$assoc[key]`.
pub(super) fn element(assoc: &str, key: &str) -> Option<String> {
    let keys = crate::ported::params::gethkparam(assoc)?;
    let vals = crate::ported::params::gethparam(assoc)?;
    keys.iter().zip(vals).find(|(k, _)| *k == key).map(|(_, v)| v)
}

/// The blocks in `__fish_bt`, innermost first: one string, `\x1d` between blocks
/// (a scalar costs a function call or substitution one `local` assignment).
fn frames() -> Vec<String> {
    var("__fish_bt").split('\x1d').filter(|f| !f.is_empty()).map(str::to_string).collect()
}

/// The user function being run (`Parser::get_function_name`).
pub(super) fn current_function() -> Option<String> {
    frames().iter().find(|f| f.starts_with("function")).and_then(|f| f.split(SEP).nth(3).map(str::to_string))
}

/// `$HOME/x` as `~/x` (`user_presentable_path`).
pub(super) fn presentable(path: &str) -> String {
    let home = var("HOME");
    match path.strip_prefix(home.as_str()) {
        Some(rest) if !home.is_empty() && (rest.is_empty() || rest.starts_with('/')) => format!("~{rest}"),
        _ => path.to_string(),
    }
}

/// Where the shell started, and the relative files read since, for after a `cd`.
static START_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
static SOURCED: std::sync::Mutex<Vec<(String, std::path::PathBuf)>> = std::sync::Mutex::new(Vec::new());

/// Note that `file` was read from the current directory.
pub(super) fn note_read(file: &str) {
    if file.starts_with('/') || file == "-" {
        return;
    }
    if let (Ok(dir), Ok(mut files)) = (std::env::current_dir(), SOURCED.lock()) {
        files.retain(|(f, _)| f != file);
        files.push((file.to_string(), dir.join(file)));
    }
}

/// The path of `file`, named where it was read.
fn where_read(file: &str) -> std::path::PathBuf {
    let noted = SOURCED.lock().ok().and_then(|files| files.iter().find(|(f, _)| f == file).map(|(_, p)| p.clone()));
    noted.unwrap_or_else(|| START_DIR.get().map_or_else(|| file.into(), |d| d.join(file)))
}

/// `cd`'s error for a directory it could not change to (src/builtins/cd.rs), status 1.
fn cd_error(argv: &[String]) -> i32 {
    let dir = argv.get(1).map(String::as_str).unwrap_or("");
    let missing = format!("The directory '{dir}' does not exist");
    let msg = if dir.is_empty() {
        "Empty directory '' does not exist".to_string()
    } else {
        match std::fs::read_dir(dir).err().and_then(|e| e.raw_os_error()) {
            Some(libc::ENOTDIR) => format!("'{dir}' is not a directory"),
            Some(libc::ELOOP) => format!("Too many levels of symbolic links: '{dir}'"),
            Some(libc::ENOENT) => match std::fs::read_link(dir) {
                Ok(to) => {
                    let link = std::path::PathBuf::from(var("PWD")).join(dir);
                    format!("'{}' is a broken symbolic link to '{}'", link.display(), to.display())
                }
                Err(_) => missing,
            },
            _ => format!("Permission denied: '{dir}'"),
        }
    };
    if crate::ported::zsh_h::interact() {
        eprintln!("cd: {msg}");
    } else {
        eprintln!("cd: {msg}\n\n{}", current_line());
    }
    1
}

/// The text of line `line` of the source the running code was parsed from.
fn source_line(line: usize) -> String {
    let nth = |src: &str, n: usize| src.split('\n').nth(n.saturating_sub(1)).unwrap_or("").to_string();
    // (a stand-in for a function of fish's says what the line is)
    let quoted = var("__fish_quoted");
    if !quoted.is_empty() {
        return quoted;
    }
    let func = var("__fish_srcfn");
    if !func.is_empty() {
        // (the lines the definition is on as written: `functions` shows `__fish_fnsrc`,
        // which fish reformats)
        let src = element("__fish_fnlines", &func).unwrap_or_default();
        let first = element("__fish_fnline", &func)
            .and_then(|l| l.parse::<usize>().ok())
            .unwrap_or(1);
        return nth(&src, line + 1 - first.min(line));
    }
    let text = var("__fish_src");
    if !text.is_empty() {
        return nth(&text, line);
    }
    let file = var("__fish_file");
    if !file.is_empty() {
        return std::fs::read_to_string(where_read(&file)).map(|s| nth(&s, line)).unwrap_or_default();
    }
    if crate::ported::zsh_h::interact() {
        let typed = crate::extensions::emulation_startup::FISH_MARK_CMDLINE.lock().map(|l| l.clone()).unwrap_or_default();
        return nth(&typed, line);
    }
    nth(&var("ZSH_EXECUTION_STRING"), line)
}

/// fish `get_backtrace` for an error with `text` at `line`/`col`/`len` of the
/// current source, whose line is `line_text`.
fn backtrace(text: &str, line: usize, col: usize, len: usize, line_text: &str) -> String {
    // (fish's interactive scope: a line typed at the prompt, not a function or a
    // substitution it runs)
    let interactive = crate::ported::zsh_h::interact() && frames().is_empty();
    let skip_caret = interactive && line == 1 && col == 0;
    let file = var("__fish_file");
    let prefix = if file.is_empty() { "fish".to_string() } else { format!("{} (line {line})", presentable(&file)) };
    let mut out = describe(text, &prefix, line_text, col, len, interactive, skip_caret);
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&stack_trace());
    out
}

/// fish `describe_with_prefix`: the message, then the line and a caret line
/// `^~~^` under the error.
fn describe(text: &str, prefix: &str, line_text: &str, col: usize, len: usize, interactive: bool, skip_caret: bool) -> String {
    if skip_caret && text.is_empty() {
        return String::new();
    }
    let mut out = if prefix.is_empty() { text.to_string() } else { format!("{prefix}: {text}") };
    if skip_caret || (interactive && line_text.is_empty() && col == 0) {
        return out;
    }
    let chars: Vec<char> = line_text.chars().collect();
    let col = col.min(chars.len());
    let len = len.min(chars.len() - col);
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(line_text);
    out.push('\n');
    for &c in &chars[..col] {
        match c {
            '\t' => out.push('\t'),
            c => out.push_str(&" ".repeat(c.width().unwrap_or(0))),
        }
    }
    out.push('^');
    let width: usize = chars[col..col + len].iter().map(|c| c.width().unwrap_or(0)).sum();
    if len > 1 && width >= 2 {
        out.push_str(&"~".repeat(width - 2));
        out.push('^');
    }
    out
}

/// fish `stack_trace`: one entry per enclosing function call, command
/// substitution and sourced file, innermost first, each followed by where it
/// was entered when that was in a file.
pub(super) fn stack_trace() -> String {
    let mut out = String::new();
    for frame in frames() {
        let mut f = frame.split(SEP);
        let (kind, file, line) = (f.next().unwrap_or(""), f.next().unwrap_or(""), f.next().unwrap_or(""));
        match kind {
            "function" => {
                out.push_str(&format!("in function '{}'", f.next().unwrap_or("")));
                let args: Vec<String> = f
                    .map(|a| if a.is_empty() { "\"\"".to_string() } else { super::complete::escape_for_insert(a) })
                    .collect();
                if !args.is_empty() {
                    out.push_str(&format!(" with arguments '{}'", args.join(" ")));
                }
                out.push('\n');
            }
            "subst" => out.push_str("in command substitution\n"),
            "source" => out.push_str(&format!("from sourcing file {}\n", presentable(f.next().unwrap_or("")))),
            _ => continue,
        }
        if !file.is_empty() {
            out.push_str(&format!("\tcalled on line {line} of file {}\n", presentable(file)));
        }
    }
    out
}

/// Functions of the user's that may run inside one another (`FISH_MAX_STACK_DEPTH`,
/// src/parser.rs).
const MAX_CALLS: usize = 129;

/// Is `name`, about to be called at nesting `level` of the engine, one call too many? Says
/// so if it is; the call then only fails, with status 1.
pub fn too_deep(level: usize, name: &str, args: &[String]) -> bool {
    use crate::ported::params::setsparam;
    // (the engine's levels include the translation's own functions, so they are never fewer)
    if level + 1 < MAX_CALLS {
        return false;
    }
    let Some(lines) = element("__fish_fnlines", name) else { return false };
    let frames = frames();
    // (a substitution, an `eval` or an event on the way takes a place)
    let inside = frames.iter().any(|f| f.starts_with("subst"))
        || crate::ported::modules::parameter::FUNCSTACK.lock().is_ok_and(|s| s.iter().any(|f| matches!(f.name.as_str(), "__fish_eval" | "__fish_fire")));
    let allowed = MAX_CALLS - usize::from(inside);
    if frames.iter().filter(|f| f.starts_with("function")).count() < allowed {
        return false;
    }
    // the error is the function's own: in its file, at its body, with this call on the stack
    let mut argv = vec![String::new(), "function".to_string(), name.to_string(), String::new()];
    argv.extend(args.iter().cloned());
    let (stack, file) = (var("__fish_bt"), var("__fish_file"));
    frame(&argv);
    setsparam("__fish_bt", &var("__fish_nf"));
    setsparam("__fish_file", &var("__fish_nfile"));
    let at = body_of(name, &lines).unwrap_or_default();
    let line = element("__fish_fnline", name).and_then(|n| n.parse().ok()).unwrap_or(1) + at.line.max(1) - 1;
    let msg = "The call stack limit has been exceeded. Do you have an accidental infinite loop?";
    shell_stderr(&backtrace(msg, line, at.col, at.len, &at.text));
    setsparam("__fish_bt", &stack);
    setsparam("__fish_file", &file);
    true
}

/// Where the body of `name` is in `lines`, the lines its definition is on.
fn body_of(name: &str, lines: &str) -> Option<super::parse::Loc> {
    use super::parse::{Cmd, Script};
    fn find(script: &Script, name: &str) -> Option<super::parse::Loc> {
        script.iter().flat_map(|st| &st.job.cmds).find_map(|(c, _)| match c {
            Cmd::Function { header, body, body_loc, .. } => {
                if header.first().and_then(|w| w.text()).as_deref() == Some(name) { Some(body_loc.clone()) } else { find(body, name) }
            }
            Cmd::If { arms, els, .. } => arms.iter().map(|(_, b)| b).chain(els).find_map(|b| find(b, name)),
            Cmd::While { body, .. } | Cmd::For { body, .. } | Cmd::Begin { body, .. } => find(body, name),
            _ => None,
        })
    }
    find(&super::parse::parse(lines).ok()?, name)
}

/// `__fish_opens OP FILE …`: can the files of these redirections be opened? Says why the
/// first that cannot be is not.
fn opens(argv: &[String]) -> i32 {
    for pair in argv[1..].chunks_exact(2) {
        let (op, file) = (&pair[0], &pair[1]);
        let mut how = std::fs::OpenOptions::new();
        // (the redirection itself truncates)
        let how = if op == "<" { how.read(true) } else { how.append(true).create(true) };
        if let Err(e) = how.open(file) {
            redirect_failed(&e, file);
            return 1;
        }
    }
    0
}

/// `__fish_frame function NAME PIPESTATUS ARG…`: the value `__fish_bt` takes in the function
/// being entered (its block, entered at `__fish_at`'s line, then the enclosing ones)
/// in `__fish_nf`,
/// and a function's own file in `__fish_nfile`, for the scope's one `local`
/// statement to take; building them here is cheaper than as words. `$?` stays as
/// it was.
fn frame(argv: &[String]) -> i32 {
    let status = crate::ported::builtin::LASTVAL.load(std::sync::atomic::Ordering::Relaxed);
    let sep = SEP.to_string();
    let mut fields = vec![argv.get(1).cloned().unwrap_or_default(), var("__fish_file")];
    if argv.get(1).map(String::as_str) == Some("function") {
        // (`function NAME PIPESTATUS ARG…`: the caller's `$pipestatus` goes to `__fish_npa`,
        // which the function's first statement reads for it)
        let name = argv.get(2).cloned().unwrap_or_default();
        // (a function autoloaded by command_not_found_handler gets the statuses the handler
        // was called with, which it hands over in `__fish_handover`)
        let handover = var("__fish_handover");
        let given = if handover.is_empty() {
            argv.get(3).cloned().unwrap_or_default()
        } else {
            crate::ported::params::setsparam("__fish_handover", "");
            handover
        };
        let statuses = given.split(' ').filter(|s| !s.is_empty()).map(str::to_string).collect();
        crate::ported::params::setaparam("__fish_npa", statuses);
        fields.push(var("__fish_at").split(' ').next().unwrap_or("").to_string());
        fields.push(name.clone());
        fields.extend(argv.iter().skip(4).cloned());
        crate::ported::params::setsparam("__fish_nfile", &element("__fish_fnfile", &name).unwrap_or_default());
    } else {
        fields.push(argv.get(2).cloned().unwrap_or_default());
    }
    let outer = var("__fish_bt");
    let mut value = fields.join(&sep);
    if !outer.is_empty() {
        value.push('\x1d');
        value.push_str(&outer);
    }
    crate::ported::params::setsparam("__fish_nf", &value);
    status
}

/// fish `full_trailer` for a builtin's usage error: where the command is
/// (`Parser::current_line`: `FILE (line N): ` or `Standard input (line N): `, the
/// line, a caret at the command, the blocks it is in), then the help hint.
pub fn trailer(cmd: &str) -> String {
    format!("{}\n(Type 'help {cmd}' for related documentation)\n", current_line())
}

/// fish `Parser::current_line`: where the command is, without the help hint.
pub(super) fn current_line() -> String {
    let at = var("__fish_at");
    let mut at = at.split(' ').map(|n| n.parse::<usize>().unwrap_or(0));
    let (line, col) = (at.next().unwrap_or(0), at.next().unwrap_or(0));
    let frames = frames();
    let in_function = frames.iter().any(|f| f.starts_with("function"));
    let interactive = crate::ported::zsh_h::interact() && frames.is_empty();
    let prefix = if !interactive || in_function {
        let file = var("__fish_file");
        if file.is_empty() { format!("Standard input (line {line})") } else { format!("{} (line {line})", presentable(&file)) }
    } else {
        String::new()
    };
    let mut out = describe("", &prefix, &source_line(line), col, 0, interactive, interactive && !in_function);
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&stack_trace());
    out
}

pub fn register_all() {
    // SAFETY: fcntl on the process's own fd 2; a failure leaves -1, and reports go to fd 2
    SHELL_STDERR.get_or_init(|| unsafe { libc::fcntl(2, libc::F_DUPFD_CLOEXEC, 10) });
    START_DIR.get_or_init(|| std::env::current_dir().unwrap_or_default());
    crate::native_cmds::register("__fish_cd_error", |argv| cd_error(argv));
    crate::native_cmds::register("__fish_frame", |argv| frame(argv));
    crate::native_cmds::register("__fish_error", |argv| run(argv));
    crate::native_cmds::register("__fish_opens", |argv| opens(argv));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_spans_the_word() {
        assert_eq!(describe("msg", "fish", "echo a*b; x", 5, 3, false, false), "fish: msg\necho a*b; x\n     ^~^");
        assert_eq!(describe("", "fish", "nosuchcmd foo", 0, 9, false, false), "fish: \nnosuchcmd foo\n^~~~~~~~^");
        // a tab before the error stays a tab; one character is a lone caret
        assert_eq!(describe("m", "f", "\tx", 1, 1, false, false), "f: m\n\tx\n\t^");
    }

    #[test]
    fn interactive_first_column_has_no_caret() {
        assert_eq!(describe("", "fish", "nosuch", 0, 6, true, true), "");
        assert_eq!(describe("m", "fish", "echo a*", 5, 2, true, false), "fish: m\necho a*\n     ^^");
    }
}
