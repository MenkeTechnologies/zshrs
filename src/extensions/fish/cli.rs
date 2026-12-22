//! fish's own command line (fish 4.10 `src/bin/fish.rs` `fish_parse_opt`).
//!
//! `zshrs --fish` accepts fish's options, not zsh's: they are parsed here with
//! fish's rules and rewritten into the argument list the rest of the binary
//! reads. What has no zsh spelling (`--init-command`, `--features`,
//! `--private`, every `-c` but the last) is kept for [`startup`] and
//! [`take_commands`].

use std::sync::{Mutex, OnceLock};

/// Option letters and long names; `true` takes an argument.
const OPTIONS: &[(char, &str, bool)] = &[
    ('c', "command", true),
    ('C', "init-command", true),
    ('f', "features", true),
    ('d', "debug", true),
    ('o', "debug-output", true),
    ('D', "debug-stack-frames", true),
    ('i', "interactive", false),
    ('l', "login", false),
    ('N', "no-config", false),
    ('n', "no-execute", false),
    ('p', "profile", true),
    ('P', "private", false),
    ('h', "help", false),
    ('v', "version", false),
    ('\u{1}', "print-rusage-self", false),
    ('\u{2}', "print-debug-categories", false),
    ('\u{3}', "profile-startup", true),
];

#[derive(Debug, Default, PartialEq)]
struct Options {
    commands: Vec<String>,
    init_commands: Vec<String>,
    features: String,
    interactive: bool,
    login: bool,
    no_config: bool,
    no_execute: bool,
    private: bool,
    version: bool,
    /// Options that ask for output zshrs does not produce.
    unsupported: Vec<&'static str>,
    /// The script and its arguments, or `$argv` for `-c`.
    operands: Vec<String>,
}

/// fish's getopt; the first operand ends the options, and so does `--version`.
fn parse(args: &[String]) -> Result<Options, String> {
    let short: String = OPTIONS.iter().map(|(c, _, takes)| if *takes { format!("{c}:") } else { c.to_string() }).collect();
    let long: Vec<(&str, char, bool)> = OPTIONS.iter().map(|&(c, name, takes)| (name, c, takes)).collect();
    let mut o = Options::default();
    let operands = super::getopt::getopt(args, &short, &long, false, |letter, value, _| {
        o.set(letter, value);
        Ok(!o.version)
    })?;
    o.operands = operands;
    Ok(o)
}

impl Options {
    fn set(&mut self, letter: char, value: String) {
        match letter {
            'c' => self.commands.push(value),
            'C' => self.init_commands.push(value),
            'f' => self.features = value,
            'h' => self.commands.push("__fish_print_help fish".into()),
            'i' => self.interactive = true,
            'l' => self.login = true,
            // (no-config is also private mode: the preamble's `[[ -o rcs ]]`)
            'N' => self.no_config = true,
            'n' => self.no_execute = true,
            'P' => self.private = true,
            'v' => self.version = true,
            'p' => self.unsupported.push("--profile"),
            '\u{1}' => self.unsupported.push("--print-rusage-self"),
            '\u{2}' => self.unsupported.push("--print-debug-categories"),
            '\u{3}' => self.unsupported.push("--profile-startup"),
            // debug categories: zshrs logs to its own file
            _ => {}
        }
    }
}

static ARGV: OnceLock<Vec<String>> = OnceLock::new();
static STARTUP: OnceLock<String> = OnceLock::new();
static COMMANDS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The rewritten argument list, once [`install`] has run.
pub fn argv() -> Option<Vec<String>> {
    ARGV.get().cloned()
}

/// Shell text for the end of the preamble: `--features` and `--private`.
pub fn startup() -> &'static str {
    STARTUP.get().map_or("", String::as_str)
}

/// The commands to run once the configuration has been read, before the
/// script or the last `-c`.
pub fn take_commands() -> Vec<String> {
    COMMANDS.lock().map(|mut c| std::mem::take(&mut *c)).unwrap_or_default()
}

/// Take over `args` when they are a fish command line: argv[0] is `fish`, or
/// the first argument is `--fish`. An option that ends the shell at once
/// (`--version`, `--no-execute`, a usage error) gives its exit status.
pub fn install(args: &[String]) -> Option<i32> {
    let name = args.first()?.rsplit('/').next()?.trim_start_matches('-');
    let flagged = args.get(1).is_some_and(|a| a == "--fish");
    if name != "fish" && !flagged {
        return None;
    }
    let mut given: Vec<String> = args[1 + usize::from(flagged)..].to_vec();
    // (the shell's own call to itself, when it was started as `fish`)
    if given.first().is_some_and(|a| a == "--fish-translate") {
        return None;
    }
    // `zshrs --fish -f` is the zsh spelling of `--no-config`; `fish -f` is `--features`
    if name != "fish" && given.first().is_some_and(|a| a == "-f") {
        given[0] = "-N".into();
    }
    let mut o = match parse(&given) {
        Ok(o) => o,
        // `zshrs --fish` also takes the shared zsh options (`-o NAME`, `--no-rcs`)
        Err(_) if name != "fish" && !given.iter().any(|a| a.starts_with("--interactive=")) => return None,
        Err(why) => {
            eprintln!("fish: {why}\n");
            return Some(1);
        }
    };
    if o.version {
        println!("fish, version {}", super::VERSION);
        return Some(0);
    }
    for option in &o.unsupported {
        eprintln!("fish: {option}: not supported by zshrs");
    }
    if o.no_execute {
        return Some(check_only(&o));
    }
    let mut argv = vec![args[0].clone(), "--fish".to_string()];
    for (on, flag) in [(o.no_config, "-f"), (o.login, "-l"), (o.interactive, "-i")] {
        if on {
            argv.push(flag.into());
        }
    }
    let last = o.commands.pop();
    let mut first = std::mem::take(&mut o.init_commands);
    first.append(&mut o.commands);
    if let Ok(mut c) = COMMANDS.lock() {
        *c = first;
    }
    if let Some(command) = last {
        argv.extend(["-c".to_string(), command]);
        // zsh takes the word after the command as `$0`; fish's are all `$argv`
        if !o.operands.is_empty() {
            argv.push(args[0].clone());
        }
    }
    argv.append(&mut o.operands);

    let mut text = String::new();
    if !o.features.is_empty() {
        text.push_str(&format!("__fish_features_apply '{}'\n", o.features.replace('\'', "'\\''")));
    }
    if o.private {
        text.push_str("typeset -ga __fish_virt_fish_private_mode=(1) __fish_virt_fish_history=('')\n");
    }
    let _ = STARTUP.set(text);
    let _ = ARGV.set(argv);
    None
}

/// `--no-execute`: report syntax errors, run nothing.
fn check_only(o: &Options) -> i32 {
    let mut status = 0;
    let mut check = |text: &str| {
        if let Err(msg) = super::translate(text) {
            eprintln!("{msg}");
            status = 127;
        }
    };
    if !o.commands.is_empty() {
        o.commands.iter().for_each(|c| check(c));
        return status;
    }
    let text = match o.operands.first() {
        Some(file) => std::fs::read(file),
        None => {
            let mut b = Vec::new();
            std::io::Read::read_to_end(&mut std::io::stdin(), &mut b).map(|_| b)
        }
    };
    match text {
        Ok(b) => {
            let text = String::from_utf8_lossy(&b);
            match o.operands.first() {
                Some(file) => {
                    super::with_source_name(file, || check(&text));
                    if status != 0 {
                        eprintln!("warning: Error while reading file {file}");
                    }
                }
                None => check(&text),
            }
        }
        Err(e) => {
            eprintln!("error: Error reading script file '{}':\n{e}", o.operands.first().map_or("", String::as_str));
            status = 127;
        }
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Options, String> {
        parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn options_follow_fish_getopt() {
        let o = p(&["-ilc", "echo a", "-Cinit", "--feat=x,no-y", "--no-config", "-c", "echo b", "arg", "-c"]).unwrap();
        assert!(o.interactive && o.login && o.no_config);
        assert_eq!(o.commands, ["echo a", "echo b"]);
        assert_eq!(o.init_commands, ["init"]);
        assert_eq!(o.features, "x,no-y");
        // the first operand ends the options
        assert_eq!(o.operands, ["arg", "-c"]);
        assert_eq!(p(&["-c", "x", "--", "-l"]).unwrap().operands, ["-l"]);
    }

    #[test]
    fn usage_errors_are_worded_as_fish_words_them() {
        assert_eq!(p(&["--interactive=value"]).unwrap_err(), "--interactive=value: option does not take an argument");
        assert_eq!(p(&["--wat"]).unwrap_err(), "--wat: unknown option");
        // `--no-` begins two names, `--pro` too
        assert_eq!(p(&["--no-"]).unwrap_err(), "--no-: unknown option");
        assert_eq!(p(&["-c"]).unwrap_err(), "-c: option requires an argument");
    }
}
