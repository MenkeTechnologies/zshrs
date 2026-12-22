//! fish's `test` / `[` (fish 4.10 `src/builtins/test.rs`): POSIX's rules by argument
//! count for up to four arguments, a combining expression beyond, numbers that may be
//! integers, floats or hexadecimal floats, and fish's messages.

use std::ops::Range;

const UNARY: &[&str] = &[
    "-b", "-c", "-d", "-e", "-f", "-G", "-g", "-h", "-k", "-L", "-O", "-p", "-S", "-s", "-t", "-r", "-u", "-w", "-x", "-n", "-z",
];
const BINARY: &[&str] = &["=", "!=", "-nt", "-ot", "-ef", "-eq", "-ne", "-gt", "-ge", "-lt", "-le"];

#[derive(Clone, Copy, PartialEq)]
enum Token {
    Unary,
    Binary,
    Bang,
    And,
    Or,
    Open,
    Close,
    Word,
}

fn token(s: &str) -> Token {
    match s {
        "!" => Token::Bang,
        "-a" => Token::And,
        "-o" => Token::Or,
        "(" => Token::Open,
        ")" => Token::Close,
        _ if UNARY.contains(&s) => Token::Unary,
        _ if BINARY.contains(&s) => Token::Binary,
        _ => Token::Word,
    }
}

enum Kind<'a> {
    Word(&'a str),
    Unary(&'a str, &'a str),
    Binary(&'a str, &'a str, &'a str),
    Not(Box<Expr<'a>>),
    /// Expressions and what joins each to the next: `-a` binds tighter than `-o`.
    Combined(Vec<Expr<'a>>, Vec<Token>),
    Group(Box<Expr<'a>>),
}

struct Expr<'a> {
    kind: Kind<'a>,
    range: Range<usize>,
}

impl<'a> Expr<'a> {
    fn new(kind: Kind<'a>, range: Range<usize>) -> Option<Expr<'a>> {
        Some(Expr { kind, range })
    }
}

struct Parser<'a> {
    args: &'a [String],
    require_arg: bool,
    /// The first is reported, at `error_idx`.
    errors: Vec<String>,
    error_idx: usize,
}

impl<'a> Parser<'a> {
    fn add_error(&mut self, idx: usize, text: String) {
        self.errors.push(text);
        if self.errors.len() == 1 {
            self.error_idx = idx;
        }
    }

    fn error(&mut self, idx: usize, text: String) -> Option<Expr<'a>> {
        self.add_error(idx, text);
        None
    }

    fn missing(&mut self, idx: usize) -> Option<Expr<'a>> {
        self.error(idx, format!("Missing argument at index {}", idx + 1))
    }

    fn token(&self, idx: usize) -> Token {
        token(&self.args[idx])
    }

    fn not(subject: Expr<'a>, start: usize) -> Option<Expr<'a>> {
        let end = subject.range.end;
        Expr::new(Kind::Not(Box::new(subject)), start..end)
    }

    fn unary_expression(&mut self, start: usize, end: usize) -> Option<Expr<'a>> {
        if start >= end {
            return self.missing(start);
        }
        if self.token(start) == Token::Bang {
            let subject = self.unary_expression(start + 1, end)?;
            return Self::not(subject, start);
        }
        self.primary(start, end)
    }

    fn combining(&mut self, start: usize, end: usize) -> Option<Expr<'a>> {
        let (mut subjects, mut combiners) = (Vec::new(), Vec::new());
        let mut idx = start;
        while idx < end {
            let first = subjects.is_empty();
            if !first {
                let joined = self.token(idx);
                if !matches!(joined, Token::And | Token::Or) {
                    self.errors.insert(0, format!("Expected a combining operator like '-a' at index {}", idx + 1));
                    self.error_idx = idx;
                    break;
                }
                combiners.push(joined);
                idx += 1;
            }
            let Some(expr) = self.unary_expression(idx, end) else {
                self.missing(idx);
                if !first {
                    combiners.pop();
                }
                break;
            };
            idx = expr.range.end;
            subjects.push(expr);
        }
        if subjects.is_empty() {
            return None;
        }
        Expr::new(Kind::Combined(subjects, combiners), start..idx)
    }

    fn unary_primary(&mut self, start: usize, end: usize) -> Option<Expr<'a>> {
        if start + 1 >= end {
            return self.missing(start + 1);
        }
        if self.token(start) != Token::Unary {
            return None;
        }
        Expr::new(Kind::Unary(&self.args[start], &self.args[start + 1]), start..start + 2)
    }

    fn binary_primary(&mut self, start: usize, end: usize) -> Option<Expr<'a>> {
        if start + 2 >= end {
            return self.missing(end.max(start));
        }
        if self.token(start + 1) != Token::Binary {
            return None;
        }
        let args = self.args;
        Expr::new(Kind::Binary(&args[start + 1], &args[start], &args[start + 2]), start..start + 3)
    }

    fn just_a_string(&mut self, start: usize) -> Option<Expr<'a>> {
        if self.token(start) != Token::Word {
            return self.error(start, format!("Unexpected argument type at index {}", start + 1));
        }
        if self.require_arg {
            return self.error(start, format!("Unknown option at index {start}"));
        }
        Expr::new(Kind::Word(&self.args[start]), start..start + 1)
    }

    fn parenthetical(&mut self, start: usize, end: usize) -> Option<Expr<'a>> {
        // (an open paren, an argument and a close paren at least)
        if start + 3 >= end || self.token(start) != Token::Open {
            return None;
        }
        let inner = self.expression(start + 1, end)?;
        let close = inner.range.end;
        if close == end {
            return self.error(close, format!("Missing close paren at index {}", close + 1));
        }
        if self.token(close) != Token::Close {
            return self.error(close, format!("Expected close paren at index {}", close + 1));
        }
        Expr::new(Kind::Group(Box::new(inner)), start..close + 1)
    }

    fn primary(&mut self, start: usize, end: usize) -> Option<Expr<'a>> {
        self.parenthetical(start, end)
            .or_else(|| self.unary_primary(start, end))
            .or_else(|| self.binary_primary(start, end))
            .or_else(|| self.just_a_string(start))
    }

    fn three(&mut self, start: usize, end: usize) -> Option<Expr<'a>> {
        match self.token(start + 1) {
            Token::Binary => self.binary_primary(start, end),
            joined @ (Token::And | Token::Or) => {
                let left = self.unary_expression(start, start + 1)?;
                let right = self.unary_expression(start + 2, start + 3)?;
                Expr::new(Kind::Combined(vec![left, right], vec![joined]), start..end)
            }
            _ => self.unary_expression(start, end),
        }
    }

    fn four(&mut self, start: usize, end: usize) -> Option<Expr<'a>> {
        match self.token(start) {
            Token::Bang => {
                let subject = self.three(start + 1, end)?;
                Self::not(subject, start)
            }
            Token::Open => self.parenthetical(start, end),
            _ => self.combining(start, end),
        }
    }

    fn expression(&mut self, start: usize, end: usize) -> Option<Expr<'a>> {
        match end - start {
            0 => self.missing(start),
            1 => self.missing(start + 1),
            2 => self.unary_expression(start, end),
            3 => self.three(start, end),
            4 => self.four(start, end),
            _ => self.combining(start, end),
        }
    }
}

/// The expression, or fish's report: the message, the arguments and a caret under the
/// one it is about.
fn parse(args: &[String], require_arg: bool) -> Result<Expr<'_>, String> {
    let mut p = Parser { args, require_arg, errors: Vec::new(), error_idx: 0 };
    if let Some(expr) = p.expression(0, args.len()) {
        let end = expr.range.end;
        if end == args.len() {
            return Ok(expr);
        }
        if p.errors.is_empty() {
            p.add_error(end, format!("unexpected argument at index {}: '{}'", end + 1, args[end]));
        }
    }
    let before = args[..p.error_idx.min(args.len())].join(" ");
    let width: usize = before.chars().map(|c| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0)).sum();
    let message = p.errors.first().map_or("", String::as_str);
    Err(format!("{message}\n{}\n{}^\n", args.join(" "), " ".repeat(width + 1)))
}

/// A number as its floor and the fraction above it: every `i64` is exact.
type Number = (i64, f64);

/// The integer at the start of `s` and what follows it (`wcstoi_partial`, radix 10):
/// `Err(true)` when it does not fit, `Err(false)` when there is none.
fn leading_int(s: &str) -> Result<(i64, &str), bool> {
    let t = s.trim_start();
    let digits_at = usize::from(t.starts_with(['+', '-']));
    let end = t[digits_at..].find(|c: char| !c.is_ascii_digit()).map_or(t.len(), |n| n + digits_at);
    if end == digits_at {
        return Err(false);
    }
    t[..end].parse().map(|n| (n, &t[end..])).map_err(|_| true)
}

/// `0x1.8p3`: the digits, scaled by the power of two after `p`.
fn hex_float(s: &str) -> Option<f64> {
    let (negative, t) = match s.strip_prefix('-') {
        Some(t) => (true, t),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X"))?;
    let (digits, power) = match t.split_once(['p', 'P']) {
        Some((d, p)) => (d, p.parse::<i32>().ok()?),
        None => (t, 0),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    let mut value = 0f64;
    for c in whole.chars().chain(fraction.chars()) {
        value = value * 16.0 + f64::from(c.to_digit(16)?);
    }
    let value = value * 2f64.powi(power - 4 * fraction.len() as i32);
    Some(if negative { -value } else { value })
}

/// The float `s` is, blanks around it aside; one too large for a double is none.
fn float(s: &str) -> Option<f64> {
    let t = s.trim();
    hex_float(t).or_else(|| {
        let v: f64 = t.parse().ok()?;
        let spelled_out = t.contains(['i', 'I', 'n', 'N']);
        (v.is_finite() || spelled_out).then_some(v)
    })
}

fn number(s: &str) -> Result<Number, String> {
    let int = leading_int(s);
    if let Ok((n, rest)) = int {
        if rest.trim_start().is_empty() {
            return Ok((n, 0.0));
        }
    }
    let float = float(s);
    match (int, float) {
        (Err(true), _) if !float.is_some_and(|f| !f.is_finite()) => Err(format!("Result too large: {s}")),
        (_, Some(f)) if f.is_nan() => Err("Not a number".into()),
        (_, Some(f)) if f.is_infinite() => Err("Number is infinite".into()),
        (_, Some(f)) => Ok((f.floor() as i64, f - f.floor())),
        _ if s.trim().is_empty() => Err(format!("Invalid number: {s}")),
        (Ok((n, _)), None) => Err(format!("Integer {n} in '{s}' followed by non-digit")),
        _ => Err(format!("Argument is not a number: '{s}'")),
    }
}

fn unary(op: &str, arg: &str, errors: &mut Vec<String>) -> bool {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let access = |mode| std::ffi::CString::new(arg).is_ok_and(|c| unsafe { libc::access(c.as_ptr(), mode) } == 0);
    match op {
        "-n" => return !arg.is_empty(),
        "-z" => return arg.is_empty(),
        "-h" | "-L" => return std::fs::symlink_metadata(arg).is_ok_and(|m| m.file_type().is_symlink()),
        "-r" => return access(libc::R_OK),
        "-w" => return access(libc::W_OK),
        "-x" => return access(libc::X_OK),
        "-t" => {
            return match number(arg) {
                Ok((fd, _)) => i32::try_from(fd).is_ok_and(|fd| unsafe { libc::isatty(fd) } == 1),
                Err(e) => {
                    errors.push(e);
                    false
                }
            }
        }
        _ => {}
    }
    let Ok(md) = std::fs::metadata(arg) else { return false };
    let kind = md.file_type();
    let bit = |mask| md.mode() & u32::from(mask) != 0;
    match op {
        "-b" => kind.is_block_device(),
        "-c" => kind.is_char_device(),
        "-d" => kind.is_dir(),
        "-e" => true,
        "-f" => kind.is_file(),
        "-G" => md.gid() == unsafe { libc::getegid() },
        "-g" => bit(libc::S_ISGID),
        "-k" => bit(libc::S_ISVTX),
        "-O" => md.uid() == unsafe { libc::geteuid() },
        "-p" => kind.is_fifo(),
        "-S" => kind.is_socket(),
        "-s" => md.len() > 0,
        "-u" => bit(libc::S_ISUID),
        _ => false,
    }
}

fn binary(op: &str, left: &str, right: &str, errors: &mut Vec<String>) -> bool {
    use std::os::unix::fs::MetadataExt;
    match op {
        "=" => return left == right,
        "!=" => return left != right,
        "-nt" | "-ot" | "-ef" => {
            let file = |path| std::fs::metadata(path).ok();
            let (left, right) = (file(left), file(right));
            // (a file that is not there is older than any that is)
            let modified = |md: &Option<std::fs::Metadata>| md.as_ref().map(|m| (m.mtime(), m.mtime_nsec()));
            let identity = |md: &Option<std::fs::Metadata>| md.as_ref().map(|m| (m.dev(), m.ino()));
            return match op {
                "-nt" => modified(&left) > modified(&right),
                "-ot" => modified(&left) < modified(&right),
                _ => identity(&left) == identity(&right),
            };
        }
        _ => {}
    }
    let mut value = |s| number(s).map_err(|e| errors.push(e)).ok();
    let Some(left) = value(left) else { return false };
    let Some(right) = value(right) else { return false };
    match op {
        "-eq" => left == right,
        "-ne" => left != right,
        "-gt" => left > right,
        "-ge" => left >= right,
        "-lt" => left < right,
        _ => left <= right,
    }
}

fn evaluate(expr: &Expr, errors: &mut Vec<String>) -> bool {
    match &expr.kind {
        Kind::Word(s) => !s.is_empty(),
        Kind::Unary(op, arg) => unary(op, arg, errors),
        Kind::Binary(op, left, right) => binary(op, left, right, errors),
        Kind::Not(e) => !evaluate(e, errors),
        Kind::Group(e) => evaluate(e, errors),
        Kind::Combined(subjects, combiners) => {
            // (fish evaluates the first once more than it needs to, so its errors
            // are printed twice)
            evaluate(&subjects[0], errors);
            let mut all = true;
            for (i, subject) in subjects.iter().enumerate() {
                all = all && evaluate(subject, errors);
                if combiners.get(i) != Some(&Token::And) {
                    if all {
                        return true;
                    }
                    all = true;
                }
            }
            false
        }
    }
}

/// `args` are the words after `test`, or after `[` with `--bracket` ahead of them.
pub fn run(args: &[String]) -> i32 {
    let bracket = args.first().is_some_and(|a| a == "--bracket");
    let name = if bracket { "[" } else { "test" };
    let args = if !bracket {
        args
    } else {
        match &args[1..] {
            [inner @ .., last] if last == "]" => inner,
            _ => {
                super::report::usage(name, "the last argument must be ']'");
                return 2;
            }
        }
    };
    let require_arg = crate::ported::subst::assoc_get("__fish_feature_flags").is_some_and(|f| f.get("test-require-arg").is_some_and(|v| v == "on"));
    match args {
        [] if require_arg => {
            super::report::usage(name, "Expected at least one argument");
            return 2;
        }
        [] => return 2,
        [one] if !require_arg => return i32::from(one.is_empty()),
        [one] if one == "-n" => return 1,
        [one] if one == "-z" => return 0,
        _ => {}
    }
    let expr = match parse(args, require_arg) {
        Ok(expr) => expr,
        Err(report) => {
            eprint!("{name}: {report}\n\n{}\n", super::report::current_line());
            return 1;
        }
    };
    let mut errors = Vec::new();
    let result = evaluate(&expr, &mut errors);
    if !errors.is_empty() {
        eprint!("{}\n{}", errors.join("\n"), super::report::current_line());
        return 2;
    }
    i32::from(!result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(words: &str) -> String {
        let args: Vec<String> = words.split(' ').map(str::to_string).collect();
        parse(&args, false).err().unwrap_or_default()
    }

    /// Messages and carets fish 4.10 prints.
    #[test]
    fn malformed_expressions_are_reported_as_fish_reports_them() {
        assert_eq!(report("a b c"), "unexpected argument at index 2: 'b'\na b c\n  ^\n");
        assert_eq!(report("a ="), "Missing argument at index 3\na =\n    ^\n");
        assert_eq!(report("( a )"), "Unexpected argument type at index 1\n( a )\n ^\n");
        assert_eq!(report("a -o b c"), "Expected a combining operator like '-a' at index 4\na -o b c\n       ^\n");
        assert_eq!(report("( a = a"), "Missing close paren at index 5\n( a = a\n        ^\n");
        assert_eq!(report("! ! a = b"), "");
    }

    #[test]
    fn numbers_are_read_as_fish_reads_them() {
        assert_eq!(number(" 5 "), Ok((5, 0.0)));
        assert_eq!(number("-1.5"), Ok((-2, 0.5)));
        assert_eq!(number("0x10"), Ok((16, 0.0)));
        assert_eq!(number("-0x1p3"), Ok((-8, 0.0)));
        assert_eq!(number("9223372036854775807"), Ok((i64::MAX, 0.0)));
        assert_eq!(number("1e400").unwrap_err(), "Integer 1 in '1e400' followed by non-digit");
        assert_eq!(number("99999999999999999999.5").unwrap_err(), "Result too large: 99999999999999999999.5");
        assert_eq!(number("-inf").unwrap_err(), "Number is infinite");
        assert_eq!(number("+ 5").unwrap_err(), "Argument is not a number: '+ 5'");
        assert_eq!(number(" ").unwrap_err(), "Invalid number:  ");
    }
}
