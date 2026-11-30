//! fish's syntax highlighting, for the `--fish` drop-in's `history` (fish 4.9
//! `builtin history search --color=always`, history.rs `format_history_record` →
//! highlight.rs `highlight_and_colorize`).
//!
//! !!! RUST-ONLY: zsh has no counterpart. The spec is fish's own code (vendor/fish):
//! the tokenizer (tokenizer.rs `next`, `read_string`, `PipeOrRedir`), the statement
//! structure the highlighter walks (ast.rs: job lists, `and`/`or` conjunctions,
//! decorated, block, if, switch, not and brace statements, with fish's rules for when
//! a keyword is one), the highlighter's visitor (highlight.rs `Highlighter`:
//! `color_command`, `color_as_argument`, `visit_keyword`, `visit_token`,
//! `visit_redirection`, `visit_variable_assignment`), `color_string_internal`,
//! `color_variable`, the cmdsub locator (parse_util.rs `locate_cmdsub`), and `colorize`
//! with the role → `fish_color_*` resolution (`resolve_spec_uncached`,
//! `get_highlight_var_name`, `get_fallback`). Highlighting here never does I/O
//! (`io_ok` false, as for history): no command validity, no path underlining.

use super::set_color::{transition, Face};

/// fish `HighlightRole`, the roles a history line can take.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Role {
    #[default]
    Normal,
    Error,
    Command,
    Keyword,
    End,
    Param,
    Option,
    Comment,
    Operator,
    Escape,
    Quote,
    Redirection,
}

impl Role {
    /// fish `get_highlight_var_name`.
    fn var(self) -> &'static str {
        match self {
            Role::Normal => "fish_color_normal",
            Role::Error => "fish_color_error",
            Role::Command => "fish_color_command",
            Role::Keyword => "fish_color_keyword",
            Role::End => "fish_color_end",
            Role::Param => "fish_color_param",
            Role::Option => "fish_color_option",
            Role::Comment => "fish_color_comment",
            Role::Operator => "fish_color_operator",
            Role::Escape => "fish_color_escape",
            Role::Quote => "fish_color_quote",
            Role::Redirection => "fish_color_redirection",
        }
    }

    /// fish `get_fallback`.
    fn fallback(self) -> Role {
        match self {
            Role::Keyword => Role::Command,
            Role::Option => Role::Param,
            _ => Role::Normal,
        }
    }
}

// ---------------------------------------------------------------------------
// The tokenizer (tokenizer.rs).
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Str,
    Pipe,
    Redirect,
    Background,
    AndAnd,
    OrOr,
    End,
    Comment,
    LeftBrace,
    RightBrace,
    Error,
}

#[derive(Clone, Copy, Debug)]
struct Tok {
    kind: Kind,
    start: usize,
    end: usize,
}

/// fish `tok_is_string_character` (with `ampersand-nobg-in-token`, on by default).
fn is_string_char(c: char, next: Option<char>) -> bool {
    match c {
        '\0' | ' ' | '\n' | '|' | '\t' | ';' | '\r' | '<' | '>' => false,
        '&' => next.is_some_and(|n| is_string_char(n, None)),
        _ => true,
    }
}

/// fish `quote_end`: the closing quote, or the `$` of a `$(` that ends a double-quoted
/// stretch.
fn quote_end(s: &[char], mut pos: usize, quote: char) -> Option<usize> {
    loop {
        pos += 1;
        let c = *s.get(pos)?;
        if c == '\\' {
            pos += 1;
        } else if c == quote || (quote == '"' && c == '$' && s.get(pos + 1) == Some(&'(')) {
            return Some(pos);
        }
    }
}

fn comment_end(s: &[char], mut pos: usize) -> usize {
    loop {
        pos += 1;
        if pos >= s.len() || s[pos] == '\n' {
            return pos.min(s.len());
        }
    }
}

/// The length of a pipe or redirection at the start of `s` (`PipeOrRedir::try_from`),
/// and whether it is a pipe.
fn pipe_or_redir(s: &[char]) -> Option<(usize, bool)> {
    let mut i = s.iter().take_while(|c| c.is_ascii_digit()).count();
    let has_fd = i > 0;
    let at = |i: usize| s.get(i).copied();
    match at(i)? {
        '|' => {
            if has_fd {
                return None;
            }
            i += 1;
            if at(i) == Some('&') {
                i += 1;
            }
            Some((i, true))
        }
        '>' => {
            i += 1;
            if at(i) == Some('>') {
                i += 1;
            }
            if at(i) == Some('|') {
                return Some((i + 1, true));
            }
            if at(i) == Some('&') {
                i += 1;
            } else if at(i) == Some('?') {
                i += 1;
            }
            Some((i, false))
        }
        '<' => {
            i += 1;
            if matches!(at(i), Some('&' | '?')) {
                i += 1;
            }
            Some((i, false))
        }
        '&' => {
            if has_fd {
                return None;
            }
            i += 1;
            match at(i) {
                Some('|') => Some((i + 1, true)),
                Some('>') => {
                    i += 1;
                    if at(i) == Some('>') {
                        i += 1;
                    }
                    if at(i) == Some('?') {
                        i += 1;
                    }
                    Some((i, false))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// fish `read_string`: the end of the word starting at `start` (incomplete constructs
/// run to the end, as with `accept_unfinished`), or `Err` with the position of a `)`
/// that closes nothing, which makes the word an error (`ClosingUnopenedSubshell`).
fn read_string(s: &[char], start: usize) -> Result<usize, usize> {
    let mut pos = start;
    let mut escaped = false;
    let mut parens: Vec<usize> = Vec::new();
    let mut braces = 0usize;
    let mut quoted_cmdsubs: Vec<usize> = Vec::new();
    let mut brackets = false;
    let mut token_begin = true;
    while pos < s.len() {
        let c = s[pos];
        if escaped {
            escaped = false;
        } else if c.is_ascii_alphabetic() {
        } else if c == '\\' {
            escaped = true;
        } else if c == '#' && token_begin {
            pos = comment_end(s, pos) - 1;
        } else if c == '(' {
            parens.push(pos);
        } else if c == '{' {
            braces += 1;
        } else if c == ')' {
            if parens.pop().is_none() {
                return Err(pos);
            }
            if quoted_cmdsubs.last() == Some(&parens.len()) {
                quoted_cmdsubs.pop();
                // the `$(` ended a double-quoted stretch, which resumes after the `)`
                match quote_end(s, pos, '"') {
                    Some(end) => {
                        if s[end] == '$' {
                            quoted_cmdsubs.push(parens.len());
                        }
                        pos = end;
                    }
                    None => return Ok(s.len()),
                }
            }
        } else if c == '}' {
            if braces == 0 {
                break;
            }
            braces -= 1;
        } else if c == '[' {
            if pos != start {
                brackets = true;
            }
        } else if c == ']' && brackets {
            brackets = false;
        } else if c == '\'' || c == '"' {
            match quote_end(s, pos, c) {
                Some(end) => {
                    if s[end] == '$' {
                        quoted_cmdsubs.push(parens.len());
                    }
                    pos = end;
                }
                None => return Ok(s.len()),
            }
        } else if parens.is_empty() && braces == 0 && !brackets && !is_string_char(c, s.get(pos + 1).copied()) {
            break;
        }
        token_begin = c == '(' || !is_string_char(c, s.get(pos + 1).copied());
        pos += 1;
    }
    Ok(pos)
}

/// fish `unescape_keyword`: a word made only of keyword characters, with its quotes
/// and backslashes taken out (an unclosed quote too), else nothing.
fn unescape_keyword(w: &[char]) -> String {
    if !w.iter().all(|&c| c.is_ascii_alphanumeric() || matches!(c, '\'' | '"' | '\\' | '\n' | '!')) {
        return String::new();
    }
    let mut out = String::new();
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < w.len() {
        let c = w[i];
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (_, '\\') => {
                i += 1;
                if let Some(&n) = w.get(i) {
                    if n != '\n' {
                        out.push(n);
                    }
                }
            }
            _ => out.push(c),
        }
        i += 1;
    }
    out
}

/// fish `parser_keywords_is_subcommand`: the words after which a command comes.
fn is_subcommand(word: &str) -> bool {
    matches!(word, "!" | "and" | "begin" | "builtin" | "command" | "else" | "exec" | "if" | "not" | "or" | "time" | "while")
}

/// fish's tokens of `s`, comments included.
fn tokenize(s: &[char]) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut pos = 0;
    let mut braces = 0usize;
    let mut at_cmd = true;
    loop {
        while pos < s.len() {
            if s[pos] == '\\' && s.get(pos + 1) == Some(&'\n') {
                pos += 2;
            } else if matches!(s[pos], ' ' | '\t') {
                pos += 1;
            } else {
                break;
            }
        }
        if pos >= s.len() {
            return out;
        }
        let start = pos;
        let c = s[pos];
        let next = s.get(pos + 1).copied();
        let mut push = |kind, len: usize, cmd: bool, pos: &mut usize, at_cmd: &mut bool| {
            out.push(Tok { kind, start, end: start + len });
            *pos = start + len;
            *at_cmd = cmd;
        };
        match c {
            '#' => {
                let end = comment_end(s, pos);
                push(Kind::Comment, end - start, at_cmd, &mut pos, &mut at_cmd);
            }
            '\r' | '\n' | ';' => push(Kind::End, 1, true, &mut pos, &mut at_cmd),
            '{' if at_cmd => {
                braces += 1;
                push(Kind::LeftBrace, 1, true, &mut pos, &mut at_cmd);
            }
            '}' => {
                let kind = if braces == 0 { Kind::Error } else { Kind::RightBrace };
                braces = braces.saturating_sub(1);
                push(kind, 1, false, &mut pos, &mut at_cmd);
            }
            '&' if next == Some('&') => push(Kind::AndAnd, 2, true, &mut pos, &mut at_cmd),
            '&' if matches!(next, Some('>' | '|')) => {
                let (len, pipe) = pipe_or_redir(&s[pos..]).unwrap_or((1, false));
                push(if pipe { Kind::Pipe } else { Kind::Redirect }, len, pipe, &mut pos, &mut at_cmd);
            }
            '&' => push(Kind::Background, 1, true, &mut pos, &mut at_cmd),
            '|' if next == Some('|') => push(Kind::OrOr, 2, true, &mut pos, &mut at_cmd),
            '|' => {
                let (len, _) = pipe_or_redir(&s[pos..]).unwrap_or((1, true));
                push(Kind::Pipe, len, true, &mut pos, &mut at_cmd);
            }
            '>' | '<' => {
                let (len, pipe) = pipe_or_redir(&s[pos..]).unwrap_or((1, false));
                push(if pipe { Kind::Pipe } else { Kind::Redirect }, len, pipe, &mut pos, &mut at_cmd);
            }
            _ => {
                // a number directly before `>`/`<`/`>|` is the redirection's descriptor
                let digits = s[pos..].iter().take_while(|c| c.is_ascii_digit()).count();
                if digits > 0 && matches!(s.get(pos + digits), Some('>' | '<')) {
                    if let Some((len, pipe)) = pipe_or_redir(&s[pos..]) {
                        push(if pipe { Kind::Pipe } else { Kind::Redirect }, len, pipe, &mut pos, &mut at_cmd);
                        continue;
                    }
                }
                match read_string(s, pos) {
                    // the word up to an unopened `)` is no token (fish colours only the
                    // error, the `)`), and the tokens go on after it
                    Err(paren) => {
                        out.push(Tok { kind: Kind::Error, start: paren, end: paren + 1 });
                        pos = paren + 1;
                        at_cmd = false;
                    }
                    Ok(end) if end == pos => push(Kind::Error, 1, false, &mut pos, &mut at_cmd),
                    Ok(end) => {
                        // (still a command's place after `and`, `command`, `NAME=value`…)
                        let w = &s[start..end];
                        let eq = w.iter().position(|&c| c == '=');
                        let cmd = at_cmd
                            && (is_subcommand(&unescape_keyword(w))
                                || eq.is_some_and(|e| e > 0 && w[..e].iter().all(|&c| valid_var_name_char(c))));
                        push(Kind::Str, end - start, cmd, &mut pos, &mut at_cmd);
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Argument colouring (highlight.rs `color_string_internal`, `color_variable`).
// ---------------------------------------------------------------------------

fn valid_var_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// parse_util `slice_length`: the length of the `[…]` at the start of `s`, 0 when there
/// is none, `None` when it does not close.
fn slice_length(s: &[char]) -> Option<usize> {
    if s.first() != Some(&'[') {
        return Some(0);
    }
    let mut depth = 0usize;
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            '\\' => i += 1,
            '\'' | '"' => match quote_end(s, i, s[i]) {
                Some(e) => i = e,
                None => return None,
            },
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn color_variable(s: &[char], colors: &mut [Role]) -> usize {
    let at = |i: usize| s.get(i).copied().unwrap_or('\0');
    let mut idx = 0;
    let mut dollars = 0;
    while at(idx) == '$' {
        let next = at(idx + 1);
        if next == '$' || valid_var_name_char(next) {
            colors[idx] = Role::Operator;
        } else if next == '(' {
            colors[idx] = Role::Operator;
            return idx + 1;
        } else {
            colors[idx] = Role::Error;
        }
        idx += 1;
        dollars += 1;
    }
    loop {
        if valid_var_name_char(at(idx)) {
            colors[idx] = Role::Operator;
            idx += 1;
        } else if at(idx) == '\\' && at(idx + 1) == '\n' {
            colors[idx] = Role::Operator;
            colors[idx + 1] = Role::Operator;
            idx += 2;
        } else {
            break;
        }
    }
    for _ in 0..dollars {
        match slice_length(&s[idx..]) {
            Some(len) if len > 0 => {
                colors[idx] = Role::Operator;
                colors[idx + len - 1] = Role::Operator;
                idx += len;
            }
            Some(_) => break,
            None => {
                let last = idx.min(colors.len() - 1);
                colors[..=last].fill(Role::Error);
                break;
            }
        }
    }
    idx
}

fn color_string_internal(s: &[char], base: Role, colors: &mut [Role]) {
    colors.fill(base);
    let n = s.len();
    if s.iter().collect::<String>() == "%self" {
        colors.fill(Role::Operator);
        return;
    }
    #[derive(PartialEq)]
    enum Mode {
        Unquoted,
        Single,
        Double,
    }
    let mut mode = Mode::Unquoted;
    let mut unclosed = None;
    let mut brackets: i32 = 0;
    let mut i = 0;
    while i < n {
        let c = s[i];
        match mode {
            Mode::Unquoted => {
                if c == '\\' {
                    let mut fill = Role::Escape;
                    let backslash = i;
                    let mut fill_end = backslash;
                    i += 1;
                    let e = s.get(i).copied().unwrap_or('\0');
                    if e == '\0' {
                        fill_end = i;
                        fill = Role::Error;
                    } else if matches!(e, '~' | '%') {
                        if i == 1 {
                            fill_end = i + 1;
                        }
                    } else if e == ',' {
                        if brackets != 0 {
                            fill_end = i + 1;
                        }
                    } else if "abefnrtv*?$(){}[]'\"<>^ \\#;|&".contains(e) || e == 'c' {
                        fill_end = i + 1;
                    } else if "uUxX01234567".contains(e) {
                        let (mut chars, mut base, mut max) = (2, 16, 0x7f_u32);
                        match e {
                            'u' => {
                                chars = 4;
                                max = 0xFFFF;
                                i += 1;
                            }
                            'U' => {
                                chars = 8;
                                max = 0x10FFFF;
                                i += 1;
                            }
                            'x' | 'X' => {
                                max = 0xFF;
                                i += 1;
                            }
                            _ => {
                                base = 8;
                                chars = 3;
                            }
                        }
                        let mut res: u64 = 0;
                        for _ in 0..chars {
                            let Some(d) = s.get(i).and_then(|c| c.to_digit(base)) else { break };
                            res = res * u64::from(base) + u64::from(d);
                            i += 1;
                        }
                        fill_end = i;
                        if res > u64::from(max) {
                            fill = Role::Error;
                        }
                        i -= 1;
                    }
                    colors[backslash..fill_end.min(n)].fill(fill);
                } else {
                    match c {
                        '~' if i == 0 => colors[i] = Role::Operator,
                        '$' => {
                            i += color_variable(&s[i..], &mut colors[i..]);
                            i = i.wrapping_sub(1);
                        }
                        '*' | '(' | ')' => colors[i] = Role::Operator,
                        '{' => {
                            colors[i] = Role::Operator;
                            brackets += 1;
                        }
                        '}' => {
                            colors[i] = Role::Operator;
                            brackets -= 1;
                        }
                        ',' if brackets > 0 => colors[i] = Role::Operator,
                        '\'' => {
                            colors[i] = Role::Quote;
                            unclosed = Some(i);
                            mode = Mode::Single;
                        }
                        '"' => {
                            colors[i] = Role::Quote;
                            unclosed = Some(i);
                            mode = Mode::Double;
                        }
                        _ => {}
                    }
                }
            }
            Mode::Single => {
                colors[i] = Role::Quote;
                if c == '\\' {
                    if matches!(s.get(i + 1), Some('\\' | '\'')) {
                        colors[i] = Role::Escape;
                        colors[i + 1] = Role::Escape;
                        i += 1;
                    }
                } else if c == '\'' {
                    mode = Mode::Unquoted;
                }
            }
            Mode::Double => {
                if colors[i] == base {
                    colors[i] = Role::Quote;
                }
                match c {
                    '"' => mode = Mode::Unquoted,
                    '\\' if i + 1 < n => {
                        if matches!(s[i + 1], '\\' | '"' | '\n' | '$') {
                            colors[i] = Role::Escape;
                            colors[i + 1] = Role::Escape;
                            i += 1;
                        }
                    }
                    '$' => {
                        i += color_variable(&s[i..], &mut colors[i..]);
                        i = i.wrapping_sub(1);
                    }
                    _ => {}
                }
            }
        }
        i = i.wrapping_add(1);
    }
    if mode != Mode::Unquoted {
        if let Some(u) = unclosed {
            colors[u] = Role::Error;
        }
    }
}

/// parse_util `locate_cmdsub` from `from`: the `(` and, when it closes, the `)` of the
/// next command substitution; `in_dq` says the scan starts inside double quotes (after
/// a quoted `$(…)`), and is left saying whether this one was quoted.
fn locate_cmdsub(s: &[char], from: usize, in_dq: &mut bool) -> Option<(usize, Option<usize>)> {
    let mut pos = from;
    if *in_dq {
        match quote_end(s, pos.saturating_sub(1), '"') {
            Some(e) if s[e] == '$' => pos = e,
            Some(e) => {
                *in_dq = false;
                pos = e + 1;
            }
            None => return None,
        }
    }
    let mut escaped = false;
    let mut token_begin = true;
    let mut depth = 0usize;
    let mut begin = None;
    let mut quoted_cmdsubs: Vec<usize> = Vec::new();
    while pos < s.len() {
        let c = s[pos];
        if escaped {
            escaped = false;
        } else if c == '\'' || c == '"' {
            match quote_end(s, pos, c) {
                Some(e) => {
                    if s[e] == '$' {
                        quoted_cmdsubs.push(depth);
                        if depth == 0 {
                            *in_dq = true;
                        }
                    } else if depth == 0 {
                        *in_dq = false;
                    }
                    pos = e;
                }
                None => break,
            }
        } else if c == '\\' {
            escaped = true;
        } else if c == '#' && token_begin {
            pos = comment_end(s, pos) - 1;
        } else if c == '(' {
            if depth == 0 && begin.is_none() {
                begin = Some(pos);
            }
            depth += 1;
        } else if c == ')' {
            if depth == 0 {
                return None;
            }
            depth -= 1;
            if depth == 0 {
                return begin.map(|b| (b, Some(pos)));
            }
            if quoted_cmdsubs.last() == Some(&depth) {
                quoted_cmdsubs.pop();
                match quote_end(s, pos, '"') {
                    Some(e) => {
                        if s[e] == '$' {
                            quoted_cmdsubs.push(depth);
                        }
                        pos = e;
                    }
                    None => break,
                }
            }
        }
        token_begin = c == '(' || !is_string_char(c, s.get(pos + 1).copied());
        pos += 1;
    }
    begin.map(|b| (b, None))
}

// ---------------------------------------------------------------------------
// The highlighter (highlight.rs `Highlighter` over ast.rs's statements).
// ---------------------------------------------------------------------------

struct Highlighter<'a> {
    s: &'a [char],
    toks: Vec<Tok>,
    i: usize,
    colors: Vec<Role>,
}

const BLOCK_ENDERS: &[&str] = &["end"];

impl<'a> Highlighter<'a> {
    fn new(s: &'a [char]) -> Self {
        let toks = tokenize(s);
        Highlighter { s, toks, i: 0, colors: vec![Role::Normal; s.len()] }
    }

    fn text(&self, t: Tok) -> String {
        self.s[t.start..t.end].iter().collect()
    }

    /// The `n`th token from here, comments skipped.
    fn peek(&self, n: usize) -> Option<Tok> {
        self.toks[self.i..].iter().filter(|t| t.kind != Kind::Comment).nth(n).copied()
    }

    /// The next token, colouring comments on the way.
    fn advance(&mut self) -> Option<Tok> {
        while let Some(t) = self.toks.get(self.i).copied() {
            self.i += 1;
            if t.kind == Kind::Comment {
                self.paint(t, Role::Comment);
                continue;
            }
            return Some(t);
        }
        None
    }

    fn paint(&mut self, t: Tok, role: Role) {
        self.colors[t.start..t.end].fill(role);
    }

    /// The keyword a token is, when it is a plain word (fish `ParseKeyword`).
    fn keyword(&self, t: Option<Tok>) -> Option<&'static str> {
        let t = t?;
        if t.kind != Kind::Str {
            return None;
        }
        const KW: &[&str] = &[
            "and", "begin", "builtin", "case", "command", "else", "end", "exec", "for", "function", "if", "in", "not", "!",
            "or", "switch", "time", "while",
        ];
        let text = unescape_keyword(&self.s[t.start..t.end]);
        KW.iter().copied().find(|k| *k == text)
    }

    fn is_str(&self, t: Option<Tok>) -> bool {
        t.is_some_and(|t| t.kind == Kind::Str)
    }

    fn is_help(&self, t: Option<Tok>) -> bool {
        t.is_some_and(|t| t.kind == Kind::Str && matches!(self.text(t).as_str(), "-h" | "--help"))
    }

    fn is_dash(&self, t: Option<Tok>) -> bool {
        t.is_some_and(|t| t.kind == Kind::Str && self.s[t.start] == '-')
    }

    fn color_command(&mut self, t: Tok) {
        let (a, b) = (t.start, t.end);
        color_string_internal(&self.s[a..b], Role::Command, &mut self.colors[a..b]);
    }

    fn color_argument(&mut self, t: Tok, options_allowed: bool) {
        let (a, b) = (t.start, t.end);
        let arg = &self.s[a..b];
        let base = if options_allowed && arg.first() == Some(&'-') { Role::Option } else { Role::Param };
        color_string_internal(arg, base, &mut self.colors[a..b]);
        let mut cursor = 0;
        let mut in_dq = false;
        while let Some((open, close)) = locate_cmdsub(arg, cursor, &mut in_dq) {
            self.colors[a + open] = Role::Operator;
            let end = close.unwrap_or(arg.len());
            if let Some(c) = close {
                self.colors[a + c] = Role::Operator;
            }
            let inner = &arg[open + 1..end];
            let sub = highlight(inner);
            self.colors[a + open + 1..a + end].copy_from_slice(&sub);
            match close {
                Some(c) => cursor = c + 1,
                None => break,
            }
        }
    }

    /// The word after a redirection operator; false when it is missing (a token that is
    /// not a word stands there, which is the error, and ends the statement).
    fn redirection(&mut self, oper: Tok) -> bool {
        self.paint(oper, Role::Redirection);
        if !self.is_str(self.peek(0)) {
            return !self.error_if_not_terminator();
        }
        let target = self.advance().unwrap();
        let mut dq = false;
        if locate_cmdsub(&self.s[target.start..target.end], 0, &mut dq).is_some_and(|(_, c)| c.is_some()) {
            self.color_argument(target, true);
        } else {
            self.paint(target, Role::Redirection);
        }
        true
    }

    /// The next token as the parse error it is when a word was needed, unless it ends
    /// the statement anyway (or there is none); true when it was one.
    fn error_if_not_terminator(&mut self) -> bool {
        match self.peek(0) {
            Some(t) if !matches!(t.kind, Kind::End | Kind::Pipe | Kind::AndAnd | Kind::OrOr | Kind::Background) => {
                self.advance();
                self.paint(t, Role::Error);
                true
            }
            _ => false,
        }
    }

    /// Arguments and redirections up to the end of the statement.
    fn args_or_redirs(&mut self, mut options_allowed: bool) {
        loop {
            match self.peek(0).map(|t| t.kind) {
                Some(Kind::Str) => {
                    let t = self.advance().unwrap();
                    self.color_argument(t, options_allowed);
                    if self.text(t) == "--" {
                        options_allowed = false;
                    }
                }
                Some(Kind::Redirect) => {
                    let t = self.advance().unwrap();
                    if !self.redirection(t) {
                        return;
                    }
                }
                _ => return,
            }
        }
    }

    /// `NAME=value` before a command (fish `variable_assignment_equals_pos`).
    fn assignment_eq(&self, t: Tok) -> Option<usize> {
        let w = &self.s[t.start..t.end];
        let eq = w.iter().position(|&c| c == '=')?;
        (eq > 0 && w[..eq].iter().all(|&c| valid_var_name_char(c))).then_some(eq)
    }

    fn assignments(&mut self) {
        while let Some(t) = self.peek(0).filter(|t| t.kind == Kind::Str) {
            let Some(eq) = self.assignment_eq(t) else { return };
            self.advance();
            self.color_argument(t, true);
            self.colors[t.start + eq] = Role::Operator;
        }
    }

    /// Statement terminators (`;`, newlines) before the next job.
    fn ends(&mut self) {
        while self.peek(0).is_some_and(|t| t.kind == Kind::End) {
            let t = self.advance().unwrap();
            self.paint(t, Role::End);
        }
    }

    /// A job list, up to one of `stop`'s keywords (left unread) or the input's end.
    fn job_list(&mut self, stop: &[&str]) {
        loop {
            self.ends();
            let Some(t) = self.peek(0) else { return };
            if let Some(k) = self.keyword(Some(t)) {
                if stop.contains(&k) {
                    return;
                }
            }
            if t.kind == Kind::RightBrace && stop.contains(&"}") {
                return;
            }
            let before = self.i;
            self.job_conjunction();
            if self.i == before {
                // a token no statement starts with
                let t = self.advance().unwrap();
                self.paint(t, Role::Error);
            }
        }
    }

    fn job_conjunction(&mut self) {
        let t = self.peek(0);
        if matches!(self.keyword(t), Some("and" | "or")) && !self.is_help(self.peek(1)) {
            let t = self.advance().unwrap();
            self.paint(t, Role::Operator);
        }
        self.job();
        while let Some(t) = self.peek(0).filter(|t| matches!(t.kind, Kind::AndAnd | Kind::OrOr)) {
            self.advance();
            self.paint(t, Role::Operator);
            self.ends();
            self.job();
        }
    }

    fn job(&mut self) {
        if self.keyword(self.peek(0)) == Some("time") && !self.is_dash(self.peek(1)) {
            let t = self.advance().unwrap();
            self.paint(t, Role::Operator);
        }
        self.assignments();
        let mut ok = self.statement();
        while let Some(t) = self.peek(0).filter(|t| t.kind == Kind::Pipe) {
            self.advance();
            self.paint(t, if ok { Role::End } else { Role::Error });
            self.ends();
            self.assignments();
            ok = self.statement();
        }
        if let Some(t) = self.peek(0).filter(|t| t.kind == Kind::Background) {
            self.advance();
            self.paint(t, Role::End);
        }
    }

    /// One statement; false when there was none, or it was an error (a `|` after it is
    /// one too).
    fn statement(&mut self) -> bool {
        let Some(t) = self.peek(0) else { return false };
        if t.kind == Kind::LeftBrace {
            self.advance();
            self.paint(t, Role::Keyword);
            self.job_list(&["}"]);
            if let Some(r) = self.peek(0).filter(|t| t.kind == Kind::RightBrace) {
                self.advance();
                self.paint(r, Role::Keyword);
            }
            self.args_or_redirs(true);
            return true;
        }
        if t.kind != Kind::Str {
            return false;
        }
        let kw = self.keyword(Some(t));
        // an `else` or `case` outside its block is a parse error whatever follows it:
        // coloured as one, and parsing goes on with the next word
        if matches!(kw, Some("else" | "case")) {
            self.advance();
            self.paint(t, Role::Error);
            return false;
        }
        // a block starter with help, or an option, or nothing after it, is a command
        // (ast.rs `allocate_populate_statement_contents`)
        if let Some(k) = kw {
            let next = self.peek(1);
            let as_command = if ["begin", "function", "if", "switch", "while"].contains(&k) {
                self.is_help(next)
            } else {
                self.is_dash(next)
            } || (!["begin", "end"].contains(&k) && next.is_none());
            if as_command {
                self.decorated();
                return true;
            }
        }
        match kw {
            Some("not" | "!") => {
                self.advance();
                self.paint(t, Role::Operator);
                if self.keyword(self.peek(0)) == Some("time") && !self.is_dash(self.peek(1)) {
                    let t = self.advance().unwrap();
                    self.paint(t, Role::Operator);
                }
                self.assignments();
                self.statement()
            }
            Some("for") => {
                self.advance();
                self.paint(t, Role::Keyword);
                if let Some(v) = self.peek(0).filter(|t| t.kind == Kind::Str) {
                    self.advance();
                    self.paint(v, Role::Param);
                }
                match self.peek(0) {
                    Some(i) if self.keyword(Some(i)) == Some("in") => {
                        self.advance();
                        self.paint(i, Role::Keyword);
                    }
                    // `for` needs its `in`: what stands there instead is the error
                    Some(other) if other.kind != Kind::End => {
                        self.advance();
                        self.paint(other, Role::Error);
                        return false;
                    }
                    _ => {}
                }
                self.args_or_redirs(true);
                self.block_rest();
                true
            }
            Some("while") => {
                self.advance();
                self.paint(t, Role::Keyword);
                self.job_conjunction();
                self.andor_jobs();
                self.block_rest();
                true
            }
            Some("function") => {
                self.advance();
                self.paint(t, Role::Keyword);
                // (it needs its name)
                if !self.is_str(self.peek(0)) && self.error_if_not_terminator() {
                    return false;
                }
                self.args_or_redirs(true);
                self.block_rest();
                true
            }
            Some("begin") => {
                self.advance();
                self.paint(t, Role::Keyword);
                self.block_rest();
                true
            }
            Some("if") => {
                self.if_statement();
                true
            }
            Some("switch") => {
                self.switch_statement();
                true
            }
            // 'end' is forbidden as a command (ast.rs)
            Some("end") => {
                self.advance();
                self.paint(t, Role::Error);
                false
            }
            _ => {
                self.decorated();
                true
            }
        }
    }

    /// `and`/`or` jobs after a `while`/`if` condition (fish `AndorJobList`).
    fn andor_jobs(&mut self) {
        loop {
            let save = self.i;
            self.ends();
            let t = self.peek(0);
            if matches!(self.keyword(t), Some("and" | "or")) && self.is_str(self.peek(1)) && !self.is_help(self.peek(1)) {
                self.job_conjunction();
            } else {
                self.i = save;
                return;
            }
        }
    }

    /// A block's body, `end` and what follows it.
    fn block_rest(&mut self) {
        self.job_list(BLOCK_ENDERS);
        self.end_keyword();
    }

    fn end_keyword(&mut self) {
        if self.keyword(self.peek(0)) == Some("end") {
            let t = self.advance().unwrap();
            self.paint(t, Role::Keyword);
            self.args_or_redirs(true);
        }
    }

    fn if_statement(&mut self) {
        let t = self.advance().unwrap();
        self.paint(t, Role::Keyword);
        self.job_conjunction();
        self.andor_jobs();
        self.job_list(&["else", "end"]);
        while self.keyword(self.peek(0)) == Some("else") {
            let e = self.advance().unwrap();
            self.paint(e, Role::Keyword);
            if self.keyword(self.peek(0)) == Some("if") {
                let i = self.advance().unwrap();
                self.paint(i, Role::Keyword);
                self.job_conjunction();
                self.andor_jobs();
            }
            self.job_list(&["else", "end"]);
        }
        self.end_keyword();
    }

    fn switch_statement(&mut self) {
        let t = self.advance().unwrap();
        self.paint(t, Role::Keyword);
        if let Some(a) = self.peek(0).filter(|t| t.kind == Kind::Str) {
            self.advance();
            self.color_argument(a, true);
        }
        self.ends();
        while self.keyword(self.peek(0)) == Some("case") {
            let c = self.advance().unwrap();
            self.paint(c, Role::Keyword);
            while let Some(a) = self.peek(0).filter(|t| t.kind == Kind::Str) {
                self.advance();
                self.color_argument(a, true);
            }
            self.job_list(&["case", "end"]);
        }
        self.end_keyword();
    }

    fn decorated(&mut self) {
        let t = self.peek(0).unwrap();
        if matches!(self.keyword(Some(t)), Some("command" | "builtin" | "exec"))
            && self.is_str(self.peek(1))
            && !self.is_dash(self.peek(1))
        {
            self.advance();
            self.paint(t, Role::Keyword);
        }
        let cmd = self.advance().unwrap();
        self.color_command(cmd);
        self.args_or_redirs(true);
    }

    fn run(mut self) -> Vec<Role> {
        self.job_list(&[]);
        // anything left (a stray `end`, `}`), as fish's error ranges
        while let Some(t) = self.advance() {
            self.paint(t, if t.kind == Kind::End { Role::End } else { Role::Error });
        }
        for t in &self.toks {
            if t.kind == Kind::Error {
                self.colors[t.start..t.end].fill(Role::Error);
            }
        }
        self.colors
    }
}

/// The role of each character of `text` (fish `highlight_shell` without I/O).
pub fn highlight(text: &[char]) -> Vec<Role> {
    Highlighter::new(text).run()
}

/// fish `colorize`: `text` with the escape sequences of its highlighting, each role's
/// face taken from its `fish_color_*` variable, else its fallback's, else
/// `fish_color_normal`, else the terminal's (`resolve_spec_uncached`).
pub fn colorize(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let roles = highlight(&chars);
    let mut faces: std::collections::HashMap<Role, Face> = std::collections::HashMap::new();
    let mut face_of = |role: Role| -> Face {
        *faces.entry(role).or_insert_with(|| {
            let mut chain = vec![role, role.fallback(), Role::Normal];
            chain.dedup();
            chain
                .iter()
                .find_map(|r| {
                    let words = crate::ported::params::getaparam(r.var())
                        .or_else(|| crate::ported::params::getsparam(r.var()).map(|v| vec![v]))?;
                    if words.iter().all(String::is_empty) {
                        return None;
                    }
                    Face::from_words(&words)
                })
                .unwrap_or(Face::DEFAULT)
                .without_background()
        })
    };
    let mut out = String::new();
    let mut now = Face::DEFAULT;
    let mut last_role = Role::Normal;
    for (i, &c) in chars.iter().enumerate() {
        let role = roles[i];
        if role != last_role {
            let (sgr, after) = transition(now, face_of(role));
            out.push_str(&sgr);
            now = after;
            last_role = role;
        }
        if i + 1 == chars.len() && c == '\n' {
            let (sgr, after) = transition(now, Face::DEFAULT);
            out.push_str(&sgr);
            now = after;
        }
        out.push(c);
    }
    out.push_str(&transition(now, Face::DEFAULT).0);
    out
}

/// `__fish_colorize LINE…`: each line highlighted as fish colours it, one per line.
pub fn run(argv: &[String]) -> i32 {
    let mut out = String::new();
    for line in &argv[1..] {
        out.push_str(&colorize(line));
        out.push('\n');
    }
    print!("{out}");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roles(s: &str) -> String {
        let chars: Vec<char> = s.chars().collect();
        highlight(&chars)
            .iter()
            .map(|r| match r {
                Role::Normal => ' ',
                Role::Error => 'E',
                Role::Command => 'c',
                Role::Keyword => 'k',
                Role::End => ';',
                Role::Param => 'p',
                Role::Option => 'o',
                Role::Comment => '#',
                Role::Operator => '$',
                Role::Escape => '\\',
                Role::Quote => 'q',
                Role::Redirection => '>',
            })
            .collect()
    }

    #[test]
    fn statements_take_fish_roles() {
        assert_eq!(roles("echo hi $HOME \"q\" | grep -v x > /dev/null"), "cccc pp $$$$$ qqq ; cccc oo p > >>>>>>>>>");
        assert_eq!(roles("ls -la ~/x; and set -l a (count 1 2)"), "cc ooo $pp; $$$ ccc oo p $ccccc p p$");
        assert_eq!(roles("nosuchcmd --opt # comment"), "ccccccccc ooooo #########");
        assert_eq!(roles("for i in 1 2; echo $i; end"), "kkk p kk p p; cccc $$; kkk");
        assert_eq!(roles("command ls; command -v ls"), "kkkkkkk cc; ccccccc oo pp");
    }

    #[test]
    fn quotes_escapes_and_substitutions() {
        assert_eq!(roles("echo 'a\\'b' \"x$y\\\"\" a\\ b"), "cccc qq\\\\qq qq$$\\\\q p\\\\p");
        assert_eq!(roles("echo \"$(date)\""), "cccc q$$cccc$q");
        assert_eq!(roles("echo 'open"), "cccc Eqqqq");
    }
}
