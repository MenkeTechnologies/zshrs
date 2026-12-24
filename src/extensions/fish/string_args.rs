//! The options of each `string` subcommand and the values they accept (fish's
//! src/builtins/string/*.rs), and PCRE2's words for a pattern that does not compile.

use super::getopt::getopt;

type Long = (&'static str, char, bool);

const QUIET: Long = ("quiet", 'q', false);

/// The short and long options of a subcommand; `None` for a name that is none.
fn spec(sub: &str) -> Option<(&'static str, Vec<Long>)> {
    Some(match sub {
        "collect" => ("Na", vec![("allow-empty", 'a', false), ("no-trim-newlines", 'N', false)]),
        "escape" | "unescape" => ("n", vec![("no-quoted", 'n', false), ("style", 's', true)]),
        "join" | "join0" => ("qn", vec![QUIET, ("no-empty", 'n', false)]),
        "length" => ("qV", vec![QUIET, ("visible", 'V', false)]),
        "lower" | "upper" => ("q", vec![QUIET]),
        "match" => (
            "aegivqrnm:",
            vec![
                ("all", 'a', false),
                ("entire", 'e', false),
                ("groups-only", 'g', false),
                ("ignore-case", 'i', false),
                ("invert", 'v', false),
                QUIET,
                ("regex", 'r', false),
                ("index", 'n', false),
                ("max-matches", 'm', true),
            ],
        ),
        "pad" => ("c:rCw:", vec![("char", 'c', true), ("chars", 'c', true), ("right", 'r', false), ("center", 'C', false), ("width", 'w', true)]),
        "repeat" => ("n:m:qN", vec![("count", 'n', true), ("max", 'm', true), QUIET, ("no-newline", 'N', false)]),
        "replace" => (
            "afiqrm:",
            vec![("all", 'a', false), ("filter", 'f', false), ("ignore-case", 'i', false), QUIET, ("regex", 'r', false), ("max-matches", 'm', true)],
        ),
        "shorten" => ("c:m:Nlq", vec![("char", 'c', true), ("chars", 'c', true), ("max", 'm', true), ("no-newline", 'N', false), ("left", 'l', false), QUIET]),
        "split" | "split0" => (
            "qrm:nf:a",
            vec![QUIET, ("right", 'r', false), ("max", 'm', true), ("no-empty", 'n', false), ("fields", 'f', true), ("allow-empty", 'a', false)],
        ),
        "sub" => ("l:qs:e:", vec![("length", 'l', true), ("start", 's', true), ("end", 'e', true), QUIET]),
        "trim" => ("c:lrq", vec![("chars", 'c', true), ("left", 'l', false), ("right", 'r', false), QUIET]),
        _ => return None,
    })
}

/// What an option's value must be, as the error it gives otherwise.
fn check(sub: &str, c: char, value: &str) -> Result<(), String> {
    // (`fish_wcstol` takes blanks in front and a sign)
    let number = || value.trim_start().parse::<i64>().map_err(|_| format!("{value}: invalid integer"));
    let at_least = |least: i64, what: &str| if number()? >= least { Ok(()) } else { Err(format!("Invalid {what} value '{value}'")) };
    match (sub, c) {
        ("match" | "replace", 'm') if !value.trim_start().parse::<u64>().is_ok_and(|n| n > 0) => Err(format!("Invalid max matches value '{value}'")),
        ("repeat", 'n') => at_least(0, "count"),
        ("repeat" | "shorten", 'm') => at_least(0, "max"),
        ("split" | "split0", 'm') => number().map(|_| ()),
        ("split" | "split0", 'f') => super::builtins::split_fields(value).map(|_| ()),
        ("sub", 'l') => at_least(0, "length"),
        ("sub", 's' | 'e') if number()? == 0 => Err(format!("Invalid {} value '{value}'", if c == 's' { "start" } else { "end" })),
        ("pad", 'w') => at_least(0, "width"),
        ("pad", 'c') => {
            let mut chars = value.chars();
            match (chars.next(), chars.next()) {
                (Some(one), None) if unicode_width::UnicodeWidthChar::width(one).unwrap_or(0) == 0 => {
                    Err(format!("Invalid padding character of width zero '{}'", super::complete::escape_for_insert(value)))
                }
                (Some(_), None) => Ok(()),
                _ => Err(format!("Padding should be a character '{value}'")),
            }
        }
        ("escape" | "unescape", 's') if !matches!(value, "script" | "url" | "var" | "regex") || sub == "unescape" && value == "regex" => {
            Err(format!("Invalid {} '{value}'", if sub == "escape" { "escape style" } else { "style value" }))
        }
        _ => Ok(()),
    }
}

pub(super) enum Refusal {
    /// The message alone.
    Plain(String),
    /// The message, then the place and the hint for help.
    Usage(String),
    NoSuchCommand,
}

/// The options given, with their values, and the operands.
pub(super) type Parsed = (Vec<(char, String)>, Vec<String>);

/// Read the arguments of `string SUB`.
pub(super) fn parse(sub: &str, args: &[String]) -> Result<Parsed, Refusal> {
    let (short, long) = spec(sub).ok_or(Refusal::NoSuchCommand)?;
    let mut options: Vec<(char, String)> = Vec::new();
    let mut wrong = None;
    let operands = getopt(args, short, &long, true, |c, value, _| {
        if let Err(msg) = check(sub, c, &value) {
            wrong = Some(msg);
            return Ok(false);
        }
        options.push((c, value));
        Ok(true)
    });
    if let Some(msg) = wrong {
        return Err(Refusal::Plain(msg));
    }
    let operands = operands.map_err(Refusal::Usage)?;
    let has = |c: char| options.iter().any(|(o, _)| *o == c);
    let clash = match sub {
        "match" if has('e') && has('n') => "--entire and --index are mutually exclusive",
        "match" if has('v') && has('g') => "--invert and --groups-only are mutually exclusive",
        "match" if has('e') && has('g') => "--entire and --groups-only are mutually exclusive",
        "sub" if has('e') && has('l') => "--end and --length are mutually exclusive",
        "split" | "split0" if has('a') && !has('f') => "--allow-empty is only valid with --fields",
        _ => return Ok((options, operands)),
    };
    // (a missing operand is noticed first)
    if operands.is_empty() && matches!(sub, "match" | "split") {
        return Ok((options, operands));
    }
    Err(Refusal::Plain(format!("invalid option combination, {clash}")))
}

/// The error report of a pattern that does not compile: PCRE2's message, the pattern and a
/// mark under the place (`RegexError::print_error`). `other` is used for an error that is
/// not recognized here.
pub(super) fn pattern_error(cmd: &str, pattern: &str, other: &str) -> String {
    match pcre2_error(&pattern.chars().collect::<Vec<_>>()) {
        Some((msg, at)) => format!("Regular expression compile error: {msg}\n{cmd}: {pattern}\n\n{cmd}: {}^\n", " ".repeat(at.saturating_sub(1))),
        None => format!("Regular expression compile error: {other}"),
    }
}

/// What PCRE2 finds wrong with a pattern, and how far it had read.
fn pcre2_error(p: &[char]) -> Option<(&'static str, usize)> {
    let at = |i: usize| p.get(i).copied();
    let digits = |mut i: usize| {
        while at(i).is_some_and(|c| c.is_ascii_digit()) {
            i += 1;
        }
        i
    };
    // the groups there are, for references
    let mut names: Vec<String> = Vec::new();
    let (mut groups, mut open) = (0usize, Vec::new());
    let mut references: Vec<(String, usize)> = Vec::new();
    // is there something a quantifier can follow?
    let mut repeatable = false;
    let mut i = 0;
    while let Some(c) = at(i) {
        i += 1;
        match c {
            '\\' => {
                let Some(e) = at(i) else { return Some(("\\ at end of pattern", i)) };
                i += 1;
                repeatable = !matches!(e, 'b' | 'B' | 'A' | 'Z' | 'z' | 'G');
                match e {
                    'c' => {
                        if at(i).is_none() {
                            return Some(("\\c at end of pattern", i));
                        }
                        i += 1;
                    }
                    'F' | 'L' | 'l' | 'U' | 'u' => return Some(("PCRE2 does not support \\F, \\L, \\l, \\N{name}, \\U, or \\u", i)),
                    'N' if at(i) == Some('{') && !at(i + 1).is_some_and(|c| c.is_ascii_digit() || c == ',') => {
                        return Some(("PCRE2 does not support \\F, \\L, \\l, \\N{name}, \\U, or \\u", i + 1));
                    }
                    'x' if at(i) == Some('{') => {
                        let end = (i + 1..p.len()).find(|&k| !p[k].is_ascii_hexdigit()).unwrap_or(p.len());
                        if at(end) != Some('}') {
                            return Some(("non-hex character in \\x{} (closing brace missing?)", end + 1));
                        }
                        i = end + 1;
                    }
                    'k' | 'g' if at(i).is_some_and(|c| matches!(c, '<' | '{' | '\'')) => {
                        let close = match p[i] {
                            '<' => '>',
                            '{' => '}',
                            q => q,
                        };
                        let end = (i + 1..p.len()).find(|&k| p[k] == close)?;
                        references.push((p[i + 1..end].iter().collect(), if e == 'k' { i + 1 } else { end }));
                        i = end + 1;
                    }
                    '1'..='9' => {
                        let end = digits(i);
                        let n: String = p[i - 1..end].iter().collect();
                        // (more digits than groups can be an octal character)
                        if n.len() == 1 {
                            references.push((n, end));
                        }
                        i = end;
                    }
                    'p' | 'P' if at(i) == Some('{') => i = (i..p.len()).find(|&k| p[k] == '}').map_or(p.len(), |k| k + 1),
                    _ => {}
                }
            }
            '[' => {
                let unterminated = Some(("missing terminating ] for character class", p.len()));
                if at(i) == Some('^') {
                    i += 1;
                }
                let first = i;
                let mut previous: Option<char> = None;
                loop {
                    let Some(k) = at(i) else { return unterminated };
                    if k == ']' && i > first {
                        break;
                    }
                    if k == '[' && at(i + 1) == Some(':') {
                        if let Some(end) = (i + 2..p.len()).find(|&n| p[n] == ':' && at(n + 1) == Some(']')) {
                            let name: String = p[i + 2..end].iter().collect();
                            let known = ["alpha", "lower", "upper", "alnum", "ascii", "blank", "cntrl", "digit", "graph", "print", "punct", "space", "word", "xdigit"];
                            if !known.contains(&name.trim_start_matches('^')) {
                                return Some(("unknown POSIX class name", end + 1));
                            }
                            i = end + 2;
                            previous = None;
                            continue;
                        }
                    }
                    if k == '\\' {
                        i += 1;
                        let Some(e) = at(i) else { return unterminated };
                        previous = (!e.is_ascii_alphanumeric()).then_some(e);
                        i += 1;
                        continue;
                    }
                    if let (Some(low), '-', Some(high)) = (previous, k, at(i + 1).filter(|c| !matches!(c, ']' | '\\' | '['))) {
                        i += 2;
                        if high < low {
                            return Some(("range out of order in character class", i));
                        }
                        previous = None;
                        continue;
                    }
                    previous = Some(k);
                    i += 1;
                }
                i += 1;
                repeatable = true;
            }
            '(' => {
                repeatable = false;
                open.push(i);
                if at(i) != Some('?') {
                    groups += usize::from(at(i) != Some('*'));
                    continue;
                }
                i += 1;
                let Some(kind) = at(i) else { return Some(("missing closing parenthesis", i)) };
                if kind == '#' {
                    let Some(end) = (i..p.len()).find(|&k| p[k] == ')') else { return Some(("missing ) after (?# comment", p.len())) };
                    open.pop();
                    i = end + 1;
                    continue;
                }
                let named = match (kind, at(i + 1)) {
                    ('P', Some('<')) => Some((i + 2, '>')),
                    ('<', Some(n)) if n != '=' && n != '!' => Some((i + 1, '>')),
                    ('\'', _) => Some((i + 1, '\'')),
                    _ => None,
                };
                if let Some((start, close)) = named {
                    if at(start).is_some_and(|c| c.is_ascii_digit()) {
                        return Some(("subpattern name must start with a non-digit", start + 1));
                    }
                    let end = (start..p.len()).find(|&k| !(p[k].is_alphanumeric() || p[k] == '_')).unwrap_or(p.len());
                    if at(end) != Some(close) || end == start {
                        return Some(("syntax error in subpattern name (missing terminator?)", end));
                    }
                    let name: String = p[start..end].iter().collect();
                    if names.contains(&name) {
                        return Some(("two named subpatterns have the same name (PCRE2_DUPNAMES not set)", end + 1));
                    }
                    names.push(name);
                    groups += 1;
                    i = end + 1;
                } else if !matches!(kind, ':' | '=' | '!' | '<' | '>' | '|' | '(' | 'R' | '&' | 'P' | '+' | '-' | '^' | 'i' | 'm' | 's' | 'x' | 'n' | 'J' | 'U' | 'a' | 'C' | '0'..='9') {
                    return Some(("unrecognized character after (? or (?-", i + 1));
                } else if kind == '<' {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            ')' => {
                if open.pop().is_none() {
                    return Some(("unmatched closing parenthesis", i - 1));
                }
                repeatable = true;
            }
            '|' | '^' => repeatable = false,
            '*' | '+' | '?' | '{' => {
                let mut end = i;
                if c == '{' {
                    let low = digits(i);
                    let comma = at(low) == Some(',');
                    let high = if comma { digits(low + 1) } else { low };
                    if at(high) != Some('}') || high == i || comma && high == i + 1 {
                        repeatable = true;
                        continue;
                    }
                    let number = |a: usize, b: usize| p[a..b].iter().collect::<String>().parse::<u64>().ok();
                    let (a, b) = (number(i, low), if comma { number(low + 1, high) } else { None });
                    if a.is_some_and(|n| n > 65535) || b.is_some_and(|n| n > 65535) {
                        let from = if a.is_some_and(|n| n > 65535) { i } else { low + 1 };
                        return Some(("number too big in {} quantifier", from + 5));
                    }
                    if let (Some(a), Some(b)) = (a, b) {
                        if a > b {
                            return Some(("numbers out of order in {} quantifier", high));
                        }
                    }
                    end = high + 1;
                }
                if !repeatable {
                    return Some(("quantifier does not follow a repeatable item", end));
                }
                i = end;
                if matches!(at(i), Some('?' | '+')) {
                    i += 1;
                }
                repeatable = false;
            }
            _ => repeatable = true,
        }
    }
    if !open.is_empty() {
        return Some(("missing closing parenthesis", p.len()));
    }
    references
        .into_iter()
        .find(|(r, _)| match r.parse::<usize>() {
            Ok(n) => n > groups,
            Err(_) => !r.starts_with(['-', '+']) && !names.contains(r),
        })
        .map(|(_, at)| ("reference to non-existent subpattern", at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pattern_errors_have_the_place_pcre2_gives() {
        for (pattern, msg, at) in [
            ("ab(c", "missing closing parenthesis", 4),
            ("ab)c", "unmatched closing parenthesis", 2),
            ("a**", "quantifier does not follow a repeatable item", 3),
            ("a??+", "quantifier does not follow a repeatable item", 4),
            ("[]", "missing terminating ] for character class", 2),
            ("[z-a]", "range out of order in character class", 4),
            ("(?<n>a)(?<n>b)", "two named subpatterns have the same name (PCRE2_DUPNAMES not set)", 12),
            ("\\g{9}", "reference to non-existent subpattern", 4),
            ("a{2,1}", "numbers out of order in {} quantifier", 5),
        ] {
            assert_eq!(pcre2_error(&pattern.chars().collect::<Vec<_>>()), Some((msg, at)), "{pattern}");
        }
        // (a brace that is no quantifier is itself)
        assert_eq!(pcre2_error(&"a{x}(b)\\1[]a]+".chars().collect::<Vec<_>>()), None);
    }
}
