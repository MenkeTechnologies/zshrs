//! fish's `argparse` builtin (src/builtins/argparse.rs), with the option parser it relies on
//! (crates/wgetopt): what it does with unknown options depends on that parser's state.

use super::report;
use std::collections::{BTreeMap, HashMap};

/// A string as its characters, which is how fish indexes one.
type Chars = Vec<char>;

fn chars(s: &str) -> Chars {
    s.chars().collect()
}

fn text(c: &[char]) -> String {
    c.iter().collect()
}

#[derive(Clone, Copy, PartialEq, Default, Debug)]
enum ArgType {
    #[default]
    No,
    Required,
    Optional,
}

struct LongOption {
    name: Chars,
    arg_type: ArgType,
    /// The letter the option is reported as.
    val: char,
}

#[derive(Clone, Copy, PartialEq)]
enum Ordering {
    /// Options end at the first operand.
    RequireOrder,
    /// An operand is reported as [`NON_OPTION`].
    ReturnInOrder,
}

const NON_OPTION: char = '\x01';

/// `WGetopter`, for the two orderings `argparse` uses.
struct Getopter {
    argv: Vec<Chars>,
    short: Vec<(char, ArgType)>,
    long: Vec<LongOption>,
    ordering: Ordering,
    strict_long: bool,
    /// The argument of the option just reported, or the operand.
    arg: Option<Chars>,
    /// What is left of a group of short options.
    remaining: Chars,
    /// The next argument to look at.
    index: usize,
    /// The options taken so far, as they were given.
    seen: Vec<Chars>,
}

impl Getopter {
    /// (`argv[0]` is the command, which is skipped)
    fn new(argv: Vec<Chars>, short: Vec<(char, ArgType)>, long: Vec<LongOption>, ordering: Ordering) -> Self {
        Getopter { argv, short, long, ordering, strict_long: false, arg: None, remaining: Vec::new(), index: 1, seen: Vec::new() }
    }

    /// The next option, and whether it was given by a long name: `?` for an unknown one, `:`
    /// for a missing argument, `;` for one that takes none.
    fn next(&mut self) -> Option<(char, bool)> {
        self.arg = None;
        if self.remaining.is_empty() {
            let Some(arg) = self.argv.get(self.index).cloned() else { return None };
            if arg == ['-', '-'] {
                self.index += 1;
                return None;
            }
            if arg.first() != Some(&'-') || arg.len() == 1 {
                if self.ordering == Ordering::RequireOrder {
                    return None;
                }
                self.arg = Some(arg);
                self.index += 1;
                return Some((NON_OPTION, false));
            }
            let skip = if !self.long.is_empty() && arg.get(1) == Some(&'-') { 2 } else { 1 };
            self.remaining = arg[skip..].to_vec();
            self.seen.push(arg);
        }
        if let Some(arg) = self.argv.get(self.index).filter(|_| !self.long.is_empty()) {
            let dashes = arg.starts_with(&['-', '-']);
            let is_short = |c: Option<&char>| c.is_some_and(|c| self.short.iter().any(|(s, _)| s == c));
            if dashes || arg.first() == Some(&'-') && !self.strict_long && !is_short(arg.get(1)) {
                if let Some(found) = self.long_option(dashes) {
                    return Some(found);
                }
            }
        }
        Some((self.short_option(), false))
    }

    fn long_option(&mut self, dashes: bool) -> Option<(char, bool)> {
        let name_end = self.remaining.iter().position(|&c| c == '=').unwrap_or(self.remaining.len());
        let name = &self.remaining[..name_end];
        let exact = self.long.iter().find(|l| l.name == name);
        let mut close = self.long.iter().filter(|l| !self.strict_long && l.name.starts_with(name));
        let found = match (exact, close.next(), close.next()) {
            (Some(l), ..) | (None, Some(l), None) => l,
            (None, Some(_), Some(_)) => {
                self.remaining.clear();
                self.index += 1;
                return Some(('?', false));
            }
            (None, None, _) => {
                if dashes || !self.remaining.first().is_some_and(|c| self.short.iter().any(|(s, _)| s == c)) {
                    // (fish takes all but the first character of an unknown name for its argument)
                    self.arg = Some(self.remaining.get(1..).unwrap_or_default().to_vec());
                    self.remaining.clear();
                    self.index += 1;
                    return Some(('?', false));
                }
                return None;
            }
        };
        let (arg_type, val) = (found.arg_type, found.val);
        self.index += 1;
        if name_end < self.remaining.len() {
            if arg_type == ArgType::No {
                self.remaining.clear();
                return Some((';', false));
            }
            self.arg = Some(self.remaining[name_end + 1..].to_vec());
        } else if arg_type == ArgType::Required && !self.take_argument() {
            self.remaining.clear();
            return Some((':', false));
        }
        self.remaining.clear();
        Some((val, true))
    }

    fn short_option(&mut self) -> char {
        let c = if self.remaining.is_empty() { '\0' } else { self.remaining.remove(0) };
        if self.remaining.is_empty() {
            self.index += 1;
        }
        let Some(&(_, arg_type)) = self.short.iter().find(|(s, _)| *s == c && c != ':') else {
            if !self.remaining.is_empty() {
                self.index += 1;
            }
            return '?';
        };
        match arg_type {
            ArgType::No => return c,
            _ if !self.remaining.is_empty() => {
                self.arg = Some(std::mem::take(&mut self.remaining));
                self.index += 1;
            }
            ArgType::Optional => {}
            ArgType::Required => {
                if !self.take_argument() {
                    return ':';
                }
            }
        }
        c
    }

    /// Take the next word as the option's argument.
    fn take_argument(&mut self) -> bool {
        let Some(value) = self.argv.get(self.index).cloned() else { return false };
        self.seen.push(value.clone());
        self.arg = Some(value);
        self.index += 1;
        true
    }

    /// Take the option just matched out of `seen`, with an argument attached to it but not one
    /// that was a word of its own (`delete_flag`).
    fn delete_last(&mut self, is_long: bool) -> Chars {
        let separate = self.arg.is_some() && self.arg.as_ref() == self.seen.last();
        if separate {
            self.seen.pop();
        }
        let given = self.seen.pop().unwrap_or_default();
        if is_long {
            return given;
        }
        // `-<before><flag><after>`, `-<before><flag><value>` or `-<before><flag>`
        let after = self.remaining.clone();
        let value = if separate { Vec::new() } else { self.arg.clone().unwrap_or_default() };
        let before = given.len().saturating_sub(after.len() + value.len() + 2);
        if before == 0 && after.is_empty() {
            return given;
        }
        let mut with = vec!['-', given[before + 1]];
        with.extend(value);
        self.seen.push([&given[..=before], &after[..]].concat());
        with
    }

    /// The word last looked at.
    fn current(&self) -> Chars {
        self.argv.get(self.index - 1).cloned().unwrap_or_default()
    }
}

/// One `NAME` of the option list.
#[derive(Default, Clone)]
struct Spec {
    short: char,
    /// Is `short` a letter the user can give, not a stand-in for a long option's?
    short_valid: bool,
    long: Chars,
    validation: String,
    values: Vec<String>,
    delete: bool,
    arg_type: ArgType,
    accumulate: bool,
    seen: usize,
}

impl Spec {
    /// `a/abc`, as errors name an option.
    fn label(&self) -> String {
        let mut out = String::new();
        if self.short_valid {
            out.push(self.short);
        }
        if !self.long.is_empty() {
            if self.short_valid {
                out.push('/');
            }
            out.extend(&self.long);
        }
        out
    }
}

#[derive(PartialEq, Default, Clone, Copy)]
enum Unknown {
    #[default]
    Error,
    Ignore,
    Move,
}

struct Options {
    unknown: Unknown,
    unknown_arguments: ArgType,
    strict_long: bool,
    stop_nonopt: bool,
    min_args: usize,
    max_args: usize,
    implicit_int: Option<char>,
    name: String,
    exclusive: Vec<String>,
    specs: BTreeMap<char, Spec>,
    long_to_short: HashMap<Chars, char>,
}

/// An error: its status and its message, `None` when it has been reported.
type Failure = (i32, Option<String>);

fn fail<T>(status: i32, msg: String) -> Result<T, Failure> {
    Err((status, Some(msg)))
}

/// fish `fish_wcstol`.
fn integer(s: &str) -> Option<i64> {
    s.trim_start().parse().ok()
}

fn alphanumeric(c: char) -> bool {
    c.is_alphanumeric()
}

fn bad_spec(spec: &[char], c: char) -> String {
    format!("Invalid option spec '{}' at char '{c}'", text(spec))
}

impl Options {
    /// `=`, `=?`, `=+`, `=*`, `&` and `!COMMAND`, which end the spec `whole`.
    fn modifiers(&self, spec: &mut Spec, whole: &[char], mut s: &[char]) -> Result<(), String> {
        if let (true, Some(&c)) = (self.implicit_int == Some(spec.short), s.first().filter(|c| !"!&".contains(**c))) {
            return Err(format!("Implicit int short flag '{}' does not allow modifiers like '{c}'", spec.short));
        }
        if let ['=', rest @ ..] = s {
            let (arg_type, accumulate, rest) = match rest {
                ['?', r @ ..] => (ArgType::Optional, false, r),
                ['+', r @ ..] => (ArgType::Required, true, r),
                ['*', r @ ..] => (ArgType::Optional, true, r),
                r => (ArgType::Required, false, r),
            };
            (spec.arg_type, spec.accumulate, s) = (arg_type, accumulate, rest);
        }
        if let ['&', rest @ ..] = s {
            spec.delete = true;
            s = rest;
        }
        match s {
            ['!', command @ ..] => {
                if spec.arg_type == ArgType::No {
                    // (fish says so and goes on)
                    eprintln!("{}: {}", self.name, bad_spec(whole, '!'));
                }
                spec.validation = text(command);
            }
            [c, ..] => return Err(bad_spec(whole, *c)),
            [] => {}
        }
        if self.implicit_int == Some(spec.short) && spec.validation.is_empty() {
            spec.validation = "_validate_int".to_string();
        }
        if self.specs.contains_key(&spec.short) {
            return Err(format!("Short flag '{}' already defined", spec.short));
        }
        Ok(())
    }

    /// `parse_option_spec`. `counter` gives the long-only options their letters.
    fn add_spec(&mut self, whole: &[char], counter: &mut u32) -> Result<(), String> {
        let Some(&first) = whole.first() else {
            return Err("An option spec must have at least a short or a long flag".to_string());
        };
        if !alphanumeric(first) && first != '#' && !(first == '/' && whole.len() > 1) {
            return Err(format!("Short flag '{first}' invalid, must be alphanum or '#'"));
        }
        let mut spec = Spec { short: first, short_valid: true, accumulate: true, ..Spec::default() };
        let mut stand_in = || {
            *counter += 1;
            char::from_u32(*counter - 1).unwrap_or('\u{F8FF}')
        };
        let taken = |c: char| format!("Implicit int flag '{c}' already defined");
        let mut s = whole;
        if whole.len() > 1 {
            if first == '#' {
                let mut i = 1;
                if whole[1] != '-' {
                    i = 0;
                    spec.short = stand_in();
                }
                if let Some(c) = self.implicit_int {
                    return Err(taken(c));
                }
                self.implicit_int = Some(spec.short);
                spec.short_valid = false;
                s = &whole[i + 1..];
            } else {
                match whole[1] {
                    c @ ('-' | '/') => {
                        spec.short_valid = c == '/';
                        if whole.len() == 2 {
                            return Err(bad_spec(whole, c));
                        }
                        s = &whole[2..];
                    }
                    '#' => {
                        if let Some(c) = self.implicit_int {
                            return Err(taken(c));
                        }
                        self.implicit_int = Some(spec.short);
                        spec.arg_type = ArgType::Required;
                        spec.accumulate = false;
                        s = &whole[2..];
                    }
                    '!' | '?' | '=' | '&' => {
                        self.modifiers(&mut spec, whole, &whole[1..])?;
                        self.specs.insert(spec.short, spec);
                        return Ok(());
                    }
                    _ => {
                        spec.short_valid = false;
                        s = &whole[usize::from(first == '/')..];
                        spec.short = stand_in();
                    }
                }
            }
        }
        // (a letter alone is its own long name: `--a`)
        let len = s.iter().take_while(|&&c| c == '-' || c == '_' || alphanumeric(c)).count();
        if len > 0 {
            spec.long = s[..len].to_vec();
            if self.long_to_short.contains_key(&spec.long) {
                return Err(format!("Long flag '{}' already defined", text(&spec.long)));
            }
        }
        self.modifiers(&mut spec, whole, &s[len..])?;
        if !spec.long.is_empty() {
            self.long_to_short.insert(spec.long.clone(), spec.short);
        }
        self.specs.insert(spec.short, spec);
        Ok(())
    }

    /// The sets of `--exclusive` options, as their letters.
    fn exclusive_sets(&self) -> Result<Vec<Vec<char>>, Failure> {
        let mut sets = Vec::new();
        for raw in &self.exclusive {
            let flags: Vec<&str> = raw.split(',').collect();
            if flags.len() < 2 {
                return fail(1, format!("exclusive flag string '{raw}' is not valid"));
            }
            let mut set = Vec::new();
            for flag in flags {
                let name = chars(flag);
                match (&name[..], self.long_to_short.get(&name)) {
                    ([c], _) if self.specs.contains_key(c) => set.push(*c),
                    (_, Some(c)) => set.push(*c),
                    _ => return fail(1, format!("exclusive flag '{flag}' is not valid")),
                }
            }
            sets.push(set);
        }
        Ok(sets)
    }

    fn check_exclusive(&self, sets: &[Vec<char>]) -> Result<(), Failure> {
        for spec in self.specs.values().filter(|s| s.seen > 0) {
            for set in sets.iter().filter(|set| set.contains(&spec.short)) {
                let other = set.iter().filter(|c| **c != spec.short).filter_map(|c| self.specs.get(c)).find(|o| o.seen > 0);
                if let Some(other) = other {
                    let mut pair = [spec.label(), other.label()];
                    pair.sort();
                    return fail(2, format!("{} {}: options cannot be used together", pair[0], pair[1]));
                }
            }
        }
        Ok(())
    }

    /// Run the validation command of the option `c` on `value`; its status if it fails.
    fn validate(&self, c: char, is_long: bool, value: &str) -> Result<(), Failure> {
        let spec = &self.specs[&c];
        if spec.validation.is_empty() {
            return Ok(());
        }
        let flag = if is_long { text(&spec.long) } else { spec.short.to_string() };
        let status = super::complete::run_validation(&spec.validation, &[("_argparse_cmd", &self.name), ("_flag_name", &flag), ("_flag_value", value)]);
        if status == 0 { Ok(()) } else { Err((status, None)) }
    }

    /// `handle_flag`.
    fn take(&mut self, w: &mut Getopter, c: char, is_long: bool) -> Result<(), Failure> {
        if self.specs[&c].delete {
            w.delete_last(is_long);
        }
        let value = w.arg.as_deref().map(text);
        if let Some(v) = value.as_deref().filter(|_| self.specs[&c].arg_type != ArgType::No) {
            self.validate(c, is_long, v)?;
        }
        let Some(spec) = self.specs.get_mut(&c) else { return Ok(()) };
        spec.seen += 1;
        if spec.arg_type == ArgType::No {
            spec.values.push(if is_long { format!("--{}", text(&spec.long)) } else { format!("-{c}") });
        } else if spec.accumulate {
            spec.values.push(value.unwrap_or_default());
        } else {
            spec.values = value.into_iter().collect();
        }
        Ok(())
    }

    /// An option of no spec: the implicit integer, or what `--ignore-unknown` and
    /// `--move-unknown` say. `false` ends the parsing.
    fn unknown(&mut self, w: &mut Getopter, operands: &mut Vec<String>) -> Result<bool, Failure> {
        let given = w.current();
        let contents = &given[1.min(given.len())..];
        if let (Some(c), true) = (self.implicit_int, integer(&text(contents)).is_some()) {
            if self.specs[&c].delete {
                w.seen.pop();
            }
            self.validate(c, false, &text(contents))?;
            if let Some(spec) = self.specs.get_mut(&c) {
                spec.values = vec![text(contents)];
                spec.seen += 1;
            }
            w.remaining.clear();
            return Ok(true);
        }
        if self.unknown == Unknown::Error {
            return fail(2, format!("{}: unknown option", text(&given)));
        }
        let is_long = contents.first() == Some(&'-');
        if is_long {
            let rest = w.arg.take().unwrap_or_else(|| w.remaining.clone());
            w.arg = rest.iter().position(|&c| c == '=').map(|i| rest[i + 1..].to_vec());
            w.remaining.clear();
        }
        if self.unknown_arguments != ArgType::No && !w.remaining.is_empty() {
            w.arg = Some(std::mem::take(&mut w.remaining));
        }
        let mut separate = None;
        if self.unknown_arguments == ArgType::Required && w.arg.is_none() {
            let Some(value) = w.argv.get(w.index).cloned() else {
                return fail(2, format!("{}: option requires an argument", text(&given)));
            };
            w.index += 1;
            separate = Some(value);
        }
        if self.unknown_arguments == ArgType::No && is_long && contents.contains(&'=') {
            return fail(2, format!("{}: option does not take an argument", text(&given)));
        }
        if self.unknown == Unknown::Ignore {
            operands.push(text(&w.delete_last(is_long)));
            operands.extend(separate.as_deref().map(text));
        } else {
            w.seen.extend(separate);
        }
        // (the rest of a group is read on)
        if !w.remaining.is_empty() {
            w.index -= 1;
        }
        Ok(w.index != w.argv.len())
    }
}

/// `argparse`'s own options and the specs after them: `None` for `--help`, else the options and
/// the arguments to parse. An error is the name it goes under and its message.
fn parse_command(args: &[String]) -> Result<Option<(Options, Vec<String>)>, (i32, String, String)> {
    const CMD: &str = "argparse";
    use ArgType::{No, Required};
    let known: [(&str, char, ArgType); 10] = [
        ("stop-nonopt", 's', No),
        ("ignore-unknown", 'i', No),
        ("move-unknown", 'u', No),
        ("unknown-arguments", 'U', Required),
        ("name", 'n', Required),
        ("exclusive", 'x', Required),
        ("help", 'h', No),
        ("strict-longopts", 'S', No),
        ("min-args", 'N', Required),
        ("max-args", 'X', Required),
    ];
    let mut opts = Options {
        unknown: Unknown::Error,
        unknown_arguments: ArgType::Optional,
        strict_long: false,
        stop_nonopt: false,
        min_args: 0,
        max_args: usize::MAX,
        implicit_int: None,
        name: String::new(),
        exclusive: Vec::new(),
        specs: BTreeMap::new(),
        long_to_short: HashMap::new(),
    };
    let short = known.iter().map(|&(_, c, t)| (c, t)).collect();
    let long = known.iter().map(|&(n, val, arg_type)| LongOption { name: chars(n), arg_type, val }).collect();
    let argv: Vec<Chars> = args.iter().map(|a| chars(a)).collect();
    let mut w = Getopter::new(argv, short, long, Ordering::RequireOrder);
    let (mut help, mut unknown_arguments) = (false, false);
    let usage = |msg: String| Err((2, CMD.to_string(), msg));
    while let Some((c, _)) = w.next() {
        let value = w.arg.as_deref().map(text).unwrap_or_default();
        let given = text(&w.current());
        match c {
            'n' => opts.name = value,
            's' => opts.stop_nonopt = true,
            'i' | 'u' => {
                if opts.unknown != Unknown::Error {
                    return usage("--ignore-unknown --move-unknown: options cannot be used together".to_string());
                }
                opts.unknown = if c == 'i' { Unknown::Ignore } else { Unknown::Move };
            }
            'U' => {
                unknown_arguments = true;
                opts.unknown_arguments = match value.as_str() {
                    "optional" => ArgType::Optional,
                    "required" => Required,
                    "none" => No,
                    _ => return usage(format!("Invalid --unknown-arguments value '{value}'")),
                };
            }
            'S' => opts.strict_long = true,
            'x' => opts.exclusive.push(value),
            'h' => help = true,
            'N' | 'X' => {
                let Some(n) = integer(&value).and_then(|n| usize::try_from(n).ok()) else {
                    return usage(format!("Invalid --{}-args value '{value}'", if c == 'N' { "min" } else { "max" }));
                };
                *(if c == 'N' { &mut opts.min_args } else { &mut opts.max_args }) = n;
            }
            ':' => return usage(format!("{given}: option requires an argument")),
            ';' => return usage(format!("{given}: option does not take an argument")),
            _ => return usage(format!("{given}: unknown option")),
        }
    }
    if unknown_arguments && opts.unknown == Unknown::Error {
        opts.unknown = Unknown::Move;
    }
    if help {
        return Ok(None);
    }
    if w.current() == ['-', '-'] {
        w.index -= 1;
    }
    let missing = || (2, CMD.to_string(), "Missing -- separator".to_string());
    if w.index >= w.argv.len() {
        return Err(missing());
    }
    if opts.name.is_empty() {
        opts.name = report::current_function().unwrap_or_else(|| CMD.to_string());
    }
    let mut counter = 0xE000;
    loop {
        let Some(spec) = w.argv.get(w.index) else { return Err(missing()) };
        w.index += 1;
        if *spec == ['-', '-'] {
            return Ok(Some((opts, args[w.index..].to_vec())));
        }
        if let Err(msg) = opts.add_spec(spec, &mut counter) {
            return Err((1, opts.name, msg));
        }
    }
}

/// Parse `args` as the specs say: the operands and the options as given.
fn parse_arguments(opts: &mut Options, args: &[String]) -> Result<(Vec<String>, Vec<String>), Failure> {
    let sets = opts.exclusive_sets()?;
    let mut operands = Vec::new();
    let mut seen = Vec::new();
    if !args.is_empty() {
        let short = opts.specs.values().filter(|s| s.short_valid).map(|s| (s.short, s.arg_type)).collect();
        let long = opts
            .specs
            .values()
            .filter(|s| !s.long.is_empty())
            .map(|s| LongOption { name: s.long.clone(), arg_type: s.arg_type, val: s.short })
            .collect();
        let argv = std::iter::once(Vec::new()).chain(args.iter().map(|a| chars(a))).collect();
        let order = if opts.stop_nonopt { Ordering::RequireOrder } else { Ordering::ReturnInOrder };
        let mut w = Getopter::new(argv, short, long, order);
        w.strict_long = opts.strict_long;
        while let Some((c, is_long)) = w.next() {
            match c {
                ':' => return fail(2, format!("{}: option requires an argument", text(&w.current()))),
                ';' => return fail(2, format!("{}: option does not take an argument", text(&w.current()))),
                '?' => {
                    if !opts.unknown(&mut w, &mut operands)? {
                        break;
                    }
                }
                NON_OPTION => operands.push(text(&w.current())),
                _ => opts.take(&mut w, c, is_long)?,
            }
        }
        opts.check_exclusive(&sets)?;
        operands.extend(w.argv.get(w.index..).unwrap_or_default().iter().map(|a| text(a)));
        seen = w.seen.iter().map(|a| text(a)).collect();
    }
    let n = operands.len();
    if n < opts.min_args {
        return fail(1, format!("expected >= {} arguments; got {n}", opts.min_args));
    }
    if n > opts.max_args {
        return fail(1, format!("expected <= {} arguments; got {n}", opts.max_args));
    }
    Ok((operands, seen))
}

/// `__fish_argparse ARG…`: `argparse`. What it sets in its caller, the emitted text does: the
/// variables are named in `__fish_argflags` and hold their values already; the operands are in
/// `__fish_argv`, the options as given in `__fish_argv_opts`.
pub fn run(args: &[String]) -> i32 {
    use crate::ported::params::setaparam;
    let (mut opts, rest) = match parse_command(args) {
        Ok(Some(parsed)) => parsed,
        Ok(None) => {
            let _ = crate::ported::exec::execute_script_zsh_pipeline("__fish_print_help argparse");
            for list in ["__fish_argv", "__fish_argv_opts", "__fish_argflags"] {
                setaparam(list, Vec::new());
            }
            return HELP;
        }
        Err((status, name, msg)) => {
            report::usage_of("argparse", &name, &msg);
            return status;
        }
    };
    match parse_arguments(&mut opts, &rest) {
        Ok((operands, seen)) => {
            let mut names = vec!["argv_opts".to_string()];
            for spec in opts.specs.values().filter(|s| s.seen > 0) {
                let short = spec.short_valid.then(|| spec.short.to_string());
                let long: String = spec.long.iter().map(|&c| if alphanumeric(c) { c } else { '_' }).collect();
                for name in short.into_iter().chain((!long.is_empty()).then_some(long)) {
                    let name = format!("_flag_{name}");
                    if !names.contains(&name) {
                        setaparam(&name, spec.values.clone());
                        names.push(name);
                    }
                }
            }
            setaparam("__fish_argflags", names);
            setaparam("__fish_argv", operands);
            setaparam("__fish_argv_opts", seen);
            0
        }
        Err((status, msg)) => {
            if let Some(msg) = msg {
                eprintln!("{}: {msg}", opts.name);
            }
            status
        }
    }
}

/// `argparse --help` succeeds and sets nothing: a status of its own tells the emitted text.
const HELP: i32 = 250;

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> (Vec<String>, Vec<String>, Vec<(String, Vec<String>)>) {
        let args: Vec<String> = std::iter::once("argparse").chain(args.iter().copied()).map(str::to_string).collect();
        let (mut opts, rest) = parse_command(&args).ok().flatten().expect("specs");
        let (operands, seen) = parse_arguments(&mut opts, &rest).unwrap_or_else(|(s, m)| panic!("{s} {m:?}"));
        let values = opts.specs.values().filter(|s| s.seen > 0).map(|s| (s.label(), s.values.clone())).collect();
        (operands, seen, values)
    }

    /// An unknown option inside a group leaves the known ones around it (fish's `delete_flag`).
    #[test]
    fn unknown_options_split_groups() {
        let (operands, seen, values) = parsed(&["--unknown-arguments=none", "-i", "a", "b", "--", "-axb", "--foo", "c"]);
        assert_eq!(operands, ["-x", "--foo", "c"]);
        assert_eq!(seen, ["-ab"]);
        assert_eq!(values, [("a/a".into(), vec!["-a".to_string()]), ("b/b".into(), vec!["-b".to_string()])]);
    }

    /// `=` keeps the last value, `=+` all of them, `=*` an empty one for a bare option.
    #[test]
    fn values_accumulate_as_the_spec_says() {
        let (_, _, values) = parsed(&["o/one=", "m/many=+", "s/some=*", "--", "-o1", "--on", "2", "-m", "1", "--many=2", "-s", "-s3"]);
        let got: Vec<String> = values.iter().map(|(n, v)| format!("{n}={}", v.join(","))).collect();
        assert_eq!(got, ["m/many=1,2", "o/one=2", "s/some=,3"]);
    }
}
