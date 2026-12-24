//! fish's syntax checker, for the `--fish` drop-in: is this text a fish program, and
//! if not, which characters are wrong and what does fish say about them.
//!
//! !!! RUST-ONLY: zsh has no counterpart. The spec is fish 4.10: the tokenizer
//! (`tokenizer.rs`), the grammar (`ast.rs`, `Populator`) and the checks made on the
//! finished tree (`parse_util.rs`, `detect_parse_errors_in_ast`). It runs over a whole
//! input before [`super::parse`] translates it, so a script with an error anywhere runs
//! nothing, and the translator only reads text fish accepts.

use super::highlight::{comment_end, is_string_char, is_subcommand, pipe_or_redir, quote_end, unescape_keyword, valid_var_name_char};
use unicode_width::UnicodeWidthChar;

/// Characters `start..end` of the source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub(super) fn to(self, last: Span) -> Span {
        Span { start: self.start.min(last.start), end: self.end.max(last.end) }
    }
}

/// One error, as fish's `ParseError`.
#[derive(Clone, Debug, PartialEq)]
pub struct SyntaxError {
    pub text: String,
    /// Where it is, in characters; `None` at the end of the input, where fish shows no
    /// source line.
    pub at: Option<(usize, usize)>,
    /// More input could complete the program (fish `ParseIssue::incomplete`): a prompt
    /// keeps reading instead of reporting it.
    pub incomplete: bool,
}

/// Why the tokenizer stopped (`TokenizerError`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum TokError {
    Quote,
    Subshell,
    Slice,
    Escape,
    Redirect,
    Pipe,
    UnopenedParen,
    UnopenedBrace,
    Brace,
    /// `Unexpected 'X' found, expecting 'Y'`
    Mismatch(char, char),
}

impl TokError {
    fn text(self) -> String {
        match self {
            TokError::Quote => "Unexpected end of string, quotes are not balanced".into(),
            TokError::Subshell => "Unexpected end of string, expecting ')'".into(),
            TokError::Slice => "Unexpected end of string, square brackets do not match".into(),
            TokError::Escape => "Unexpected end of string, incomplete escape sequence".into(),
            TokError::Redirect => "Invalid input/output redirection".into(),
            TokError::Pipe => "Cannot use stdin (fd 0) as pipe output".into(),
            TokError::UnopenedParen => "Unexpected ')' for unopened parenthesis".into(),
            TokError::UnopenedBrace => "Unexpected '}' for unopened brace".into(),
            TokError::Brace => "Unexpected end of string, incomplete parameter expansion".into(),
            TokError::Mismatch(found, wanted) => format!("Unexpected '{found}' found, expecting '{wanted}'"),
        }
    }

    fn unfinished(self) -> bool {
        matches!(self, TokError::Quote | TokError::Subshell)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Str,
    Pipe,
    Redirect,
    Background,
    AndAnd,
    OrOr,
    End,
    LeftBrace,
    RightBrace,
    /// The end of the input.
    Terminate,
    Error(TokError),
}

/// fish's `ParseToken`.
#[derive(Clone, Debug)]
pub(super) struct Token {
    pub(super) kind: Kind,
    pub(super) span: Span,
    /// The keyword the word is, or empty.
    pub(super) keyword: &'static str,
    dash: bool,
    help: bool,
    double_dash: bool,
    pub(super) newline: bool,
    /// Where the `=` of a word like `a=b` is.
    pub(super) equals: Option<usize>,
}

impl Token {
    /// `user_presentable_description`.
    fn describe(&self) -> String {
        if self.keyword.is_empty() {
            describe_kind(self.kind).to_string()
        } else {
            format!("keyword: '{}'", self.keyword)
        }
    }

    fn dash_word(&self) -> bool {
        self.kind == Kind::Str && self.dash
    }

    fn double_dash_word(&self) -> bool {
        self.kind == Kind::Str && self.double_dash
    }
}

/// `token_type_user_presentable_description` of a token that is no keyword.
fn describe_kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Str => "a string",
        Kind::Pipe => "a pipe",
        Kind::Redirect => "a redirection",
        Kind::Background => "a '&'",
        Kind::LeftBrace => "a '{'",
        Kind::RightBrace => "a '}'",
        Kind::AndAnd => "'&&'",
        Kind::OrOr => "'||'",
        Kind::End => "end of the statement",
        Kind::Terminate => "end of the input",
        Kind::Error(_) => "an incomplete token",
    }
}

const KEYWORDS: &[&str] = &[
    "!", "and", "begin", "builtin", "case", "command", "else", "end", "exec", "for", "function", "if", "in", "not", "or", "switch", "time",
    "while",
];

/// `variable_assignment_equals_pos`.
fn equals_pos(word: &[char]) -> Option<usize> {
    let name = word.iter().take_while(|&&c| valid_var_name_char(c)).count();
    (name > 0 && word.get(name) == Some(&'=')).then_some(name)
}

// ---------------------------------------------------------------------------
// The tokenizer
// ---------------------------------------------------------------------------

/// Every token of `s`, the last one [`Kind::Terminate`] (after a [`Kind::Error`], if
/// there was one).
pub(super) fn tokenize(s: &[char]) -> Vec<Token> {
    let mut out = Vec::new();
    let mut pos = 0;
    let mut continue_after_comment = false;
    let (mut at_command, mut after_time, mut braces) = (true, false, 0usize);
    let blank = |c: char| c != '\n' && (matches!(c, ' ' | '\t' | '\r') || c.is_whitespace());
    loop {
        loop {
            if s.get(pos) == Some(&'\\') && s.get(pos + 1) == Some(&'\n') {
                pos += 2;
                continue_after_comment = true;
            } else if s.get(pos).is_some_and(|&c| blank(c)) {
                pos += 1;
            } else {
                break;
            }
        }
        while s.get(pos) == Some(&'#') {
            pos = comment_end(s, pos);
            // (a comment between a `\` continuation and the rest of the line)
            if s.get(pos) == Some(&'\n') && continue_after_comment {
                pos += 1;
            }
            while s.get(pos).is_some_and(|&c| blank(c)) {
                pos += 1;
            }
        }
        continue_after_comment = false;
        let start = pos;
        let (mut now_command, mut now_time) = (false, false);
        let fixed = |kind, len: usize| (kind, Span { start, end: start + len });
        let Some(&c) = s.get(pos).filter(|&&c| c != '\0') else {
            out.push(token(s, Kind::Terminate, Span { start, end: start }));
            return out;
        };
        let next = s.get(pos + 1).copied();
        let (kind, span) = match c {
            '\r' | '\n' | ';' => {
                now_command = true;
                pos += 1;
                while matches!(s.get(pos), Some('\n' | '\r' | ' ' | '\t')) {
                    pos += 1;
                }
                fixed(Kind::End, 1)
            }
            '{' if at_command => {
                braces += 1;
                now_command = true;
                pos += 1;
                fixed(Kind::LeftBrace, 1)
            }
            '}' if braces == 0 => fixed(Kind::Error(TokError::UnopenedBrace), 1),
            '}' => {
                braces -= 1;
                pos += 1;
                fixed(Kind::RightBrace, 1)
            }
            '&' | '|' if next == Some(c) => {
                now_command = true;
                pos += 2;
                fixed(if c == '&' { Kind::AndAnd } else { Kind::OrOr }, 2)
            }
            '&' if !matches!(next, Some('>' | '|')) => {
                now_command = true;
                pos += 1;
                fixed(Kind::Background, 1)
            }
            _ => match pipe_or_redir(&s[pos..]) {
                Some((len, is_pipe)) => {
                    let digits: String = s[pos..].iter().take_while(|c| c.is_ascii_digit()).collect();
                    let fd = digits.parse::<i32>();
                    if matches!(c, '>' | '<') || !is_pipe || fd != Ok(0) {
                        now_command = is_pipe && c != '>';
                        pos += len;
                        fixed(if is_pipe { Kind::Pipe } else { Kind::Redirect }, len)
                    } else {
                        fixed(Kind::Error(TokError::Pipe), len)
                    }
                }
                None => match read_string(s, start) {
                    Ok(end) => {
                        pos = end;
                        if at_command {
                            let word = &s[start..end];
                            let keyword = unescape_keyword(word);
                            now_time = keyword == "time";
                            now_command =
                                is_subcommand(&keyword) || equals_pos(word).is_some() || (after_time && word == ['-', '-']);
                        }
                        (Kind::Str, Span { start, end })
                    }
                    Err((error, span)) => (Kind::Error(error), span),
                },
            },
        };
        at_command = now_command;
        after_time = now_time;
        out.push(token(s, kind, span));
        if matches!(kind, Kind::Error(_)) {
            out.push(token(s, Kind::Terminate, Span { start: s.len(), end: s.len() }));
            return out;
        }
    }
}

fn token(s: &[char], kind: Kind, span: Span) -> Token {
    let word: &[char] = if kind == Kind::Str { &s[span.start..span.end] } else { &[] };
    let keyword = if word.is_empty() { String::new() } else { unescape_keyword(word) };
    Token {
        kind,
        span,
        keyword: KEYWORDS.iter().find(|k| **k == keyword).copied().unwrap_or(""),
        dash: word.first() == Some(&'-'),
        help: word == ['-', 'h'] || word.iter().collect::<String>() == "--help",
        double_dash: word == ['-', '-'],
        newline: kind == Kind::End && s[span.start] == '\n',
        equals: equals_pos(word),
    }
}

/// `read_string`: the end of the word at `start`, or what is wrong with it.
fn read_string(s: &[char], start: usize) -> Result<usize, (TokError, Span)> {
    let one = |at: usize| Span { start: at, end: at + 1 };
    // the open `(`, `{` and `[`, and the depth of `(` each quoted `$(` was opened at
    let mut open: Vec<(char, usize)> = Vec::new();
    let mut quoted: Vec<(usize, usize)> = Vec::new();
    let parens = |open: &[(char, usize)]| open.iter().filter(|(c, _)| *c == '(').count();
    let mut pos = start;
    let mut token_begin = true;
    while pos < s.len() {
        let c = s[pos];
        match c {
            '\\' => {
                if pos + 1 >= s.len() {
                    return Err((TokError::Escape, Span { start: pos, end: pos }));
                }
                pos += 1;
            }
            '#' if token_begin => pos = comment_end(s, pos) - 1,
            '(' | '{' => open.push((c, pos)),
            ')' => {
                match open.pop() {
                    Some(('(', _)) => {}
                    Some(('{', _)) => return Err((TokError::Mismatch(')', '}'), one(pos))),
                    Some(_) => return Err((TokError::Mismatch(')', ']'), one(pos))),
                    None => return Err((TokError::UnopenedParen, one(pos))),
                }
                // the double quotes a `$(` interrupted go on after its `)`
                if quoted.last().is_some_and(|q| q.0 == parens(&open)) {
                    let (depth, quote) = quoted.pop().unwrap_or_default();
                    let Some(end) = quote_end(s, pos, '"') else {
                        return Err((TokError::Quote, Span { start: quote, end: quote }));
                    };
                    if s[end] == '$' {
                        quoted.push((depth, quote));
                    }
                    pos = end;
                }
            }
            '}' => match open.pop() {
                Some(('{', _)) => {}
                Some(('(', _)) => return Err((TokError::Mismatch('}', ')'), one(pos))),
                Some(_) => return Err((TokError::Mismatch('}', ']'), one(pos))),
                None => break,
            },
            '[' if pos != start => open.push((c, pos)),
            ']' if open.last().is_some_and(|o| o.0 == '[') => {
                open.pop();
            }
            '\'' | '"' => {
                let Some(end) = quote_end(s, pos, c) else {
                    return Err((TokError::Quote, one(pos)));
                };
                if s[end] == '$' {
                    quoted.push((parens(&open), pos));
                }
                pos = end;
            }
            _ if open.is_empty() && !is_string_char(c, s.get(pos + 1).copied()) => break,
            _ => {}
        }
        token_begin = c == '(' || !is_string_char(c, s.get(pos + 1).copied());
        pos += 1;
    }
    match open.last() {
        Some(&('(', at)) => Err((TokError::Subshell, one(at))),
        Some(&('{', at)) => Err((TokError::Brace, one(at))),
        Some(&(_, at)) => Err((TokError::Slice, one(at))),
        None => Ok(pos.min(s.len())),
    }
}

// ---------------------------------------------------------------------------
// The tree: the parts of ast.rs's nodes that the checks and the translator look at
// ---------------------------------------------------------------------------

pub(super) struct Conjunction {
    /// `and` or `or` in front, and where.
    pub decorator: Option<(&'static str, Span)>,
    pub job: Job,
    /// Each `&&` or `||` and the job after it.
    pub rest: Vec<(&'static str, Span, Job)>,
}

pub(super) struct Job {
    pub span: Span,
    pub timed: bool,
    pub stages: Vec<Stage>,
    pub background: bool,
}

/// One statement of a pipeline.
pub(super) struct Stage {
    /// The `NAME=value` words in front.
    pub assigns: Vec<Span>,
    pub statement: Statement,
    /// The pipe after it.
    pub pipe: Option<Span>,
}

/// An argument, or a redirection and its target.
#[derive(Clone, Copy)]
pub(super) enum Arg {
    Word(Span),
    Redir(Span, Span),
}

impl Arg {
    pub(super) fn word(self) -> Option<Span> {
        match self {
            Arg::Word(w) => Some(w),
            Arg::Redir(..) => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Form {
    For,
    While,
    Function,
    Begin,
    Brace,
    If,
    Switch,
}

pub(super) enum Statement {
    Command {
        /// `command`, `builtin` or `exec` in front (a `--` between them is dropped).
        decoration: Option<Span>,
        span: Span,
        command: Span,
        args: Vec<Arg>,
    },
    Not {
        timed: bool,
        assigns: Vec<Span>,
        inner: Box<Statement>,
    },
    Block {
        form: Form,
        /// From the keyword through the closing `end` or `}`.
        span: Span,
        /// Words of the header: a loop's variable and list, a function's name and
        /// options, a `switch`'s subject.
        header: Vec<Span>,
        parts: Vec<Part>,
        /// What follows the closing `end` or `}`: redirections (an argument is an error).
        tail: Vec<Arg>,
    },
}

/// One piece of a compound statement, in source order.
pub(super) enum Part {
    /// A condition: it cannot run in the background.
    Condition(Conjunction),
    /// The `and` / `or` lines after a condition.
    Tail(Vec<Conjunction>),
    Jobs(Vec<Conjunction>),
    /// The patterns of a `case`.
    Words(Vec<Span>),
}

struct Parser<'a> {
    src: &'a [char],
    tokens: Vec<Token>,
    pos: usize,
    /// Blocks whose header is read and whose `end` is not.
    open: usize,
}

type Parsed<T> = Result<T, SyntaxError>;

impl<'a> Parser<'a> {
    fn peek(&self, ahead: usize) -> &Token {
        &self.tokens[(self.pos + ahead).min(self.tokens.len() - 1)]
    }

    fn kind(&self) -> Kind {
        self.peek(0).kind
    }

    /// Take the next token.
    fn take(&mut self) -> Span {
        let span = self.peek(0).span;
        self.pos = (self.pos + 1).min(self.tokens.len() - 1);
        span
    }

    /// An error at `tok`. The end of the input has no place in the source.
    fn error_at<T>(&self, tok: &Token, text: String) -> Parsed<T> {
        // (more text could finish an open block, quote or substitution, and a job after `|`,
        // `&&` or `||`; a word still missing elsewhere, `not` or `echo >`, is just an error)
        let connected = self.pos > 0 && matches!(self.tokens[self.pos - 1].kind, Kind::Pipe | Kind::AndAnd | Kind::OrOr);
        let incomplete = match tok.kind {
            Kind::Terminate => self.open > 0 || connected,
            Kind::Error(e) => e.unfinished(),
            _ => false,
        };
        Err(SyntaxError { text, at: (tok.kind != Kind::Terminate).then_some((tok.span.start, tok.span.end - tok.span.start)), incomplete })
    }

    fn expected<T>(&self, what: &str) -> Parsed<T> {
        let tok = self.peek(0);
        self.error_at(tok, format!("Expected {what}, but found {}", tok.describe()))
    }

    fn expect_kind(&mut self, kind: Kind) -> Parsed<Span> {
        if self.kind() == kind {
            Ok(self.take())
        } else {
            self.expected(describe_kind(kind))
        }
    }

    /// Skip the newlines and, for most lists, the semicolons between the items of a list.
    fn chomp(&mut self, semicolons: bool) {
        while self.kind() == Kind::End && (semicolons || self.peek(0).newline) {
            self.take();
        }
    }

    /// The whole input (`populate_list` with `exhaust_stream`).
    fn program(&mut self) -> Parsed<Vec<Conjunction>> {
        let jobs = self.job_list()?;
        if self.kind() == Kind::Terminate {
            return Ok(jobs);
        }
        self.excess_token()
    }

    /// `consume_excess_token_generating_error`.
    fn excess_token<T>(&mut self) -> Parsed<T> {
        let tok = self.peek(0).clone();
        let text = match (tok.kind, tok.keyword) {
            (Kind::Str, "case") => "'case' builtin not inside of switch block".to_string(),
            (Kind::Str, "end") => "'end' outside of a block".to_string(),
            (Kind::Str, "else") => "'else' builtin not inside of if block".to_string(),
            (Kind::Error(e), _) => e.text(),
            (Kind::Redirect, _) if self.peek(1).kind == Kind::Str => {
                let span = tok.span.to(self.peek(1).span);
                return Err(SyntaxError {
                    text: "Expected a string, but found a redirection".to_string(),
                    at: Some((span.start, span.end - span.start)),
                    incomplete: false,
                });
            }
            _ => format!("Expected a string, but found {}", tok.describe()),
        };
        self.error_at(&tok, text)
    }

    fn job_list(&mut self) -> Parsed<Vec<Conjunction>> {
        let mut jobs = Vec::new();
        loop {
            self.chomp(true);
            let tok = self.peek(0);
            if !(tok.kind == Kind::LeftBrace || tok.kind == Kind::Str && !matches!(tok.keyword, "case" | "end" | "else")) {
                return Ok(jobs);
            }
            jobs.push(self.conjunction()?);
        }
    }

    fn conjunction(&mut self) -> Parsed<Conjunction> {
        let keyword = self.peek(0).keyword;
        let decorator =
            (matches!(keyword, "and" | "or") && !self.peek(1).help).then(|| (keyword, self.take()));
        let job = self.job()?;
        let mut rest = Vec::new();
        while matches!(self.kind(), Kind::AndAnd | Kind::OrOr) {
            let word = if self.kind() == Kind::AndAnd { "&&" } else { "||" };
            let span = self.take();
            self.chomp(false);
            rest.push((word, span, self.job()?));
        }
        if self.kind() == Kind::End {
            self.take();
        }
        Ok(Conjunction { decorator, job, rest })
    }

    fn job(&mut self) -> Parsed<Job> {
        let first = self.peek(0).span;
        let timed = self.time();
        let assigns = self.variables();
        let mut stages = vec![Stage { assigns, statement: self.statement()?, pipe: None }];
        while self.kind() == Kind::Pipe {
            let next = self.peek(1);
            if matches!(next.keyword, "and" | "or") {
                return self.error_at(next, pipeline_error(next.keyword));
            }
            let pipe = self.take();
            if let Some(before) = stages.last_mut() {
                before.pipe = Some(pipe);
            }
            self.chomp(false);
            let assigns = self.variables();
            stages.push(Stage { assigns, statement: self.statement()?, pipe: None });
        }
        let background = self.kind() == Kind::Background;
        if background {
            self.take();
        }
        // (the last token taken is the last one of the job)
        Ok(Job { span: first.to(self.tokens[self.pos.max(1) - 1].span), timed, stages, background })
    }

    /// `TimeDecorator`: is the job timed?
    fn time(&mut self) -> bool {
        if self.peek(0).keyword != "time" {
            return false;
        }
        let next = self.peek(1);
        let separated = next.double_dash_word();
        if if separated { !matches!(self.peek(2).kind, Kind::Str | Kind::LeftBrace) } else { next.dash_word() } {
            return false;
        }
        self.take();
        if separated {
            self.take();
        }
        true
    }

    /// `VariableAssignmentList`.
    fn variables(&mut self) -> Vec<Span> {
        let mut assigns = Vec::new();
        while self.peek(0).equals.is_some() && matches!(self.peek(1).kind, Kind::Str | Kind::LeftBrace) {
            assigns.push(self.take());
        }
        assigns
    }

    /// `allocate_populate_statement`.
    fn statement(&mut self) -> Parsed<Statement> {
        let tok = self.peek(0).clone();
        if tok.kind == Kind::LeftBrace {
            return self.brace_block();
        }
        if tok.kind != Kind::Str {
            return self.expected("a command");
        }
        if let Some(eq) = tok.equals {
            let word = &self.src[tok.span.start..tok.span.end];
            let text = |part: &[char]| part.iter().collect::<String>();
            return self.error_at(
                &tok,
                format!("Unsupported use of '='. In fish, please use 'set {} {}'.", text(&word[..eq]), text(&word[eq + 1..])),
            );
        }
        // a block keyword asked for help, or alone at the end, is an ordinary command
        let next = self.peek(1);
        let plain = if matches!(tok.keyword, "begin" | "function" | "if" | "switch" | "while") { next.help } else { next.dash_word() };
        if plain || (!matches!(tok.keyword, "begin" | "end") && next.kind == Kind::Terminate) {
            return self.command();
        }
        match tok.keyword {
            "not" | "!" => {
                self.take();
                let timed = self.time();
                let assigns = self.variables();
                Ok(Statement::Not { timed, assigns, inner: Box::new(self.statement()?) })
            }
            "for" | "while" | "function" | "begin" => self.block(tok.keyword),
            "if" => self.if_statement(),
            "switch" => self.switch_statement(),
            "end" => self.expected("a command"),
            _ => self.command(),
        }
    }

    fn command(&mut self) -> Parsed<Statement> {
        let first = self.peek(0).span;
        let mut decoration = None;
        if matches!(self.peek(0).keyword, "command" | "builtin" | "exec") {
            let next = self.peek(1);
            let separated = next.double_dash_word();
            if if separated { self.peek(2).kind == Kind::Str } else { next.kind == Kind::Str && !next.dash } {
                decoration = Some(self.take());
                if separated {
                    self.take();
                }
            }
        }
        let command = self.expect_kind(Kind::Str)?;
        let args = self.args_or_redirections()?;
        if self.kind() == Kind::LeftBrace {
            return self.expected("end of the statement");
        }
        Ok(Statement::Command { decoration, span: first.to(self.tokens[self.pos - 1].span), command, args })
    }

    fn args_or_redirections(&mut self) -> Parsed<Vec<Arg>> {
        let mut args = Vec::new();
        loop {
            match self.kind() {
                Kind::Str => args.push(Arg::Word(self.take())),
                Kind::Redirect => {
                    let op = self.take();
                    args.push(Arg::Redir(op, self.expect_kind(Kind::Str)?));
                }
                _ => return Ok(args),
            }
        }
    }

    fn words(&mut self) -> Vec<Span> {
        let mut words = Vec::new();
        while self.kind() == Kind::Str {
            words.push(self.take());
        }
        words
    }

    /// The `end` of the block whose keyword is `opener`, and what follows it.
    fn end(&mut self, opener: Span, what: &str) -> Parsed<(Span, Vec<Arg>)> {
        let tok = self.peek(0);
        if tok.keyword == "end" {
            let span = opener.to(self.take());
            self.open -= 1;
            return Ok((span, self.args_or_redirections()?));
        }
        if tok.kind == Kind::Error(TokError::UnopenedBrace) {
            return self.error_at(tok, TokError::UnopenedBrace.text());
        }
        if matches!(tok.keyword, "case" | "else") {
            return self.excess_token();
        }
        let incomplete = tok.kind == Kind::Terminate || matches!(tok.kind, Kind::Error(e) if e.unfinished());
        Err(SyntaxError {
            text: format!("Missing end to balance this {what}"),
            at: Some((opener.start, opener.end - opener.start)),
            incomplete,
        })
    }

    fn block(&mut self, keyword: &str) -> Parsed<Statement> {
        let opener = self.take();
        let (mut header, mut parts) = (Vec::new(), Vec::new());
        let (form, what) = match keyword {
            "for" => {
                header.push(self.expect_kind(Kind::Str)?);
                self.open += 1;
                if self.peek(0).keyword != "in" {
                    return self.expected("keyword 'in'");
                }
                self.take();
                header.extend(self.words());
                self.expect_kind(Kind::End)?;
                (Form::For, "for loop")
            }
            "while" => {
                parts.push(Part::Condition(self.conjunction()?));
                self.open += 1;
                parts.push(Part::Tail(self.and_or_tail()?));
                (Form::While, "while loop")
            }
            "function" => {
                header.push(self.expect_kind(Kind::Str)?);
                self.open += 1;
                header.extend(self.words());
                self.expect_kind(Kind::End)?;
                (Form::Function, "function definition")
            }
            _ => {
                self.open += 1;
                if self.kind() == Kind::End {
                    self.take();
                }
                (Form::Begin, "begin")
            }
        };
        parts.push(Part::Jobs(self.job_list()?));
        let (span, tail) = self.end(opener, what)?;
        Ok(Statement::Block { form, span, header, parts, tail })
    }

    fn brace_block(&mut self) -> Parsed<Statement> {
        let opener = self.take();
        self.open += 1;
        let jobs = self.job_list()?;
        let span = opener.to(self.expect_kind(Kind::RightBrace)?);
        self.open -= 1;
        let tail = self.args_or_redirections()?;
        Ok(Statement::Block { form: Form::Brace, span, header: Vec::new(), parts: vec![Part::Jobs(jobs)], tail })
    }

    /// `AndorJobList`: lines starting with `and` or `or` that belong to the condition.
    fn and_or_tail(&mut self) -> Parsed<Vec<Conjunction>> {
        let mut jobs = Vec::new();
        loop {
            self.chomp(true);
            let next = self.peek(1);
            if !matches!(self.peek(0).keyword, "and" | "or") || !matches!(next.kind, Kind::Str | Kind::LeftBrace) || next.help {
                return Ok(jobs);
            }
            jobs.push(self.conjunction()?);
        }
    }

    fn if_statement(&mut self) -> Parsed<Statement> {
        let opener = self.peek(0).span;
        let mut parts = Vec::new();
        self.if_clause(&mut parts)?;
        loop {
            self.chomp(false);
            if self.peek(0).keyword != "else" || self.peek(1).keyword != "if" {
                break;
            }
            self.take();
            self.if_clause(&mut parts)?;
        }
        if self.peek(0).keyword == "else" {
            self.take();
            if self.kind() == Kind::End {
                self.take();
            }
            parts.push(Part::Jobs(self.job_list()?));
        }
        let (span, tail) = self.end(opener, "if statement")?;
        Ok(Statement::Block { form: Form::If, span, header: Vec::new(), parts, tail })
    }

    fn if_clause(&mut self, parts: &mut Vec<Part>) -> Parsed<()> {
        self.take();
        // (the first condition opens the block; `else if` is in it already)
        let first = parts.is_empty();
        parts.push(Part::Condition(self.conjunction()?));
        self.open += usize::from(first);
        parts.push(Part::Tail(self.and_or_tail()?));
        parts.push(Part::Jobs(self.job_list()?));
        Ok(())
    }

    fn switch_statement(&mut self) -> Parsed<Statement> {
        let opener = self.take();
        let header = vec![self.expect_kind(Kind::Str)?];
        self.open += 1;
        self.expect_kind(Kind::End)?;
        let mut parts = Vec::new();
        loop {
            self.chomp(true);
            if self.peek(0).keyword != "case" {
                break;
            }
            self.take();
            parts.push(Part::Words(self.words()));
            self.expect_kind(Kind::End)?;
            parts.push(Part::Jobs(self.job_list()?));
        }
        let (span, tail) = self.end(opener, "switch statement")?;
        Ok(Statement::Block { form: Form::Switch, span, header, parts, tail })
    }
}

fn pipeline_error(command: &str) -> String {
    format!("The '{command}' command can not be used in a pipeline")
}

// ---------------------------------------------------------------------------
// The checks on the finished tree (`detect_parse_errors_in_ast`)
// ---------------------------------------------------------------------------

struct Checker<'a> {
    src: &'a [char],
    errors: Vec<SyntaxError>,
}

impl Checker<'_> {
    fn error(&mut self, span: Span, text: impl Into<String>) {
        self.errors.push(SyntaxError { text: text.into(), at: Some((span.start, span.end - span.start)), incomplete: false });
    }

    /// Every check in source order; only the first error is ever shown, so the walk ends
    /// there.
    fn jobs(&mut self, jobs: &[Conjunction], in_loop: bool) {
        for (i, job) in jobs.iter().enumerate() {
            self.conjunction(job, in_loop, false, jobs.get(i + 1));
            if !self.errors.is_empty() {
                return;
            }
        }
    }

    fn conjunction(&mut self, c: &Conjunction, in_loop: bool, condition: bool, next: Option<&Conjunction>) {
        let after_background = |word: &str| format!("The '{word}' command can not be used immediately after a backgrounded job");
        let jobs = std::iter::once(&c.job).chain(c.rest.iter().map(|r| &r.2));
        if let Some((_, r)) = jobs.zip(&c.rest).find(|(job, _)| job.background) {
            self.error(r.1, after_background(r.0));
        }
        if c.job.background {
            if condition {
                self.error(c.job.span, "Backgrounded commands can not be used as conditionals");
            } else if let Some((word, span)) = next.and_then(|n| n.decorator) {
                self.error(span, after_background(word));
            }
        }
        for job in std::iter::once(&c.job).chain(c.rest.iter().map(|r| &r.2)) {
            for (i, s) in job.stages.iter().enumerate() {
                self.statement(&s.statement, in_loop, (job.stages.len() > 1).then_some(i), true);
            }
        }
    }

    /// `position`: where in a pipeline the statement is, `None` outside one. `direct` is
    /// false below a `not`.
    fn statement(&mut self, s: &Statement, in_loop: bool, position: Option<usize>, direct: bool) {
        match s {
            // (`is_same_node(&job.statement, st)` fails for the statement inside a `not`,
            // which fish then takes for a later one of the pipeline)
            Statement::Not { inner, .. } => self.statement(inner, in_loop, position, false),
            Statement::Command { decoration, span, command, args } => {
                let position = position.map(|p| if direct { p } else { 1 });
                let args: Vec<Span> = args.iter().filter_map(|a| a.word()).collect();
                self.command(*decoration, *span, *command, &args, in_loop, position);
                for a in args {
                    self.argument(a);
                }
            }
            Statement::Block { form, header, parts, tail, .. } => {
                if let Some(arg) = tail.iter().find_map(|a| a.word()) {
                    let word = if *form == Form::Brace { "}" } else { "end" };
                    self.error(arg, format!("'{word}' does not take arguments. Did you forget a ';'?"));
                }
                let in_loop = match form {
                    Form::For | Form::While => true,
                    Form::Function => false,
                    _ => in_loop,
                };
                // (a loop's variable is no argument)
                for w in &header[usize::from(*form == Form::For)..] {
                    self.argument(*w);
                }
                for part in parts {
                    match part {
                        Part::Condition(c) => self.conjunction(c, in_loop, true, None),
                        // (their parent is not a job list, so no background check)
                        Part::Tail(tail) => tail.iter().for_each(|c| self.conjunction(c, in_loop, false, None)),
                        Part::Jobs(jobs) => self.jobs(jobs, in_loop),
                        Part::Words(words) => words.iter().for_each(|w| self.argument(*w)),
                    }
                }
            }
        }
    }

    /// `detect_errors_in_decorated_statement`.
    fn command(&mut self, decoration: Option<Span>, span: Span, command: Span, args: &[Span], in_loop: bool, position: Option<usize>) {
        let before = self.errors.len();
        let word = &self.src[command.start..command.end];
        let text: String = word.iter().collect();
        let decoration = decoration.map(|d| unescape_keyword(&self.src[d.start..d.end])).unwrap_or_default();
        if position.is_some() && decoration == "exec" {
            self.error(span, pipeline_error("exec"));
        }
        if position.is_some_and(|p| p > 0) && decoration.is_empty() {
            match text.as_str() {
                "and" | "or" => self.error(span, pipeline_error(&text)),
                "time" => self.error(span, "The 'time' command may only be at the beginning of a pipeline"),
                _ => {}
            }
        }
        if text == "$status" {
            self.error(span, "$status is not valid as a command. See `help language#conditions`");
        }
        let expanded = expand_command(word);
        let failed = expanded.is_err() || self.errors.len() > before;
        let name = expanded.as_deref().unwrap_or("").to_string();
        let help = args.first().is_some_and(|a| matches!(self.src[a.start..a.end].iter().collect::<String>().as_str(), "-h" | "--help"));
        if !failed {
            if position.is_some() && matches!(name.as_str(), "exec" | "case" | "break" | "return" | "continue") {
                self.error(span, pipeline_error(&name));
            } else if matches!(name.as_str(), "break" | "continue") && !help && !in_loop {
                self.error(span, format!("'{name}' while not inside of loop"));
            } else if decoration == "builtin" && !text.contains(['$', '(']) && !super::complete::FISH_BUILTINS.iter().any(|(b, _)| *b == text) {
                self.error(span, format!("Unknown builtin '{text}'"));
            }
        }
        if let Err(mut e) = expanded {
            e.at = e.at.map(|(start, len)| (start + command.start, len));
            self.errors.push(e);
        }
    }

    /// `detect_errors_in_argument`.
    fn argument(&mut self, arg: Span) {
        let src = &self.src[arg.start..arg.end];
        let (mut cursor, mut checked) = (0, 0);
        let (mut quoted, mut checked_quoted) = (false, false);
        while cursor < src.len() {
            match locate_cmdsub(src, cursor, false, &mut quoted) {
                Err(()) => return self.error(Span { start: arg.start, end: arg.start + 1 }, "Mismatched parenthesis"),
                Ok(None) => break,
                Ok(Some(sub)) => {
                    self.subtoken(src, arg.start, checked, sub.start - usize::from(sub.dollar), checked_quoted);
                    let inside = sub.start + 1..sub.end - usize::from(sub.closed);
                    if let Err(mut e) = check(&src[inside]) {
                        e.at = e.at.map(|(start, len)| (start + arg.start + sub.start + 1, len));
                        e.incomplete = false;
                        self.errors.push(e);
                    }
                    cursor = sub.end;
                    checked = sub.end;
                    checked_quoted = quoted;
                }
            }
        }
        self.subtoken(src, arg.start, checked, src.len(), checked_quoted);
    }

    /// `check_subtoken`: the part of an argument between two substitutions.
    fn subtoken(&mut self, arg: &[char], arg_start: usize, begin: usize, end: usize, in_quotes: bool) {
        let Some(word) = unescape(&arg[begin..end], in_quotes, false) else {
            let text: String = arg.iter().collect();
            let message = if arg.len() == 2 && arg[0] == '\\' && matches!(arg[1], 'c' | 'u' | 'U' | 'x' | 'X') {
                format!("Incomplete escape sequence '{text}'")
            } else {
                format!("Invalid token '{text}'")
            };
            return self.error(Span { start: arg_start + begin, end: arg_start + end }, message);
        };
        for (i, &c) in word.iter().enumerate() {
            if !is_dollar(c) {
                continue;
            }
            let next = word.get(i + 1).copied().unwrap_or('\0');
            if !is_dollar(next) && next != '(' && !valid_var_name_char(next) {
                let first = i - word[..i].iter().rev().take_while(|c| is_dollar(**c)).count();
                self.errors.push(variable_error(&word, arg_start, first));
            }
        }
    }
}

/// `expand_variable_error`: what is wrong with the `$` at `dollar` of the unescaped word.
fn variable_error(word: &[char], start: usize, dollar: usize) -> SyntaxError {
    let quoted = word[dollar] == VAR_QUOTED;
    let next = word.get(dollar + 1).copied().unwrap_or('\0');
    let (at, text) = match next {
        BRACE_BEGIN | '{' => {
            let close = if next == '{' { '}' } else { BRACE_END };
            let name: Option<String> =
                word[dollar + 2..].iter().position(|c| *c == close || (close == '}' && *c == BRACE_END)).map(|n| word[dollar + 2..dollar + 2 + n].iter().collect());
            match name.filter(|n| !n.is_empty() && n.chars().all(valid_var_name_char)) {
                Some(name) => {
                    // (fish shows 16 characters of the name)
                    let short: String =
                        if name.chars().count() > 16 { name.chars().take(15).chain(['…']).collect() } else { name };
                    let use_ = if quoted { format!("\"${short}\"") } else { format!("{{${short}}}") };
                    (1, format!("Variables cannot be bracketed. In fish, please use {use_}."))
                }
                None => (1, "${ is not a valid variable in fish.".to_string()),
            }
        }
        QUOTE | '\0' => (0, "Expected a variable name after this $.".to_string()),
        '?' => (1, "$? is not the exit status. In fish, please use $status.".to_string()),
        '#' => (1, "$# is not supported. In fish, please use 'count $argv'.".to_string()),
        '@' => (1, "$@ is not supported. In fish, please use $argv.".to_string()),
        '*' | STAR => (1, "$* is not supported. In fish, please use $argv.".to_string()),
        '$' | VAR | VAR_QUOTED => (1, "$$ is not the pid. In fish, please use $fish_pid.".to_string()),
        BRACE_END | '}' | ',' | BRACE_SEP => (1, "Expected a variable name after this $.".to_string()),
        c => (1, format!("${c} is not a valid variable in fish.")),
    };
    SyntaxError { text, at: Some((start + dollar + at, 1)), incomplete: false }
}

/// `expand_to_command_and_args` with no variables set: the name of the command when it
/// can be told, empty when it depends on a variable, or the error in the word.
fn expand_command(word: &[char]) -> Parsed<String> {
    let error = |start: usize, len: usize, text: &str| Err(SyntaxError { text: text.to_string(), at: Some((start, len)), incomplete: false });
    let (mut cursor, mut quoted, mut dynamic) = (0, false, false);
    while cursor < word.len() {
        match locate_cmdsub(word, cursor, true, &mut quoted) {
            Err(()) | Ok(None) => break,
            Ok(Some(sub)) => {
                if !sub.dollar {
                    return error(
                        sub.start,
                        sub.end - sub.start,
                        "Only `$()` command substitutions are allowed in command position. Try `$(your-cmd) ...`",
                    );
                }
                dynamic = true;
                cursor = sub.end;
            }
        }
    }
    let word = unescape(word, false, true).unwrap_or_default();
    // fish expands the last variable first; one that is not set, outside quotes, ends it
    let mut end = word.len();
    while let Some(dollar) = word[..end].iter().rposition(|c| is_dollar(*c)) {
        let mut stop = dollar + 1;
        while word.get(stop).is_some_and(|c| valid_var_name_char(*c)) {
            stop += 1;
        }
        if stop == dollar + 1 {
            // (`$$x` names the variable whose name is in `x`)
            if !word.get(stop).is_some_and(|c| is_dollar(*c)) {
                return Err(variable_error(&word, 0, dollar));
            }
        } else if word.get(stop) == Some(&SLICE_BEGIN) {
            if let Some((bad, text)) = slice_error(&word[stop..]) {
                return error(stop + bad, 0, text);
            }
        }
        dynamic = true;
        if word[dollar] == VAR {
            break;
        }
        end = dollar;
    }
    if dynamic {
        return Ok(String::new());
    }
    Ok(word.into_iter().filter(|c| *c != QUOTE).collect())
}

/// `parse_slice`'s errors: where the bad index of `[…]` is, and the message.
fn slice_error(s: &[char]) -> Option<(usize, &'static str)> {
    let mut pos = 1;
    let mut first = true;
    let skip = |mut p: usize| {
        while s.get(p).is_some_and(|c| c.is_whitespace() || *c == QUOTE) {
            p += 1;
        }
        p
    };
    let dots = |p: usize| s.get(p) == Some(&'.') && s.get(p + 1) == Some(&'.');
    let number = |p: usize| -> Result<usize, (usize, &'static str)> {
        let sign = usize::from(matches!(s.get(p), Some('-' | '+')));
        let digits: String = s[p + sign..].iter().take_while(|c| c.is_ascii_digit()).collect();
        match digits.trim_start_matches('0') {
            _ if digits.is_empty() => Err((p, "Invalid index value")),
            "" => Err((p, "array indices start at 1, not 0.")),
            _ => Ok(p + sign + digits.len()),
        }
    };
    loop {
        pos = skip(pos);
        if matches!(s.get(pos), Some(&SLICE_END)) {
            return None;
        }
        if !(first && dots(pos)) {
            match number(pos) {
                Ok(p) => pos = skip(p),
                Err(e) => return Some(e),
            }
        }
        first = false;
        if dots(pos) {
            pos = skip(pos + 2);
            if s.get(pos) != Some(&SLICE_END) {
                match number(pos) {
                    Ok(p) => pos = skip(p),
                    Err(e) => return Some(e),
                }
            }
        }
    }
}

struct CmdSub {
    /// The `(`.
    start: usize,
    /// One past the `)`.
    end: usize,
    closed: bool,
    dollar: bool,
}

/// The end of the quoted stretch opened at `pos` (`process_opening_quote`): its closing
/// quote, or the `$` of the `$(` that interrupts it, which `subs` then remembers.
/// `quoted` is only about what surrounds the outermost substitution.
fn open_quote(s: &[char], pos: usize, quote: char, depth: i32, subs: &mut Vec<i32>, quoted: &mut bool) -> Option<usize> {
    let end = quote_end(s, pos, quote)?;
    if s[end] == '$' {
        subs.push(depth);
    }
    if depth == 0 {
        *quoted = s[end] == '$';
    }
    Some(end)
}

/// `locate_cmdsub`: the next command substitution at or after `from`. `quoted` says
/// whether `from` is inside double quotes, and is left saying it for the end.
fn locate_cmdsub(s: &[char], from: usize, allow_incomplete: bool, quoted: &mut bool) -> Result<Option<CmdSub>, ()> {
    let mut subs: Vec<i32> = Vec::new();
    let mut depth = 0i32;
    let mut pos = from;
    if *quoted {
        pos = open_quote(s, pos.saturating_sub(1), '"', depth, &mut subs, quoted).map_or(s.len(), |end| end + 1);
    }
    let mut begin = None;
    let mut token_begin = true;
    while pos < s.len() {
        let c = s[pos];
        match c {
            '\'' | '"' => match open_quote(s, pos, c, depth, &mut subs, quoted) {
                Some(end) => pos = end,
                None => break,
            },
            '\\' => {
                pos += 2;
                token_begin = false;
                continue;
            }
            '#' if token_begin => pos = comment_end(s, pos) - 1,
            '(' => {
                if depth == 0 && begin.is_none() {
                    begin = Some(pos);
                }
                depth += 1;
            }
            ')' => {
                depth -= 1;
                if depth <= 0 {
                    break;
                }
                if subs.last() == Some(&depth) {
                    subs.pop();
                    match open_quote(s, pos - 1, '"', depth, &mut subs, quoted) {
                        Some(end) => pos = end,
                        None => break,
                    }
                }
            }
            _ => {}
        }
        token_begin = c == '(' || !is_string_char(c, s.get(pos + 1).copied());
        pos += 1;
    }
    if depth < 0 || (depth > 0 && !allow_incomplete) {
        return Err(());
    }
    let closed = depth == 0;
    Ok(begin.map(|start| CmdSub {
        start,
        end: if closed { pos + 1 } else { s.len() },
        closed,
        dollar: start > 0 && s[start - 1] == '$' && (start < 2 || s[start - 2] != '\\'),
    }))
}

// What `unescape` leaves in place of the characters that mean something, as fish's
// `unescape_string` with `special` does.
const VAR: char = '\u{F710}';
const VAR_QUOTED: char = '\u{F711}';
const QUOTE: char = '\u{F712}';
const BRACE_BEGIN: char = '\u{F713}';
const BRACE_END: char = '\u{F714}';
const BRACE_SEP: char = '\u{F715}';
const STAR: char = '\u{F716}';
// (these two show up in fish's message about `$[`, so they are fish's own code points)
const SLICE_BEGIN: char = '\u{FDDA}';
const SLICE_END: char = '\u{FDDB}';

fn is_dollar(c: char) -> bool {
    matches!(c, VAR | VAR_QUOTED)
}

/// `unescape_string_internal`: quotes and escapes taken out, special characters marked;
/// `None` for a bad escape.
pub(super) fn unescape(s: &[char], in_quotes: bool, incomplete: bool) -> Option<Vec<char>> {
    let mut out: Vec<char> = Vec::new();
    // the open braces (their places in `out`), and where in the input the `$` and `,` are
    let (mut braces, mut parts): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    let mut quote = in_quotes.then_some('"');
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        let next = s.get(i + 1).copied();
        match (quote, c) {
            (None, '\\') => {
                i = unescape_one(s, i, &mut out, incomplete)?;
                continue;
            }
            (Some(q), '\\') => match next {
                None if !incomplete => return None,
                Some('\n') if q == '"' => i += 1,
                Some(n) if n == '\\' || n == q || (q == '"' && n == '$') => {
                    out.push(n);
                    i += 1;
                }
                _ => out.push(c),
            },
            (None, '\'' | '"') => {
                quote = Some(c);
                out.push(QUOTE);
            }
            (Some(q), c) if c == q => {
                quote = None;
                out.push(QUOTE);
            }
            (Some('\''), c) => out.push(c),
            (Some(_), '$') => {
                out.push(VAR_QUOTED);
                parts.push(i);
            }
            (None, '$') if next != Some('(') => {
                out.push(VAR);
                parts.push(i);
            }
            (_, '[') => out.push(SLICE_BEGIN),
            (_, ']') => out.push(SLICE_END),
            (None, '*') => out.push(STAR),
            (None, '{') => {
                braces.push(out.len());
                out.push(BRACE_BEGIN);
            }
            (None, '}') => {
                // braces with no `,` or `$` in them are literal
                match braces.pop() {
                    Some(open) if parts.last().is_none_or(|p| *p < open) => {
                        out[open] = '{';
                        out.push('}');
                    }
                    Some(open) => {
                        parts.retain(|p| *p <= open);
                        out.push(BRACE_END);
                    }
                    None => out.push(BRACE_END),
                }
            }
            (None, ',') if !braces.is_empty() => {
                parts.push(i);
                out.push(BRACE_SEP);
            }
            _ => out.push(c),
        }
        i += 1;
    }
    Some(out)
}

/// `unescape_one`: the escape whose backslash is at `at`; returns the position after it.
fn unescape_one(s: &[char], at: usize, out: &mut Vec<char>, incomplete: bool) -> Option<usize> {
    let mut i = at + 1;
    let Some(&c) = s.get(i) else {
        return incomplete.then_some(i);
    };
    i += 1;
    let digits = |from: usize, base: u32, most: usize| {
        s[from..].iter().take(most).map_while(|c| c.to_digit(base)).fold((0u64, 0), |(v, n), d| (v * u64::from(base) + u64::from(d), n + 1))
    };
    let mut bytes = Vec::new();
    match c {
        'x' | 'X' => loop {
            let (value, len) = digits(i, 16, 2);
            if len == 0 {
                return None;
            }
            bytes.push(value as u8);
            i += len;
            if s.get(i) != Some(&'\\') || !matches!(s.get(i + 1), Some('x' | 'X')) {
                break;
            }
            i += 2;
        },
        '0'..='7' | 'u' | 'U' => {
            let (from, base, most, max) = match c {
                'u' => (i, 16, 4, 0xFFFF),
                'U' => (i, 16, 8, u64::from(u32::from(char::MAX))),
                _ => (i - 1, 8, 3, 0x7F),
            };
            let (value, len) = digits(from, base, most);
            // (fish keeps two ranges of code points for itself)
            if len == 0 || value > max || (0xFDD0..0xFDF0).contains(&value) || (0xF600..0xF700).contains(&value) {
                return None;
            }
            out.push(char::from_u32(value as u32).unwrap_or('\u{FFFD}'));
            i = from + len;
        }
        'c' => {
            let control = u32::from(*s.get(i)?);
            if !(0x40..0x7F).contains(&control) {
                return None;
            }
            out.push(char::from_u32(control % 32)?);
            i += 1;
        }
        '\n' => {}
        'a' => out.push('\x07'),
        'b' => out.push('\x08'),
        'e' => out.push('\x1b'),
        'f' => out.push('\x0c'),
        'n' => out.push('\n'),
        'r' => out.push('\r'),
        't' => out.push('\t'),
        'v' => out.push('\x0b'),
        c => out.extend([QUOTE, c]),
    }
    out.extend(String::from_utf8_lossy(&bytes).chars());
    Some(i)
}

/// The tree of `src`, or the first error of its grammar (not the later checks of [`check`]).
pub(super) fn tree(src: &[char]) -> Result<Vec<Conjunction>, SyntaxError> {
    Parser { src, tokens: tokenize(src), pos: 0, open: 0 }.program()
}

/// `detect_parse_errors`: the first error in `src`.
pub fn check(src: &[char]) -> Result<(), SyntaxError> {
    check_in(src, false)
}

/// The same for text that runs inside of a loop, or may.
pub fn check_in(src: &[char], in_loop: bool) -> Result<(), SyntaxError> {
    let jobs = tree(src)?;
    let mut checker = Checker { src, errors: Vec::new() };
    checker.jobs(&jobs, in_loop);
    match checker.errors.into_iter().next() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// `describe_with_prefix`: the message, then the source from the line the error starts on
/// to the line it ends on, and carets under it.
pub fn describe(e: &SyntaxError, src: &[char], prefix: &str, interactive: bool) -> String {
    let mut out = if prefix.is_empty() { e.text.clone() } else { format!("{prefix}: {}", e.text) };
    let Some((mut start, mut len)) = e.at.filter(|(start, _)| *start <= src.len() && !src.is_empty()) else {
        return out;
    };
    if interactive && start == 0 {
        return out;
    }
    if start >= src.len() {
        (start, len) = (src.len() - 1, 0);
    }
    len = len.min(src.len() - start);
    let line_start = src[..start].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
    let last = start + len.max(1) - 1;
    let line_end = src[last..].iter().position(|c| *c == '\n').map_or(src.len(), |p| last + p);
    len = len.min(line_end.saturating_sub(start));
    out.push('\n');
    out.extend(&src[line_start..line_end.max(line_start)]);
    out.push('\n');
    for &c in &src[line_start..start] {
        match c {
            '\t' => out.push('\t'),
            c => out.push_str(&" ".repeat(c.width().unwrap_or(0))),
        }
    }
    out.push('^');
    // (a control character in the error leaves its width unknown: one caret)
    let width = src[start..start + len].iter().map(|c| c.width()).sum::<Option<usize>>().unwrap_or(0);
    if len > 1 && width >= 2 {
        out.push_str(&"~".repeat(width - 2));
        out.push('^');
    }
    out
}

/// The 1-based line of character `at`.
pub fn line_of(src: &[char], at: usize) -> usize {
    1 + src[..at.min(src.len())].iter().filter(|c| **c == '\n').count()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The report for `src`, or nothing when fish accepts it.
    fn report(src: &str) -> String {
        let chars: Vec<char> = src.chars().collect();
        check(&chars).err().map(|e| describe(&e, &chars, "fish", false)).unwrap_or_default()
    }

    fn incomplete(src: &str) -> bool {
        check(&src.chars().collect::<Vec<_>>()).is_err_and(|e| e.incomplete)
    }

    /// The messages and carets are what `fish --no-config -c` 4.10 prints for the same text.
    #[test]
    fn errors_name_the_place_fish_names() {
        for (src, want) in [
            ("echo (", "fish: Unexpected end of string, expecting ')'\necho (\n     ^"),
            ("echo $(true", "fish: Unexpected end of string, expecting ')'\necho $(true\n      ^"),
            ("echo )", "fish: Unexpected ')' for unopened parenthesis\necho )\n     ^"),
            ("echo $x[", "fish: Unexpected end of string, square brackets do not match\necho $x[\n       ^"),
            ("echo {a", "fish: Unexpected end of string, incomplete parameter expansion\necho {a\n     ^"),
            ("echo $?", "fish: $? is not the exit status. In fish, please use $status.\necho $?\n      ^"),
            ("echo ${a}", "fish: Variables cannot be bracketed. In fish, please use {$a}.\necho ${a}\n      ^"),
            ("x=1", "fish: Unsupported use of '='. In fish, please use 'set x 1'.\nx=1\n^~^"),
            ("builtin nosuch", "fish: Unknown builtin 'nosuch'\nbuiltin nosuch\n^~~~~~~~~~~~~^"),
        ] {
            assert_eq!(report(src), want, "{src}");
        }
    }

    #[test]
    fn keywords_out_of_place_are_reported_at_the_keyword() {
        for (src, want) in [
            ("end", "fish: 'end' outside of a block\nend\n^~^"),
            ("echo a; else", "fish: 'else' builtin not inside of if block\necho a; else\n        ^~~^"),
            ("case a", "fish: 'case' builtin not inside of switch block\ncase a\n^~~^"),
            ("break", "fish: 'break' while not inside of loop\nbreak\n^~~~^"),
            ("begin; echo a | end", "fish: Expected a command, but found keyword: 'end'\nbegin; echo a | end\n                ^~^"),
            ("return | cat", "fish: The 'return' command can not be used in a pipeline\nreturn | cat\n^~~~~^"),
            ("for in a; end", "fish: Expected keyword 'in', but found a string\nfor in a; end\n       ^"),
            ("if true", "fish: Missing end to balance this if statement\nif true\n^^"),
            ("and", "fish: Expected a command, but found end of the input"),
        ] {
            assert_eq!(report(src), want, "{src}");
        }
        // a keyword may be written with escapes, quotes and line breaks
        assert_eq!(report("\\i\\\n\\U00000066\\\n true\n\\145n\\\nd\\\n\n'if' true; end"), "");
    }

    /// What makes a prompt ask for another line, and what is wrong however it goes on.
    #[test]
    fn unfinished_text_is_told_from_wrong_text() {
        // (`commandline --is-valid` in fish 4.10 gives 2 for the first list)
        for src in [
            "if true", "echo 'a", "echo \"", "echo (", "echo a |", "while true; echo a", "true &&", "for x", "for x in", "function f", "switch a", "begin; and",
            "if true; else if", "{", "{ echo a", "echo a | cat |",
        ] {
            assert!(incomplete(src), "{src}");
        }
        for src in [
            "end", "echo )", "echo {", "begin; echo {", "break", "x=1", "x=1 y=2", "and", "not", "time", "echo a\\", "if true; end", "echo a", "for", "function", "switch", "echo >", "if", "while", "true; and", "echo a | not",
            "true && not",
        ] {
            assert!(!incomplete(src), "{src}");
        }
    }
}
