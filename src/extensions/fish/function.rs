//! The options of fish's `function` (fish 4.10 `src/builtins/function.rs`): read when the
//! header is translated, or when it runs if a word of it has to be expanded first.

use super::emit::{fish_escape, READ_ONLY};
use super::getopt::getopt;

/// What a handler option names, under the kinds the preamble's event functions use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Event,
    Variable,
    Signal,
    JobExit,
    ProcessExit,
}

impl Kind {
    pub(super) fn name(self) -> &'static str {
        match self {
            Kind::Event => "event",
            Kind::Variable => "variable",
            Kind::Signal => "signal",
            Kind::JobExit => "job",
            Kind::ProcessExit => "process",
        }
    }

    fn option(self) -> &'static str {
        match self {
            Kind::Event => "--on-event",
            Kind::Variable => "--on-variable",
            Kind::Signal => "--on-signal",
            Kind::JobExit => "--on-job-exit",
            Kind::ProcessExit => "--on-process-exit",
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Header {
    pub name: String,
    pub argnames: Vec<String>,
    pub description: String,
    pub inherit: Vec<String>,
    pub wraps: Vec<String>,
    pub no_shadow: bool,
    /// The handlers, in the order given; a signal by its full name.
    pub events: Vec<(Kind, String)>,
}

/// Words no function can be named after (`parser_keywords_is_reserved`).
const RESERVED: &[&str] = &[
    "[", "_", "and", "argparse", "begin", "break", "builtin", "case", "command", "continue", "else", "end", "eval", "exec",
    "for", "function", "if", "not", "or", "read", "return", "set", "status", "string", "switch", "test", "time", "while",
];

const OPTIONS: &[(&str, char, bool)] = &[
    ("description", 'd', true),
    ("on-signal", 's', true),
    ("on-job-exit", 'j', true),
    ("on-process-exit", 'p', true),
    ("on-variable", 'v', true),
    ("on-event", 'e', true),
    ("wraps", 'w', true),
    ("help", 'h', false),
    ("argument-names", 'a', true),
    ("no-scope-shadowing", 'S', false),
    ("inherit-variable", 'V', true),
];

/// `SIGHUP`, `hup` or `1` as `SIGHUP`.
fn signal_name(text: &str) -> Option<String> {
    let number = match text.trim().parse::<i32>() {
        Ok(n) => n,
        Err(_) => {
            let upper = text.to_ascii_uppercase();
            let bare = upper.strip_prefix("SIG").unwrap_or(&upper);
            crate::ported::jobs::getsigidx(bare)?
        }
    };
    let name = (1..=31).contains(&number).then(|| crate::ported::jobs::getsigname(number))?;
    Some(format!("SIG{}", name.trim_start_matches("SIG")))
}

fn check_variable(name: &str, may_be_read_only: bool) -> Result<(), String> {
    if name.is_empty() || !name.chars().all(|c| c == '_' || c.is_alphanumeric()) {
        return Err(format!("{name}: invalid variable name. See `help language#shell-variable-and-function-names`"));
    }
    if !may_be_read_only && READ_ONLY.contains(&name) {
        return Err(format!("variable '{name}' is read-only"));
    }
    Ok(())
}

/// Read the words after `function`; an error is what fish says after `function: `.
pub(super) fn parse(words: &[String]) -> Result<Header, String> {
    let Some((name, args)) = words.split_first() else { return Err("function name required".into()) };
    // (every message but the one above ends its line)
    header(name, args).map_err(|msg| msg + "\n")
}

fn header(name: &str, args: &[String]) -> Result<Header, String> {
    if name.is_empty() || name.starts_with('-') || name.contains(['/', '\0']) {
        return Err(format!("{name}: invalid function name"));
    }
    if RESERVED.contains(&name) {
        return Err(format!("{name}: cannot use reserved keyword as function name"));
    }
    let mut h = Header { name: name.to_string(), ..Header::default() };
    // Options and words come in order: words after `--argument-names NAME` name more
    // arguments, until another option.
    let (mut rest, after) = match args.iter().position(|a| a == "--") {
        Some(at) => (args[..at].to_vec(), args[at + 1..].to_vec()),
        None => (args.to_vec(), Vec::new()),
    };
    let mut naming = false;
    let mut word = |h: &mut Header, arg: String, naming: bool| {
        if !naming {
            return Err(format!("{arg}: unexpected positional argument"));
        }
        check_variable(&arg, false)?;
        h.argnames.push(arg);
        Ok(())
    };
    loop {
        let mut operands = getopt(&rest, "a:d:e:hj:p:s:v:w:SV:", OPTIONS, false, |letter, value, _| {
            naming = letter == 'a';
            match letter {
                'a' => {
                    check_variable(&value, false)?;
                    h.argnames.push(value);
                }
                'd' => h.description = value,
                'e' => h.events.push((Kind::Event, value)),
                'v' => {
                    check_variable(&value, true)?;
                    h.events.push((Kind::Variable, value));
                }
                's' => {
                    let signal = signal_name(&value).ok_or_else(|| format!("Unknown signal '{value}'"))?;
                    h.events.push((Kind::Signal, signal));
                }
                'j' if value == "caller" => h.events.push((Kind::JobExit, value)),
                'p' if value == "%self" => h.events.push((Kind::ProcessExit, std::process::id().to_string())),
                'j' | 'p' => {
                    let pid = value.trim().parse::<i32>().ok().filter(|p| *p >= 0).ok_or_else(|| format!("'{value}' is not a valid process ID"))?;
                    h.events.push((if letter == 'j' { Kind::JobExit } else { Kind::ProcessExit }, pid.to_string()));
                }
                'w' => h.wraps.push(value),
                'S' => h.no_shadow = true,
                'V' => {
                    check_variable(&value, false)?;
                    h.inherit.push(value);
                }
                _ => {}
            }
            Ok(true)
        })?
        .into_iter();
        let Some(arg) = operands.next() else { break };
        word(&mut h, arg, naming)?;
        rest = operands.collect();
    }
    for arg in after {
        word(&mut h, arg, naming)?;
    }
    Ok(h)
}

impl Header {
    /// The `function NAME …` line as fish prints a definition back: the options in fish's
    /// order and long spelling.
    pub(super) fn canonical(&self) -> String {
        let mut head = format!("function {}", fish_escape(&self.name));
        for w in &self.wraps {
            head.push_str(&format!(" --wraps={}", fish_escape(w)));
        }
        if !self.description.is_empty() {
            head.push_str(&format!(" --description {}", fish_escape(&self.description)));
        }
        if self.no_shadow {
            head.push_str(" --no-scope-shadowing");
        }
        for (kind, value) in &self.events {
            head.push_str(&format!(" {} {value}", kind.option()));
        }
        if !self.argnames.is_empty() {
            head.push_str(" --argument-names");
            for a in &self.argnames {
                head.push_str(&format!(" {}", fish_escape(a)));
            }
        }
        head
    }
}

/// `__fish_function_header WORD…`: a header whose words were expanded. What the definition
/// needs of it goes to `__fish_dn` (name), `__fish_dh` (header line), `__fish_dd`
/// (description), `__fish_de` (KIND VALUE…) and `__fish_dw` (wrapped commands); an error to
/// `__fish_dn`, with status 2.
pub(super) fn run(args: &[String]) -> i32 {
    use crate::ported::params::{setaparam, setsparam};
    let h = match parse(args) {
        Ok(h) => h,
        Err(msg) => {
            setsparam("__fish_dn", &format!("function: {msg}"));
            return 2;
        }
    };
    setsparam("__fish_dn", &h.name);
    setsparam("__fish_dh", &h.canonical());
    setsparam("__fish_dd", &h.description);
    setaparam("__fish_de", h.events.into_iter().flat_map(|(k, v)| [k.name().to_string(), v]).collect());
    setaparam("__fish_dw", h.wraps);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Header, String> {
        parse(&line.split(' ').map(|w| w.replace('_', " ").trim().to_string()).collect::<Vec<_>>())
    }

    /// The lines `functions f` prints in fish 4.10.
    #[test]
    fn a_header_is_printed_back_as_fish_prints_it() {
        for (given, shown) in [
            ("f -e x -s hup -v y -j 0 -w z -d a", "function f --wraps=z --description a --on-event x --on-signal SIGHUP --on-variable y --on-job-exit 0"),
            ("f -s 2 -s HUP -e x", "function f --on-signal SIGINT --on-signal SIGHUP --on-event x"),
            ("h -a a b -S", "function h --no-scope-shadowing --argument-names a b"),
        ] {
            assert_eq!(read(given).unwrap().canonical(), shown);
        }
    }

    #[test]
    fn a_wrong_header_is_refused_with_fishs_words() {
        for (given, msg) in [
            ("a/b", "a/b: invalid function name\n"),
            ("if", "if: cannot use reserved keyword as function name\n"),
            ("f -q", "-q: unknown option\n"),
            ("f -d", "-d: option requires an argument\n"),
            ("f --on-signal=0", "Unknown signal '0'\n"),
            ("f -p bar", "'bar' is not a valid process ID\n"),
            ("f -a status", "variable 'status' is read-only\n"),
            ("f -a x-y", "x-y: invalid variable name. See `help language#shell-variable-and-function-names`\n"),
            ("f x", "x: unexpected positional argument\n"),
            ("f -a x -d q y", "y: unexpected positional argument\n"),
        ] {
            assert_eq!(read(given).unwrap_err(), msg, "{given}");
        }
        assert_eq!(parse(&[]).unwrap_err(), "function name required");
    }
}
