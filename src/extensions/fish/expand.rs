//! The parts of fish's word expansion that need values: indices (`$x[2..3]`), names held
//! in variables (`$$x`), and `case` patterns.
//!
//! !!! RUST-ONLY: zsh has no counterpart. The spec is fish's `parse_slice` and
//! `expand_variables` (src/expand.rs), and `wildcard_match` (src/wildcard.rs).

use crate::ported::params::{getaparam, getsparam, setaparam, setsparam};

/// Ends the index words of `__fish_index`, ahead of the list's values.
pub const VALUES: &str = "\x1d";

/// The 1-based elements an index selects in a list of `size`, or where in `text` it cannot
/// be read and why (`parse_slice`).
pub fn parse_slice(text: &str, size: usize) -> Result<Vec<usize>, (usize, &'static str)> {
    let c: Vec<char> = text.chars().collect();
    let size = i64::try_from(size).unwrap_or(i64::MAX);
    let mut out = Vec::new();
    let mut pos = 0;
    let blank = |pos: &mut usize| {
        while c.get(*pos).is_some_and(|c| c.is_whitespace()) {
            *pos += 1;
        }
    };
    let dots = |pos: usize| c.get(pos) == Some(&'.') && c.get(pos + 1) == Some(&'.');
    let number = |pos: &mut usize| {
        let start = *pos;
        let sign = usize::from(matches!(c.get(start), Some('-' | '+')));
        let digits = c[(start + sign).min(c.len())..].iter().take_while(|c| c.is_ascii_digit()).count();
        let end = start + sign + digits;
        let n = c[start..end.min(c.len())].iter().collect::<String>().parse::<i32>();
        match n {
            Ok(0) => Err((start, "array indices start at 1, not 0.")),
            Ok(n) => {
                *pos = end;
                Ok(i64::from(n))
            }
            Err(_) => Err((start, "Invalid index value")),
        }
    };
    loop {
        blank(&mut pos);
        if pos >= c.len() {
            return Ok(out);
        }
        let from = if out.is_empty() && dots(pos) {
            1
        } else {
            let n = number(&mut pos)?;
            blank(&mut pos);
            n
        };
        let mut i1 = if from > -1 { from } else { size + from + 1 };
        let mut push = |i: i64| out.extend(usize::try_from(i).ok());
        if !dots(pos) {
            push(i1);
            continue;
        }
        pos += 2;
        blank(&mut pos);
        let to = if pos >= c.len() {
            -1
        } else {
            let n = number(&mut pos)?;
            blank(&mut pos);
            n
        };
        let mut i2 = if to > -1 { to } else { size + to + 1 };
        // `17..18` of a shorter list is nothing
        if i1 > size && i2 > size {
            continue;
        }
        let mut step = if i2 < i1 { -1 } else { 1 };
        if (to > -1) != (from > -1) {
            // one end counted from the back fixes the direction: `[5..-1]` never reverses
            step = if to > -1 { -1 } else { 1 };
        } else {
            i1 = i1.min(size);
            i2 = i2.min(size);
        }
        while i1 * step <= i2 * step {
            push(i1);
            i1 += step;
        }
    }
}

/// `$?` as it is, for the helpers that run while words are put together.
fn kept_status() -> i32 {
    crate::ported::builtin::LASTVAL.load(std::sync::atomic::Ordering::Relaxed)
}

/// `__fish_index DEST LINE COL TEXT INDEX… ␝ VALUE…`: the elements the indices select, in the
/// array DEST. A bad index is reported at LINE and COL and stops the command
/// (`Emitter::capture`'s `__fish_xe`).
fn index(argv: &[String]) -> i32 {
    // (an expansion that failed stops the ones after it)
    if getsparam("__fish_xe").is_some_and(|e| !matches!(e.as_str(), "" | "0")) {
        return kept_status();
    }
    let end = argv.iter().position(|a| a == VALUES).unwrap_or(argv.len());
    let values = &argv[(end + 1).min(argv.len())..];
    let mut out = Vec::new();
    for spec in &argv[5.min(end)..end] {
        match parse_slice(spec, values.len()) {
            Ok(ix) => out.extend(ix.into_iter().filter_map(|i| values.get(i.checked_sub(1)?).cloned())),
            Err((at, msg)) => {
                let num = |i: usize| argv[i].parse::<usize>().unwrap_or(0);
                super::report::located(msg, num(2), num(3) + at + 1, 0, &argv[4]);
                setsparam("__fish_xe", "121");
                setsparam("__fish_xa", "reported");
                out.clear();
                break;
            }
        }
    }
    setaparam(&argv[1], out);
    kept_status()
}

/// `$assoc[key]`, when it is set and not empty.
fn element(assoc: &str, key: &str) -> Option<String> {
    super::report::element(assoc, key).filter(|v| !v.is_empty())
}

/// `__fish_deref [-q] DEST NAME…`: the values of the fish variables called NAME, in the array
/// DEST. A local in view comes first (emit.rs `dynamic_names`). With `-q` the one NAME is
/// quoted text that starts with a name, and what follows the name is joined to the values.
fn deref(argv: &[String]) -> i32 {
    if argv[1] == "-q" {
        let text = argv.get(3).map(String::as_str).unwrap_or("");
        let end = text.find(|c: char| !super::highlight::valid_var_name_char(c)).unwrap_or(text.len());
        let mut out = named_values(&text[..end]);
        if end < text.len() {
            out = vec![format!("{}{}", out.join(" "), &text[end..])];
        }
        setaparam(&argv[2], out);
        return kept_status();
    }
    let out = argv[2..].iter().flat_map(|name| named_values(name)).collect();
    setaparam(&argv[1], out);
    kept_status()
}

/// The values of the fish variable called `name`.
fn named_values(name: &str) -> Vec<String> {
    if name.is_empty() {
        return Vec::new();
    }
    let tied = format!("__fx_{name}");
    let z = element("__fish_lm", name)
        .or_else(|| getaparam(&tied).map(|_| tied))
        .or_else(|| element("__fish_zmap", name))
        .unwrap_or_else(|| super::emit::zname(name));
    getaparam(&z).unwrap_or_else(|| getsparam(&z).into_iter().collect())
}

/// Does `text` match a `case` pattern, where `*` stands for any text and `\*` for itself?
fn case_matches(pattern: &[char], text: &[char]) -> bool {
    match pattern {
        [] => text.is_empty(),
        ['*', rest @ ..] => (0..=text.len()).any(|n| case_matches(rest, &text[n..])),
        ['\\', '*', rest @ ..] => text.first() == Some(&'*') && case_matches(rest, &text[1..]),
        ['\\', '\\', rest @ ..] => text.starts_with(&['\\', '\\']) && case_matches(rest, &text[2..]),
        [c, rest @ ..] => text.first() == Some(c) && case_matches(rest, &text[1..]),
    }
}

/// `__fish_case VALUE PATTERN…`: does one of the patterns match?
fn case(argv: &[String]) -> i32 {
    let text: Vec<char> = argv.get(1).map(|t| t.chars().collect()).unwrap_or_default();
    let hit = argv.iter().skip(2).any(|p| case_matches(&p.chars().collect::<Vec<_>>(), &text));
    i32::from(!hit)
}

/// The status `return N` or `exit N` leaves: above 255 it is 255, and a negative one
/// counts down from 256, which `exit` does only down to -255.
fn status_of(n: i32, exit: bool) -> u32 {
    let rest = n.unsigned_abs() % 256;
    match n {
        0.. => n.min(255) as u32,
        _ if rest == 0 => 255,
        ..=-256 if exit => rest,
        _ => 256 - rest,
    }
}

/// `__fish_retarg return|exit ARG…`: the status the arguments ask for, in `__fish_rv`, or
/// fish's usage error and 2 (`parse_return_value`, src/builtins/return.rs).
fn return_argument(argv: &[String]) -> i32 {
    let status = kept_status();
    let name = argv.get(1).cloned().unwrap_or_default();
    let args: Vec<&String> = argv.iter().skip(2).filter(|a| *a != "--").collect();
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        setsparam("__fish_rv", "help");
        return 0;
    }
    let error = match args.as_slice() {
        [] => {
            setsparam("__fish_rv", &status.to_string());
            return 0;
        }
        [one] => match one.trim().parse::<i32>() {
            Ok(n) => {
                if name == "exit" && n < 0 {
                    eprintln!("warning: builtin exit returned invalid exit code {n}");
                }
                setsparam("__fish_rv", &status_of(n, name == "exit").to_string());
                return 0;
            }
            // (fish names the first argument, a `--` included)
            Err(_) => format!("{}: invalid integer", argv[2]),
        },
        _ => "too many arguments".to_string(),
    };
    super::report::usage(&name, &error);
    2
}

/// `__fish_alias_src ARG…`: what `alias` is to do, for the preamble's `__fish_alias`: `help`,
/// `list` or `define` in `__fish_al`, with the name, body, source and `--save` after it.
fn alias(argv: &[String]) -> i32 {
    use super::setcmd::{alias_source, Alias};
    let result = match alias_source(&argv[1..]) {
        Ok(Alias::Help) => vec!["help".to_string()],
        Ok(Alias::List) => vec!["list".to_string()],
        Ok(Alias::Define(name, body, source, save)) => vec!["define".to_string(), name, body, source, u8::from(save).to_string()],
        Err(msg) => {
            eprintln!("alias: {msg}");
            return if msg.ends_with("unknown option") { 2 } else { 1 };
        }
    };
    setaparam("__fish_al", result);
    0
}

/// `__fish_show_value VALUE`: a value as `set --show` writes it (`escape_string` with
/// NO_PRINTABLES and NO_QUOTED): only backslashes and control characters are escaped.
fn show_value(argv: &[String]) -> i32 {
    let mut out = String::new();
    for c in argv.get(1).map(String::as_str).unwrap_or("").chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\x08' => out.push_str("\\b"),
            '\x1b' => out.push_str("\\e"),
            '\x01'..='\x1a' => out.push_str(&format!("\\c{}", char::from(b'a' + c as u8 - 1))),
            c if c.is_ascii_control() => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    setsparam("__fish_shown", &out);
    kept_status()
}

/// Register the commands the translated text calls.
pub fn register_all() {
    crate::native_cmds::register("__fish_index", |argv| index(argv));
    crate::native_cmds::register("__fish_deref", |argv| deref(argv));
    crate::native_cmds::register("__fish_case", |argv| case(argv));
    crate::native_cmds::register("__fish_alias_src", |argv| alias(argv));
    crate::native_cmds::register("__fish_show_value", |argv| show_value(argv));
    crate::native_cmds::register("__fish_retarg", |argv| return_argument(argv));
}

#[cfg(test)]
mod tests {
    use super::{case_matches, parse_slice, status_of};

    #[test]
    fn statuses_outside_a_byte_become_what_fish_makes_of_them() {
        for (n, ret, exit) in [(0, 0, 0), (255, 255, 255), (256, 255, 255), (300, 255, 255), (-1, 255, 255), (-255, 1, 1), (-256, 255, 255), (-257, 255, 1), (-300, 212, 44), (-1000, 24, 232), (i32::MIN, 255, 255)] {
            assert_eq!((status_of(n, false), status_of(n, true)), (ret, exit), "{n}");
        }
    }

    #[test]
    fn ranges_clamp_and_reverse_as_fish_does() {
        assert_eq!(parse_slice("1 3", 3), Ok(vec![1, 3]));
        assert_eq!(parse_slice("2..", 4), Ok(vec![2, 3, 4]));
        assert_eq!(parse_slice(" .. 2", 4), Ok(vec![1, 2]));
        assert_eq!(parse_slice("3..1", 4), Ok(vec![3, 2, 1]));
        assert_eq!(parse_slice("2..9", 4), Ok(vec![2, 3, 4]));
        assert_eq!(parse_slice("5..9", 4), Ok(vec![]));
        assert_eq!(parse_slice("5..-1", 3), Ok(vec![]));
        assert_eq!(parse_slice("-1..1", 3), Ok(vec![3, 2, 1]));
    }

    #[test]
    fn a_bad_index_says_where() {
        assert_eq!(parse_slice("1 0", 3), Err((2, "array indices start at 1, not 0.")));
        assert_eq!(parse_slice("00", 3), Err((0, "array indices start at 1, not 0.")));
        assert_eq!(parse_slice("1..2..", 3), Err((4, "Invalid index value")));
        assert_eq!(parse_slice("..1..2", 3), Err((3, "Invalid index value")));
        assert_eq!(parse_slice("a", 3), Err((0, "Invalid index value")));
    }

    #[test]
    fn only_a_star_is_special_in_a_case() {
        let m = |p: &str, t: &str| case_matches(&p.chars().collect::<Vec<_>>(), &t.chars().collect::<Vec<_>>());
        assert!(m("*ee*", "green") && m("*", "") && m("a?c", "a?c") && m("a\\*", "a*"));
        assert!(!m("a?c", "abc") && !m("a\\*", "ab") && !m("", "a"));
    }
}
