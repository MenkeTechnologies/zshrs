//! fish AST → zsh source.
//!
//! The model: every fish variable is a list, and a zsh array is a list. A
//! variable reference expands to the elements without word splitting or empty
//! removal, and an undefined variable expands to no words at all:
//!
//! | fish | zsh |
//! |---|---|
//! | `$x` | `${x+"${x[@]}"}` (no words when unset, empty elements kept) |
//! | `"$x"` | `"${(j: :)x}"` |
//! | `$x[2]` | `"${__fcN[@]}"` after `__fish_index __fcN x 2` (no word when out of range) |
//! | `$x.txt` | `${^x}.txt` (one word per element, as fish's cartesian product) |
//! | `(cmd)` | `${(f)"$(cmd)"}` (split on newlines only) |
//!
//! Exported variables are zsh scalars (`typeset -x`), because zsh does not
//! export arrays; a list is joined with `:` for names ending in `PATH` and
//! with a space otherwise, which is also what fish puts in the environment.

use super::parse::{Cmd, Conn, DPart, Job, Loc, Part, Pipe, Redir, Script, Slice, Stmt, VarRef, Word};

/// Lowercase fish variable names that collide with zsh special parameters. A fish
/// `for path in $list` must not rewrite `$PATH`, so these live under a prefix.
pub(super) const ZSH_SPECIAL_LOWER: &[&str] = &[
    "path", "cdpath", "fpath", "manpath", "mailpath", "module_path", "signals", "options",
    "commands", "functions", "aliases", "parameters", "history", "widgets",
    "keymaps", "modules", "nameddirs", "userdirs", "galiases", "saliases", "funcstack",
    "funcfiletrace", "funcsourcetrace", "functrace", "jobtexts", "jobstates", "jobdirs",
    "builtins", "reswords", "patchars", "histchars", "termcap", "terminfo", "watch",
    "psvar", "fignore", "reply", "match", "mbegin", "mend", "zsh_eval_context", "zsh_scheduled_events", "dis_aliases", "dis_builtins", "dis_functions",
    "dis_galiases", "dis_reswords", "dis_saliases", "status", "pipestatus", "prompt",
];

/// zsh's own parameters that are ordinary, usually unset variables in fish: `$SECONDS` is
/// empty there and `set SECONDS a b` makes a list. They live under the same prefix, or
/// tied to an exported scalar when the environment had them (`is_inherited_special`).
pub(super) const ZSH_SPECIAL_UPPER: &[&str] = &[
    "ARGC", "BAUD", "CPUTYPE", "DIRSTACKSIZE", "EGID", "ENV", "ERRNO", "FCEDIT", "FIGNORE", "FPATH", "FUNCNEST",
    "GID", "HISTCHARS", "HISTCMD", "HISTFILE", "HISTSIZE", "HOST", "KEYBOARD_HACK", "KEYTIMEOUT",
    "LINENO", "LISTMAX", "LOGCHECK", "LOGNAME", "MACHTYPE", "MAIL", "MAILCHECK", "MAILPATH", "MATCH",
    "MBEGIN", "MEND", "MODULE_PATH", "NULLCMD", "OLDPWD", "OPTARG", "OPTIND", "OSTYPE", "POSTEDIT",
    "PPID", "PROMPT", "PROMPT2", "PROMPT3", "PROMPT4", "PROMPT_EOL_MARK", "PS1", "PS2", "PS3", "PS4",
    "PSVAR", "RANDOM", "READNULLCMD", "REPLY", "REPORTMEMORY", "REPORTTIME", "RPROMPT", "RPROMPT2",
    "RPS1", "RPS2", "SAVEHIST", "SECONDS", "SPROMPT", "SRANDOM", "STTY", "TERMINFO", "TERMINFO_DIRS",
    "TIMEFMT", "TMOUT", "TMPPREFIX", "TMPSUFFIX", "TRY_BLOCK_ERROR", "TRY_BLOCK_INTERRUPT", "TTY",
    "TTYIDLE", "UID", "USERNAME", "VENDOR", "WATCH", "WATCHFMT", "WORDCHARS", "ZDOTDIR", "ZSH_ARGZERO",
    "ZSH_EVAL_CONTEXT", "ZSH_EXEPATH", "ZSH_NAME", "ZSH_PATCHLEVEL", "ZSH_SCRIPT", "ZSH_SUBSHELL",
    "ZSH_VERSION",
];

/// Parameters both shells use, which the engine itself reads: a `set` stores them as the
/// scalars (or numbers) zsh has.
pub(super) const ENGINE_SCALARS: &[&str] = &[
    "HOME", "TERM", "COLUMNS", "LINES", "LANG", "LC_ALL", "LC_COLLATE", "LC_CTYPE", "LC_MESSAGES", "LC_NUMERIC", "LC_TIME",
];

/// Words that start a compound command in zsh but are plain command names in fish.
const ZSH_ONLY_RESERVED: &[&str] = &[
    "repeat", "select", "until", "foreach", "coproc", "nocorrect", "always", "[[", "((", "{", "}", "then", "elif", "fi", "do", "done", "esac",
];

/// Variables fish computes and no `for` or `set` can write (`ELECTRIC_VARIABLES`,
/// src/env/impl/var.rs).
pub(super) const READ_ONLY: &[&str] = &[
    "FISH_VERSION", "PWD", "SHLVL", "_", "fish_kill_signal", "fish_killring", "fish_pid", "history", "hostname",
    "pipestatus", "status", "status_generation", "version",
];

/// The words that are part of fish's grammar and also builtins, which only print their
/// help (`builtin_generic`, src/builtins/shared/misc.rs): what a bare `if` runs.
const GRAMMAR_BUILTINS: &[&str] = &["!", "and", "begin", "case", "else", "end", "for", "function", "if", "not", "or", "switch", "time", "while"];

/// Stands in `watched_vars` for a handler whose variable is only known at run time.
pub(super) const ANY_VARIABLE: &str = "*";

/// Marks the target of `<?` and `>?`: what to do when it is missing, or already there.
pub(crate) const REDIR_TRY: char = '\u{F708}';

/// Why fish refuses the redirection `op` to `target`, if it does.
pub(super) fn redir_refusal(op: &str, target: &str) -> Option<String> {
    if target.is_empty() {
        return Some("Invalid redirection target: ".to_string());
    }
    let fd = !op.ends_with('&') || target == "-" || target.parse::<i32>().is_ok_and(|n| n >= 0);
    (!fd).then(|| format!("Requested redirection to '{target}', which is not a valid file descriptor"))
}

#[derive(Default)]
pub struct Emitter {
    /// The source has handlers that run between statements (`--on-job-exit`, `block`).
    pub(super) events: bool,
    /// The compound commands around the one being emitted, within its function.
    block_depth: usize,
    /// Where the `set` being emitted is.
    pub(super) set_at: String,
    /// Where the job being emitted starts.
    job_at: Loc,
    /// Function nesting; `set -l` is `local` only inside one.
    pub(super) fn_depth: usize,
    /// `__fcN="$(…)"` assignments the command being emitted needs ahead of it.
    pub(super) hoists: Vec<String>,
    hoist_id: usize,
    /// A substitution in the command being emitted reports its own failure, and the
    /// command does not run after one (see [`Emitter::capture`]).
    gate_job: bool,
    /// What `$status` reads while a `set` is emitted: the status from before the
    /// `set`, which its wrapper keeps in `__fish_ss` (an assignment resets `$?`).
    pub(super) status_as: Option<&'static str>,
    /// While a function's first statement is emitted `$pipestatus` is the caller's, which
    /// `__fish_frame` keeps in `__fish_npa` (the function's opening commands replace it).
    entry_pipestatus: bool,
    /// The next statement emitted is a function body's first.
    entry_pending: bool,
    /// Lexical scopes, innermost last; see [`Frame`].
    scopes: Vec<Frame>,
    local_id: usize,
    /// Set while emitting the words of `set` and `count`, where a wildcard with no
    /// match is an empty list rather than an error.
    null_glob: bool,
    /// True while emitting a statement that only runs if the one before it succeeded or
    /// failed (`a; or set -l x …`).
    pub(super) guarded: bool,
    /// Source line of the statement being emitted (for `status line-number`).
    pub(super) cur_line: usize,
    /// The script names variables at run time or uses `eval`: its top-level and block
    /// locals are recorded in `__fish_lm` (see `dynamic_names`).
    pub(super) plain_top: bool,
    /// Variables some `--on-variable` handler in this script watches; only their
    /// `set`s are followed by the handler call.
    pub(super) watched_vars: std::collections::HashSet<String>,
    /// Lines a guarded declaration needs ahead of the whole `and`/`or` chain.
    pub(super) pre_chain: Vec<String>,
    /// The command about to be emitted reads a pipe: it is not the first of its job. fish
    /// gives `string` its stdin only then or under a stdin redirection of its own.
    piped_in: bool,
    /// The command about to be emitted has its output held back (see [`buffered_when`]).
    buffer: Option<String>,
    /// The names `function_auto_local` gave out: they may refer to the global itself.
    pub(super) auto_locals: std::collections::HashSet<String>,
    /// Emitting the body of a function that may run no command: a body that does run one
    /// clears the function's `__fish_nr` as it starts (see [`Emitter::function`]).
    track_ran: bool,
    /// Locals an erase may have turned into a reference to the next scope out (see
    /// `erase_one`): a later declaration must drop the reference first.
    pub(super) ref_locals: std::collections::HashSet<String>,
    /// The locals of the code that runs `eval`, which the evaluated text sees: fish name
    /// to zsh parameter (`ZSHRS_FISH_LOCALS`, from `__fish_lm`).
    pub(super) seeded: std::collections::HashMap<String, String>,
    /// The source reads `$pipestatus`: blocks and `not` keep it as fish does.
    pub(super) pipes: bool,
    /// The text is an `eval`'s (its number): a `set -l` in it is for the code that runs
    /// the `eval`, so the caller runs the text itself (see `Emitter::eval_cmd`).
    pub(super) eval: Option<usize>,
    /// That text declares such a local.
    pub(super) eval_locals: bool,
    /// The loops around, up to the function's body.
    pub(super) loops: usize,
    /// In the condition of an `if` or `while`: what a `return` there gives. The statement
    /// takes no branch and leaves its own status, whatever `return` was given. `!` after a
    /// `not`, which inverts what it was given.
    cond_status: Option<String>,
    /// How many of the open scopes are substitutions', which are no blocks.
    subst_frames: usize,
    /// An `eval` was emitted: a name that is no local here may be one it made.
    after_eval: bool,
    /// The commands are to be traced (see trace.rs).
    pub(super) trace: bool,
    /// The blocks around the command being emitted, within its function or substitution.
    trace_depth: usize,
    /// The commands of the pipeline being emitted are traced ahead of it.
    trace_ahead: bool,
    /// The command being emitted has `NAME=value` in front.
    trace_assigned: bool,
    /// What ends each open block, with its depth and whether it is a loop.
    trace_open: Vec<(usize, &'static str, bool)>,
}

/// One lexical scope. fish scopes `set -l` to the enclosing block (`if`, `while`,
/// `for`, `switch` case, `begin`) and to a function body; zsh has only function scope.
/// A block-local variable therefore lives under a unique zsh name for as long as its
/// block is being emitted, and a function body is a `barrier`, since a fish function
/// does not see the locals of the block it is defined in.
#[derive(Default)]
struct Frame {
    vars: std::collections::HashMap<String, String>,
    barrier: bool,
    /// The scope of `NAME=value` in front of a command: a zsh function of its own, whose
    /// `local`s end with it.
    anon: bool,
    /// The function body names variables at run time (`set $name`, `$$name`, `eval`):
    /// its locals are recorded in `__fish_lm` (see `Emitter::dynamic_names`).
    plain: bool,
    /// A function body: fish's function scope, where `set -f` and a `set` of a name
    /// that is neither local nor global put the variable.
    func: bool,
    /// The block's exported locals: the fish name and the parameter that keeps what the
    /// name was, put back when the block ends (`__fish_lx_push`, preamble.zsh).
    exports: Vec<(String, String)>,
    /// Declarations the function body starts with (see `function_auto_local`).
    entry: Vec<String>,
}

thread_local! {
    /// Names declared `set -l` outside any block or function. Kept across translations
    /// in this process, so `set -l x 1` typed at the prompt is still local to the session
    /// on the next line; a sourced file or `eval` is translated in its own process and
    /// has its own.
    static TOP_LOCALS: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

thread_local! {
    /// Names exported with `set -x` outside functions. They are kept as a zsh array
    /// (`__fx_NAME`) tied to the exported scalar, because fish exports a list but a zsh
    /// array cannot be exported. Kept across translations like [`TOP_LOCALS`].
    static TOP_EXPORTED: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

thread_local! {
    /// Names exported with `set -lx` outside blocks and functions: locals of the script,
    /// which `set -S` says.
    static TOP_LOCAL_EXPORTS: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

/// Remember whether the script's own `name` is an exported local.
pub(super) fn note_top_local_export(name: &str, local: bool) {
    TOP_LOCAL_EXPORTS.with(|t| if local { t.borrow_mut().insert(name.to_string()) } else { t.borrow_mut().remove(name) });
}

pub(super) fn is_top_local_export(name: &str) -> bool {
    TOP_LOCAL_EXPORTS.with(|t| t.borrow().contains(name))
}

/// Remember that `name` is an exported list from now on.
pub fn note_exported(name: &str) {
    TOP_EXPORTED.with(|t| t.borrow_mut().insert(name.to_string()));
}

/// The zsh parameter that holds a fish variable.
pub fn zname(name: &str) -> String {
    match name {
        "PATH" => "path".into(),
        "CDPATH" => "cdpath".into(),
        "MANPATH" => "manpath".into(),
        // variables fish always has that no zsh parameter stands for
        "fish_bind_mode" | "fish_private_mode" | "fish_killring" | "fish_history" | "status_generation" | "IFS"
        | "history" | "hostname" => format!("__fish_virt_{name}"),
        // (fish's names may start with a digit)
        n if n.starts_with(|c: char| c.is_ascii_digit()) => format!("_fish_v_{n}"),
        n if ZSH_SPECIAL_LOWER.contains(&n) && n != "pipestatus" || ZSH_SPECIAL_UPPER.contains(&n) => format!("_fish_v_{n}"),
        n => n.into(),
    }
}

/// A name of zsh's own that the environment had, which makes it an exported variable in
/// fish: kept in `__fx_NAME`, like every exported list (`mod.rs` `env_fixups`).
pub fn is_inherited_special(name: &str) -> bool {
    ZSH_SPECIAL_UPPER.contains(&name) && super::inherited_value(name).is_some()
}

/// fish makes a variable a path variable by its name when nothing says otherwise
/// (`variable_should_auto_pathvar`, env/impl/environment.rs:46).
pub fn is_auto_pathvar(name: &str) -> bool {
    name.ends_with("PATH") || name == "LANGUAGE"
}

/// A path variable fish imported from the environment, split on `:`
/// (`colon_split` in `set_in_node`, env/impl/environment.rs:940). The preamble ties it to
/// the list `__fx_NAME`, like an exported list (see `mod.rs` `env_fixups`).
pub fn is_imported_pathvar(name: &str) -> bool {
    is_auto_pathvar(name) && !matches!(name, "PATH" | "CDPATH" | "MANPATH") && !ZSH_SPECIAL_UPPER.contains(&name) && std::env::var_os(name).is_some()
}

thread_local! {
    /// Some script translated in this process uses `set --path` / `--unpath`: whether a
    /// variable is a path variable is then known only at run time (`__fish_is_pathvar`).
    static PATH_FLAGS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Some script translated in this process names `IFS`, without which a command
    /// substitution's output always splits at newlines.
    static IFS_NAMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn note_ifs(src: &str) {
    if src.contains("IFS") {
        IFS_NAMED.with(|p| p.set(true));
    }
}

/// Note a script that uses `set --path` / `--unpath`.
pub fn note_path_flags(src: &str) {
    if src.contains("--path") || src.contains("--unpath") {
        PATH_FLAGS.with(|p| p.set(true));
    }
}

pub(super) fn path_flags_seen() -> bool {
    PATH_FLAGS.with(std::cell::Cell::get)
}

/// Whether `set` stores `name` as a path variable (split on `:`, joined with `:`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PathKind {
    Never,
    Always,
    AtRunTime,
}

/// `explicit` is `--path` (true) / `--unpath` (false). Without it fish keeps what the
/// variable already was, else goes by the name (`EnvStackImpl::set`, env/impl/environment.rs:638-648).
pub(super) fn path_kind(name: &str, explicit: Option<bool>) -> PathKind {
    match explicit {
        Some(true) => PathKind::Always,
        Some(false) => PathKind::Never,
        None if path_flags_seen() => PathKind::AtRunTime,
        None if is_auto_pathvar(name) => PathKind::Always,
        None => PathKind::Never,
    }
}

/// Does translated text hold an `exit` or `return` command word?
fn leaves_shell(text: &str) -> bool {
    // (the capture code of a nested substitution, and the replay of a pipeline's
    // statuses, end in an `exit` of their own)
    let text = text.replace("exit $__fish_cs", "").replace("exit $__fish_ips", "").replace("exit $__fish_ipp", "");
    text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
        .any(|w| w == "exit" || w == "return")
}

/// A name fish can have a variable of. (One starting with a digit has another here: [`zname`].)
fn valid_param(name: &str) -> bool {
    !name.is_empty()
}

/// `'…'` for zsh.
pub fn squote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// A literal as a zsh word: bare when every character is plain, quoted otherwise.
pub fn quote_lit(s: &str) -> String {
    let plain = !s.is_empty()
        && !s.starts_with(['=', '~'])
        && s.chars().all(|c| c.is_ascii_alphanumeric() || "_./:@%+,=-".contains(c));
    if plain {
        s.to_string()
    } else {
        squote(s)
    }
}

/// Text inside a zsh double-quoted string.
fn dq_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\\' | '"' | '$' | '`' => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c == '\x7f' => {
                // leave the quotes, emit the control character, re-enter them
                out.push_str(&format!("\"$'\\x{:02x}'\"", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

impl Emitter {
    /// The zsh parameter a fish name currently refers to, block-locals included.
    pub(super) fn zn(&self, name: &str) -> String {
        if name == "pipestatus" && self.entry_pipestatus {
            return "__fish_npa".to_string();
        }
        self.local_of(name).unwrap_or_else(|| Self::global_of(name))
    }

    /// The zsh parameter of the fish local `name` visible here, if there is one.
    /// fish reads a variable from the innermost local scope that has it, then from the
    /// global scope (`EnvStackImpl::getf`, env/impl/environment.rs:366).
    pub(super) fn local_of(&self, name: &str) -> Option<String> {
        for f in self.scopes.iter().rev() {
            if let Some(m) = f.vars.get(name) {
                return Some(m.clone());
            }
            if f.barrier {
                // a function does not see the locals of the script that defines it
                return None;
            }
        }
        if self.eval.is_some() {
            return self.seeded.get(name).cloned();
        }
        TOP_LOCALS.with(|t| t.borrow().contains(name)).then(|| format!("_fl_top_{name}"))
    }

    /// The locals in view that `argparse` may set: what sets them when it has.
    fn flag_locals(&self) -> String {
        let mut names: Vec<(&String, &String)> = self.scopes.iter().flat_map(|s| s.vars.iter()).filter(|(n, z)| n.starts_with("_flag_") && n != z).collect();
        names.sort();
        names.iter().map(|(n, z)| format!("(( ${{__fish_argflags[(Ie){n}]}} )) && {z}=(\"${{{n}[@]}}\"); ")).collect()
    }

    /// The zsh parameter of the fish global `name`.
    pub(super) fn global_of(name: &str) -> String {
        if TOP_EXPORTED.with(|t| t.borrow().contains(name)) || is_imported_pathvar(name) || is_inherited_special(name) {
            return format!("__fx_{name}");
        }
        zname(name)
    }

    /// `set -e x` removed the local `x`: from here on `$x` is the next scope out again.
    /// Only when the erase runs whenever the declaration did (same block, not behind
    /// `and`/`or`) can the name simply stop being mapped; returns false otherwise, where
    /// the caller turns the local into a reference to that next scope instead.
    pub(super) fn unmap_local(&mut self, name: &str) -> bool {
        if self.guarded {
            return false;
        }
        if let Some(f) = self.scopes.last_mut() {
            return f.vars.remove(name).is_some();
        }
        if self.fn_depth == 0 {
            return TOP_LOCALS.with(|t| t.borrow_mut().remove(name));
        }
        false
    }

    /// The zsh parameter `$name` reads once the innermost local of that name is gone:
    /// the next local out, else the global (`EnvStackImpl::getf`, env/impl/environment.rs:366).
    pub(super) fn outer_of(&self, name: &str) -> String {
        let mut seen = false;
        for f in self.scopes.iter().rev() {
            if let Some(m) = f.vars.get(name) {
                if seen {
                    return m.clone();
                }
                seen = true;
            }
            if f.barrier {
                return Self::global_of(name);
            }
        }
        if seen && TOP_LOCALS.with(|t| t.borrow().contains(name)) {
            return format!("_fl_top_{name}");
        }
        Self::global_of(name)
    }

    /// Declare `name` in fish's function scope (`set -f`): the outermost scope of the
    /// enclosing function, or the script's top-level locals outside any function
    /// (`EnvStackImpl::set`, env/impl/environment.rs:665-678).
    pub(super) fn declare_function_local(&mut self, name: &str) -> String {
        let Some(at) = self.scopes.iter().rposition(|f| f.func) else {
            if self.fn_depth > 0 {
                return self.declare_local(name);
            }
            return self.declare_top_local(name);
        };
        if let Some(m) = self.scopes[at].vars.get(name) {
            return m.clone();
        }
        self.local_id += 1;
        let m = format!("_fl{}_{name}", self.local_id);
        self.scopes[at].vars.insert(name.to_string(), m.clone());
        self.register(name, &m);
        m
    }

    /// `set x …` (no scope) in a function, where `x` is not local: fish assigns the
    /// global if one exists, and otherwise makes `x` local to the function
    /// (`resolve_unspecified_scope`, env/impl/environment.rs:957). Which one is known
    /// only at run time, so the function gets a name for `x` that is declared unset on
    /// entry and, at the first assignment, becomes either a reference to the global or
    /// the function's own list. Returns that name and the text that settles it, or
    /// `None` where the plain name must stay (no function, fish's special variables).
    pub(super) fn function_auto_local(&mut self, name: &str) -> Option<(String, String)> {
        let at = self.scopes.iter().rposition(|f| f.func)?;
        let global = zname(name);
        if !self.scopes[at].barrier || (global != name && !global.starts_with("_fish_v_")) || Self::global_of(name) != global || ENGINE_SCALARS.contains(&name) {
            return None;
        }
        if matches!(name, "argv" | "PWD" | "SHLVL" | "umask" | "version" | "FISH_VERSION" | "fish_pid" | "_") {
            return None;
        }
        self.local_id += 1;
        let m = format!("_fl{}_{name}", self.local_id);
        self.auto_locals.insert(m.clone());
        let dynamic = self.dynamic_names();
        let f = &mut self.scopes[at];
        f.vars.insert(name.to_string(), m.clone());
        // (a global that exists when the function starts is what `$x` shows until then)
        f.entry.push(format!("if (( ${{+{global}}} )); then local -n {m}={global}; else local -a {m}; builtin unset {m}; fi"));
        if dynamic {
            f.entry.push(format!("__fish_lm[{name}]={m}"));
        }
        let settle = Self::auto_settle(&m, name);
        Some((m, settle))
    }

    /// The text that settles the `function_auto_local` name `m` at an assignment: the
    /// global if there is one by then, else the function's own list. Every scopeless
    /// assignment needs it, not only the first one written: the first may be on a path
    /// that does not run (`if …; set -a x …; return; end; set -a x …`).
    pub(super) fn auto_settle(m: &str, name: &str) -> String {
        let name = zname(name);
        format!("(( ${{+{m}}} )) || {{ if (( ${{+{name}}} )); then local -n {m}={name}; else local -a {m}; fi; }}")
    }

    /// The text that makes the unsettled `function_auto_local` name `m` refer to the
    /// global once there is one (after `set -g x`, before `set -e x`), or nothing when
    /// `z` is no such name.
    pub(super) fn auto_ref(&self, z: &str, name: &str) -> Option<String> {
        let name = zname(name);
        self.auto_locals
            .contains(z)
            .then(|| format!("{{ (( ${{+{z}}} )) || ! (( ${{+{name}}} )) || local -n {z}={name}; }}"))
    }

    /// Declare `name` local to the innermost scope, whatever that is, and return the zsh
    /// name it lives under.
    pub(super) fn declare_local(&mut self, name: &str) -> String {
        if self.block_level() > 0 || self.fn_depth > 0 {
            return self.declare_block_local(name);
        }
        self.declare_top_local(name)
    }

    /// A local of the script's top level.
    fn declare_top_local(&mut self, name: &str) -> String {
        if name == "fish_trace" {
            return name.to_string();
        }
        if let Some(n) = self.eval {
            self.eval_locals = true;
            let m = format!("_fle{n}_{name}");
            self.seeded.insert(name.to_string(), m.clone());
            self.register(name, &m);
            return m;
        }
        let m = format!("_fl_top_{name}");
        if TOP_LOCALS.with(|t| t.borrow_mut().insert(name.to_string())) {
            self.register(name, &m);
        }
        m
    }

    /// Does the code being emitted name variables at run time (`$$name`, `set $name …`,
    /// `eval`)? Then `__fish_lm` maps the name of each local in view to the zsh
    /// parameter it lives under, so the run-time name finds it: the script's top level
    /// keeps it global, a function body starts its own empty one (its caller's locals
    /// are not in view), and a block puts back on exit what it changed.
    pub(super) fn dynamic_names(&self) -> bool {
        match self.scopes.iter().rev().find(|f| f.barrier) {
            Some(f) => f.plain,
            None => self.plain_top,
        }
    }

    /// Record a new local in `__fish_lm` (see `dynamic_names`), ahead of the statement.
    fn register(&mut self, name: &str, z: &str) {
        if self.dynamic_names() {
            // (ahead of the statement, so it keeps the status the statement reads)
            self.pre_chain.push(format!("__fish_reg {name} {z}"));
        }
    }

    /// The `__fish_lm` entry for `name` as the static scopes now see it.
    pub(super) fn reregister(&self, name: &str) -> String {
        match self.local_of(name) {
            Some(z) => format!("__fish_lm[{name}]={z}"),
            None => format!("builtin unset '__fish_lm[{name}]'"),
        }
    }

    /// Does the innermost scope already map `name` to `to`?
    pub(super) fn is_mapped(&self, name: &str, to: &str) -> bool {
        self.scopes.last().is_some_and(|f| f.vars.get(name).is_some_and(|m| m == to))
    }

    /// The status a `return` of `given` leaves here (see `cond_status`).
    fn return_status(&self, given: &str) -> String {
        match self.cond_status.as_deref() {
            None => given.to_string(),
            Some("!") => format!("$(( ! {given} ))"),
            // (a failed condition gives back what the loop had; a true one is 0)
            Some(kept) if kept != "0" => format!("$(( {given} ? {kept} : 0 ))"),
            Some(s) => s.to_string(),
        }
    }

    /// The slot that has the global `name`, when a block's exported local hides it: the
    /// outermost block's.
    pub(super) fn global_slot(&self, name: &str) -> Option<String> {
        self.export_slot(name)?;
        let from = self.scopes.iter().rposition(|f| f.barrier).unwrap_or(0);
        self.scopes[from..].iter().find_map(|f| f.exports.iter().find(|(n, _)| n == name)).map(|(_, slot)| slot.clone())
    }

    /// The slot of `name` when what is in view is a block's exported local.
    pub(super) fn export_slot(&self, name: &str) -> Option<String> {
        for f in self.scopes.iter().rev() {
            if let Some((_, slot)) = f.exports.iter().find(|(n, _)| n == name) {
                return Some(slot.clone());
            }
            if f.barrier || f.vars.contains_key(name) {
                return None;
            }
        }
        None
    }

    /// The scope an exported local of `name` goes in: the innermost for `set -lx`, the one
    /// that has the local for a `set -x` of it.
    pub(super) fn export_scope(&self, name: &str, local: bool) -> Option<usize> {
        if local {
            return self.scopes.len().checked_sub(1);
        }
        let from = self.scopes.iter().rposition(|f| f.barrier).unwrap_or(0);
        (from..self.scopes.len()).rev().find(|i| self.scopes[*i].vars.contains_key(name))
    }

    /// Is the scope a block, and not a function's body?
    pub(super) fn is_block_scope(&self, at: usize) -> bool {
        !self.scopes[at].barrier && !self.scopes[at].anon
    }

    /// Declare `name` an exported local of the block `at`: what must run ahead of the
    /// assignment. `to` is the parameter it is read from, unless it keeps its own name.
    pub(super) fn declare_export(&mut self, name: &str, at: usize, to: Option<&str>) -> String {
        if self.scopes[at].exports.iter().any(|(n, _)| n == name) {
            return String::new();
        }
        self.local_id += 1;
        let slot = format!("__fxs{}", self.local_id);
        let outer = self.zn(name);
        self.scopes[at].exports.push((name.to_string(), slot.clone()));
        if let Some(to) = to {
            self.scopes[at].vars.insert(name.to_string(), to.to_string());
            self.register(name, to);
        }
        // (a slot of the function's own: it may call itself)
        let decl = if self.in_local_scope() { "local -a" } else { "typeset -ga" };
        let push = format!("{decl} {slot}=(); __fish_lx_push {slot} {name}");
        if !self.guarded {
            return format!("{push}; ");
        }
        // when the declaration is skipped, `$x` still reads what was in view
        self.pre_chain.push(match to {
            Some(to) if to != outer => format!("__fish_st __fish_rc; {push}; (( ${{+{outer}}} )) && typeset -ga {to}=(\"${{{outer}[@]}}\"); __fish_ret $__fish_rc"),
            _ => format!("__fish_st __fish_rc; {push}; __fish_ret $__fish_rc"),
        });
        String::new()
    }

    /// Make `name` refer to the zsh parameter `to` in the innermost scope.
    pub(super) fn map_local(&mut self, name: &str, to: &str) {
        if let Some(f) = self.scopes.last_mut() {
            f.vars.insert(name.to_string(), to.to_string());
        }
    }

    /// Is a `local` declaration legal here? Inside a function, or in a sourced file,
    /// which `source` wraps in an anonymous function so its locals die with it.
    pub(super) fn in_local_scope(&self) -> bool {
        self.fn_depth > 0 || super::source_mode() || self.eval.is_some()
    }

    /// The zsh names of the locals declared since the enclosing function began.
    pub(super) fn scope_locals(&self) -> Vec<String> {
        self.scopes.iter().rev().take_while(|f| !f.barrier).flat_map(|f| f.vars.values().cloned()).chain(self.scopes.iter().rev().find(|f| f.barrier).into_iter().flat_map(|f| f.vars.values().cloned())).collect()
    }

    /// Blocks open since the enclosing function (or the script) began.
    pub(super) fn block_level(&self) -> usize {
        self.scopes.iter().rev().take_while(|f| !f.barrier).count()
    }

    /// Register `name` as local to the innermost block and return its zsh name.
    pub(super) fn declare_block_local(&mut self, name: &str) -> String {
        // (the shell reads it, so it keeps its name)
        if name == "fish_trace" {
            return name.to_string();
        }
        if let Some(m) = self.scopes.last().and_then(|f| f.vars.get(name)) {
            return m.clone();
        }
        self.local_id += 1;
        let m = format!("_fl{}_{name}", self.local_id);
        if let Some(f) = self.scopes.last_mut() {
            f.vars.insert(name.to_string(), m.clone());
        }
        self.register(name, &m);
        m
    }

    pub fn script(&mut self, script: &Script) -> String {
        let mut out = String::new();
        let mut chain_start = 0;
        for (n, st) in script.iter().enumerate() {
            self.cur_line = st.job.line;
            self.guarded = st.conn != Conn::Seq;
            let entry = std::mem::take(&mut self.entry_pending);
            let outer_entry = std::mem::replace(&mut self.entry_pipestatus, entry);
            let job = self.job(&st.job);
            self.entry_pipestatus = outer_entry;
            self.guarded = false;
            match (n, st.conn) {
                (0, Conn::And) => out.push_str("(( ! $? )) && "),
                // skipped, `or` leaves the status it found (a `&&` would turn 0 into 1)
                (0, Conn::Or) => out.push_str("if (( $? )); then "),
                (0, _) => {}
                (_, Conn::Seq) => {
                    out.push('\n');
                    // (fish looks after a job, and a bare block is none)
                    if self.events && !is_block(&script[n - 1].job) {
                        out.push_str("__fish_reap\n");
                    }
                    chain_start = out.len();
                }
                (_, Conn::And) => out.push_str(" && "),
                (_, Conn::Or) => out.push_str(" || "),
            }
            out.push_str(&job);
            if n == 0 && st.conn == Conn::Or {
                out.push_str("\nfi");
            }
            if !self.pre_chain.is_empty() {
                let pre = std::mem::take(&mut self.pre_chain).join("\n") + "\n";
                out.insert_str(chain_start, &pre);
            }
        }
        // (the end of a file or an `eval` ends the `block` made in it)
        if self.events && self.fn_depth == 0 && self.block_depth == 0 && script_holds_block(script) {
            out.push_str("\n__fish_unblock 0");
        }
        if self.events && script.last().is_some_and(|st| !is_block(&st.job)) {
            out.push_str("\n__fish_reap");
        }
        out
    }

    /// A body, never empty: zsh rejects an empty `then`/`do`/`{}`.
    fn body(&mut self, s: &Script) -> String {
        // in a function that may run nothing, a body that runs a command records that it
        // did, keeping the status the body starts with
        let mark = self.track_ran && !may_run_nothing(s);
        self.trace_depth += 1;
        let ahead = std::mem::take(&mut self.trace_ahead);
        let track = self.track_ran;
        self.track_ran = track && !mark;
        self.scopes.push(Frame::default());
        let mut t = self.script(s);
        self.trace_ahead = ahead;
        self.trace_depth -= 1;
        let frame = self.scopes.pop().unwrap_or_default();
        // the block's locals leave `__fish_lm` with it (see `dynamic_names`)
        if self.dynamic_names() && !frame.vars.is_empty() {
            let mut names: Vec<&String> = frame.vars.keys().collect();
            names.sort();
            let restore: Vec<String> = names.into_iter().map(|n| self.reregister(n)).collect();
            // (keeping the block's status, and `$pipestatus` where it is read)
            t.push_str(&if self.pipes {
                format!("\n__fish_bp=($? \"${{pipestatus[@]}}\"); {}; __fish_ret_pipeline -s \"${{__fish_bp[@]}}\"", restore.join("; "))
            } else {
                format!("\n__fish_st __fish_bs; {}; __fish_ret $__fish_bs", restore.join("; "))
            });
        }
        if !frame.exports.is_empty() {
            let pops: Vec<String> = frame.exports.iter().rev().map(|(n, slot)| format!("__fish_lx_pop {slot} {n}")).collect();
            let pops = pops.join("; ");
            // (`always`: `break`, `continue` and `return` leave the block too)
            t = if self.pipes {
                format!("{{ {t}\n__fish_lp=($? \"${{pipestatus[@]}}\"); }} always {{ {pops}; }}; __fish_ret_pipeline -s \"${{__fish_lp[@]}}\"")
            } else {
                format!("{{ {t}\n}} always {{ {pops}; }}")
            };
        }
        self.track_ran = track;
        if t.trim().is_empty() {
            ":".into()
        } else if mark {
            format!("__fish_ret $? ${{__fish_nr::=0}}\n{t}")
        } else {
            t
        }
    }

    /// `if`/`while` conditions: the `and`/`or` chain on one line.
    fn cond(&mut self, stmts: &[Stmt]) -> String {
        self.script(&stmts.to_vec())
    }

    /// The job, after the trace of a pipeline's commands: they run at once, so their own
    /// lines would come in any order.
    fn job(&mut self, j: &Job) -> String {
        if !self.trace {
            return self.job_inner(j);
        }
        let plain = |w: &Word| !has_glob(std::slice::from_ref(w));
        let ahead = (j.cmds.len() > 1 || j.bg)
            && j.cmds.iter().all(|(c, _)| match c {
                Cmd::Simple { words, .. } => words.iter().all(|w| plain(w) && Self::assignment_parts(w).is_none()) && Self::index_error(words).is_none(),
                Cmd::WithEnv { .. } | Cmd::Function { .. } => false,
                _ => true,
            });
        let mut j = j.clone();
        let outer = std::mem::replace(&mut self.trace_ahead, ahead);
        let outer_depth = self.trace_depth;
        let mut text = String::new();
        if ahead {
            let hoists = std::mem::take(&mut self.hoists);
            for (c, _) in &mut j.cmds {
                if let Cmd::Simple { words, .. } = c {
                    self.run_substitutions(words);
                }
            }
            let stages: Vec<String> = j
                .cmds
                .iter()
                .map(|(c, _)| match c {
                    Cmd::Simple { words, .. } => {
                        let (program, words) = Self::traced_words(words);
                        let words = words.iter().map(|w| self.word_list(w)).collect::<Vec<_>>().join(" ");
                        if program { format!("{} {words}", squote(super::trace::PROGRAM)) } else { words }
                    }
                    _ => squote(super::trace::BLOCK),
                })
                .collect();
            for h in std::mem::replace(&mut self.hoists, hoists) {
                text.push_str(&format!("{h}; "));
            }
            // (what the words needed first has replaced `$?`)
            let trace = format!("__fish_trace -p {outer_depth} {}", stages.join(&format!(" {} ", squote(super::trace::NEXT))));
            text = if text.is_empty() { trace } else { format!("__fish_ps=$?; {text}__fish_ret $__fish_ps; {trace}") };
        }
        let job = self.job_inner(&j);
        self.trace_ahead = outer;
        if text.is_empty() { job } else { format!("{{ {text}\n{job}\n}}") }
    }

    /// A command's words as the trace shows them, without `command` or `builtin` in front;
    /// whether it was `command`.
    fn traced_words(words: &[Word]) -> (bool, &[Word]) {
        let decorated = words.len() > 1 && words[0].loc.is_none() && words[1].loc.is_some();
        (decorated && words[0].bare() == Some("command"), &words[usize::from(decorated)..])
    }

    /// Each word that holds a substitution becomes the list it gave, run ahead: once, for the
    /// trace and the command.
    fn run_substitutions(&mut self, words: &mut [Word]) {
        for w in words.iter_mut().filter(|w| holds_substitution(w)) {
            let list = self.word_list(w);
            self.hoist_id += 1;
            self.hoists.push(format!("__fc{}=({list})", self.hoist_id));
            w.parts = vec![Part::Raw(format!("\"${{__fc{}[@]}}\"", self.hoist_id))];
        }
    }

    fn traced(&self, what: &str) -> String {
        format!("__fish_trace {} {what}", self.trace_depth)
    }

    /// The blocks that `break`, `continue` or `return` leaves end here.
    fn traced_ends(&self, all: bool) -> String {
        let open = self.trace_open.iter().rev().take_while(|(_, _, is_loop)| all || !is_loop);
        open.map(|(depth, end, _)| format!("; __fish_trace {depth} end {end}")).collect()
    }

    fn job_inner(&mut self, j: &Job) -> String {
        // an expansion error in any command of a pipeline keeps the whole job from starting
        // (populate_job_from_job_node, src/parse_execution.rs, expands every process before
        // exec_job), and a `not` in front does not invert its 121
        if let Some(err) = j.cmds.iter().find_map(|(c, _)| match c {
            Cmd::Simple { words, redirs } => Self::index_error(words).or_else(|| Self::redir_error(redirs)),
            Cmd::If { redirs, .. } | Cmd::While { redirs, .. } | Cmd::For { redirs, .. } | Cmd::Switch { redirs, .. } | Cmd::Begin { redirs, .. } => Self::redir_error(redirs),
            _ => None,
        }) {
            return err;
        }
        if j.at.line > 0 {
            self.job_at = j.at.clone();
        }
        let mut out = String::new();
        let mut stages = Vec::new();
        // `not` inverts a status, but 127 (command not found) stays 127 in fish
        let wrap_not = j.negate && !j.bg;
        let inverts = wrap_not && self.cond_status.is_none();
        if inverts {
            self.cond_status = Some("!".into());
        }
        if j.negate && !wrap_not {
            out.push_str("! ");
        }
        for (n, (cmd, pipe)) in j.cmds.iter().enumerate() {
            self.piped_in = n > 0;
            self.buffer = buffered_when(&j.cmds, n);
            let text = self.cmd(cmd);
            stages.push(if n + 1 < j.cmds.len() { stage(&text, *pipe) } else { text });
        }
        out.push_str(&stages.concat());
        // (where `N>|` sends what the pipe does not take: see `stage`)
        let split = j.cmds[..j.cmds.len() - 1].iter().any(|(_, p)| matches!(p, Pipe::Fd(_)));
        if split {
            out = format!("{{ {{ {out}\n}} 9>&1; }}");
        }
        // fish runs a pipeline's functions in-process: when the first command is one that
        // sets a global, its output goes through a file so the global is not lost to a subshell
        if let (Some((Cmd::Simple { words, redirs }, Pipe::Out)), true) = (j.cmds.first(), j.cmds.len() > 1 && !j.bg && !split) {
            if let (Some(name), true) = (
                // (a builtin or a plain utility is no function of the kind, and the extra
                // `if` would cost `$pipestatus` its list)
                words.first().and_then(Word::bare).filter(|n| !PLAIN_PIPE_HEADS.contains(n)),
                // (a redirection of stderr alone leaves stdout for the file)
                redirs.iter().all(|r| r.fd == Some(2)),
            ) {
                self.piped_in = false;
                self.buffer = buffered_when(&j.cmds, 0);
                let head = self.cmd(&j.cmds[0].0);
                let mut rest = String::new();
                for (n, (cmd, pipe)) in j.cmds.iter().enumerate().skip(1) {
                    self.piped_in = true;
                    self.buffer = buffered_when(&j.cmds, n);
                    let text = self.cmd(cmd);
                    rest.push_str(&if n + 1 < j.cmds.len() { stage(&text, *pipe) } else { text });
                }
                // (an `if` leaves one status, so the list is kept in `__fish_ipp` and replayed
                // as a pipeline of `exit`s, which is what sets `$pipestatus`)
                let replay = (1..=j.cmds.len()).map(|i| format!("(exit $__fish_ipp[{i}])")).collect::<Vec<_>>().join(" | ");
                // (names of this function's own: what it runs may do the same)
                self.hoist_id += 2;
                let (file, st) = (format!("__fc{}", self.hoist_id - 1), format!("__fc{}", self.hoist_id));
                out = format!(
                    "if __fish_inproc {q}; then {file}=$(mktemp \"${{TMPDIR:-/tmp}}/.zrp.XXXXXX\"); {{ {head}\n}} >${file}; {st}=$?; {{ {rest}\n__fish_ipp=(${st} $pipestatus); }} <${file}; command rm -f ${file}; else {out}\n__fish_ipp=($pipestatus); fi; {replay}",
                    q = quote_lit(name)
                );
            }
        }
        if inverts {
            self.cond_status = None;
        }
        // a builtin that writes to a pipe nobody reads any more is not ended by it, as a
        // command is, and gives 0
        if self.pipes && !j.bg {
            let builtin = |c: &Cmd| super::complete::FISH_BUILTINS.iter().any(|(b, _)| *b == command_name(c));
            let fix: String = (1..j.cmds.len()).filter(|n| builtin(&j.cmds[n - 1].0)).map(|n| format!("__fish_np[{n}]=${{__fish_np[{n}]/#%141/1}}; ")).collect();
            if !fix.is_empty() {
                out = format!("{{ {out}; __fish_nrc=$? __fish_np=(\"${{pipestatus[@]}}\"); {fix}__fish_ret_pipeline -s $__fish_nrc \"${{__fish_np[@]}}\"; }}");
            }
        }
        if j.bg {
            // (jobs.rs keeps the job: the engine's own table is not visible in a subshell)
            let names: Vec<String> = j.cmds.iter().map(|(c, _)| squote(&command_name(c))).collect();
            out.push_str(&format!(" & __fish_jobreg $! {} {}", squote(&j.src), names.join(" ")));
        }
        if let Some((at, test)) = self.launch_check(j) {
            // (the commands after the one that cannot start do not start either)
            let failed = " 1".repeat(j.cmds.len() - at);
            let failed = match at {
                _ if j.bg => "__fish_ret 1".to_string(),
                0 => format!("__fish_ret_pipeline -s 1{failed}"),
                // (the pipe has no reader, which ends a command and not a builtin)
                _ => format!("{}:; __fish_ret_pipeline -s 1 ${{pipestatus[1,{at}]/#%141/0}}{failed}", stages[..at].concat()),
            };
            out = format!("if {test}; then {out}\nelse {failed}; fi");
            out = format!("{{ {out}; }}");
        }
        // (nor does it start when a wildcard in any of them matches nothing)
        let globs: Vec<&Word> = j.cmds.iter().flat_map(|(c, _)| match c {
            Cmd::Simple { words, .. } if j.cmds.len() > 1 && !matches!(command_name(c).as_str(), "set" | "count") => &words[..],
            _ => &[],
        }).filter(|w| has_glob(std::slice::from_ref(*w)) && !holds_substitution(w)).collect();
        let (tests, ifs) = self.glob_tests(&globs);
        if ifs > 0 {
            out = if self.pipes {
                format!("{{ __fish_gs=$? __fish_np=(124 124); {tests}se __fish_ret $__fish_gs; {out}\n__fish_np=($? \"${{pipestatus[@]}}\")\nfi; __fish_ret_pipeline -s \"${{__fish_np[@]}}\"; }}")
            } else {
                format!("{{ __fish_gs=$?; {tests}se __fish_ret $__fish_gs; {out}\nfi; }}")
            };
        }
        if let Some(check) = self.ready_check(j) {
            out = if self.pipes {
                format!("{{ {check}; case $__fish_rd in 0) {out}\n__fish_np=($? \"${{pipestatus[@]}}\") ;; *) __fish_np=($__fish_rd $__fish_rd) ;; esac; __fish_ret_pipeline -s \"${{__fish_np[@]}}\"; }}")
            } else {
                format!("{{ {check}; case $__fish_rd in 0) {out}\n;; *) __fish_ret $__fish_rd ;; esac; }}")
            };
        }
        // (a command that was not found keeps 127: its handler sets `__fish_xerr`, while
        // one that ran and returned 127, `command -q NAME`, is inverted like any other)
        if wrap_not {
            // (`$pipestatus` keeps the statuses as they were)
            let (keep, give) = if self.pipes {
                (" __fish_np=(\"${pipestatus[@]}\")", "; __fish_ret_pipeline -s $? \"${__fish_np[@]}\"")
            } else {
                ("", "")
            };
            out = format!("{{ {{ __fish_ss=$?; __fish_xerr=0; __fish_ret $__fish_ss; }}; {out}; __fish_nrc=$?{keep}; if (( __fish_nrc == 127 && __fish_xerr == 127 )); then __fish_ret 127; else (( __fish_nrc != 0 )); fi; }}{give}");
            if self.pipes {
                out = format!("{{ {out}; }}");
            }
        } else if self.pipes && j.cmds.len() == 1 && !j.bg && matches!(j.cmds[0].0, Cmd::Begin { .. } | Cmd::If { .. } | Cmd::While { .. } | Cmd::For { .. } | Cmd::Switch { .. }) {
            // a block leaves the `$pipestatus` of the last job in it, where zsh's becomes
            // the block's own status
            out = format!("{{ {{ {out}\n__fish_np=($? \"${{pipestatus[@]}}\") }}; __fish_ret_pipeline -s \"${{__fish_np[@]}}\"; }}");
        }
        if j.timed {
            // fish's `time` report, on stderr after the job
            return format!("{{ __fish_time_begin; {out}; __fish_time_end $?; }}");
        }
        out
    }

    /// What finds out whether the commands of a job are there, for a job that starts more than
    /// one or opens files first (ready.rs). `None` when they are all builtins.
    fn ready_check(&mut self, j: &Job) -> Option<String> {
        let opens = matches!(j.cmds.first(), Some((Cmd::Simple { redirs, .. }, _)) if !redirs.is_empty());
        if j.cmds.len() < 2 && !j.bg && !opens {
            return None;
        }
        let mut items = String::new();
        for (c, _) in &j.cmds {
            let Cmd::Simple { words, .. } = c else { continue };
            let assigned = words.iter().map_while(Self::assignment_parts).map(|(name, _)| name).collect::<Vec<_>>();
            // (`PATH=… cmd` is looked up there)
            if assigned.iter().any(|name| name == "PATH") {
                return None;
            }
            let words = &words[assigned.len()..];
            let decorated = words.len() > 1 && words[0].loc.is_none() && words[1].loc.is_some();
            let decoration = if decorated { words[0].bare().unwrap_or("") } else { "" };
            let words = &words[usize::from(decorated)..];
            let Some((command, args)) = words.split_first() else { continue };
            let Some(at) = command.loc.as_deref() else { continue };
            let builtin = |n: &str| n.starts_with("__fish_") || super::complete::FISH_BUILTINS.iter().any(|(b, _)| *b == n);
            let known = match command.text() {
                Some(name) => name.is_empty() || !matches!(decoration, "command" | "exec") && builtin(&name),
                None => !is_dynamic_command(command) || !command.parts.iter().all(is_plain_part),
            };
            if known || decoration == "builtin" {
                continue;
            }
            let mut all = vec![command];
            // (for the user's `fish_command_not_found`, when finding them out does nothing)
            if args.iter().all(|w| w.parts.iter().all(is_plain_part)) && !has_glob(args) {
                all.extend(args);
            }
            let all: Vec<String> = all.into_iter().map(|w| self.word_list(w)).collect();
            items.push_str(&format!(" {} '{} {} {}' {} $'\\x1f'", quote_lit(decoration), at.line, at.col, at.len, all.join(" ")));
        }
        (!items.is_empty()).then(|| format!("__fish_ready{items}"))
    }

    /// The first external command of a job whose redirections may not open, with the test
    /// that they do: the job stops there. (The last command of a job in front has nothing
    /// after it and fails by itself. A builtin or function that cannot start is only a
    /// status in the pipeline.)
    fn launch_check(&mut self, j: &Job) -> Option<(usize, String)> {
        let last = j.cmds.len() - usize::from(!j.bg);
        for (at, (c, _)) in j.cmds.iter().enumerate().take(last) {
            let Cmd::Simple { words, redirs } = c else { continue };
            let Some(name) = words.first().and_then(Word::text) else { continue };
            if super::complete::FISH_BUILTINS.iter().any(|(b, _)| *b == name) {
                continue;
            }
            let files: Vec<String> = redirs
                .iter()
                .filter(|r| matches!(r.op.as_str(), "<" | ">" | ">>" | "&>" | "&>>"))
                .filter(|r| r.target.text().is_none_or(|t| t != "/dev/null"))
                .filter(|r| r.target.parts.iter().all(is_plain_part))
                .map(|r| format!("{} {}", squote(&r.op), self.word_scalar(&r.target)))
                .collect();
            if !files.is_empty() {
                return Some((at, format!("(( ${{+functions[{name}]}} )) || __fish_opens {}", files.join(" "), name = quote_lit(&name))));
            }
        }
        None
    }

    /// One command. A command substitution in its words is run first, into a
    /// variable, so an output of no lines gives no words while blank lines inside the
    /// output stay words (`${(f)…}` alone can do only one of the two).
    fn cmd(&mut self, c: &Cmd) -> String {
        let (kind, redirs) = match c {
            Cmd::If { redirs, .. } => ("if", redirs),
            Cmd::While { redirs, .. } => ("while", redirs),
            Cmd::For { redirs, .. } => ("for", redirs),
            Cmd::Switch { redirs, .. } => ("switch", redirs),
            Cmd::Begin { redirs, .. } => ("begin", redirs),
            _ => return self.cmd_untraced(c),
        };
        if !self.trace {
            return self.cmd_untraced(c);
        }
        // (a block that is a process of its own is one level more, under a line without words)
        let ahead = std::mem::take(&mut self.trace_ahead);
        let own = ahead || !redirs.is_empty();
        let mut lead = if own && !ahead { format!("{}\n", self.traced(&squote(super::trace::BLOCK))) } else { String::new() };
        self.trace_depth += usize::from(own);
        if matches!(kind, "if" | "while" | "begin") {
            lead.push_str(&self.traced(kind));
            lead.push('\n');
        }
        self.trace_open.push((self.trace_depth, kind, matches!(kind, "while" | "for")));
        let text = self.cmd_untraced(c);
        self.trace_open.pop();
        let text = format!("{{ {lead}{text}\n{}\n}}", self.traced(&format!("end {kind}")));
        self.trace_depth -= usize::from(own);
        self.trace_ahead = ahead;
        text
    }

    fn cmd_untraced(&mut self, c: &Cmd) -> String {
        // (a compound command takes the pipe itself: the commands inside it do not)
        self.piped_in = std::mem::take(&mut self.piped_in) && matches!(c, Cmd::Simple { .. });
        if !self.events || !holds_block(c) {
            return self.hoisted(c, |s| s.cmd_inner(c));
        }
        if let Cmd::Simple { .. } = c {
            let depth = self.block_depth;
            return self.hoisted(c, |s| format!("__fish_bd={depth} {}", s.cmd_inner(c)));
        }
        // (a `block` inside lasts until the `end`, however it is reached)
        self.block_depth += 1;
        let text = self.hoisted(c, |s| s.cmd_inner(c));
        let depth = self.block_depth;
        self.block_depth -= 1;
        format!("{{ {text}\n__fish_unblock {depth}\n}}")
    }

    /// The text `emit` gives for `c`, after what its words needed run first.
    fn hoisted(&mut self, c: &Cmd, emit: impl FnOnce(&mut Self) -> String) -> String {
        let outer = std::mem::take(&mut self.hoists);
        let outer_gate = std::mem::take(&mut self.gate_job);
        let text = emit(self);
        let mut mine = std::mem::replace(&mut self.hoists, outer);
        let gate = std::mem::replace(&mut self.gate_job, outer_gate);
        if mine.is_empty() {
            return text;
        }
        // `$pipestatus[…]`: every command run to build the words (the index helper too)
        // replaces zsh's `$pipestatus`, so it is saved, with `$?`, by one assignment
        // before any of them, and the command reads the copy
        // (a substitution's prologue, `__fish_npa=(…)`, takes the live list itself)
        let reads = |h: &String| !h.contains("__fish_npa=(") && h.contains("${pipestatus");
        if mine.iter().any(reads) || text.contains("${pipestatus") || text.contains(")pipestatus}") {
            for h in mine.iter_mut().filter(|h| reads(h)) {
                *h = h.replace("${pipestatus", "${__fish_pss");
            }
            let text = self.cmd_hoisted(c, mine, gate, text.replace("${pipestatus", "${__fish_pss").replace(")pipestatus}", ")__fish_pss}"));
            return format!("{{ __fish_pss=(\"${{pipestatus[@]}}\") __fish_pst=$?; __fish_ret_pipeline -s $__fish_pst \"${{__fish_pss[@]}}\"; {text}; }}");
        }
        self.cmd_hoisted(c, mine, gate, text)
    }

    /// A command whose words needed commands run first (`mine`), put together.
    fn cmd_hoisted(&self, c: &Cmd, mine: Vec<String>, gate: bool, text: String) -> String {
        // a substitution that failed (see `capture`) has reported it: the command does not
        // run and its status is the substitution's
        let text = if gate {
            // (one that names the command: the statement is what fails, with 123)
            let names_command = matches!(c, Cmd::Simple { words, .. }
                if words.iter().find(|w| w.loc.is_some()).is_some_and(|w| w.parts.iter().any(|p| matches!(p, Part::Cmd(..)))));
            let status = if names_command { "123" } else { "$__fish_xe" };
            format!("{{ __fish_hs=$?; if (( __fish_xe )); then __fish_error cmdsub $__fish_xe ${{=__fish_xa}} \"$__fish_xt\"; __fish_hs={status}; __fish_xe=0; __fish_ret $__fish_hs; else __fish_ret $__fish_hs; {text}\nfi; }}")
        } else {
            text
        };
        // (only an assignment: `set -q`, `-e` and `-S` report their own status)
        let sets_variable = matches!(c, Cmd::Simple { words, .. }
            if words.first().and_then(Word::bare) == Some("set")
                && !words[1..].iter().any(|w| w.bare().is_some_and(|t| {
                    t == "--query" || t == "--erase" || t == "--show"
                        || (t.starts_with('-') && !t.starts_with("--") && t[1..].contains(['q', 'e', 'S', 'n']))
                })));
        // `set x (cmd)` leaves the status of `cmd`, unless `set` itself fails
        // (`set`, builtins/set.rs:1046)
        // building word lists must not change the `$status` the command reads
        let keeps_status = text.contains("$?") && !mine.iter().any(|h| h.contains("$(") || h.contains("${ "));
        // (text that reads its own `$?` further in, a loop's or a check's, needs the real one)
        // and so does a function (any name that is no builtin may be one)
        let live = !mine.iter().any(|h| h.contains("$(") || h.contains("${ "));
        let may_be_function = matches!(c, Cmd::Simple { words, .. }
            if words.iter().find(|w| w.loc.is_some()).is_some_and(|w| w.bare().is_none_or(|n| !super::complete::FISH_BUILTINS.iter().any(|(b, _)| *b == n))));
        if live && may_be_function || keeps_status && text.strip_prefix("{ __fish_ss=$?;").unwrap_or(&text).contains("=$?") {
            return format!("{{ __fish_ps=$?; {}; __fish_ret $__fish_ps; {text}; }}", mine.join("; "));
        }
        if sets_variable && keeps_status {
            format!(
                "{{ __fish_ps=$?; {}; __fish_cs=$?; {{ {}; }} || __fish_cs=$?; __fish_ret $__fish_cs; }}",
                mine.join("; "),
                text.replace("$?", "$__fish_ps")
            )
        } else if sets_variable {
            format!("{{ {}; __fish_cs=$?; {{ {text}; }} || __fish_cs=$?; __fish_ret $__fish_cs; }}", mine.join("; "))
        } else if keeps_status {
            format!("{{ __fish_ps=$?; {}; {}; }}", mine.join("; "), text.replace("$?", "$__fish_ps"))
        } else {
            format!("{{ {}; {text}; }}", mine.join("; "))
        }
    }

    fn cmd_inner(&mut self, c: &Cmd) -> String {
        if let Some(when) = self.buffer.take() {
            let mut bare = c.clone();
            if let Some(redirs) = redirs_of(&mut bare).map(std::mem::take) {
                let text = self.cmd_inner(&bare);
                // (`always`: a `return` in it still writes what came before)
                let held = format!("{{ __fish_bo=${{ {{ {text}\n}} always {{ builtin print -rn x; }} }}; __fish_bs=$?; builtin print -rn -- \"${{__fish_bo%x}}\"; __fish_ret $__fish_bs; }}");
                let text = if when.is_empty() { held } else { format!("if {when}; then {held}; else {text}\nfi") };
                return self.with_redirs(&text, &redirs);
            }
        }
        match c {
            Cmd::Simple { words, redirs } => self.simple(words, redirs),
            Cmd::If { arms, els, redirs } => {
                let mut out = String::new();
                for (n, (cond, body)) in arms.iter().enumerate() {
                    out.push_str(if n == 0 { "if " } else { "\nelif " });
                    if n > 0 && self.trace {
                        out.push_str(&format!("{}\n", self.traced("else if")));
                    }
                    let first = self.cond_status.is_none();
                    self.cond_status.get_or_insert_with(|| "0".into());
                    out.push_str(&self.cond(cond));
                    if first {
                        self.cond_status = None;
                    }
                    out.push_str("\nthen\n");
                    out.push_str(&self.body(body));
                }
                if let Some(e) = els {
                    out.push_str("\nelse\n");
                    if self.trace {
                        out.push_str(&format!("{}\n", self.traced("else")));
                    }
                    out.push_str(&self.body(e));
                }
                out.push_str("\nfi");
                self.with_redirs(&out, redirs)
            }
            Cmd::While { cond, body, redirs } => {
                let release = self.loop_release(body);
                let mut before = String::new();
                // (a `break` in the condition is the enclosing loop's)
                let cond = if self.cond_status.is_some() {
                    self.cond(cond)
                } else {
                    // (0 before the first turn, then the status of the body's last command)
                    self.hoist_id += 1;
                    let kept = format!("__fish_ws{}", self.hoist_id);
                    self.cond_status = Some(kept.clone());
                    let text = self.cond(cond);
                    self.cond_status = None;
                    if text.contains(&kept) {
                        before = format!("__fish_ret $? ${{${{{kept}::=-1}}:+}}\n");
                        format!("{{ __fish_wn=$?; {kept}=$(( {kept} < 0 ? 0 : __fish_wn )); __fish_ret $__fish_wn; {text}\n}}")
                    } else {
                        text
                    }
                };
                self.loops += 1;
                let text = format!("while {cond}\ndo\n{release}{}\ndone", self.body(body));
                let text = if before.is_empty() { text } else { format!("{{ {before}{text}\n}}") };
                self.loops -= 1;
                self.with_redirs(&text, redirs)
            }
            Cmd::For {
                var,
                list,
                body,
                redirs,
            } => {
                if let Some(err) = Self::index_error(list) {
                    return err;
                }
                let at = var.loc.as_deref().cloned().unwrap_or_default();
                let Some(name) = var.text() else {
                    return Self::fail(121, &at, "Unable to expand variable name ''");
                };
                if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    let msg = format!("for: {name}: invalid variable name. See `help language#shell-variable-and-function-names`\n");
                    return Self::fail(2, &at, &msg);
                }
                // a wildcard that matches nothing leaves the list without it, not an
                // error (fish `for`); `null_glob_loop` covers the words in the list, and
                // `null_glob` the ones put together ahead of it (`$dir*`, hoisted)
                let lenient = std::mem::replace(&mut self.null_glob, true);
                let items: Vec<String> = list.iter().map(|w| self.word_list(w)).collect();
                self.null_glob = lenient;
                if READ_ONLY.contains(&name.as_str()) {
                    return Self::fail(2, &at, &format!("for: {name}: cannot overwrite read-only variable"));
                }
                // the loop variable is local to the scope the loop is in and starts with
                // the value it had (`run_for_statement`): `set -l NAME $NAME`, which no
                // `--on-variable` handler hears of
                let lit = |part| Word { parts: vec![part], ..Word::default() };
                let own = Part::Var(VarRef::plain(&name));
                let any = self.watched_vars.contains(ANY_VARIABLE).then(|| name.clone());
                let watched = self.watched_vars.take(&name).or(any);
                let declare = self.set_cmd(&[lit(Part::Lit("-l".into())), lit(Part::Lit(name.clone())), lit(own)]);
                let mut event = String::new();
                if let Some(w) = watched {
                    event = format!("__fish_st __fish_rc; (( ${{+__fish_events[var:{name}]}} )) && __fish_var_event {name} SET; __fish_ret $__fish_rc\n");
                    self.watched_vars.insert(w);
                }
                let v = self.zn(&name);
                // `$status` is what the last command run in the body left, and the status
                // from before the loop when nothing ran: a list of no items, or a body of
                // no commands (parse_execution.rs `run_for_statement` sets none itself).
                // zsh's `for` would be 0 there, so an empty list skips the loop, and the
                // list is tested before the body can run another loop over the same name.
                self.loops += 1;
                let body = self.body(body);
                self.loops -= 1;
                let body = if body == ":" { "__fish_ret $?".to_string() } else { body };
                // (the list reads the status and the variables from before the loop; the
                // loop runs over a scalar of its own, since zsh's `for` would make the
                // variable, a list, a scalar)
                // (setting the variable is an event, which those held back come before)
                if self.events {
                    event.push_str(&format!("__fish_unblock {} drain\n", self.block_depth));
                }
                self.hoist_id += 1;
                let it = format!("__fc{}", self.hoist_id);
                let traced = if self.trace { format!("{}\n", self.traced("for \"${__fish_fl[@]}\"")) } else { String::new() };
                let text = format!(
                    "{{ __fish_fs=$?; __fish_fl=({})\n__fish_ret $__fish_fs; {traced}{declare}\nif (( $#__fish_fl )); then __fish_ret $__fish_fs\nfor {it} in \"${{__fish_fl[@]}}\"\ndo\n{{ __fish_st __fish_fs; {v}=(\"${it}\"); __fish_ret $__fish_fs; }}\n{event}{body}\ndone\nelse __fish_ret $__fish_fs; fi\n}}",
                    items.join(" ").replace("$?", "$__fish_fs")
                );
                let text = self.with_redirs(&text, redirs);
                if has_glob(list) {
                    null_glob_loop(&text)
                } else {
                    text
                }
            }
            Cmd::Switch {
                subject,
                cases,
                redirs,
            } => {
                if let Some(err) = Self::index_error(std::slice::from_ref(subject)) {
                    return err;
                }
                // the subject is expanded as an argument is: a wildcard matching nothing
                // is fish's wildcard error (status 124) unless the word's variables were
                // empty, and more than one value is an error (status 2,
                // parse_execution.rs `run_switch_statement`)
                let list = self.word_list(subject);
                let at = subject.loc.as_deref().cloned().unwrap_or_default();
                let place = format!("{} {} {} {}", at.line, at.col, at.len, squote(&at.text));
                let mut out = String::from("{ __fish_sws=$?; ");
                if has_glob(std::slice::from_ref(subject)) {
                    let words = self.word_list(&literal_wildcards(subject));
                    out.push_str(&format!(
                        "() {{ builtin setopt localoptions nullglob; __fish_swv=({list}) }} \"$@\"\n\
                         if (( ! ${{#__fish_swv}} )) && () {{ set -- {words}; (( $# )) }} \"$@\"; then \
                         __fish_xerr=124; __fish_error wildcard {place}; __fish_ret 124; el"
                    ));
                } else {
                    out.push_str(&format!("__fish_swv=({list})\n"));
                }
                out.push_str(&format!(
                    "if (( ${{#__fish_swv}} > 1 )); then __fish_error switch ${{#__fish_swv}} {place}; __fish_ret 2; else __fish_ret $__fish_sws\n"
                ));
                if self.trace {
                    out.push_str(&format!("{}\n", self.traced("switch \"${__fish_swv[@]}\"")));
                }
                // patterns that expand (a variable, a substitution, an unquoted `*`, which
                // matches files first) are a command's arguments, one test per `case`
                if cases.iter().any(|(pats, _)| pats.iter().any(|p| p.text().is_none())) {
                    let word = |part| Word { parts: vec![part], ..Word::default() };
                    for (n, (pats, body)) in cases.iter().enumerate() {
                        let mut words = vec![word(Part::Lit("__fish_case".into())), word(Part::Raw("\"${__fish_swv[1]-}\"".into()))];
                        words.extend(pats.iter().cloned());
                        let test = self.cmd(&Cmd::Simple { words, redirs: Vec::new() });
                        out.push_str(&format!("{} {test}\nthen\n__fish_ret $__fish_sws\n", if n == 0 { "if" } else { "elif" }));
                        let text = self.body(body);
                        out.push_str(if text == ":" { "__fish_ret $?" } else { &text });
                        out.push('\n');
                    }
                    out.push_str("else __fish_ret $__fish_sws\nfi\nfi; }");
                    return self.with_redirs(&out, redirs);
                }
                out.push_str("case ${__fish_swv[1]-} in\n");
                // with no case matched, or an empty one, `$status` stays as it was
                // (parse_execution.rs `run_switch_statement` runs no job then)
                for (pats, body) in cases {
                    let pats: Vec<String> = pats.iter().map(|p| self.case_pattern(p)).collect();
                    let body = self.body(body);
                    let body = if body == ":" { "__fish_ret $?".to_string() } else { body };
                    out.push_str(&format!("({})\n{body}\n;;\n", pats.join("|")));
                }
                out.push_str("(*) __fish_ret $? ;;\nesac\nfi; }");
                self.with_redirs(&out, redirs)
            }
            Cmd::Function { header, body, src, body_src, lines, line, loc, recursion, .. } => {
                let text = self.function(header, body, [src, body_src, lines], *line, loc, recursion.as_ref());
                if !self.trace {
                    return text;
                }
                let words: Vec<String> = header.iter().filter(|w| !holds_substitution(w)).map(|w| self.word_list(w)).collect();
                format!("{{ {}\n{text}\n}}", self.traced(&format!("function {}", words.join(" "))))
            }
            Cmd::WithEnv { assigns, inner } => {
                // the assignments live for the duration of the compound command
                let vars: Vec<String> = assigns.iter().filter_map(|w| self.assignment(w)).collect();
                self.fn_depth += 1;
                self.scopes.push(Frame { anon: true, ..Frame::default() });
                let text = self.cmd(inner);
                self.scopes.pop();
                self.fn_depth -= 1;
                format!("() {{\nlocal -x {}\n{text}\n}} \"$@\"", vars.join(" "))
            }
            Cmd::Begin { body, redirs } => {
                // an empty block leaves `$status` alone (parse_execution.rs `run_begin_statement`
                // runs no job)
                let body = self.body(body);
                let body = if body == ":" { "__fish_ret $?".to_string() } else { body };
                self.with_redirs(&format!("{{\n{body}\n}}"), redirs)
            }
        }
    }

    /// What starts each turn of a `while`: the last turn's `block` is over.
    fn loop_release(&self, body: &Script) -> String {
        if self.events && script_holds_block(body) {
            format!("__fish_unblock {}\n", self.block_depth)
        } else {
            String::new()
        }
    }

    /// A `case` pattern. fish compares with its wildcard matcher where only `*` is
    /// special (checked: `case "a?c"` does not match `abc`), so everything else is
    /// escaped.
    fn case_pattern(&mut self, w: &Word) -> String {
        match w.text() {
            // (an empty pattern matches the empty string; zsh's `()` is not a pattern)
            Some(t) if t.is_empty() => "''".to_string(),
            Some(t) => {
                // fish's pattern text (parse_util `unescape_wildcards`): `\*` is a
                // literal `*`, `\\` stays two backslashes, any other backslash is
                // literal (`?` is no wildcard, so `\?` is two characters too):
                // `case "a\*"` matches only `a*`
                let lit = |c: char| match c {
                    c if c.is_ascii_alphanumeric() || c == '_' => c.to_string(),
                    c if (c as u32) < 0x20 => format!("$'\\x{:02x}'", c as u32),
                    // (zsh drops an escaped blank at the end of a pattern)
                    ' ' => "' '".to_string(),
                    c => format!("\\{c}"),
                };
                let mut out = String::new();
                let mut chars = t.chars().peekable();
                while let Some(c) = chars.next() {
                    match (c, chars.peek()) {
                        ('*', _) => out.push('*'),
                        ('\\', Some('*')) => {
                            out.push_str(&lit('*'));
                            chars.next();
                        }
                        ('\\', Some('\\')) => {
                            out.push_str(&lit('\\').repeat(2));
                            chars.next();
                        }
                        (c, _) => out.push_str(&lit(c)),
                    }
                }
                out
            }
            // a variable holds patterns, one per element
            None => {
                let s = self.word_scalar(w);
                match s.strip_prefix("\"${(j: :)").and_then(|r| r.strip_suffix("}\"")) {
                    Some(name) if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') => format!("${{~${{(j:|:){name}}}}}"),
                    _ => s,
                }
            }
        }
    }

    fn function(&mut self, header: &[Word], body: &Script, [src, body_src, lines]: [&str; 3], line: usize, loc: &Loc, recursion: Option<&Loc>) -> String {
        // (a word to expand first stands for itself here, and the whole header is read again
        // when the definition runs)
        let computed = header.iter().any(|w| w.text().is_none());
        let words: Vec<String> = header.iter().enumerate().map(|(n, w)| w.text().unwrap_or_else(|| format!("__fish_dyn{n}"))).collect();
        let head = match super::function::parse(&words) {
            Ok(h) => h,
            Err(msg) if !computed => return Self::fail(2, loc, &format!("function: {msg}")),
            // (`function f (…) -V x`: a word may be none, or an option and its value)
            Err(_) => {
                let known: Vec<String> = words.iter().enumerate().filter(|(n, w)| *n == 0 || !w.starts_with("__fish_dyn")).map(|(_, w)| w.clone()).collect();
                super::function::parse(&known).unwrap_or_else(|_| super::function::Header { name: words[0].clone(), ..Default::default() })
            }
        };
        let shown_header = head.canonical();
        let super::function::Header { name, argnames, description, inherit, wraps, no_shadow, events } = head;
        let run_header = computed.then(|| {
            let words: Vec<String> = header.iter().map(|w| self.word_list(w)).collect();
            format!("__fish_function_header {}", words.join(" "))
        });
        // the name as the definition's code spells it, and as the function itself does
        let q = if computed { "$__fish_dn".to_string() } else { quote_lit(&name) };
        let own = if computed { "\"${funcstack[1]}\"".to_string() } else { q.clone() };
        // `--inherit-variable NAME`: the function starts with its own copy of NAME as it
        // was when the function was defined, kept in a global named after both
        let inherited: Vec<(String, String, String)> = inherit
            .iter()
            .filter(|v| valid_param(v))
            .map(|v| {
                let hex: String = name.bytes().map(|b| format!("{b:02x}")).collect();
                // (a name only known when it runs: in `__fish_ik`, with the variable's)
                let key = if computed { format!("${{(P)__fish_ik}}{v}") } else { format!("__fish_inh_{hex}_{v}") };
                (v.clone(), self.zn(v), key)
            })
            .collect();
        self.fn_depth += 1;
        let outer_eval = std::mem::take(&mut self.after_eval);
        let outer_loops = std::mem::take(&mut self.loops);
        let outer_cond = self.cond_status.take();
        let outer_trace = (std::mem::take(&mut self.trace_depth), std::mem::take(&mut self.trace_open));
        // the body is the function's own scope: its locals are `local`, under names no
        // function it calls can see
        // (`--no-scope-shadowing` keeps the locals of where it is defined in view)
        self.scopes.push(Frame {
            barrier: !no_shadow,
            plain: uses_dynamic_names(body),
            func: true,
            ..Frame::default()
        });
        let mut inner = String::new();
        let outer_pre = self.pre_chain.len();
        for (v, z, key) in &inherited {
            let m = self.declare_block_local(v);
            // a variable that was unset when the function was defined is not inherited:
            // the function sees whatever the name holds when it runs
            if computed {
                inner.push_str(&format!("local __fish_ik=__fish_inh_${{${{funcstack[1]}}//[^A-Za-z0-9_]/_}}_{v}\nif (( ${{(P)+__fish_ik}} )); then local -a {m}=(\"${{(@P)__fish_ik}}\"); else local -a {m}=(\"${{(@){z}}}\"); fi\n"));
                continue;
            }
            inner.push_str(&format!("if (( ${{+{key}}} )); then local -a {m}=(\"${{{key}[@]}}\"); else local -a {m}=(\"${{(@){z}}}\"); fi\n"));
        }
        for (k, a) in argnames.iter().enumerate() {
            let m = self.declare_block_local(a);
            inner.push_str(&format!("local -a {m}=(\"${{(@)argv[{},{}]}}\")\n", k + 1, k + 1));
        }
        // (the argument names' `__fish_lm` entries, see `dynamic_names`)
        for r in self.pre_chain.split_off(outer_pre) {
            inner.push_str(&format!("{r}\n"));
        }
        let dynamic = self.dynamic_names();
        // a function that ran no command at all returns 0 (exec.rs
        // `get_performer_for_function`, `was_empty`). When the body may run none (its
        // statements are loops, blocks and switches whose bodies can all go unrun),
        // `__fish_nr` stays 1 until a body that runs a command starts, and the end of the
        // function turns its status into 0 if it is still 1.
        let track = std::mem::replace(&mut self.track_ran, !body.is_empty() && may_run_nothing(body));
        let tracked = self.track_ran;
        self.entry_pending = true;
        let outer_depth = std::mem::take(&mut self.block_depth);
        let text = match recursion {
            Some(at) => format!("__fish_error recursion {own} {}\n__fish_ret 1", Self::place(at, "")),
            None => self.script(body),
        };
        self.block_depth = outer_depth;
        self.entry_pending = false;
        self.track_ran = track;
        if let Some(f) = self.scopes.pop() {
            for d in f.entry {
                inner.insert_str(0, &format!("{d}\n"));
            }
        }
        // a function starts with no locals in view
        if dynamic && !no_shadow {
            inner.insert_str(0, "local -A __fish_lm\n");
        }
        // the block fish's error messages list (fish/report.rs): the call, where it was
        // made (`__fish_at`, set by the calling command) and its arguments; the
        // function's own file and source and `__fish_xerr` (see `capture`). `$status`
        // starts as the caller's, as in fish.
        // and the translation's temporaries (`__fc1`, `__fa2`, `__fi3_0`) of its own: they
        // are numbered from 1 in every translation, so a function it calls would reuse them
        let temps = temporaries(&format!("{inner}{text}"));

        inner.insert_str(
            0,
            &format!(
                "__fish_frame function {own} \"${{(j: :)pipestatus}}\" \"$@\"; local __fish_fs=$? __fish_bt=$__fish_nf __fish_file=$__fish_nfile __fish_srcfn={own} __fish_xerr=0{temps}{}\n",
                if self.trace { " __fish_td=$(( __fish_tl + 2 ))" } else { "" }
            ),
        );
        // (the declarations above have reset `$?`: the caller's status, kept in
        // `__fish_fs`, is what the body starts with)
        inner.push_str("__fish_ret $__fish_fs\n");
        if tracked {
            inner.push_str(&format!(
                "{{ __fish_es=$?; local __fish_nr=1; __fish_ret $__fish_es; }}\n{text}\n__fish_ret $(( __fish_nr ? 0 : $? ))"
            ));
        } else {
            inner.push_str(if text.trim().is_empty() { ":" } else { &text });
        }
        self.fn_depth -= 1;
        self.after_eval = outer_eval;
        self.loops = outer_loops;
        self.cond_status = outer_cond;
        (self.trace_depth, self.trace_open) = outer_trace;
        let mut out = format!("function {q} {{\n{inner}\n}}");
        // what `functions NAME`, `type` and `funcsave` show: the definition as written, with
        // the header line in fish's canonical spelling
        let rest = format!("\n{body_src}{}end", if body_src.ends_with('\n') { "" } else { "\n" });
        let shown = if computed { format!("$__fish_dh{}", squote(&rest)) } else { squote(&format!("{shown_header}{rest}")) };
        if sets_global(src) {
            out.push_str(&format!("\n__fish_gset[{q}]=1"));
        }
        for (v, z, key) in &inherited {
            if computed {
                out.push_str(&format!("\n__fish_ik=__fish_inh_${{__fish_dn//[^A-Za-z0-9_]/_}}_{v}; builtin unset $__fish_ik; (( ${{+{z}}} )) && : ${{(PA)__fish_ik::=\"${{(@){z}[@]}}\"}}"));
                continue;
            }
            out.push_str(&format!("\nbuiltin unset {key}; (( ${{+{z}}} )) && typeset -ga {key}=(\"${{(@){z}[@]}}\")"));
        }
        out.push_str(&format!(
            "\n__fish_fnsrc[{q}]={}; __fish_fnlines[{q}]={}; __fish_fnline[{q}]={line}; __fish_fnfile[{q}]=\"${{__fish_srcfile:-$__fish_file}}\"",
            shown,
            squote(lines),
        ));
        out.push_str(&format!("\n__fish_fndesc[{q}]={}", if computed { "$__fish_dd".into() } else { squote(&description) }));
        out.push_str(&format!("\n__fish_fnshadow[{q}]={}", if no_shadow { "1" } else { "''" }));
        // (a new definition starts without the handlers of the old one)
        out.push_str(&format!("\n__fish_forget_events {q}"));
        let place = Self::place(loc, "");
        if let Some(read) = run_header {
            // fish `function --wraps`: the function completes like the wrapped command
            // (`complete_add_wrapper`)
            return format!(
                "if {read}; then\n{out}\n__fish_function_handlers {place}\nelse __fish_error at {} \"$__fish_dn\"; __fish_ret 2; fi",
                place.strip_suffix(" ''").unwrap_or(&place)
            );
        }
        for (kind, value) in &events {
            out.push_str(&format!("\n__fish_on_{} {} {q}{}", kind.name(), squote(value), if value == "caller" { format!(" {place}") } else { String::new() }));
        }
        for w in &wraps {
            out.push_str(&format!("\n__fish_complete_wrap {q} {}", quote_lit(w)));
        }
        out
    }

    // ---- simple commands --------------------------------------------------------

    /// The error the words' own text already decides (see `Word::error`), which keeps the
    /// command from running (status 121).
    fn index_error(words: &[Word]) -> Option<String> {
        let (msg, at) = words.iter().find_map(|w| w.error.as_deref())?;
        Some(Self::fail(121, at, msg))
    }

    /// Text that reports `msg` at `at` and leaves `status`, the way fish refuses to run a
    /// command whose expansion failed.
    pub(super) fn fail(status: i32, at: &Loc, msg: &str) -> String {
        format!("{{ __fish_error at {}; __fish_xerr={status}; __fish_ret {status}; }}", Self::place(at, msg))
    }

    /// The operands of `__fish_error at`.
    fn place(at: &Loc, msg: &str) -> String {
        format!("{} {} {} {} {}", at.line, at.col, at.len, squote(&at.text), squote(msg))
    }

    /// A redirection fish refuses before anything runs (`determine_redirections`,
    /// src/parse_execution.rs): its target is empty, or no descriptor where one is needed.
    fn redir_error(rs: &[Redir]) -> Option<String> {
        rs.iter().find_map(|r| {
            let target = r.target.text()?;
            let msg = redir_refusal(&r.op, &target)?;
            Some(Self::fail(2, &r.loc, &msg))
        })
    }

    /// `text`, a command with the redirections `rs`, run only when the targets that
    /// expand at run time turn out usable. Each becomes one word first, in a parameter
    /// the redirection reads.
    fn with_redirs(&mut self, text: &str, rs: &[Redir]) -> String {
        let mut checks = Vec::new();
        let redirs = self.redirs(rs, &mut checks);
        // stderr alone into the pipe: standard output goes where the job's goes
        if checks.is_empty() {
            return format!("{text}{redirs}");
        }
        format!(
            "{{ __fish_gs=$?; if {}; then __fish_ret $__fish_gs; {text}{redirs}\nelse __fish_xerr=2; __fish_ret 2; fi; }}",
            checks.join(" && ")
        )
    }

    /// Run `text`, the command, as fish runs a command with wildcards: when one of
    /// them matches nothing the command does not run, its status is 124 and fish's
    /// error names the first such word (parse_execution.rs `report_wildcard_error`);
    /// zsh would end the whole script. Each wildcard word is expanded first with
    /// no-match-is-empty. A word holding a substitution would run it again, so a
    /// command with one goes through [`isolate_glob`] instead.
    fn guard_globs(&mut self, text: &str, globs: &[&Word]) -> String {
        let report = |at: &Loc| format!("__fish_error wildcard {} {} {} {}", at.line, at.col, at.len, squote(&at.text));
        let first = globs.iter().find_map(|w| w.loc.as_deref());
        if globs.iter().any(|w| w.parts.iter().any(|p| matches!(p, Part::Cmd(..)))) {
            return isolate_glob(text, &first.map(report).unwrap_or_default());
        }
        let (tests, ifs) = self.glob_tests(globs);
        if ifs == 0 {
            return isolate_glob(text, "");
        }
        format!("{{ __fish_gs=$?; {tests}se __fish_ret $__fish_gs; {text}\nfi; }}")
    }

    /// `if`s, up to the `el` of an `else`, that report the first of `globs` without a match and
    /// give 124; and how many there are.
    fn glob_tests(&mut self, globs: &[&Word]) -> (String, usize) {
        let report = |at: &Loc| format!("__fish_error wildcard {} {} {} {}", at.line, at.col, at.len, squote(&at.text));
        let mut out = String::new();
        for w in globs {
            let Some(at) = w.loc.as_deref() else { continue };
            let word = self.word_list(w);
            let words = self.word_list(&literal_wildcards(w));
            out.push_str(&format!(
                // (a word whose variables are empty is no word, and no wildcard to match)
                "if () {{ builtin setopt localoptions nullglob; set -- {word}; (( ! $# )) }} \"$@\" && () {{ set -- {words}; (( $# )) }} \"$@\"; then __fish_xerr=124; {}; __fish_ret 124; el",
                report(at)
            ));
        }
        (out, globs.iter().filter(|w| w.loc.is_some()).count())
    }

    /// A simple command, after its trace.
    fn simple(&mut self, words: &[Word], redirs: &[Redir]) -> String {
        // words expand in order: `$status` before a substitution is the last command's
        if let Some(sub) = words.iter().position(holds_substitution).filter(|_| self.status_as.is_none()) {
            let early: Vec<usize> = (0..sub).filter(|&i| words[i].parts.iter().any(names_status)).collect();
            if !early.is_empty() {
                self.hoist_id += 1;
                let kept = format!("$__fc{}", self.hoist_id);
                self.hoists.push(if self.pipes {
                    format!("{}=$? __fish_sp=(\"${{pipestatus[@]}}\"); __fish_ret_pipeline -s {kept} \"${{__fish_sp[@]}}\"", &kept[1..])
                } else {
                    format!("{}=$?; __fish_ret {kept}", &kept[1..])
                });
                let mut words = words.to_vec();
                for i in early {
                    words[i].parts = vec![Part::Raw(self.word_list(&words[i]).replace("$?", &kept))];
                }
                return self.simple(&words, redirs);
            }
        }
        let assigned = if std::mem::take(&mut self.trace_assigned) { "-a " } else { "" };
        let n = words.iter().take_while(|w| Self::assignment_parts(w).is_some()).count();
        let shown = Self::traced_words(&words[n..]).1;
        let name = shown.first().and_then(Word::text).unwrap_or_default();
        // (`exec` has no line, nor what the translation adds)
        if !self.trace || self.trace_ahead || n > 0 || shown.is_empty() || name.starts_with("__fish_case") || words[0].bare() == Some("exec") || Self::index_error(words).is_some() {
            return self.simple_untraced(words, redirs);
        }
        // a substitution runs once, for the line and the command
        let mut words = words.to_vec();
        self.run_substitutions(&mut words);
        let shown = Self::traced_words(&words).1;
        let unnamed = is_dynamic_command(&shown[0]);
        let list: Vec<String> = shown.iter().map(|w| self.word_list(w)).collect();
        let mut trace = self.traced(&format!("{assigned}{}", list.join(" ")));
        if unnamed || has_glob(shown) {
            // (a command that a wildcard without a match stops has no line, nor has one that
            // expands to nothing)
            let lenient = matches!(name.as_str(), "set" | "count");
            let needed = shown.iter().zip(&list).enumerate().filter(|(n, (w, _))| *n == 0 && unnamed || !lenient && has_glob(std::slice::from_ref(*w)));
            let found: String = needed.map(|(_, (_, text))| format!("() {{ (( $# )) }} {text} && ")).collect();
            trace = format!("__fish_tst=$?; () {{ builtin setopt localoptions nullglob; {found}{trace} }} \"$@\"; __fish_ret $__fish_tst").replace("$?", "$__fish_tst").replacen("$__fish_tst", "$?", 1);
        }
        let ends = match name.as_str() {
            "break" | "continue" => self.traced_ends(false),
            "return" => self.traced_ends(true),
            _ => String::new(),
        };
        self.trace_ahead = true;
        let text = self.simple_untraced(&words, redirs);
        self.trace_ahead = false;
        format!("{{ {trace}{ends}\n{text}\n}}")
    }

    fn simple_untraced(&mut self, words: &[Word], redirs: &[Redir]) -> String {
        let piped_in = std::mem::take(&mut self.piped_in);
        if let Some(err) = Self::index_error(words) {
            return err;
        }
        // `NAME=value… cmd` is fish's `begin; set -lx NAME value…; cmd; end`: the
        // value expands to a list (`files=$dir/* cmd`) and the command's own words
        // see it (`files=… string join \n $files`), neither of which a zsh prefix
        // assignment does
        let n = words.iter().take_while(|w| Self::assignment_parts(w).is_some()).count();
        if n > 0 && n < words.len() {
            let lit = |s: &str| Word {
                parts: vec![Part::Lit(s.to_string())],
                ..Word::default()
            };
            self.fn_depth += 1;
            self.trace_depth += 1;
            self.scopes.push(Frame { anon: true, ..Frame::default() });
            let sets: Vec<String> = words[..n]
                .iter()
                .filter_map(Self::assignment_parts)
                .map(|(name, value)| {
                    // `NAME= cmd` is the empty string
                    let value = if value.parts.is_empty() { Word { parts: vec![Part::Single(String::new())], ..Word::default() } } else { value };
                    let words = vec![lit("set"), lit("-lx"), lit(&name), value];
                    // (`a=x b=$a`: each value sees the ones before it; no match is no value)
                    let set = Cmd::Simple { words: words.clone(), redirs: Vec::new() };
                    self.hoisted(&set, |s| {
                        s.null_glob = true;
                        let text = s.set_cmd(&words[1..]);
                        s.null_glob = false;
                        text
                    })
                })
                .collect();
            self.piped_in = piped_in;
            let command = Cmd::Simple { words: words[n..].to_vec(), redirs: Vec::new() };
            self.trace_assigned = self.trace;
            let text = self.hoisted(&command, |s| s.simple(&words[n..], redirs));
            self.trace_assigned = false;
            self.scopes.pop();
            self.fn_depth -= 1;
            self.trace_depth -= 1;
            let before = if self.trace { "__fish_trace -o\n" } else { "" };
            return format!("() {{\n{before}{}\n{text}\n}} \"$@\"", sets.join("\n"));
        }
        // leading `NAME=value` words are environment assignments for this command
        let mut prefix = Vec::new();
        let mut k = 0;
        while let Some(a) = words.get(k).and_then(|w| self.assignment(w)) {
            prefix.push(a);
            k += 1;
        }
        // a command name in quotes is that command
        let mut spelled = words[k..].to_vec();
        if let Some(w) = spelled.iter_mut().find(|w| w.loc.is_some()) {
            if let Some(t) = w.text().filter(|t| !t.is_empty()) {
                w.parts = vec![Part::Lit(t)];
            }
        }
        // `command`, `builtin` or `exec` in front of the command
        let decorated = spelled.len() > 1 && spelled[0].loc.is_none() && spelled[1].loc.is_some();
        let decoration = if decorated { spelled[0].bare().unwrap_or("").to_string() } else { String::new() };
        let command = usize::from(decorated);
        let mut at = spelled.get(command).and_then(|w| w.loc.as_deref()).cloned().unwrap_or_default();
        // (a builtin's errors are placed at the start of its job, those of a function call
        // or an unknown command at the command)
        if at.line > 0 && self.job_at.line > 0 && !matches!(decoration.as_str(), "command" | "exec") && spelled[command].text().is_some_and(|n| super::complete::FISH_BUILTINS.iter().any(|(b, _)| *b == n)) {
            at = self.job_at.clone();
        } else if at.line > 0 && self.job_at.line > 0 && spelled[command].text().is_some_and(|n| n.starts_with("__fish_builtin_")) {
            at = self.job_at.clone();
        }
        // `builtin NAME …` is fish's builtin NAME, which is this translation's NAME (the
        // translated `set`/`read`, the preamble's `type`/`functions`/`echo`, a native
        // command), not zsh's builtin of that name; `history` is the builtin under the
        // function fish wraps it in
        if decoration == "builtin" {
            if let Some(n) = spelled[1].bare() {
                if super::complete::FISH_BUILTINS.iter().any(|(b, _)| *b == n) {
                    // (fish wraps these in functions)
                    if matches!(n, "history" | "realpath" | "bg" | "fg" | "disown" | "wait" | "cd") {
                        spelled[1].parts = vec![Part::Lit(format!("__fish_builtin_{n}"))];
                    }
                    spelled.remove(0);
                    self.piped_in = piped_in;
                    let text = self.simple(&spelled, redirs);
                    return if prefix.is_empty() { text } else { format!("{} {text}", prefix.join(" ")) };
                }
                // (it points at the whole command)
                let end = spelled.iter().rev().find_map(|w| w.loc.as_deref()).map_or(0, |l| l.col + l.len);
                return Self::fail(1, &Loc { len: end.saturating_sub(at.col), ..at }, &format!("Unknown builtin '{n}'"));
            }
        }
        let rest = &spelled[..];
        let name = rest.first().and_then(|w| w.bare()).map(str::to_string);
        if let (Some(n @ ("break" | "continue")), Some(operand)) = (name.as_deref(), rest.get(1).and_then(Word::text)) {
            if matches!(operand.as_str(), "-h" | "--help") {
                return format!("__fish_print_help {n}");
            }
            return format!("{{ builtin print -u2 -r -- {}; __fish_ret 2; }}", squote(&format!("{n}: {operand}: unknown option")));
        }
        // a loop's own condition is not inside it: the parser lets this through and the
        // builtin refuses it (`builtin_break_continue`, builtins/shared/misc.rs)
        if let (Some(n @ ("break" | "continue")), 1, 0) = (name.as_deref(), rest.len(), self.loops) {
            return format!("{{ builtin print -u2 -r -- '{n}: Not inside of loop'; __fish_ret 1; }}");
        }
        // what leaves the code around an `eval` is run by that code
        if self.eval.is_some() && self.fn_depth == 0 {
            match name.as_deref() {
                Some("return") => self.eval_locals = true,
                Some("break" | "continue") if rest.len() == 1 => self.eval_locals = true,
                _ => {}
            }
        }
        // `""`: nothing to run
        if rest.get(command).is_some_and(|w| w.loc.is_some() && w.text().is_some_and(|t| t.is_empty())) {
            return Self::fail(123, &at, "The expanded command was empty.");
        }
        // a command named by a variable or a substitution: what it is, and whether there
        // is one, is known when it has expanded
        if rest.get(command).is_some_and(is_dynamic_command) {
            // (the command word goes in an array: how many words it gave is what matters)
            self.hoist_id += 1;
            let words = format!("__fc{}", self.hoist_id);
            let command_word = self.word_list(&rest[command]);
            self.hoists.push(format!("{words}=({command_word})"));
            let mut all = vec![format!("${{#{words}}} \"${{{words}[@]}}\"")];
            all.extend(rest[command + 1..].iter().map(|w| self.word_list(w)));
            let flag = if piped_in || redirs.iter().any(|r| r.op.starts_with('<')) { "1" } else { "''" };
            let mut out = format!("__fish_run {} {flag} {} {}", quote_lit(&format!("-{decoration}")), Self::place(&at, "").trim_end_matches(" ''"), all.join(" "));
            if !prefix.is_empty() {
                out = format!("{} {out}", prefix.join(" "));
            }
            return self.with_redirs(&out, redirs);
        }
        let lenient_glob = matches!(name.as_deref(), Some("set" | "count"));
        self.null_glob = lenient_glob;
        let mut out = match name.as_deref() {
            Some("exit") if super::source_mode() && self.fn_depth == 0 => {
                let tail: Vec<String> = rest[1..].iter().map(|w| self.word_list(w)).collect();
                format!("return {}", tail.join(" "))
            }
            Some("status")
                if matches!(
                    rest.get(1).and_then(|w| w.bare()),
                    Some("line-number" | "current-line-number" | "-n")
                ) =>
            {
                format!("builtin print -r -- {}", self.cur_line)
            }
            Some(n) if !decorated && (GRAMMAR_BUILTINS.contains(&n) || rest.len() == 1 && matches!(n, "command" | "builtin" | "exec")) => {
                let (help, status) = match rest.get(1).and_then(Word::text).as_deref() {
                    Some("-h" | "--help") => (true, 0),
                    None if rest.len() == 1 => (true, 2),
                    _ => (n == "time", if n == "time" { 2 } else { 1 }),
                };
                let all: Vec<String> = rest.iter().map(|w| self.word_list(w)).collect();
                match (n, rest.get(1)) {
                    // (`!` is no reserved word: a function can have the name)
                    ("!", _) => format!("if (( ${{+functions[!]}} )); then '!' {}; else {}__fish_ret {status}; fi", all[1..].join(" "), if help { "__fish_print_help !; " } else { "" }),
                    ("time", Some(w)) if status == 2 => {
                        let flag = w.text().unwrap_or_default();
                        format!("{{ __fish_ret 0 ${{${{__fish_at::={} {} {}}}:+}}; __fish_error usage time {}; __fish_ret 2; }}", at.line, at.col, at.len, squote(&format!("{flag}: unknown option")))
                    }
                    _ => format!("{{ {}__fish_ret {status}; }}", if help { format!("__fish_print_help {n}; ") } else { String::new() }),
                }
            }
            // options of its own, and none to run without
            Some("exec") if rest.get(1).and_then(Word::text).is_some_and(|t| t.len() > 1 && t.starts_with('-') && (t != "--" || rest.len() == 2)) => {
                let option = rest[1].text().unwrap_or_default();
                if option == "--" {
                    "__fish_ret 1".to_string()
                } else if option == "-h" || option.len() > 2 && "--help".starts_with(&option) {
                    "__fish_print_help exec".to_string()
                } else {
                    format!("{{ __fish_at='{} {} {}'; __fish_error usage exec {}; __fish_ret 2; }}", at.line, at.col, at.len, squote(&format!("{option}: unknown option")))
                }
            }
            Some(n @ ("command" | "builtin")) if rest.len() == 2 && rest[1].text().as_deref() == Some("--") => format!("{{ __fish_print_help {n}; __fish_ret 2; }}"),
            Some("pwd") if rest.len() > 1 => {
                let all: Vec<String> = rest[1..].iter().map(|w| self.word_list(w)).collect();
                format!("__fish_pwd {}", all.join(" "))
            }
            Some("set") => {
                self.set_at = format!("{} {} {}", at.line, at.col, at.len);
                self.set_cmd(&rest[1..])
            }
            // (a name that zsh would match files or assign with)
            Some(n) if !decorated && !n.starts_with("__fish_") && !n.contains('/') && n.len() > 1 && n.contains(['=', '*', '?', '[', ']']) => {
                let all: Vec<String> = rest.iter().map(|w| self.word_list(w)).collect();
                format!("__fish_odd {} {}", place_marker(&at), all.join(" "))
            }
            Some(".") => {
                let all: Vec<String> = rest[1..].iter().map(|w| self.word_list(w)).collect();
                format!("__fish_dot {} {}", place_marker(&at), all.join(" "))
            }
            Some("read") if redirs.iter().any(|r| r.op == "<&" && r.fd.is_none_or(|fd| fd == 0) && r.target.bare() == Some("-")) => {
                "{ builtin print -u2 -r -- 'read: stdin is closed'; __fish_ret 1; }".to_string()
            }
            Some("read") => {
                self.set_at = format!("{} {} {}", at.line, at.col, at.len);
                self.read_cmd(&rest[1..])
            }
            Some("eval") => self.eval_cmd(&rest[1..]),
            // an argument that is no plain number is looked at when it is known
            Some(t @ ("return" | "exit")) if !(rest.len() == 1 || rest.len() == 2 && rest[1].text().is_some_and(|a| a.parse::<u8>().is_ok())) => {
                let all: Vec<String> = rest[1..].iter().map(|w| self.word_list(w)).collect();
                let leave = if t == "exit" && !(super::source_mode() && self.fn_depth == 0) { "exit" } else { "return" };
                let status = if t == "return" { self.return_status("$__fish_rv") } else { "$__fish_rv".into() };
                format!(
                    "{{ __fish_ret $? ${{${{__fish_at::={} {} {}}}:+}}; __fish_retarg {t} {}; }} && {{ if [[ $__fish_rv == help ]]; then __fish_print_help {t}; else {leave} {status}; fi; }}",
                    at.line,
                    at.col,
                    at.len,
                    all.join(" ")
                )
            }
            Some("return") if self.cond_status.is_some() => format!("return {}", self.return_status(&rest.get(1).and_then(Word::text).unwrap_or("$?".into()))),
            Some("alias") => self.alias_cmd(&rest[1..]),
            Some("abbr") => {
                let all: Vec<String> = rest[1..].iter().map(|w| self.word_list(w)).collect();
                format!("__fish_abbr {} {}", place_marker(&at), all.join(" "))
            }
            // inside a function or any block, `status is-block` is true
            Some("status") if rest.len() == 2 && matches!(rest[1].text().as_deref(), Some("is-block" | "-b")) => {
                format!("__fish_ret {}", if self.fn_depth > 0 || self.block_level() > self.subst_frames { 0 } else { 1 })
            }
            // fish's bare `test` is a usage error (status 2); zsh's is false (1)
            Some("test") if rest.len() == 1 => "__fish_ret 2".to_string(),
            Some(t @ ("test" | "[")) => {
                let all: Vec<String> = rest[1..].iter().map(|w| self.word_list(w)).collect();
                format!("__fish_test{} {} {}", if t == "[" { " --bracket" } else { "" }, place_marker(&at), all.join(" "))
            }
            // argparse sets the caller's `argv`, which a function cannot do: the parse
            // leaves the operands in `__fish_argv` and the caller's own `set --` takes them
            // fish has no kill builtin: it is the system's
            Some("kill") => {
                let all: Vec<String> = rest[1..].iter().map(|w| self.word_list(w)).collect();
                format!("__fish_kill {}", all.join(" "))
            }
            Some("argparse") => {
                let all: Vec<String> = rest[1..].iter().map(|w| self.word_list(w)).collect();
                format!(
                    "{{ __fish_argparse {} {}; __fish_cs=$?; if (( ! __fish_cs )); then set -- \"${{__fish_argv[@]}}\"; argv_opts=(\"${{__fish_argv_opts[@]}}\"); {}{}fi; (( __fish_cs != 250 )) || __fish_cs=0; __fish_ret $__fish_cs; }}",
                    place_marker(&at),
                    all.join(" "),
                    if self.fn_depth > 0 { "for __fn in \"${__fish_argflags[@]}\"; do __fv=(\"${(@P)__fn}\"); builtin unset $__fn; builtin eval \"local -a $__fn=(\\\"\\${__fv[@]}\\\")\"; done; " } else { "" },
                    self.flag_locals()
                )
            }
            Some(n) if ZSH_ONLY_RESERVED.contains(&n) => {
                let tail: Vec<String> = rest[1..].iter().map(|w| self.word_list(w)).collect();
                format!("{} {} {}", squote(n), place_marker(&at), tail.join(" "))
            }
            _ => {
                let mut all: Vec<String> = rest.iter().map(|w| self.word_list(w)).collect();
                // fish's `echo` takes -n -s -e -E (and `--`); zsh's does not
                let flagged = rest.get(1).is_some_and(|w| w.may_start_dash());
                if name.as_deref() == Some("echo") && flagged {
                    all[0] = "__fish_echo".into();
                }
                // `command -s NAME` / `-q` / `-v` / `-a` look commands up; zsh's `command` has no -s
                if name.as_deref() == Some("command")
                    && rest.get(1).and_then(Word::text).is_some_and(|t| t.len() > 1 && t.starts_with('-') && t != "--")
                {
                    all[0] = "__fish_command_query".into();
                }
                // `builtin -n` lists fish's builtins, `builtin -q NAME…` asks about them
                if name.as_deref() == Some("builtin") && rest.get(1).is_some_and(|w| w.text().is_some_and(|t| t.starts_with('-'))) {
                    all[0] = "__fish_builtin_query".into();
                }
                // fish's printf converts numbers its own way; the native one follows it
                if name.as_deref() == Some("printf") {
                    all[0] = "__fish_printf".into();
                }
                // zshrs resolves these names before a function of the same name
                if let Some(n @ ("bind" | "commandline" | "complete" | "eval" | "ulimit")) = name.as_deref() {
                    all[0] = format!("__fish_{n}");
                }
                // where the command is, for an unknown command's error and for the block a
                // function call opens (fish/report.rs): a word that sets `__fish_at` as the
                // words expand and is itself no word, so `$?` and `$pipestatus` stay
                // (only for a name that can be a function or an unknown command: a builtin
                // is neither, and zsh's `continue` and the like take no such word; `source`
                // is the preamble's function, whose block records where it was called)
                let builtin = name.as_deref().is_some_and(|n| !PLACED_BUILTINS.contains(&n) && !matches!(n, "source" | "set_color" | "string" | "math" | "path" | "random" | "count" | "contains" | "functions" | "status") && super::complete::FISH_BUILTINS.iter().any(|(b, _)| *b == n));
                if (!builtin || decorated) && at.line > 0 {
                    all.insert((command + 1).min(all.len()), place_marker(&at));
                }
                let mut text = all.join(" ");
                // a directory alone is a `cd` to it (`path_as_implicit_cd`)
                let word = all[0].trim_start_matches(['\'', '"']);
                if rest.len() == 1 && redirs.is_empty() && (["/", "./", "../", "~"].iter().any(|p| word.starts_with(p)) || rest[0].text().is_some_and(|t| t.ends_with('/') || t == "..")) {
                    text = format!("if __fish_is_dir {w}; then cd {} -- {w}; else {text}; fi", place_marker(&at), w = all[0]);
                }
                match rest.get(command).and_then(Word::bare) {
                    // (a name starting with `-` would be an option of zsh's `command`)
                    Some(n) if decoration == "command" && n.starts_with('-') => text.replacen("command ", "command -- ", 1),
                    // zsh leaves the shell when `exec` finds no command
                    Some(n) if decoration == "exec" && !n.contains('/') => format!(
                        "{{ __fish_st __fish_es; if builtin whence -- {q} >/dev/null; then __fish_ret $__fish_es; {text}; else __fish_ret $__fish_es; {}; fi; }}",
                        &text["exec ".len()..],
                        q = quote_lit(n)
                    ),
                    _ => text,
                }
            }
        };
        self.null_glob = false;
        if name.as_deref() == Some("string") {
            if let Some(map) = self.capture_map(&rest[1..]) {
                out = format!("__fish_capmap={} {out}", quote_lit(&map));
            }
        }
        // fish's `string`, `count`, `math` and `path` read stdin only when their own stdin is
        // redirected: not first in the pipeline, or a `<` (other than a close) of their own
        // (exec.rs `get_performer_for_builtin`, `stdin_is_directly_redirected`; read by
        // builtins/shared/misc.rs `Arguments::new`)
        let builtin_name = if name.as_deref() == Some("builtin") { rest.get(1).and_then(Word::bare) } else { name.as_deref() };
        let reads_stdin = matches!(builtin_name, Some("string" | "count" | "math" | "path"));
        let stdin_redirected = redirs.iter().any(|r| {
            let reads = r.fd == Some(0) || (r.fd.is_none() && r.op.starts_with('<'));
            reads && !(r.op.ends_with('&') && r.target.bare() == Some("-"))
        });
        if reads_stdin && (piped_in || stdin_redirected) {
            out = format!("__fish_stdin=1 {out}");
        }
        if !prefix.is_empty() {
            out = format!("{} {out}", prefix.join(" "));
        }
        let plain = out;
        let mut out = self.with_redirs(&plain, redirs);
        // A wildcard with no match is an error in both shells, but zsh ends the whole
        // script on it and fish only skips the command. `eval` confines the abort.
        if !lenient_glob && has_glob(rest) {
            let globs: Vec<&Word> = rest.iter().filter(|w| has_glob(std::slice::from_ref(*w))).collect();
            out = self.guard_globs(&out, &globs);
        }
        // a builtin of the engine's that fish does not have is a function of the user's or a
        // program
        if let Some(n) = name.as_deref().filter(|n| !decorated && prefix.is_empty() && plain.starts_with(*n) && is_engine_builtin(n)) {
            let program = out.replacen(&plain, &format!("command {plain}"), 1);
            out = format!("{{ __fish_st __fish_xs; if (( ${{+functions[{n}]}} )); then __fish_ret $__fish_xs; {out}\nelse __fish_ret $__fish_xs; {program}\nfi; }}");
        }
        out
    }

    /// `string match -r PATTERN …` sets a variable per named group of PATTERN
    /// (`(?<name>…)`), which the native `string` does by name. A group named
    /// after a variable this code holds under another zsh name (a `set -l`
    /// local) goes to it as `name=zshname` in `__fish_capmap` — fish's own
    /// `__fish_anypython` declares `set -l minor_version` and fills it with
    /// `(?<minor_version>\d+)`. Only a literal pattern can be read here.
    fn capture_map(&self, args: &[Word]) -> Option<String> {
        let (sub, args) = args.split_first()?;
        if sub.bare() != Some("match") {
            return None;
        }
        let mut regex = false;
        let mut pattern = None;
        for (i, w) in args.iter().enumerate() {
            let t = w.text()?;
            match t.as_str() {
                "--" => {
                    pattern = args.get(i + 1);
                    break;
                }
                "--regex" => regex = true,
                f if f.starts_with("--") => {}
                f if f.starts_with('-') && f.len() > 1 => regex |= f.contains('r'),
                _ => {
                    pattern = Some(w);
                    break;
                }
            }
        }
        let pattern = pattern?.text()?;
        if !regex {
            return None;
        }
        let mut map = Vec::new();
        for start in ["(?<", "(?P<"] {
            for (at, _) in pattern.match_indices(start) {
                let rest = &pattern[at + start.len()..];
                let Some(name) = rest.split_once('>').map(|(n, _)| n) else { continue };
                let z = self.zn(name);
                if z != zname(name) {
                    map.push(format!("{name}={z}"));
                }
            }
        }
        (!map.is_empty()).then(|| map.join(" "))
    }

    /// `NAME=value`: the name and the value word, or `None` for any other word.
    fn assignment_parts(w: &Word) -> Option<(String, Word)> {
        let Some(Part::Lit(first)) = w.parts.first() else {
            return None;
        };
        let (name, value) = first.split_once('=')?;
        if name.is_empty()
            || name.starts_with(|c: char| c.is_ascii_digit())
            || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return None;
        }
        let mut tail = Word {
            parts: w.parts[1..].to_vec(),
            ..Word::default()
        };
        if !value.is_empty() {
            tail.parts.insert(0, Part::Lit(value.to_string()));
        }
        Some((name.to_string(), tail))
    }

    /// `NAME=value` as an environment assignment word.
    fn assignment(&mut self, w: &Word) -> Option<String> {
        let (name, tail) = Self::assignment_parts(w)?;
        let name = name.as_str();
        let v = if tail.parts.is_empty() {
            "''".to_string()
        } else {
            self.word_scalar(&tail)
        };
        // (the command sees the variable's own name)
        let z = zname(name);
        Some(format!("{}={v}", if z.starts_with("_fish_v_") { name } else { &z }))
    }

    /// The redirections as zsh text. A target only known at run time is put in a parameter
    /// ahead of the command, and `checks` gets the test that it is usable.
    fn redirs(&mut self, rs: &[Redir], checks: &mut Vec<String>) -> String {
        let mut out = String::new();
        for r in rs {
            let glob = has_glob(std::slice::from_ref(&r.target));
            let target = if r.target.text().is_some() || glob || r.target.parts.iter().all(|p| matches!(p, Part::Lit(_) | Part::Raw(_) | Part::Single(_))) {
                self.word_scalar(&r.target)
            } else {
                let list = self.word_list(&r.target);
                self.hoist_id += 1;
                let v = format!("__fr{}", self.hoist_id);
                self.hoists.push(format!("{v}=({list})"));
                checks.push(format!("__fish_error redir {} {} \"${{{v}[@]}}\"", squote(&r.op), Self::place(&r.loc, "")));
                format!("\"${{{v}[1]}}\"")
            };
            // (zsh's grammar has descriptors of one digit: of a higher one the file is opened,
            // and what little reads it does without)
            if r.fd.is_some_and(|fd| fd > 9) {
                if !r.op.contains('&') {
                    let op = r.op.trim_end_matches('?');
                    self.hoists.push(format!(": {op} {target}"));
                }
                continue;
            }
            out.push(' ');
            if let Some(fd) = r.fd {
                out.push_str(&fd.to_string());
            }
            match r.op.as_str() {
                op if op.ends_with('?') => out.push_str(&format!("{} {REDIR_TRY}{target}", &op[..op.len() - 1])),
                ">>&" => out.push_str(&format!(">&{target}")),
                op @ (">&" | "<&") => out.push_str(&format!("{op}{target}")),
                op => out.push_str(&format!("{op} {target}")),
            }
        }
        out
    }

    // ---- words ------------------------------------------------------------------

    /// The word as zsh text that expands to zero or more words.
    pub(super) fn word_list(&mut self, w: &Word) -> String {
        let text = self.word_list_inner(w);
        if self.null_glob && has_glob(std::slice::from_ref(w)) && !text.starts_with('"') {
            format!("{text}(N)")
        } else {
            text
        }
    }

    fn word_list_inner(&mut self, w: &Word) -> String {
        let has_brace = w.parts.iter().any(|p| matches!(p, Part::Raw(r) if r == "{"));
        match w.parts.as_slice() {
            [] => "''".into(),
            [Part::Var(v)] => self.var_list(v),
            [Part::Cmd(s, idx, sub)] => self.cmd_list(s, idx.as_deref(), sub),
            // a list part makes the word as many words as it has elements: none for an
            // unset variable, which only a loop can express
            parts if parts.iter().any(|p| is_list_part(p) && !always_set(p)) => self.cartesian(parts),
            // Brace groups are expanded here, not by zsh: fish varies the LAST group
            // slowest (`{+,-}{a,b}` is `+a -a +b -b`), zsh the first.
            parts if has_brace => expand_braces(parts)
                .into_iter()
                .map(|parts| self.word_list_inner(&Word { parts, ..Word::default() }))
                .collect::<Vec<_>>()
                .join(" "),
            parts => parts.iter().map(|p| self.part(p, false)).collect(),
        }
    }

    /// A word with list parts, as the product fish's expansion stages build, in fish's
    /// order. Substitutions expand first, the leftmost varying slowest (expand_cmdsubst
    /// loops over a substitution's lines outside the rest of the word); then variables,
    /// the LAST varying slowest (expand_variables works back from the end of the word),
    /// so `$a$b` with a=(1 2) b=(x y) is `1x 2x 1y 2y`; then brace groups, which vary
    /// fastest of all (`{a,b}$l` is `a1 b1 a2 b2`). The product is built by nested
    /// loops with the brace alternatives in the innermost body.
    fn cartesian(&mut self, parts: &[Part]) -> String {
        self.hoist_id += 1;
        let id = self.hoist_id;
        let (mut cmd_loops, mut var_loops) = (Vec::new(), Vec::new());
        let mut body = Vec::with_capacity(parts.len());
        for p in parts {
            let (list, loops) = match p {
                Part::Var(v) if is_list_part(p) => (self.var_list(v), &mut var_loops),
                Part::Cmd(s, idx, sub) => (self.cmd_list(s, idx.as_deref(), sub), &mut cmd_loops),
                _ => {
                    body.push(p.clone());
                    continue;
                }
            };
            let var = format!("__fi{id}_{}", body.len());
            loops.push(format!("for {var} in {list}; do"));
            body.push(Part::Raw(format!("\"${{{var}}}\"")));
        }
        let words: Vec<String> = expand_braces(&body)
            .iter()
            .map(|alt| {
                let mut word: String = alt.iter().map(|p| self.part(p, false)).collect();
                if word.is_empty() {
                    word.push_str("''");
                }
                // put together ahead of the command, a wildcard matching nothing must
                // not stop the script (zsh's NOMATCH): the command's own wildcard test
                // reports it as fish does, and `set`, `count` and `for` take it as none
                if alt.iter().any(|p| matches!(p, Part::Raw(r) if r.starts_with('*'))) {
                    word.push_str("(N)");
                }
                word
            })
            .collect();
        let v = format!("__fc{id}");
        let mut text = format!("{v}=(); ");
        let n = cmd_loops.len() + var_loops.len();
        for l in cmd_loops.iter().chain(var_loops.iter().rev()) {
            text.push_str(l);
            text.push(' ');
        }
        text.push_str(&format!("{v}+=({}); ", words.join(" ")));
        text.push_str(&vec!["done"; n].join("; "));
        self.hoists.push(text);
        format!("\"${{{v}[@]}}\"")
    }

    /// The elements of the list `values` (zsh words) that `slice` selects, put by
    /// `__fish_index` (fish/expand.rs) into a hoisted array whose name is returned. The
    /// index expands like a word: `$x[$i]` selects once per element of `$i`.
    fn index_array(&mut self, values: &str, slice: &Slice) -> String {
        let specs = self.word_list(&slice.word);
        // (one that is only known now can be wrong, which stops the command)
        self.gate_job |= slice.word.text().is_none();
        self.hoist_id += 1;
        let v = format!("__fc{}", self.hoist_id);
        let at = &slice.at;
        self.hoists.push(format!("__fish_index {v} {} {} {} {specs} $'\\x1d' {values}", at.line, at.col, squote(&at.text)));
        v
    }

    /// The word as zsh text that expands to exactly one word.
    pub(super) fn word_scalar(&mut self, w: &Word) -> String {
        if w.parts.is_empty() {
            return "''".into();
        }
        w.parts.iter().map(|p| self.part(p, true)).collect()
    }

    /// One part of a multi-part word. `scalar` joins lists; otherwise a list part
    /// distributes over its neighbours the way fish's cartesian product does.
    fn part(&mut self, p: &Part, scalar: bool) -> String {
        match p {
            Part::Lit(s) => quote_lit(s),
            Part::Raw(s) => s.clone(),
            Part::Single(s) => squote(s),
            Part::Double(ds) => self.double(ds),
            Part::Var(v) if scalar => format!("\"{}\"", self.var_join(v)),
            Part::Var(v) => self.var_rc(v),
            Part::Cmd(s, idx, sub) if scalar => {
                let inner = self.script(s);
                match idx {
                    None => format!("\"$( {inner} )\""),
                    Some(_) => self.cmd_list(s, idx.as_deref(), sub),
                }
            }
            Part::Cmd(s, idx, sub) => format!("${{^{}}}", self.cmd_list(s, idx.as_deref(), sub)),
        }
    }

    fn double(&mut self, ds: &[DPart]) -> String {
        if ds.is_empty() {
            return "\"\"".into();
        }
        let mut out = String::from("\"");
        for d in ds {
            match d {
                DPart::Lit(s) => out.push_str(&dq_escape(s)),
                DPart::Var(v) => out.push_str(&self.var_join(v)),
                DPart::Cmd(s, sub) if sub.slice.is_some() => {
                    // (the lines it selects stay lines)
                    let list = self.cmd_list(s, Some(&[]), sub);
                    let arr = list.trim_start_matches("\"${").trim_end_matches("[@]}\"").to_string();
                    out.push_str(&format!("${{(pj:\\n:){arr}}}"));
                }
                DPart::Cmd(s, sub) => out.push_str(&format!("${{{}}}", self.capture_trimmed(s, &sub.src, Some(&sub.at)))),
            }
        }
        out.push('"');
        out
    }

    /// Run `s` before the command, as fish runs a substitution: in this shell, in a block
    /// of its own. A `cd`, a function variable or global it sets and a function it
    /// defines all stay, while its `set -l` names do not (`body` gives it a scope frame).
    /// Returns the variable that holds the output with an `x` after it, so no trailing
    /// newline is lost; the status is the substitution's.
    ///
    /// `src` is the substitution's own text, which an error inside it is shown in, and
    /// `at` where it is in the text around it: when its last command fails the way an
    /// expansion fails (an unmatched wildcard, an unknown command), fish reports the
    /// substitution as failing and does not run the command around it (expand.rs
    /// `expand_cmdsubst`, `break_expand`).
    fn capture(&mut self, s: &Script, src: &str, at: Option<&Loc>) -> String {
        let line = self.cur_line;
        // (inside the substitution `$status` is its own)
        let status_as = self.status_as.take();
        // (and its first command sees the `$pipestatus` of the command before it, kept
        // in `__fish_npa` by the prologue below, as a function's does)
        let entry = std::mem::replace(&mut self.entry_pending, true);
        self.subst_frames += 1;
        let open = std::mem::take(&mut self.trace_open);
        let outer_cond = self.cond_status.take();
        let inner = self.body(s);
        self.cond_status = outer_cond;
        self.trace_open = open;
        self.subst_frames -= 1;
        self.entry_pending = entry;
        self.status_as = status_as;
        self.hoist_id += 1;
        let v = format!("__fc{}", self.hoist_id);
        if leaves_shell(&inner) {
            // an `exit` or `return` in it ends the shell or the function, which `return`
            // inside `${ … }` would not: the output is collected through a file
            self.hoists.push(format!(
                "__fish_ipf{id}=$(mktemp \"${{TMPDIR:-/tmp}}/.zrcs.XXXXXX\"); {{ {inner}\n}} >$__fish_ipf{id}; __fish_ips=$?; IFS= read -rd '' {v} <$__fish_ipf{id}; {v}+=x; command rm -f $__fish_ipf{id}; (exit $__fish_ips)",
                id = self.hoist_id
            ));
            return v;
        }
        // `${ … }` captures without a subshell. its scope holds
        // `__fish_incs`, which `status is-command-substitution` looks for, the block
        // fish's error messages list, its source, and `__fish_xerr`, which an expansion
        // error in it sets: when that is how its last command ended, `__fish_xe` and
        // `__fish_xa`/`__fish_xt` (where the substitution is) carry it out to the
        // command around it, which reports it and does not run
        let fail = match at {
            Some(at) => {
                self.gate_job = true;
                format!(
                    "(( __fish_xerr && __fish_cs == __fish_xerr )) && {{ __fish_xe=$__fish_cs; __fish_xa='{} {} {}'; __fish_xt={}; }}; ",
                    at.line,
                    at.col,
                    at.len,
                    squote(&at.text)
                )
            }
            None => String::new(),
        };
        self.hoists.push(format!(
            "{v}=${{ local __fish_incs=$? __fish_npa=(\"${{pipestatus[@]}}\") __fish_bt=\"subst\"$'\\x1e'\"$__fish_file\"$'\\x1e'{line}${{__fish_bt:+$'\\x1d'$__fish_bt}} __fish_srcfn= __fish_src={} __fish_xerr=0; __fish_ret_pipeline \"${{__fish_npa[@]}}\"\n{inner}\n__fish_cs=$?; {fail}builtin print -rn x; __fish_ret $__fish_cs }}",
            squote(src)
        ));
        v
    }

    /// [`capture`](Self::capture) for `"$(cmd)"` and an index `[(cmd)]`: one word, every
    /// trailing newline dropped (fish `"[$(printf 'a\n\n')]"` is `[a]`).
    fn capture_trimmed(&mut self, s: &Script, src: &str, at: Option<&Loc>) -> String {
        let v = self.capture(s, src, at);
        self.hoists.push(format!(
            "{{ __fish_cs=$?; {v}=${{{v}%x}}; while [[ ${v} == *$'\\n' ]]; do {v}=${{{v}%$'\\n'}}; done; __fish_ret $__fish_cs; }}"
        ));
        v
    }

    /// `(cmd)` as a word list: one word per output line, none for empty output. fish
    /// drops only ONE trailing newline and keeps empty lines, so `(echo)` is one empty
    /// element and `(printf '')` is none.
    fn cmd_list(&mut self, s: &Script, idx: Option<&[String]>, sub: &super::parse::Subst) -> String {
        let v = self.capture(s, &sub.src, Some(&sub.at));
        let out = format!("${{{v}%x}}");
        // `(… | string collect)` is one word, newlines and all, even when empty
        if idx.is_none() && ends_in_string_collect(s) {
            return format!("\"{out}\"");
        }
        let list = format!("${{{out}:+\"${{(@f)${{{out}%$'\\n'}}}}\"}}");
        let by_ifs = IFS_NAMED.with(|p| p.get());
        if idx.is_none() && !by_ifs {
            return list;
        }
        // an index counts elements, so the list is made an array first
        self.hoist_id += 1;
        let arr = format!("__fa{}", self.hoist_id);
        // (keeping the substitution's status, which `set` gives)
        let ifs = self.zn("IFS");
        let fill = if by_ifs {
            // (an empty or erased IFS keeps the output whole, but for the last newline)
            format!("if [[ -n ${{{ifs}[1]-}} ]]; then {arr}=({list}); else {arr}=(${{{out}:+\"${{{out}%$'\\n'}}\"}}); fi")
        } else {
            format!("{arr}=({list})")
        };
        self.hoists.push(format!("{{ __fish_cs=$?; {fill}; __fish_ret $__fish_cs; }}"));
        if idx.is_none() {
            return format!("\"${{{arr}[@]}}\"");
        }
        let mut slice = sub.slice.clone().unwrap_or_else(|| Slice { word: Word::default(), at: sub.at.clone(), start: 0, raw: String::new() });
        // (`(…)[$i]` is an error once the substitution has run, and stops the command)
        self.gate_job |= slice.word.text().as_ref() != Some(&slice.raw);
        slice.word = Word { parts: vec![Part::Single(slice.raw.clone())], ..Word::default() };
        // (`__fish_index` places an error in an index that expanded one character on)
        slice.at.col = slice.at.col.saturating_sub(1);
        format!("\"${{{}[@]}}\"", self.index_array(&format!("\"${{{arr}[@]}}\""), &slice))
    }

    /// Could `$name` be a local that an `eval` before it made?
    fn maybe_evaluated(&self, name: &str) -> bool {
        self.after_eval && name != "argv" && zname(name) == name && self.local_of(name).is_none()
    }

    /// `eval WORD…`. The text runs in a function of its own, where its errors are shown,
    /// unless it declares a local, which has to be made here.
    fn eval_cmd(&mut self, words: &[Word]) -> String {
        let all: Vec<String> = words.iter().map(|w| self.word_list(w)).collect();
        self.after_eval = true;
        format!(
            "{{ __fish_eve=$?; __fish_ret $__fish_eve ${{${{__fish_evi::=}}:+}}; {} {}; __fish_evs=$?; if [[ -n $__fish_evi ]]; then __fish_ret $__fish_eve; builtin eval \"$__fish_evi\"; else __fish_ret $__fish_evs; fi; }}",
            if self.loops > 0 { "__fish_eval_in_loop" } else { "__fish_eval" },
            all.join(" ")
        )
    }

    /// The list a variable with indices or more than one `$` stands for, in a hoisted array
    /// whose name is returned: each index applies to the list before the next `$` takes
    /// its elements as names (`expand_variables`, src/expand.rs).
    fn var_array(&mut self, v: &VarRef, quoted: bool) -> String {
        let z = self.zn(&v.name);
        let mut values = format!("${{{z}+\"${{{z}[@]}}\"}}");
        let mut arr = z;
        if self.maybe_evaluated(&v.name) {
            self.hoist_id += 1;
            arr = format!("__fc{}", self.hoist_id);
            self.hoists.push(format!("__fish_deref {arr} {}", v.name));
            values = format!("\"${{{arr}[@]}}\"");
        }
        for level in 0..=v.depth {
            if let Some(slice) = v.slices.get(level) {
                arr = self.index_array(&values, slice);
                values = format!("\"${{{arr}[@]}}\"");
            }
            if level < v.depth {
                self.hoist_id += 1;
                let source = arr;
                arr = format!("__fc{}", self.hoist_id);
                // (in quotes the list is one text before its next `$`: "x y" is `$x` and " y")
                self.hoists.push(if quoted { format!("__fish_deref -q {arr} \"${{(j: :){source}}}\"") } else { format!("__fish_deref {arr} {values}") });
                values = format!("\"${{{arr}[@]}}\"");
            }
        }
        arr
    }

    /// `$x` as a word list.
    fn var_list(&mut self, v: &VarRef) -> String {
        let n = &v.name;
        if let Some(special) = special_scalar(n) {
            return self.status_ref(special);
        }
        if !valid_param(n) {
            return "\"\"".into();
        }
        let z = self.zn(n);
        if v.deref || v.index.is_some() || self.maybe_evaluated(n) {
            return format!("\"${{{}[@]}}\"", self.var_array(v, false));
        }
        format!("${{{z}+\"${{{z}[@]}}\"}}")
    }

    /// `$x` inside a larger word: one word per element.
    fn var_rc(&mut self, v: &VarRef) -> String {
        let n = &v.name;
        if let Some(special) = special_scalar(n) {
            return self.status_ref(special);
        }
        if !valid_param(n) {
            return "\"\"".into();
        }
        let z = self.zn(n);
        if v.deref || v.index.is_some() {
            return format!("\"{}\"", self.var_join(v));
        }
        format!("${{^{z}}}")
    }

    /// `$x` joined to one string, for use inside `"…"`.
    fn var_join(&mut self, v: &VarRef) -> String {
        let n = &v.name;
        if let Some(special) = special_scalar(n) {
            return self.status_ref(special);
        }
        if !valid_param(n) {
            return String::new();
        }
        let z = self.zn(n);
        if v.deref || v.index.is_some() || self.maybe_evaluated(n) {
            // only the elements that exist are joined, with the list's delimiter
            let arr = self.var_array(v, true);
            let flag = if v.deref { "j: :".to_string() } else { self.join_flag(n) };
            return format!("${{({flag}){arr}}}");
        }
        format!("${{({}){z}}}", self.join_flag(n))
    }

    /// The `(j…)` flag that joins the list `name` the way fish does in a string: with `:`
    /// for a path variable, else a space (`EnvVar::delimiter`, env/var.rs:235).
    fn join_flag(&mut self, name: &str) -> String {
        match path_kind(name, None) {
            PathKind::Always => "j.:.".into(),
            PathKind::Never => "j: :".into(),
            PathKind::AtRunTime => {
                self.hoist_id += 1;
                let sep = format!("__fc{}", self.hoist_id);
                let auto = if is_auto_pathvar(name) { ":" } else { " " };
                self.hoists.push(format!("{sep}=\"${{__fish_pathvars[{z}]-${{__fish_pathvars[{name}]-{auto}}}}}\"", z = self.zn(name)));
                format!("pj:${sep}:")
            }
        }
    }
}

impl Emitter {
    /// `$status` as [`special_scalar`] spells it, or the saved status inside a `set`.
    fn status_ref(&self, special: &str) -> String {
        match (special, self.status_as) {
            ("$?", Some(saved)) => saved.to_string(),
            _ => special.to_string(),
        }
    }
}

/// Variables whose value is a scalar zsh already has under another spelling.
fn special_scalar(name: &str) -> Option<&'static str> {
    match name {
        "status" => Some("$?"),
        "fish_pid" => Some("$$"),
        "last_pid" => Some("$!"),
        // fish's `$_` is empty outside an interactive command
        "_" => Some("\"\""),
        _ => None,
    }
}

/// Variables every shell session has, so `$HOME/x` need not pay for a loop.
fn always_set(p: &Part) -> bool {
    matches!(p, Part::Var(v) if matches!(v.name.as_str(), "HOME" | "PWD" | "OLDPWD" | "USER" | "SHELL"))
}

/// Does the part expand to a list that multiplies the word it is in?
fn is_list_part(p: &Part) -> bool {
    match p {
        Part::Var(v) => {
            special_scalar(&v.name).is_none() && valid_param(&v.name)
        }
        Part::Cmd(..) => true,
        _ => false,
    }
}

/// The text of a pipeline's stage with the pipe after it. `N>|` puts only descriptor N in
/// the pipe; standard output keeps going where the job's goes, which `Emitter::job` keeps
/// on descriptor 9.
fn stage(text: &str, pipe: Pipe) -> String {
    match pipe {
        Pipe::Out => format!("{text} | "),
        Pipe::Both => format!("{text} |& "),
        Pipe::Fd(n) => format!("{{ {text}\n}} {n}>&1 1>&9 9>&- | "),
    }
}

/// Can running `s` execute no command at all? Only when every statement is a `for`
/// (whose list may be empty, or whose body may run nothing), a `begin`, a `switch`
/// (whose subject may match no case, or an empty one) or a function definition, with no
/// command substitution in a list, subject or pattern. A plain command, a condition
/// (`if`, `while`), a pipeline, `not`, and an `and`/`or` statement count as running one.
fn may_run_nothing(s: &Script) -> bool {
    fn has_cmdsub(w: &Word) -> bool {
        w.parts.iter().any(|p| match p {
            Part::Cmd(..) => true,
            Part::Double(ds) => ds.iter().any(|d| matches!(d, DPart::Cmd(..))),
            _ => false,
        })
    }
    fn cmd(c: &Cmd) -> bool {
        match c {
            Cmd::For { list, body, .. } => {
                let literal = !list.is_empty() && list.iter().all(|w| w.text().is_some());
                !list.iter().any(has_cmdsub) && (!literal || may_run_nothing(body))
            }
            Cmd::Begin { body, .. } => may_run_nothing(body),
            Cmd::Switch { subject, cases, .. } => !has_cmdsub(subject) && !cases.iter().any(|(pats, _)| pats.iter().any(has_cmdsub)),
            Cmd::Function { .. } => true,
            Cmd::WithEnv { inner, .. } => cmd(inner),
            Cmd::Simple { .. } | Cmd::If { .. } | Cmd::While { .. } => false,
        }
    }
    s.iter().all(|st| st.conn == Conn::Seq && !st.job.negate && !st.job.bg && st.job.cmds.len() == 1 && cmd(&st.job.cmds[0].0))
}

/// `w` with its wildcards as literal text: what it expands to before globbing, which
/// tells a word whose variables were empty (no word, so no error) from a wildcard
/// that matched nothing.
fn literal_wildcards(w: &Word) -> Word {
    let mut w = w.clone();
    for p in &mut w.parts {
        if let Part::Raw(r) = p {
            if r.starts_with('*') {
                *p = Part::Lit(r.clone());
            }
        }
    }
    w
}

fn has_glob(words: &[Word]) -> bool {
    words.iter().any(|w| {
        w.parts
            .iter()
            .any(|p| matches!(p, Part::Raw(r) if r.starts_with('*')))
    })
}

/// Run `text` so that a wildcard with no match ends only this command, with status
/// 124 as in fish; zsh would end the whole script. The marker is set after the command
/// ran, so a failed expansion (which skips it) is told from a command that failed.
/// `report` prints fish's error for the word that matched nothing, and `__fish_xerr`
/// records the expansion error (see `Emitter::capture`).
fn isolate_glob(text: &str, report: &str) -> String {
    format!(
        "{{ __fish_g=; builtin eval {}; [[ -n $__fish_g ]] || {{ __fish_cs=124; __fish_xerr=124; {report}\n}}; __fish_ret $__fish_cs; }}",
        squote(&format!("{text}; __fish_cs=$?; __fish_g=1"))
    )
}

/// A `for` list whose wildcard matches nothing is an empty list in fish, not an error.
fn null_glob_loop(text: &str) -> String {
    format!("() {{ builtin setopt local_options null_glob; {text}\n}} \"$@\"")
}

/// Is the last command of the script `string collect`?
fn ends_in_string_collect(s: &Script) -> bool {
    let Some(Stmt { job, .. }) = s.last() else {
        return false;
    };
    match job.cmds.last() {
        Some((Cmd::Simple { words, .. }, _)) => {
            words.first().and_then(Word::bare) == Some("string") && words.get(1).and_then(Word::bare) == Some("collect")
        }
        _ => false,
    }
}

/// Does the script name a variable at run time (`set $name …`, `read $name`, `$$name`)?
/// Such a function keeps its locals under their own names so the run-time name finds them.
pub(super) fn uses_dynamic_names(script: &Script) -> bool {
    fn word_dynamic(w: &Word) -> bool {
        w.parts.iter().any(|p| match p {
            Part::Var(v) => v.deref,
            Part::Double(ds) => ds.iter().any(|d| matches!(d, DPart::Var(v) if v.deref)),
            Part::Cmd(s, _, _) => uses_dynamic_names(s),
            _ => false,
        })
    }
    fn cmd_dynamic(c: &Cmd) -> bool {
        match c {
            Cmd::Simple { words, .. } => {
                let named = matches!(words.first().and_then(Word::bare), Some("set" | "read"))
                    && words[1..]
                        .iter()
                        .find(|w| !w.bare().is_some_and(|t| t.starts_with('-')))
                        .is_some_and(|w| w.text().is_none() && !matches!(w.parts.first(), Some(Part::Raw(_))));
                // `eval` runs code that names the caller's locals
                named || words.first().and_then(Word::bare) == Some("eval") || words.iter().any(word_dynamic)
            }
            Cmd::If { arms, els, .. } => {
                arms.iter().any(|(c, b)| script_dynamic(c) || uses_dynamic_names(b))
                    || els.as_ref().is_some_and(uses_dynamic_names)
            }
            Cmd::While { cond, body, .. } => script_dynamic(cond) || uses_dynamic_names(body),
            Cmd::For { list, body, .. } => list.iter().any(word_dynamic) || uses_dynamic_names(body),
            Cmd::Switch { cases, .. } => cases.iter().any(|(_, b)| uses_dynamic_names(b)),
            Cmd::Begin { body, .. } => uses_dynamic_names(body),
            Cmd::WithEnv { inner, .. } => cmd_dynamic(inner),
            Cmd::Function { .. } => false,
        }
    }
    fn script_dynamic(stmts: &[Stmt]) -> bool {
        stmts.iter().any(|st| st.job.cmds.iter().any(|(c, _)| cmd_dynamic(c)))
    }
    script_dynamic(script)
}

/// Expand the brace groups of a word (`Raw("{")` … `Raw(",")` … `Raw("}")`) into the words
/// they stand for, the first group varying fastest.
fn expand_braces(parts: &[Part]) -> Vec<Vec<Part>> {
    let is = |p: &Part, t: &str| matches!(p, Part::Raw(r) if r == t);
    // each segment is a list of alternatives; plain text is a segment with one
    let mut segments: Vec<Vec<Vec<Part>>> = Vec::new();
    let mut plain: Vec<Part> = Vec::new();
    let mut i = 0;
    while i < parts.len() {
        if !is(&parts[i], "{") {
            plain.push(parts[i].clone());
            i += 1;
            continue;
        }
        // find the matching `}` and the top-level commas
        let (mut depth, mut j) = (0usize, i);
        let mut cuts = vec![i];
        while j < parts.len() {
            if is(&parts[j], "{") {
                depth += 1;
            } else if is(&parts[j], "}") {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            } else if depth == 1 && is(&parts[j], ",") {
                cuts.push(j);
            }
            j += 1;
        }
        if j >= parts.len() {
            // unbalanced: leave the rest as it is
            plain.extend_from_slice(&parts[i..]);
            break;
        }
        cuts.push(j);
        if !plain.is_empty() {
            segments.push(vec![std::mem::take(&mut plain)]);
        }
        let mut options: Vec<Vec<Part>> = Vec::new();
        for pair in cuts.windows(2) {
            options.extend(expand_braces(&parts[pair[0] + 1..pair[1]]));
        }
        segments.push(options);
        i = j + 1;
    }
    if !plain.is_empty() || segments.is_empty() {
        segments.push(vec![plain]);
    }
    let mut acc: Vec<Vec<Part>> = vec![Vec::new()];
    for seg in segments.iter().rev() {
        acc = acc
            .iter()
            .flat_map(|later| {
                seg.iter().map(move |opt| {
                    let mut w = opt.clone();
                    w.extend(later.iter().cloned());
                    w
                })
            })
            .collect();
    }
    acc
}

/// A word as fish prints it back: bare when plain, single-quoted otherwise.
pub(super) fn fish_escape(s: &str) -> String {
    let plain = !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "_./:@%+,=-".contains(c));
    if plain {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
    }
}

/// Does a function's text assign a global or universal variable (`set -g`, `-gx`, `-U`, …)?
fn sets_global(src: &str) -> bool {
    let words: Vec<&str> = src.split(|c: char| c.is_whitespace() || c == ';').collect();
    words.iter().enumerate().any(|(i, w)| {
        *w == "set"
            && words[i + 1..]
                .iter()
                .take_while(|t| t.starts_with('-'))
                .any(|t| matches!(*t, "--global" | "--universal") || (!t.starts_with("--") && t[1..].contains(['g', 'U'])))
    })
}

/// Does `src` have handlers for exits, or hold events back, so that each statement is
/// followed by a look at what is due?
pub(super) fn has_deferred_events(src: &str) -> bool {
    static SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let here = src.contains("-job-exit")
        || src.contains("-process-exit")
        || src.split(|c: char| c.is_whitespace() || c == ';').any(|w| w == "block")
        || src.lines().any(|l| l.contains("function ") && (l.contains(" -p ") || l.contains(" -j ")));
    // (kept, so code read later sees handlers defined before it)
    SEEN.fetch_or(here, std::sync::atomic::Ordering::Relaxed) || here
}

/// The redirections of a block or a simple command.
fn redirs_of(c: &mut Cmd) -> Option<&mut Vec<Redir>> {
    match c {
        Cmd::Simple { redirs, .. } | Cmd::If { redirs, .. } | Cmd::While { redirs, .. } | Cmd::For { redirs, .. } | Cmd::Switch { redirs, .. } | Cmd::Begin { redirs, .. } => Some(redirs),
        _ => None,
    }
}

/// When the output of `cmds[n]` is held back until it ends, as a zsh condition (`""`:
/// always). fish buffers the standard output of a block or function that pipes into another
/// internal process (`exec_block_or_func_process`, src/exec.rs:1090), except for the last one
/// ahead of external commands (`get_deferred_process`, :1398). It shows only where stderr goes
/// into the same pipe: what is written there arrives first.
fn buffered_when(cmds: &[(Cmd, Pipe)], n: usize) -> Option<String> {
    let (cmd, pipe) = &cmds[n];
    if n + 1 == cmds.len() {
        return None;
    }
    let mut head = cmd.clone();
    let redirs = redirs_of(&mut head)?;
    let merges = |r: &Redir| r.op == ">&" && r.target.text().as_deref() == Some("1");
    if !redirs.iter().all(|r| r.fd == Some(2)) || !(matches!(pipe, Pipe::Both) || matches!(pipe, Pipe::Out) && redirs.last().is_some_and(merges)) {
        return None;
    }
    // `Some("")` for a block or builtin, `Some(test)` for a name that may be a function
    let internal = |c: &Cmd| match c {
        Cmd::Simple { words, .. } => {
            let name = words.first().and_then(Word::bare)?;
            if super::complete::FISH_BUILTINS.iter().any(|(b, _)| *b == name) {
                return (!matches!(name, "command" | "exec")).then(String::new);
            }
            let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'));
            plain.then(|| format!("${{+functions[{name}]}}"))
        }
        _ => Some(String::new()),
    };
    let own = match cmd {
        // (a builtin's own output is not a block's)
        Cmd::Simple { .. } => internal(cmd).filter(|t| !t.is_empty())?,
        _ => String::new(),
    };
    let later: Vec<String> = cmds[n + 1..].iter().filter_map(|(c, _)| internal(c)).collect();
    let later = match later.iter().any(String::is_empty) {
        true => String::new(),
        false if later.is_empty() => return None,
        false => format!("({})", later.join(" || ")),
    };
    let tests: Vec<String> = [own, later].into_iter().filter(|t| !t.is_empty()).collect();
    Some(if tests.is_empty() { String::new() } else { format!("(( {} ))", tests.join(" && ")) })
}

/// Is the job one `if`, `begin`, `while` … statement?
fn is_block(j: &Job) -> bool {
    !j.bg && matches!(&j.cmds[..], [(Cmd::Begin { .. } | Cmd::If { .. } | Cmd::While { .. } | Cmd::For { .. } | Cmd::Switch { .. }, _)])
}

/// Is `name` a builtin here and not in fish?
fn is_engine_builtin(name: &str) -> bool {
    !name.starts_with("__fish_")
        && !super::complete::FISH_BUILTINS.iter().any(|(b, _)| *b == name)
        && (name == "compdef"
            || crate::ported::builtin::BUILTINS.iter().any(|b| b.node.nam == name)
            || crate::extensions::ext_builtins::is_extension_builtin(name)
            || crate::daemon::builtins::is_zshrs_builtin(name))
}

/// Text and whole variables: a part that can be expanded twice and gives the same.
fn is_plain_part(p: &Part) -> bool {
    let plain = |v: &VarRef| !v.deref && v.index.is_none();
    match p {
        Part::Lit(_) | Part::Single(_) => true,
        Part::Raw(r) => r == "~",
        Part::Var(v) => plain(v),
        Part::Double(ds) => ds.iter().all(|d| match d {
            DPart::Lit(_) => true,
            DPart::Var(v) => plain(v),
            DPart::Cmd(..) => false,
        }),
        Part::Cmd(..) => false,
    }
}

/// Does the command, or one inside it, hold events back with `block`?
fn holds_block(c: &Cmd) -> bool {
    match c {
        Cmd::Simple { .. } => command_name(c) == "block",
        Cmd::If { arms, els, .. } => arms.iter().any(|(c, b)| script_holds_block(c) || script_holds_block(b)) || els.as_ref().is_some_and(|b| script_holds_block(b)),
        Cmd::While { cond, body, .. } => script_holds_block(cond) || script_holds_block(body),
        Cmd::For { body, .. } | Cmd::Begin { body, .. } => script_holds_block(body),
        Cmd::Switch { cases, .. } => cases.iter().any(|(_, b)| script_holds_block(b)),
        Cmd::WithEnv { inner, .. } => holds_block(inner),
        Cmd::Function { .. } => false,
    }
}
fn script_holds_block(script: &[Stmt]) -> bool {
    script.iter().any(|st| st.job.cmds.iter().any(|(c, _)| holds_block(c)))
}

/// The first word of a command as `jobs --command` and `wait NAME` know it.
fn command_name(c: &Cmd) -> String {
    match c {
        Cmd::Simple { words, .. } => {
            let mut words = words.iter().filter_map(Word::text).peekable();
            while words.next_if(|w| matches!(w.as_str(), "command" | "builtin" | "exec")).is_some() {}
            words.next().unwrap_or_default()
        }
        Cmd::WithEnv { inner, .. } => command_name(inner),
        Cmd::If { .. } => "if".into(),
        Cmd::While { .. } => "while".into(),
        Cmd::For { .. } => "for".into(),
        Cmd::Switch { .. } => "switch".into(),
        _ => "begin".into(),
    }
}

/// The word that records where a command is in `__fish_at` and is itself no word.
fn place_marker(at: &Loc) -> String {
    format!("${{${{__fish_at::={} {} {}}}:+}}", at.line, at.col, at.len)
}

/// Is the command `w` named by what a variable or substitution holds? (Not a path with
/// one in it, `$HOME/bin/x`: that is neither empty nor a builtin's name.)
fn is_dynamic_command(w: &Word) -> bool {
    let expands = w.parts.iter().any(|p| match p {
        Part::Var(_) | Part::Cmd(..) => true,
        Part::Double(ds) => ds.iter().any(|d| !matches!(d, DPart::Lit(_))),
        _ => false,
    });
    expands && !w.parts.iter().any(|p| matches!(p, Part::Lit(t) if t.contains('/')))
}

/// fish's builtins that are functions here and place their errors themselves.
const PLACED_BUILTINS: &[&str] = &[
    "bg", "bind", "block", "breakpoint", "builtin", "cd", "command", "commandline", "complete", "disown", "emit", "fg",
    "history", "jobs", "printf", "pwd", "realpath", "type", "ulimit", "wait",
];

/// Commands that start pipelines and never are functions that set a global.
const PLAIN_PIPE_HEADS: &[&str] = &[
    "true", "false", "echo", "printf", "set", "string", "math", "count", "test", "read", "cat", "ls",
    "grep", "sed", "awk", "seq", "sort", "uniq", "head", "tail", "wc", "tr", "cut", "find", "xargs",
    "yes", "env", "command", "builtin", "git", "curl", "sleep", "random", "path", "contains",
];

/// `text` without the `__fish_at` location words the simple-command emitter puts in
/// (`${${__fish_at::=L C N}:+} `), as the text a job is listed under.
fn without_markers(text: &str) -> String {
    const OPEN: &str = "${${__fish_at::=";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(OPEN) {
        out.push_str(&rest[..at]);
        let after = &rest[at + OPEN.len()..];
        match after.find("}:+}") {
            Some(end) => rest = after[end + 4..].strip_prefix(' ').unwrap_or(&after[end + 4..]),
            None => {
                out.push_str(OPEN);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The translation's temporaries named in `text` (`__fcN`, `__faN`, `__fiN_M`), each
/// once, as ` NAME…` for a `local` statement.
fn temporaries(text: &str) -> String {
    let mut names: Vec<&str> = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while let Some(off) = text[i..].find("__f") {
        let start = i + off;
        let mut j = start + 3;
        let kind = b.get(j).copied();
        if matches!(kind, Some(b'c' | b'a' | b'i' | b'r')) && b.get(j + 1).is_some_and(u8::is_ascii_digit) {
            j += 1;
            while b.get(j).is_some_and(u8::is_ascii_digit) {
                j += 1;
            }
            if kind == Some(b'i') && b.get(j) == Some(&b'_') && b.get(j + 1).is_some_and(u8::is_ascii_digit) {
                j += 1;
                while b.get(j).is_some_and(u8::is_ascii_digit) {
                    j += 1;
                }
            }
            let ends = !b.get(j).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_');
            let name = &text[start..j];
            if ends && !names.contains(&name) {
                names.push(name);
            }
        }
        i = start + 3;
    }
    names.iter().map(|n| format!(" {n}")).collect()
}

/// Does the word run something: a substitution, in quotes or not?
pub(super) fn holds_substitution(w: &Word) -> bool {
    w.parts.iter().any(|p| match p {
        Part::Cmd(..) => true,
        Part::Double(ds) => ds.iter().any(|d| matches!(d, DPart::Cmd(..))),
        _ => false,
    })
}

/// Does the part read `$status`?
fn names_status(p: &Part) -> bool {
    match p {
        Part::Var(v) => v.name == "status",
        Part::Double(ds) => ds.iter().any(|d| matches!(d, DPart::Var(v) if v.name == "status")),
        _ => false,
    }
}
