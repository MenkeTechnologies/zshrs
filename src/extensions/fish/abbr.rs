//! fish's abbreviations: the `abbr` builtin (src/builtins/abbr.rs), the set it changes
//! (src/abbrs.rs) and the one the cursor is on (src/reader/reader.rs).

use super::complete::{commandline_extent, escape, innermost_cmdsubst_start, matching_paren, word_spans};
use super::report;
use std::sync::Mutex;

pub(super) struct Abbreviation {
    pub name: String,
    /// The tokens it stands in for, when that is not its name: the pattern as given and
    /// compiled to match a whole token.
    pub regex: Option<(String, fancy_regex::Regex)>,
    /// The commands it is an argument of (any if empty).
    commands: Vec<String>,
    pub replacement: String,
    /// The replacement is the output of the function of that name.
    is_function: bool,
    /// Expanded in every place, not only as the command.
    anywhere: bool,
    /// What the cursor goes to in the replacement.
    cursor: Option<String>,
    pub description: Option<String>,
}

impl Abbreviation {
    fn matches(&self, token: &str, is_command: bool, command: &str) -> bool {
        (self.anywhere || is_command)
            && (self.commands.is_empty() || self.commands.iter().any(|c| c == command))
            && match &self.regex {
                Some((_, re)) => re.is_match(token).unwrap_or(false),
                None => self.name == token,
            }
    }

    /// The command that makes it.
    fn shown(&self) -> String {
        let mut out = String::from("abbr -a");
        if let Some((pattern, _)) = &self.regex {
            out += &format!(" --regex {}", escape(pattern));
        }
        if self.anywhere {
            out += " --position anywhere";
        }
        if let Some(marker) = &self.cursor {
            out += &format!(" --set-cursor={}", escape(marker));
        }
        if let Some(text) = &self.description {
            out += &format!(" --description={}", escape(text));
        }
        if self.is_function {
            out += &format!(" --function {}", escape(&self.replacement));
        }
        for command in &self.commands {
            out += &format!(" --command {}", escape(command));
        }
        out += &format!(" -- {}", escape(&self.name));
        if !self.is_function {
            out += &format!(" {}", escape(&self.replacement));
        }
        out
    }
}

/// In the order they were made.
static ABBREVIATIONS: Mutex<Vec<Abbreviation>> = Mutex::new(Vec::new());

pub(super) fn with<T>(f: impl FnOnce(&mut Vec<Abbreviation>) -> T) -> T {
    f(&mut ABBREVIATIONS.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
}

/// Is there an abbreviation for the command `token`?
pub fn has_match(token: &str) -> bool {
    with(|all| all.iter().any(|a| a.matches(token, true, "")))
}

const LONG: &[(&str, char, bool)] = &[
    ("add", 'a', false),
    ("command", 'c', true),
    ("position", 'p', true),
    ("regex", 'r', true),
    ("function", 'f', true),
    ("rename", 'R', false),
    ("erase", 'e', false),
    ("query", 'q', false),
    ("show", 's', false),
    ("list", 'l', false),
    ("global", 'g', false),
    ("universal", 'U', false),
    ("help", 'h', false),
    ("color", 'C', true),
];

#[derive(Default)]
struct Options {
    /// The letters of what to do.
    actions: Vec<char>,
    function: Option<String>,
    regex: Option<String>,
    commands: Vec<String>,
    anywhere: Option<bool>,
    cursor: Option<String>,
    description: Option<String>,
    color: bool,
    args: Vec<String>,
}

/// Why it stopped: a message under a name, with the place and a hint, or a status alone.
enum Stop {
    Message(&'static str, String, i32),
    Usage(String),
    Status(i32),
}

fn wrong<T>(msg: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Message("abbr", msg.into(), 2))
}

/// `abbr ARG…`.
fn run(args: &[String]) -> i32 {
    match parse(args).and_then(perform) {
        Ok(()) => 0,
        Err(Stop::Message(name, msg, status)) => {
            eprintln!("{name}: {msg}");
            status
        }
        Err(Stop::Usage(msg)) => {
            report::usage("abbr", &msg);
            2
        }
        Err(Stop::Status(status)) => status,
    }
}

fn parse(args: &[String]) -> Result<Options, Stop> {
    let mut o = Options::default();
    let mut rest = args;
    // the options go between the operands, up to the second operand of a new abbreviation:
    // `abbr e emacs -nw`
    loop {
        // (these two take their argument only as `--name=ARG`)
        let optional = |a: &str| {
            let text = a.strip_prefix("--").or_else(|| a.strip_prefix('-').filter(|t| t.starts_with('d')))?;
            let (name, value) = text.split_once('=').map_or((text, None), |(n, v)| (n, Some(v.to_string())));
            let full = ["set-cursor", "description"].into_iter().find(|full| (name.len() > 1 || name == "d") && full.starts_with(name))?;
            Some((full, value))
        };
        if let Some((name, value)) = rest.first().and_then(|a| optional(a)) {
            if name == "description" {
                o.description = value;
            } else if o.cursor.replace(value.unwrap_or_else(|| "%".to_string())).is_some() {
                return wrong("Cannot specify multiple set-cursor options");
            }
            rest = &rest[1..];
            continue;
        }
        // (up to one of those)
        let end = rest.iter().position(|a| a == "--" || optional(a).is_some()).filter(|&i| rest[i] != "--").unwrap_or(rest.len());
        let mut stop = None;
        let operands = super::getopt::getopt(&rest[..end], "ac:f:r:seqgUh", LONG, false, |c, value, given| {
            match c {
                'c' => o.commands.push(value),
                'p' => match value.as_str() {
                    _ if o.anywhere.is_some() => stop = Some(wrong("Cannot specify multiple positions")),
                    "command" => o.anywhere = Some(false),
                    "anywhere" => o.anywhere = Some(true),
                    v => stop = Some(wrong(format!("Invalid position '{v}'\nPosition must be one of: command, anywhere"))),
                },
                'r' if o.regex.is_some() => stop = Some(wrong("Cannot specify multiple regex patterns")),
                'r' => o.regex = Some(value),
                'f' => o.function = Some(value),
                'U' => report::usage("abbr", &format!("Warning: Option '{given}' was removed and is now ignored")),
                'C' => match value.as_str() {
                    // SAFETY: isatty only looks at the descriptor
                    "auto" => o.color = unsafe { libc::isatty(1) } == 1,
                    "always" => o.color = true,
                    "never" => o.color = false,
                    v => stop = Some(wrong(format!("Invalid value for '--color' option: '{v}'. Expected 'always', 'never', or 'auto'"))),
                },
                'h' => {
                    let _ = crate::ported::exec::execute_script_zsh_pipeline("__fish_print_help abbr");
                    stop = Some(Err(Stop::Status(0)));
                }
                'g' => {}
                c if o.actions.contains(&c) => {}
                c => o.actions.push(c),
            }
            Ok(stop.is_none())
        });
        let operands = match operands {
            Err(msg) if msg.ends_with("unknown option") => return wrong(msg),
            Err(msg) => return Err(Stop::Usage(msg)),
            Ok(operands) => operands,
        };
        if let Some(stop) = stop {
            return stop;
        }
        let taken = end - operands.len();
        if taken > 0 && rest[taken - 1] == "--" {
            o.args.extend_from_slice(&rest[taken..]);
            return Ok(o);
        }
        rest = &rest[taken..];
        if operands.is_empty() {
            if rest.is_empty() {
                return Ok(o);
            }
            continue;
        }
        o.args.push(rest[0].clone());
        rest = &rest[1..];
        if o.args.len() >= 2 && o.actions.iter().all(|c| *c == 'a') {
            o.args.extend_from_slice(rest);
            return Ok(o);
        }
    }
}

fn perform(o: Options) -> Result<(), Stop> {
    // (in this order, however they were given)
    let actions: Vec<(char, &str)> = [('a', "add"), ('R', "rename"), ('s', "show"), ('l', "list"), ('e', "erase"), ('q', "query")].into_iter().filter(|(c, _)| o.actions.contains(c)).collect();
    let action = match actions[..] {
        [] if o.args.is_empty() => 's',
        [] => 'a',
        [(c, _)] => c,
        _ => return wrong(format!("Cannot combine options {}", actions.iter().map(|(_, n)| *n).collect::<Vec<_>>().join(", "))),
    };
    if action != 'a' {
        let given = [("--position", o.anywhere.is_some()), ("--regex", o.regex.is_some()), ("--function", o.function.is_some()), ("--set-cursor", o.cursor.is_some())];
        if let Some((name, _)) = given.iter().find(|(_, given)| *given) {
            return wrong(format!("{name} option requires --add"));
        }
    }
    if o.cursor.as_deref() == Some("") {
        return wrong("--set-cursor argument cannot be empty");
    }
    match action {
        'a' => add(o),
        's' => {
            for line in with(|all| all.iter().map(Abbreviation::shown).collect::<Vec<_>>()) {
                println!("{}", if o.color { super::highlight::colorize(&line) } else { line });
            }
            Ok(())
        }
        'l' => {
            if let Some(extra) = o.args.first() {
                return Err(Stop::Message("abbr --list", format!("Unexpected argument -- '{extra}'"), 2));
            }
            with(|all| all.iter().for_each(|a| println!("{}", a.name)));
            Ok(())
        }
        'R' => rename(&o),
        'e' => {
            if o.args.is_empty() {
                return Err(Stop::Status(1));
            }
            let missing = with(|all| {
                let mut missing = false;
                for name in &o.args {
                    match all.iter().position(|a| a.name == *name && a.commands == o.commands) {
                        Some(i) => drop(all.remove(i)),
                        None => missing = true,
                    }
                }
                missing
            });
            // (`EnvStackSetResult::NotFound`)
            if missing { Err(Stop::Status(4)) } else { Ok(()) }
        }
        _ => {
            let known = with(|all| all.iter().any(|a| o.args.contains(&a.name)));
            if known { Ok(()) } else { Err(Stop::Status(1)) }
        }
    }
}

fn add(o: Options) -> Result<(), Stop> {
    let wrong_here = |msg: String| Err(Stop::Message("abbr --add", msg, 2));
    if o.args.len() < 2 && o.function.is_none() {
        return wrong_here("Requires at least two arguments".to_string());
    }
    let Some((name, words)) = o.args.split_first().filter(|(name, _)| !name.is_empty()) else {
        return wrong_here("Name cannot be empty".to_string());
    };
    if name.contains(char::is_whitespace) {
        return wrong_here(format!("Abbreviation '{name}' cannot have spaces in the word"));
    }
    let regex = match o.regex {
        Some(pattern) => match fancy_regex::Regex::new(&pattern).and_then(|_| fancy_regex::Regex::new(&format!("^(?:{pattern})$"))) {
            Ok(re) => Some((pattern, re)),
            Err(e) => return wrong(super::string_args::pattern_error("abbr", &pattern, &e.to_string()).replace("\n\n", "\n").trim_end()),
        },
        None => None,
    };
    if o.function.is_some() && !words.is_empty() {
        return wrong("too many arguments");
    }
    if let Some(f) = o.function.as_deref().filter(|f| f.is_empty() || f.starts_with('-') || f.contains('/') || f.contains(char::is_whitespace)) {
        return wrong(format!("Invalid function name: {f}"));
    }
    let anywhere = o.anywhere.unwrap_or(!o.commands.is_empty());
    if !o.commands.is_empty() && !anywhere {
        return wrong("--command cannot be combined with --position=command");
    }
    let new = Abbreviation {
        name: name.clone(),
        regex,
        is_function: o.function.is_some(),
        replacement: o.function.unwrap_or_else(|| words.join(" ")),
        commands: o.commands,
        anywhere,
        cursor: o.cursor,
        description: o.description,
    };
    with(|all| {
        all.retain(|a| a.name != new.name || a.commands != new.commands);
        all.push(new);
    });
    Ok(())
}

fn rename(o: &Options) -> Result<(), Stop> {
    let wrong_here = |msg: String, status| Err(Stop::Message("abbr --rename", msg, status));
    let [old, new] = &o.args[..] else {
        return wrong_here("Requires exactly two arguments".to_string(), 2);
    };
    if old.is_empty() || new.is_empty() {
        return wrong_here("Name cannot be empty".to_string(), 2);
    }
    if new.contains(char::is_whitespace) {
        return wrong_here(format!("Abbreviation '{new}' cannot have spaces in the word"), 2);
    }
    with(|all| {
        let find = |name: &str| all.iter().position(|a| a.name == name && a.commands == o.commands);
        let Some(i) = find(old) else {
            return wrong_here(format!("No abbreviation named {old} with the specified command restrictions"), 1);
        };
        if find(new).is_some() {
            let commands: Vec<String> = o.commands.iter().map(|c| escape(c)).collect();
            let restricted = if commands.is_empty() { String::new() } else { format!(" for commands {}", commands.join(", ")) };
            return wrong_here(format!("Abbreviation {new} already exists{restricted}, cannot rename {old}"), 2);
        }
        all[i].name.clone_from(new);
        Ok(())
    })
}

/// The token of `line` the cursor is in or at the end of, whether it is a command, and else
/// the command it is an argument of.
fn token_at(line: &[char], cursor: usize) -> Option<(usize, usize, bool, String)> {
    let inside = innermost_cmdsubst_start(&line[..cursor.min(line.len())]);
    if inside > 0 {
        let end = matching_paren(line, inside - 1).clamp(cursor, line.len());
        let (from, to, is_command, command) = token_at(&line[inside..end], cursor - inside)?;
        return Some((from + inside, to + inside, is_command, command));
    }
    let (from, to) = word_spans(line).into_iter().rfind(|(from, to)| *from <= cursor && cursor <= *to)?;
    let (start, _) = commandline_extent(line, from, 'p');
    let text = |(from, to): (usize, usize)| line[from..to].iter().collect::<String>();
    // (the words that stand before a command)
    let mut words = word_spans(line).into_iter().filter(|(a, b)| *a >= start && *b <= to).skip_while(|&(a, b)| {
        let word = text((a, b));
        b < to && (matches!(word.as_str(), "and" | "or" | "not" | "!" | "if" | "while" | "else" | "begin" | "time" | "command" | "builtin" | "exec" | "{") || is_assignment(&word))
    });
    let command = words.next()?;
    let is_command = command == (from, to);
    Some((from, to, is_command, if is_command { String::new() } else { text(command) }))
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_'))
}

/// `__fish_abbr_match LINE CURSOR [execute]`: what the token at the cursor may be replaced
/// by, in `__fish_ab`: START END TOKEN, then for each abbreviation, the latest first, its
/// replacement, `function` when that names one, and its cursor marker.
fn matching(argv: &[String]) -> i32 {
    let (Some(line), Some(cursor)) = (argv.get(1), argv.get(2).and_then(|c| c.parse().ok())) else { return 1 };
    let line: Vec<char> = line.chars().collect();
    // (a line that will not run stays as it is)
    if argv.get(3).is_some() && super::syntax::check(&line).is_err_and(|e| !e.incomplete) {
        return 1;
    }
    let Some((from, to, is_command, command)) = token_at(&line, cursor) else { return 1 };
    let token: String = line[from..to].iter().collect();
    let mut found = vec![from.to_string(), to.to_string(), token.clone()];
    with(|all| {
        for a in all.iter().rev().filter(|a| a.matches(&token, is_command, &command)) {
            let kind = if a.is_function { "function" } else { "" };
            found.extend([a.replacement.clone(), kind.to_string(), a.cursor.clone().unwrap_or_default()]);
        }
    });
    if found.len() == 3 {
        return 1;
    }
    crate::ported::params::setaparam("__fish_ab", found);
    0
}

pub(super) fn register_all() {
    crate::native_cmds::register("__fish_abbr_run", |argv| run(argv.get(1..).unwrap_or_default()));
    crate::native_cmds::register("__fish_abbr_match", |argv| matching(argv));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_end(line: &str) -> (String, bool, String) {
        let chars: Vec<char> = line.chars().collect();
        let (from, to, is_command, command) = token_at(&chars, chars.len()).unwrap();
        (chars[from..to].iter().collect(), is_command, command)
    }

    /// What counts as the command of the token under the cursor.
    #[test]
    fn a_token_knows_its_command() {
        let of = |t: &str, c: bool, command: &str| (t.to_string(), c, command.to_string());
        assert_eq!(at_end("gc"), of("gc", true, ""));
        assert_eq!(at_end("git co"), of("co", false, "git"));
        assert_eq!(at_end("ls | gc"), of("gc", true, ""));
        assert_eq!(at_end("if not A=1 gc"), of("gc", true, ""));
        assert_eq!(at_end("echo (command git co"), of("co", false, "git"));
        assert_eq!(at_end("true; and git -C /x co"), of("co", false, "git"));
    }

    #[test]
    fn listings_are_commands_that_make_them() {
        let a = Abbreviation {
            name: "x".into(),
            regex: Some(("a.*".into(), fancy_regex::Regex::new("a").unwrap())),
            commands: vec!["git".into()],
            replacement: "one two".into(),
            is_function: false,
            anywhere: true,
            cursor: Some("%".into()),
            description: None,
        };
        assert_eq!(a.shown(), "abbr -a --regex 'a.*' --position anywhere --set-cursor='%' --command git -- x 'one two'");
    }
}
