//! fish's `math` (src/builtins/math.rs) and its expressions (src/tinyexpr.rs).

use super::builtins::{inputs, stdin_redirected};

pub(super) fn run(args: &[String]) -> i32 {
    let (o, operands) = match MathOpts::parse(args) {
        Ok(parsed) => parsed,
        Err(e) if e.ends_with("option requires an argument") => {
            super::report::usage("math", &e);
            return 2;
        }
        Err(e) => {
            eprintln!("math: {e}");
            return 2;
        }
    };
    // the operands, or the lines of a redirected stdin instead, joined by spaces
    let expr = if stdin_redirected() { inputs(&[], false).join(" ") } else { operands.join(" ") };
    if expr.is_empty() {
        eprintln!("math: expected >= 1 arguments; got 0");
        return 1;
    }
    match eval_math(&expr) {
        Ok(v) => {
            let wrong = if v.is_infinite() {
                "Result is infinite"
            } else if v.is_nan() {
                "Result is not a number"
            } else if v.abs() >= 9_007_199_254_740_992.0 {
                "Result magnitude is too large"
            } else {
                println!("{}", o.format(v));
                return 0;
            };
            eprintln!("math: Error: {wrong}\n'{expr}'\n");
            1
        }
        Err(Wrong { msg: e, at: col, len }) => {
            let carets = if len > 1 { format!("^{}^", "~".repeat(len - 2)) } else { "^".to_string() };
            eprintln!("math: Error: {e}\n'{expr}'\n{}{carets}", " ".repeat(col + 1));
            1
        }
    }
}

/// How `math` prints its result.
struct MathOpts {
    /// Digits after the point.
    scale: usize,
    /// 10, 16 or 8.
    base: u32,
    /// `--scale-mode`: what brings the value to the scale. By default printing rounds
    /// it, and a scale of 0 truncates.
    mode: Option<fn(f64) -> f64>,
}

impl MathOpts {
    /// The options and the expression's words. An unknown option is the start of the
    /// expression, which may begin with a minus sign.
    fn parse(args: &[String]) -> Result<(MathOpts, Vec<String>), String> {
        let mut o = MathOpts { scale: 6, base: 10, mode: None };
        let mut scale_given = false;
        let long = [("scale", 's', true), ("base", 'b', true), ("help", 'h', false), ("scale-mode", 'm', true)];
        let parsed = super::getopt::getopt(args, "hs:b:m:", &long, false, |letter, value, _| {
            match letter {
                's' => {
                    scale_given = true;
                    o.scale = match value.as_str() {
                        "max" => 15,
                        v => v.trim().parse().ok().filter(|n| *n <= 15).ok_or(format!("{v}: invalid scale"))?,
                    }
                }
                'm' => {
                    o.mode = Some(match value.as_str() {
                        "truncate" | "trunc" => f64::trunc,
                        "round" => f64::round,
                        "floor" => f64::floor,
                        "ceiling" | "ceil" => f64::ceil,
                        v => return Err(format!("{v}: invalid mode")),
                    })
                }
                'b' => {
                    o.base = match value.as_str() {
                        "hex" | "16" => 16,
                        "octal" | "8" => 8,
                        v => return Err(format!("{v}: invalid base value")),
                    }
                }
                _ => {}
            }
            Ok(true)
        });
        let operands = match parsed {
            Ok(operands) => operands,
            Err(e) => {
                let unknown = e.strip_suffix(": unknown option");
                let start = unknown.and_then(|u| args.iter().position(|a| a == u)).ok_or(e)?;
                args[start..].to_vec()
            }
        };
        if scale_given && o.scale != 0 && o.base != 10 {
            return Err("invalid option combination, non-zero scale value only valid for base 10".into());
        }
        Ok((o, operands))
    }

    /// math.rs `format_double`.
    fn format(&self, v: f64) -> String {
        let sign = if v.is_sign_negative() { "-" } else { "" };
        let whole = v.trunc().abs() as u64;
        match self.base {
            16 => return format!("{sign}0x{whole:x}"),
            // (not 00)
            8 if whole == 0 => return "0".into(),
            8 => return format!("{sign}0{whole:o}"),
            _ => {}
        }
        let power = 10f64.powi(self.scale as i32);
        let scaled = v * power;
        let scaled = match self.mode {
            Some(mode) => mode(scaled),
            None if self.scale == 0 => scaled.trunc(),
            None => scaled,
        };
        if self.scale == 0 {
            return format!("{scaled:.0}");
        }
        let digits = self.scale;
        let s = format!("{:.digits$}", scaled / power);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// What is wrong with an expression: the characters from `at` on, `len` of them.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wrong {
    msg: &'static str,
    at: usize,
    len: usize,
}

const UNEXPECTED: &str = "Unexpected token";
const TOO_FEW: &str = "Too few arguments";
const TOO_MANY: &str = "Too many arguments";
const NO_CLOSE: &str = "Missing closing parenthesis";
const NO_OPERATOR: &str = "Missing operator";
/// A number that cannot be read, which any other message replaces.
const BOGUS: &str = "Expression is bogus";

#[derive(Clone, Copy)]
enum Function {
    Constant(f64),
    One(fn(f64) -> f64),
    Two(fn(f64, f64) -> f64),
    Any(fn(&[f64]) -> f64),
}

impl Function {
    fn arity(self) -> Option<usize> {
        match self {
            Function::Constant(_) => Some(0),
            Function::One(_) => Some(1),
            Function::Two(_) => Some(2),
            Function::Any(_) => None,
        }
    }

    fn call(self, args: &[f64]) -> f64 {
        match (self, args) {
            (Function::Constant(n), _) => n,
            (Function::One(f), [a, ..]) => f(*a),
            (Function::Two(f), [a, b, ..]) => f(*a, *b),
            (Function::Any(f), args) => f(args),
            _ => f64::NAN,
        }
    }
}

fn function(name: &str) -> Option<Function> {
    use std::f64::consts;
    use Function::{Any, Constant, One, Two};
    Some(match name {
        "abs" => One(f64::abs),
        "acos" => One(f64::acos),
        "asin" => One(f64::asin),
        "atan" => One(f64::atan),
        "atan2" => Two(f64::atan2),
        "bitand" => Two(|a, b| (a as u64 & b as u64) as f64),
        "bitor" => Two(|a, b| (a as u64 | b as u64) as f64),
        "bitxor" => Two(|a, b| (a as u64 ^ b as u64) as f64),
        "ceil" => One(f64::ceil),
        "cos" => One(f64::cos),
        "cosh" => One(f64::cosh),
        "e" => Constant(consts::E),
        "exp" => One(f64::exp),
        "fac" => One(fac),
        "floor" => One(f64::floor),
        "ln" => One(f64::ln),
        "log" | "log10" => One(f64::log10),
        "log2" => One(f64::log2),
        "max" => Any(|v| extreme(v, f64::NEG_INFINITY, |a, b| a > b || a == b && a.is_sign_positive())),
        "min" => Any(|v| extreme(v, f64::INFINITY, |a, b| a < b || a == b && a.is_sign_negative())),
        "ncr" => Two(ncr),
        "npr" => Two(|n, r| ncr(n, r) * fac(r)),
        "pi" => Constant(consts::PI),
        "pow" => Two(f64::powf),
        "round" => One(f64::round),
        "sin" => One(f64::sin),
        "sinh" => One(f64::sinh),
        "sqrt" => One(f64::sqrt),
        "tan" => One(f64::tan),
        "tanh" => One(f64::tanh),
        "tau" => Constant(consts::TAU),
        _ => return None,
    })
}

/// The one of `v` that `wins` against the others; a NaN wins against all.
fn extreme(v: &[f64], start: f64, wins: fn(f64, f64) -> bool) -> f64 {
    v.iter().fold(start, |a, &b| match () {
        _ if a.is_nan() => a,
        _ if b.is_nan() => b,
        _ if wins(a, b) => a,
        _ => b,
    })
}

fn fac(n: f64) -> f64 {
    if n < 0.0 {
        return f64::NAN;
    }
    (1..=n as u64).try_fold(1_u64, |acc, i| acc.checked_mul(i)).map_or(f64::INFINITY, |x| x as f64)
}

fn ncr(n: f64, r: f64) -> f64 {
    if n.is_nan() {
        return f64::INFINITY;
    }
    if n < 0.0 || r < 0.0 || n < r {
        return f64::NAN;
    }
    let (n, r) = (n as u64, r as u64);
    let r = r.min(n - r);
    let product = (1..=r).try_fold(1_u64, |acc, i| Some(acc.checked_mul(n - r + i)? / i));
    product.map_or(f64::INFINITY, |x| x as f64)
}

#[derive(Clone, Copy)]
enum Token {
    Error,
    End,
    Sep,
    Open,
    Close,
    Number(f64),
    Function(Function),
    Infix(char),
}

struct Parser {
    s: Vec<char>,
    /// After the current token.
    pos: usize,
    current: Token,
    wrong: Option<Wrong>,
}

/// The value of an expression.
fn eval_math(src: &str) -> Result<f64, Wrong> {
    let mut p = Parser { s: src.chars().collect(), pos: 0, current: Token::End, wrong: None };
    p.next();
    let value = p.expr();
    match p.current {
        Token::End => Ok(value),
        // (a token left over)
        _ => Err(p.wrong.unwrap_or(Wrong { msg: TOO_MANY, at: p.pos, len: 0 })),
    }
}

/// The number `s` starts with and its length, underscores allowed (`wcstod_underscores`).
fn number(s: &[char]) -> Result<(f64, usize), Wrong> {
    let bogus = Wrong { msg: BOGUS, at: 0, len: 1 };
    // (without the underscores, and where each character was)
    let (at, digits): (Vec<usize>, Vec<char>) = s.iter().copied().enumerate().take_while(|(_, c)| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '+' | '-')).filter(|(_, c)| *c != '_').unzip();
    let is = |i: usize, set: &str| digits.get(i).is_some_and(|c| set.contains(*c));
    let run = |mut i: usize, hex: bool| {
        while digits.get(i).is_some_and(|c| if hex { c.is_ascii_hexdigit() } else { c.is_ascii_digit() }) {
            i += 1;
        }
        i
    };
    let hex = is(0, "0") && is(1, "xX") && digits.get(2).is_some_and(char::is_ascii_hexdigit);
    let mut end = run(if hex { 2 } else { 0 }, hex);
    if is(end, ".") {
        end = run(end + 1, hex);
    }
    let mantissa = end;
    if is(end, if hex { "pP" } else { "eE" }) {
        let sign = end + 1 + usize::from(is(end + 1, "+-"));
        let exponent = run(sign, false);
        if exponent > sign {
            end = exponent;
        }
    }
    let text = |from: usize, to: usize| digits[from..to].iter().collect::<String>();
    let value = if hex {
        let whole = text(2, mantissa);
        let (whole, fraction) = whole.split_once('.').unwrap_or((&whole, ""));
        let digit = |acc: f64, c: char| acc * 16.0 + f64::from(c.to_digit(16).unwrap_or(0));
        let power: i32 = if end > mantissa { text(mantissa + 1, end).parse().unwrap_or(0) } else { 0 };
        whole.chars().chain(fraction.chars()).fold(0.0, digit) * 2f64.powi(power - 4 * fraction.len() as i32)
    } else {
        text(0, end).parse().map_err(|_| bogus)?
    };
    // (the underscores after it are part of it)
    let mut len = at.get(end.max(1) - 1).map_or(0, |i| i + 1);
    while s.get(len) == Some(&'_') {
        len += 1;
    }
    if value.is_infinite() {
        return Err(Wrong { msg: "Number is too large", at: 0, len: 0 });
    }
    Ok((value, len))
}

impl Parser {
    fn fail(&mut self, msg: &'static str, place: Option<(usize, usize)>) {
        self.current = Token::Error;
        let (at, len) = place.unwrap_or((self.pos, 0));
        self.wrong = Some(Wrong { msg, at, len });
    }

    fn no_specific_error(&self) -> bool {
        !matches!(self.current, Token::Error) || self.wrong.is_some_and(|w| w.msg == BOGUS)
    }

    fn next(&mut self) {
        while self.s.get(self.pos).is_some_and(|c| matches!(c, ' ' | '\t' | '\n' | '\r')) {
            self.pos += 1;
        }
        let (len, token) = self.token();
        self.pos += len;
        self.current = token;
    }

    /// The token at `pos` and its length.
    fn token(&mut self) -> (usize, Token) {
        let rest = &self.s[self.pos..];
        let Some(&c) = rest.first() else { return (0, Token::End) };
        if c.is_ascii_digit() || c == '.' {
            return match number(rest) {
                Ok((n, len)) => (len, Token::Number(n)),
                Err(w) => {
                    self.fail(w.msg, Some((self.pos, w.len)));
                    (0, Token::Error)
                }
            };
        }
        // (`x` before a space multiplies)
        if c.is_alphabetic() && !(c == 'x' && rest.get(1).is_some_and(|c| c.is_whitespace())) {
            let len = rest.iter().position(|c| !(c.is_alphabetic() || c.is_ascii_digit() || *c == '_')).unwrap_or(rest.len());
            if let Some(f) = function(&rest[..len].iter().collect::<String>()) {
                return (len, Token::Function(f));
            }
            if self.no_specific_error() {
                self.fail("Unknown function", Some((self.pos, len)));
            }
            return (len, Token::Error);
        }
        let token = match c {
            '+' | '-' | '*' | '/' | '^' | '%' => Token::Infix(c),
            'x' => Token::Infix('*'),
            '(' => Token::Open,
            ')' => Token::Close,
            ',' => Token::Sep,
            '=' | '>' | '<' | '&' | '|' | '!' => {
                self.fail("Logical operations are not supported, use `test` instead", None);
                Token::Error
            }
            _ => {
                self.fail(NO_OPERATOR, None);
                Token::Error
            }
        };
        (1, token)
    }

    /// A number, a constant, a function and its arguments, or a group.
    fn base(&mut self) -> f64 {
        match self.current {
            Token::Number(n) => {
                let after = self.pos;
                self.next();
                if let Token::Number(_) | Token::Function(_) = self.current {
                    let spaces = self.s[after..].iter().take_while(|c| matches!(c, ' ' | '\t' | '\n' | '\r')).count();
                    self.fail(NO_OPERATOR, Some((after, spaces)));
                }
                n
            }
            Token::Function(f) => self.call(f),
            Token::Open => {
                self.next();
                let value = self.expr();
                if let Token::Close = self.current {
                    self.next();
                    return value;
                }
                if !matches!(self.current, Token::Error | Token::End) && self.wrong.is_none() {
                    self.fail(TOO_MANY, None);
                } else if self.no_specific_error() {
                    self.fail(NO_CLOSE, None);
                }
                f64::NAN
            }
            Token::End => {
                self.fail(TOO_FEW, None);
                f64::NAN
            }
            _ => {
                if self.no_specific_error() {
                    self.fail(UNEXPECTED, None);
                }
                f64::NAN
            }
        }
    }

    /// What follows the name of `f`.
    fn call(&mut self, f: Function) -> f64 {
        self.next();
        let open = matches!(self.current, Token::Open);
        if open {
            self.next();
        }
        if let Function::Constant(n) = f {
            if open {
                if let Token::Close = self.current {
                    self.next();
                } else if self.no_specific_error() {
                    self.fail(NO_CLOSE, None);
                }
            }
            return n;
        }
        let mut args = Vec::new();
        let mut first_extra = None;
        loop {
            if f.arity() == Some(args.len()) {
                first_extra = Some(self.pos - 1);
            }
            args.push(self.expr());
            if !matches!(self.current, Token::Sep) {
                break;
            }
            self.next();
        }
        if f.arity().is_none_or(|n| n == args.len()) {
            if !open {
                return f.call(&args);
            }
            if let Token::Close = self.current {
                self.next();
                return f.call(&args);
            }
            if !matches!(self.current, Token::Error) {
                self.fail(NO_CLOSE, None);
            }
        }
        // the number of arguments goes before what is wrong with the last one
        if !matches!(self.current, Token::Error) || self.wrong.is_some_and(|w| w.msg == UNEXPECTED) {
            let commas = args.len() - 1;
            let place = first_extra.map(|from| {
                let on_close = matches!(self.current, Token::Close | Token::End);
                (from, self.pos - from + usize::from(!on_close))
            });
            self.fail(if f.arity().map_or(commas == 0, |n| commas < n) { TOO_FEW } else { TOO_MANY }, place);
        }
        f64::NAN
    }

    /// Signs and what they are of.
    fn power(&mut self) -> f64 {
        let mut sign = 1.0;
        while let Token::Infix(op @ ('+' | '-')) = self.current {
            if op == '-' {
                sign = -sign;
            }
            self.next();
        }
        sign * self.base()
    }

    fn factor(&mut self) -> f64 {
        let value = self.power();
        if let Token::Infix('^') = self.current {
            self.next();
            return value.powf(self.factor());
        }
        value
    }

    fn term(&mut self) -> f64 {
        let mut value = self.factor();
        while let Token::Infix(op @ ('*' | '/' | '%')) = self.current {
            let at = self.pos - 1;
            self.next();
            let by = self.factor();
            if by == 0.0 && op != '*' {
                self.fail("Division by zero", Some((at, 1)));
            }
            value = match op {
                '*' => value * by,
                '/' => value / by,
                _ => value % by,
            };
        }
        value
    }

    fn expr(&mut self) -> f64 {
        let mut value = self.term();
        while let Token::Infix(op @ ('+' | '-')) = self.current {
            self.next();
            let next = self.term();
            value = if op == '+' { value + next } else { value - next };
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MATH: MathOpts = MathOpts { scale: 6, base: 10, mode: None };

    fn m(src: &str) -> String {
        MATH.format(eval_math(src).unwrap())
    }

    #[test]
    fn math_matches_fish_formatting() {
        assert_eq!(m("1+2"), "3");
        assert_eq!(m("7/2"), "3.5");
        assert_eq!(m("2/3"), "0.666667");
        assert_eq!(m("2^10"), "1024");
        assert_eq!(m("0.1+0.2"), "0.3");
        assert_eq!(m("1e3"), "1000");
        assert_eq!(m("sqrt 16"), "4");
        assert_eq!(m("max 1,5,3"), "5");
        assert_eq!(m("1 + 2 * 3"), "7");
        assert_eq!(m("10 % 3"), "1");
        assert_eq!(MathOpts { scale: 0, ..MATH }.format(3.5), "3");
        assert_eq!(MathOpts { base: 16, ..MATH }.format(255.0), "0xff");
        assert!(eval_math("5 / 0").is_err());
    }

    /// The message, and the place it is shown at, as fish 4.10 gives them.
    #[test]
    fn errors_say_what_and_where() {
        let wrong = |src: &str| eval_math(src).map_err(|w| (w.msg, w.at, w.len)).unwrap_err();
        assert_eq!(wrong("abs(1,2)"), (TOO_MANY, 6, 2));
        assert_eq!(wrong("max()"), (TOO_FEW, 5, 0));
        assert_eq!(wrong("5 5"), (NO_OPERATOR, 1, 1));
        assert_eq!(wrong("12abc"), ("Unknown function", 2, 3));
        assert_eq!(wrong("1 / 0"), ("Division by zero", 2, 1));
    }

    #[test]
    fn numbers_take_underscores_hex_and_exponents() {
        assert_eq!(m("1_000 + 0xff + 1e2 + .5"), "1355.5");
        assert_eq!(m("0x1.8p1"), "3");
        assert!(eval_math("1e").is_err());
    }
}
