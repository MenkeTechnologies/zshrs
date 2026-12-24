//! fish's `read`: its options, what it takes from its input and how it splits that
//! (src/builtins/read.rs). The translated text assigns the values (`Emitter::read_cmd`).

use super::getopt::getopt;
use crate::ported::params::{setaparam, setsparam};

const SHORT: &str = "ac:d:fghLln:p:sStuxzP:UR:";
const LONG: &[(&str, char, bool)] = &[
    ("array", 'a', false),
    ("command", 'c', true),
    ("delimiter", 'd', true),
    ("export", 'x', false),
    ("function", 'f', false),
    ("global", 'g', false),
    ("help", 'h', false),
    ("line", 'L', false),
    ("list", 'a', false),
    ("local", 'l', false),
    ("nchars", 'n', true),
    ("null", 'z', false),
    ("prompt", 'p', true),
    ("prompt-str", 'P', true),
    ("right-prompt", 'R', true),
    ("shell", 'S', false),
    ("silent", 's', false),
    ("tokenize", 't', false),
    ("tokenize-raw", '\x01', false),
    ("unexport", 'u', false),
    ("universal", 'U', false),
];

/// `READ_BYTE_LIMIT`, past which `read` gives up with status 122.
const LIMIT: usize = 100 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Options {
    help: bool,
    array: bool,
    line: bool,
    null: bool,
    pub(super) silent: bool,
    /// `--tokenize`, or `--tokenize-raw` (true).
    tokens: Option<bool>,
    delimiter: Option<String>,
    nchars: usize,
    prompt: Option<String>,
    prompt_str: Option<String>,
    export: Option<bool>,
    /// The scope options (`l f g U`) and `x` or `u`, for `set`.
    pub(super) scope: String,
}

/// An error, and whether fish adds the place and the help hint to it.
type Refusal = (String, bool);

/// The options and the names of `args`.
pub(super) fn options(args: &[String]) -> Result<(Options, Vec<String>), Refusal> {
    let mut o = Options::default();
    let names = getopt(args, SHORT, LONG, true, |c, value, _| {
        match c {
            'h' => o.help = true,
            'a' => o.array = true,
            'L' => o.line = true,
            'z' => o.null = true,
            's' => o.silent = true,
            'd' => o.delimiter = Some(value),
            'p' => o.prompt = Some(value),
            'P' => o.prompt_str = Some(value),
            'n' => {
                o.nchars = match value.trim().parse::<i128>() {
                    Ok(n) if (0..=i128::from(i32::MAX)).contains(&n) => n as usize,
                    Ok(n) if n > i128::from(i32::MAX) => return Err(format!("Argument '{value}' is out of range")),
                    _ => return Err(format!("{value}: invalid integer")),
                }
            }
            't' | '\x01' => {
                let raw = c == '\x01';
                if o.tokens.is_some_and(|t| t != raw) {
                    let (first, second) = if raw { ("--tokenize", "--tokenize-raw") } else { ("--tokenize-raw", "--tokenize") };
                    return Err(format!("invalid option combination, {first} and {second} are mutually exclusive"));
                }
                o.tokens = Some(raw);
            }
            'x' | 'u' => {
                if o.export.is_some_and(|x| x != (c == 'x')) {
                    return Err("cannot both export and unexport".to_string());
                }
                o.export = Some(c == 'x');
                if !o.scope.contains(c) {
                    o.scope.push(c);
                }
            }
            'l' | 'f' | 'g' | 'U' if !o.scope.contains(c) => o.scope.push(c),
            _ => {}
        }
        Ok(true)
    })
    .map_err(|msg| (msg, true))?;
    Ok((o, names))
}

/// `validate_read_args`.
fn validate(o: &Options, names: &[String]) -> Result<(), Refusal> {
    let together = |a: &str, b: &str| format!("Options {a} and {b} cannot be used together");
    let exclusive = |a: &str| {
        let b = if o.tokens == Some(true) { "--tokenize-raw" } else { "--tokenize" };
        format!("{a} {b}: options cannot be used together")
    };
    if o.prompt.is_some() && o.prompt_str.is_some() {
        return Err((together("-p", "-P"), true));
    }
    if o.delimiter.is_some() && o.line {
        return Err((together("--delimiter", "--line"), false));
    }
    if o.line && o.null {
        return Err((together("-z", "--line"), false));
    }
    if o.scope.chars().filter(|c| "lfgU".contains(*c)).count() > 1 {
        return Err(("scope can be only one of: universal function global local".to_string(), true));
    }
    if o.array && names.len() != 1 {
        return Err((format!("expected 1 arguments; got {}", names.len()), false));
    }
    if o.tokens.is_some() && o.delimiter.is_some() {
        return Err((exclusive("--delimiter"), false));
    }
    if o.tokens.is_some() && o.line {
        return Err((exclusive("--line"), false));
    }
    for name in names {
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return Err((format!("{name}: invalid variable name. See `help language#shell-variable-and-function-names`"), true));
        }
        if super::emit::READ_ONLY.contains(&name.as_str()) {
            return Err((format!("{name}: cannot overwrite read-only variable"), true));
        }
    }
    Ok(())
}

/// One byte or more from standard input; 0 at its end or on an error.
fn read_some(buf: &mut [u8]) -> usize {
    loop {
        // SAFETY: `buf` is valid for its length
        let n = unsafe { libc::read(0, buf.as_mut_ptr().cast(), buf.len()) };
        if n >= 0 {
            return n as usize;
        }
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted || crate::ported::utils::errflag.load(std::sync::atomic::Ordering::Relaxed) != 0 {
            return 0;
        }
    }
}

/// One record of standard input, up to `end` (or `nchars` characters). Nothing after it is
/// consumed: a seekable input is read in chunks and moved back, another byte by byte.
/// The error is the status.
fn record(end: u8, nchars: usize) -> Result<Vec<u8>, i32> {
    // SAFETY: only asks where the descriptor is
    let seekable = nchars == 0 && unsafe { libc::lseek(0, 0, libc::SEEK_CUR) } >= 0;
    let mut chunk = vec![0u8; if seekable { 4096 } else { 1 }];
    let mut out = Vec::new();
    let (mut chars, mut pending) = (0, Vec::new());
    loop {
        let n = read_some(&mut chunk);
        if n == 0 {
            return if out.is_empty() { Err(1) } else { Ok(out) };
        }
        let taken = chunk[..n].iter().position(|b| *b == end);
        out.extend_from_slice(&chunk[..taken.unwrap_or(n)]);
        if let Some(at) = taken {
            if at + 1 < n {
                // SAFETY: as above; the input was found to be seekable
                unsafe { libc::lseek(0, at as libc::off_t + 1 - n as libc::off_t, libc::SEEK_CUR) };
            }
            return Ok(out);
        }
        if out.len() > LIMIT {
            return Err(122);
        }
        if nchars > 0 {
            pending.extend_from_slice(&chunk[..n]);
            let whole = match std::str::from_utf8(&pending) {
                Ok(_) => true,
                Err(e) => e.error_len().is_some(),
            };
            if whole {
                pending.clear();
                chars += 1;
                if chars == nchars {
                    return Ok(out);
                }
            }
        }
    }
}

/// `split_string_tok`: the words of `text` between runs of `seps`, at most `max`, the last
/// of which is the rest of the text after one separator.
fn split_tokens(text: &str, seps: &str, max: usize) -> Vec<String> {
    let s: Vec<char> = text.chars().collect();
    let sep = |c: &char| seps.contains(*c);
    let (mut out, mut at) = (Vec::new(), 0);
    while at < s.len() && out.len() + 1 < max {
        at += s[at..].iter().take_while(|c| sep(c)).count();
        if at == s.len() {
            break;
        }
        let end = s[at..].iter().position(sep).map_or(s.len(), |n| at + n);
        out.push(s[at..end].iter().collect());
        at = end + 1;
    }
    if at < s.len() {
        out.push(s[at..].iter().collect());
    }
    out
}

/// The values the variables get from `text`, `vars` of them (one list with `--list`); fewer
/// when the rest are to be empty lists.
fn values(o: &Options, text: &str, vars: usize, ifs: &str) -> Vec<Vec<String>> {
    let each = |v: Vec<String>| if o.array { vec![v] } else { v.into_iter().map(|x| vec![x]).collect() };
    if let Some(raw) = o.tokens {
        let s: Vec<char> = text.chars().collect();
        let tokens = super::complete::token_spans(&s);
        let word = |&(a, b): &(usize, usize)| {
            let whole: String = s[a..b].iter().collect();
            if raw { whole } else { super::builtins::unescape(&whole, "script").unwrap_or(whole) }
        };
        if o.array {
            return vec![tokens.iter().map(word).collect()];
        }
        let mut out: Vec<Vec<String>> = tokens.iter().take(vars - 1).map(|t| vec![word(t)]).collect();
        out.extend(tokens.get(vars - 1).map(|&(a, _)| vec![s[a..].iter().collect()]));
        return out;
    }
    let delimiter = o.delimiter.as_deref().unwrap_or(ifs);
    if delimiter.is_empty() {
        let max = if o.array { usize::MAX } else { vars };
        let mut chars = text.char_indices();
        let mut out = Vec::new();
        while let Some((at, c)) = chars.next() {
            if out.len() + 1 == max {
                out.push(text[at..].to_string());
                break;
            }
            out.push(c.to_string());
        }
        return each(out);
    }
    if o.delimiter.is_some() {
        return each(if o.array { text.split(delimiter).map(str::to_string).collect() } else { text.splitn(vars, delimiter).map(str::to_string).collect() });
    }
    if o.array {
        return vec![split_tokens(text, delimiter, usize::MAX)];
    }
    let mut out = split_tokens(text, delimiter, vars);
    out.resize(vars, String::new());
    each(out)
}

/// `__fish_readn IFS ARG…`: `read ARG…`, but for the assignments. `__fish_rdo` says whether
/// to make them, `__fish_rdn` has the names, `__fish_rds` the scope options for `set` and
/// `__fish_rd1` … the values. On a terminal it asks for a line first: status 200, with the
/// prompt in `__fish_rdp`, `__fish_rdc` characters (0 for a line), and `__fish_rdh` when
/// they are not to be shown; the line is then in `__fish_rdl`.
pub fn run(argv: &[String]) -> i32 {
    setsparam("__fish_rdo", "0");
    let ifs = argv.get(1).map_or("", String::as_str);
    let args = argv.get(2..).unwrap_or_default();
    let parsed = options(args).and_then(|(o, names)| if o.help { Ok((o, names)) } else { validate(&o, &names).map(|()| (o, names)) });
    let (mut o, names) = match parsed {
        Ok(p) => p,
        Err((msg, true)) => {
            super::report::usage("read", &msg);
            return 2;
        }
        Err((msg, false)) => {
            eprintln!("read: {msg}");
            return 2;
        }
    };
    if o.help {
        let _ = crate::ported::exec::execute_script_zsh_pipeline("__fish_print_help read");
        return 0;
    }
    // SAFETY: both only look at the descriptor
    let (open, tty) = unsafe { (libc::fcntl(0, libc::F_GETFD) >= 0, libc::isatty(0) == 1) };
    if !open {
        eprintln!("read: stdin is closed");
        return 1;
    }
    if o.line {
        o.delimiter = Some("\n".to_string());
    }
    let mut typed = if tty && !o.null { crate::ported::params::getsparam("__fish_rdl") } else { None };
    if tty && !o.null && typed.is_none() {
        let prompt = match (&o.prompt_str, &o.prompt) {
            (Some(text), _) => text.clone(),
            (_, Some(command)) => {
                setsparam("__fish_rdq", command);
                String::new()
            }
            _ => "\x1b[32mread\x1b[m> ".to_string(),
        };
        setsparam("__fish_rdp", &prompt);
        setsparam("__fish_rdc", &o.nchars.to_string());
        setsparam("__fish_rdh", if o.silent { "1" } else { "" });
        return 200;
    }
    let mut got: Vec<Vec<String>> = Vec::new();
    let mut status = 0;
    loop {
        let text = match typed.take() {
            Some(line) => line,
            None => match record(if o.null { 0 } else { b'\n' }, o.nchars) {
                Ok(bytes) => crate::script_bytes::decode_script_bytes(&bytes),
                Err(s) => {
                    status = s;
                    break;
                }
            },
        };
        if names.is_empty() {
            use std::io::Write;
            let _ = std::io::stdout().write_all(text.as_bytes());
            let _ = std::io::stdout().flush();
            return 0;
        }
        // (with `--line` one variable is filled at a time: a line has no newline in it)
        got.extend(values(&o, &text, names.len() - got.len(), ifs));
        if !o.line || o.array || got.len() >= names.len() {
            break;
        }
    }
    got.resize(names.len(), Vec::new());
    for (n, list) in got.into_iter().enumerate() {
        setaparam(&format!("__fish_rd{}", n + 1), list);
    }
    setaparam("__fish_rdn", names);
    setsparam("__fish_rds", &o.scope);
    setsparam("__fish_rdo", "1");
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn the_last_variable_gets_the_rest_after_one_separator() {
        assert_eq!(split_tokens("a  b   c", " ", 2), ["a", " b   c"]);
        assert_eq!(split_tokens("  a b  ", " ", 1), ["  a b  "]);
        assert_eq!(split_tokens("  a b  ", " ", usize::MAX), ["a", "b"]);
        assert_eq!(split_tokens("   ", " ", 3), [""; 0]);
    }

    #[test]
    fn variables_without_a_field_differ_by_how_the_line_is_split() {
        let of = |line: &str, text: &str, vars| values(&options(&args(line)).ok().unwrap().0, text, vars, " \t\n");
        // (split by IFS they are one empty string, by a delimiter an empty list)
        assert_eq!(of("", "a", 2), [vec!["a".to_string()], vec![String::new()]]);
        assert_eq!(of("-d ,", "a", 2), [vec!["a".to_string()]]);
        assert_eq!(of("-t", "a \"b c\" x\"y z", 3), [vec!["a".to_string()], vec!["b c".into()], vec!["x\"y z".into()]]);
    }

    #[test]
    fn combinations_fish_refuses() {
        let why = |line: &str| {
            let (o, names) = options(&args(line)).map_err(|e| e.0)?;
            validate(&o, &names).map_err(|e| e.0)
        };
        assert_eq!(why("-lg x").unwrap_err(), "scope can be only one of: universal function global local");
        assert_eq!(why("-a x y").unwrap_err(), "expected 1 arguments; got 2");
        assert_eq!(why("-t -d : x").unwrap_err(), "--delimiter --tokenize: options cannot be used together");
        assert_eq!(why("-xu x").unwrap_err(), "cannot both export and unexport");
        assert_eq!(why("PWD").unwrap_err(), "PWD: cannot overwrite read-only variable");
        assert_eq!(why("-lx --nchars=3 1x y"), Ok(()));
    }
}
