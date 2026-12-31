//! fish source → AST.
//!
//! Statements come from [`super::syntax`], which has fish's tokenizer and grammar; this
//! file turns its tree into the one the emitter reads and takes the words apart: quotes,
//! escapes, variables, substitutions, braces and wildcards.

use super::syntax::{self, Arg, Conjunction, Form, Span, Statement};

/// `$name`, `$$name`, `$name[idx…]`.
#[derive(Debug, Clone, PartialEq)]
pub struct VarRef {
    pub name: String,
    /// `$$name`: the value of the variable named by `$name`.
    pub deref: bool,
    /// Whitespace-separated tokens between `[` and `]`, raw (`1`, `-1`, `2..4`, `$i`).
    pub index: Option<Vec<String>>,
    /// How many names the value goes through (`$$x`: 1).
    pub depth: usize,
    /// The indices: one after a plain name; `$$x[1][2]` takes the first from `$x` and the
    /// second from the variable it names.
    pub slices: Vec<Slice>,
}

/// The text between `[` and `]`, which expands as a word does before it is read as
/// numbers and ranges.
#[derive(Debug, Clone, PartialEq)]
pub struct Slice {
    pub word: Word,
    pub at: Loc,
    /// Where it starts in the text.
    pub start: usize,
    /// The text itself. A substitution's index is read as written: nothing in it expands
    /// (`expand_cmdsubst`, src/expand.rs:989).
    pub raw: String,
}

impl VarRef {
    /// `$name`.
    pub fn plain(name: &str) -> VarRef {
        VarRef { name: name.to_string(), deref: false, index: None, depth: 0, slices: Vec::new() }
    }
}

/// One piece of a double-quoted string.
#[derive(Debug, Clone, PartialEq)]
pub enum DPart {
    Lit(String),
    Var(VarRef),
    Cmd(Script, Box<Subst>),
}

/// One piece of a word; a word is the concatenation of its parts.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    /// Unquoted text, escapes resolved. Literal in fish, so the emitter quotes it for zsh.
    Lit(String),
    /// zsh syntax passed through unchanged: `*`, `**`, brace-expansion `{`,`,`,`}`, leading `~`.
    Raw(String),
    /// `'…'` with `\\` and `\'` resolved.
    Single(String),
    /// `"…"`.
    Double(Vec<DPart>),
    /// Unquoted `$name`.
    Var(VarRef),
    /// `(cmd)` or `$(cmd)`, optionally indexed: `(cmd)[1]`.
    Cmd(Script, Option<Vec<String>>, Box<Subst>),
}

/// Where something is in the source it was parsed from (a file, an `eval` string, or
/// a command substitution's own text, whose lines fish numbers from 1), for fish's
/// error messages: the line, the column and width in characters, the line's text.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Loc {
    pub line: usize,
    pub col: usize,
    pub len: usize,
    pub text: String,
}

/// A command substitution's place in the text around it (from `(` to `)`) and its
/// own text, which is the source an error inside it is shown in.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Subst {
    pub at: Loc,
    pub src: String,
    /// The index after it.
    pub slice: Option<Slice>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Word {
    pub parts: Vec<Part>,
    /// Where the word is, kept for a command name and a word with a wildcard: the
    /// words fish's errors point at.
    pub loc: Option<Box<Loc>>,
    /// An index fish refuses when the word expands: the message, and where.
    pub error: Option<Box<(&'static str, Loc)>>,
}

impl Word {
    /// The text of a word with no expansion in it (`foo`, `'foo'`, `"foo"`, `fo\o`).
    pub fn text(&self) -> Option<String> {
        let mut out = String::new();
        for p in &self.parts {
            match p {
                Part::Lit(s) | Part::Single(s) => out.push_str(s),
                Part::Double(ds) => {
                    for d in ds {
                        match d {
                            DPart::Lit(s) => out.push_str(s),
                            _ => return None,
                        }
                    }
                }
                _ => return None,
            }
        }
        Some(out)
    }

    /// The text of a word made only of unquoted literal characters. Keywords are bare
    /// words: `'if'` is a command named `if`, not the keyword.
    pub fn bare(&self) -> Option<&str> {
        match self.parts.as_slice() {
            [Part::Lit(s)] => Some(s),
            _ => None,
        }
    }

    /// Can this word, once expanded, start with a `-`? A literal says so itself; in a quoted
    /// word that opens with a variable or substitution, a literal `-` elsewhere in it is the
    /// sign it may expand to just a dash (`"$x-"` with `x` empty). A bare `$x` is left alone:
    /// it is by far the commonest and keeps the plain `echo`.
    pub fn may_start_dash(&self) -> bool {
        match self.parts.first() {
            None => false,
            Some(Part::Lit(t) | Part::Single(t) | Part::Raw(t)) => t.starts_with('-'),
            Some(Part::Double(ds)) => match ds.first() {
                None => false,
                Some(DPart::Lit(t)) => t.starts_with('-'),
                Some(_) => ds.iter().any(|d| matches!(d, DPart::Lit(t) if t.contains('-'))),
            },
            Some(Part::Var(_) | Part::Cmd(..)) => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Redir {
    pub fd: Option<u32>,
    /// `>`, `>>`, `<`, `>&`, `<&`, `>?`, `&>`, `&>>`.
    pub op: String,
    pub target: Word,
    /// The operator and target, which an error about it points at.
    pub loc: Loc,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    Simple {
        words: Vec<Word>,
        redirs: Vec<Redir>,
    },
    If {
        /// `(condition, body)` per `if` / `else if`.
        arms: Vec<(Vec<Stmt>, Script)>,
        els: Option<Script>,
        redirs: Vec<Redir>,
    },
    While {
        cond: Vec<Stmt>,
        body: Script,
        redirs: Vec<Redir>,
    },
    For {
        var: Word,
        list: Vec<Word>,
        body: Script,
        redirs: Vec<Redir>,
    },
    Switch {
        subject: Word,
        cases: Vec<(Vec<Word>, Script)>,
        redirs: Vec<Redir>,
    },
    Function {
        /// Name and options exactly as written.
        header: Vec<Word>,
        body: Script,
        /// The definition as written, `function` through `end`.
        src: String,
        /// Its body as written: from after the header's `;` or newline up to `end`.
        body_src: String,
        /// The whole lines the definition is on, as written: what an error inside the
        /// function shows its line from.
        lines: String,
        /// Line the definition starts on.
        line: usize,
        /// The header, for an error about its options.
        loc: Loc,
        /// The statement by which the function calls itself before anything else, which
        /// fish refuses to run.
        recursion: Option<Loc>,
        /// The commands in it, for the error about too many calls.
        body_loc: Loc,
    },
    Begin {
        body: Script,
        redirs: Vec<Redir>,
    },
    /// `NAME=value … if …`: environment assignments in front of a compound command.
    WithEnv {
        assigns: Vec<Word>,
        inner: Box<Cmd>,
    },
}

/// How a job is joined to the one before it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Conn {
    /// Separator (newline or `;`).
    Seq,
    /// `&&` or the `and` modifier.
    And,
    /// `||` or the `or` modifier.
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pipe {
    /// `|`
    Out,
    /// `&|`
    Both,
    /// `2>|`, `N>|`: that file descriptor only.
    Fd(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    /// Source line the job starts on (1-based, within the file or `eval` string).
    pub line: usize,
    /// Where the job starts, which is the place a builtin's usage error names.
    pub at: Loc,
    pub negate: bool,
    /// Prefixed with `time`.
    pub timed: bool,
    /// Each command and the pipe that follows it (the last one's is unused).
    pub cmds: Vec<(Cmd, Pipe)>,
    pub bg: bool,
    /// The source of a background job, which `jobs` shows.
    pub src: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub conn: Conn,
    pub job: Job,
}

pub type Script = Vec<Stmt>;

type PResult<T> = Result<T, String>;

/// The words of a source, whose statements are in a [`syntax`] tree.
struct Parser {
    s: Vec<char>,
    i: usize,
    /// Where the word being read ends.
    limit: usize,
    /// Positions of the newlines, for line numbers.
    nl: Vec<usize>,
}

/// Parse a whole fish script. The error is a syntax error's message alone; what fish
/// prints for it is [`syntax::describe`]'s.
pub fn parse(src: &str) -> PResult<Script> {
    let s: Vec<char> = src.chars().collect();
    let tree = syntax::tree(&s).map_err(|e| format!("fish: {}", e.text))?;
    let nl = s.iter().enumerate().filter(|(_, &c)| c == '\n').map(|(i, _)| i).collect();
    Parser { limit: s.len(), s, i: 0, nl }.jobs(&tree)
}

impl Parser {
    fn line_at(&self, i: usize) -> usize {
        self.nl.partition_point(|&p| p < i) + 1
    }

    /// Where `start..end` is: its line, column and width (cut off at the end of the line)
    /// and the text of the line.
    fn loc(&self, start: usize, end: usize) -> Loc {
        let n = self.nl.partition_point(|&p| p < start);
        let from = if n == 0 { 0 } else { self.nl[n - 1] + 1 };
        let to = self.nl.get(n).copied().unwrap_or(self.s.len());
        Loc {
            line: n + 1,
            col: start - from,
            len: end.min(to).saturating_sub(start),
            text: self.s[from..to].iter().collect(),
        }
    }

    fn peek(&self) -> Option<char> {
        self.at(0)
    }

    fn at(&self, off: usize) -> Option<char> {
        self.s[..self.limit].get(self.i + off).copied()
    }

    fn text(&self, span: Span) -> String {
        self.s[span.start..span.end].iter().collect()
    }

    fn skip_comment(&mut self) {
        while !matches!(self.peek(), None | Some('\n')) {
            self.i += 1;
        }
    }

    /// The word at `span`.
    fn word_at(&mut self, span: Span) -> PResult<Word> {
        let outer = (self.i, self.limit);
        (self.i, self.limit) = (span.start, span.end);
        let word = self.word();
        (self.i, self.limit) = outer;
        word
    }

    /// The word at `span`, which an error can point at.
    fn located(&mut self, span: Span) -> PResult<Word> {
        let mut w = self.word_at(span)?;
        w.loc = Some(Box::new(self.loc(span.start, span.end)));
        Ok(w)
    }

    fn words(&mut self, spans: &[Span]) -> PResult<Vec<Word>> {
        spans.iter().map(|s| self.word_at(*s)).collect()
    }

    fn jobs(&mut self, list: &[Conjunction]) -> PResult<Script> {
        let mut out = Vec::new();
        for c in list {
            out.extend(self.conjunction(c)?);
        }
        Ok(out)
    }

    /// A job with the `&&` and `||` jobs after it. With an `and` or `or` in front the
    /// whole line runs or not, so it is one statement.
    fn conjunction(&mut self, c: &Conjunction) -> PResult<Script> {
        let mut out = vec![Stmt { conn: Conn::Seq, job: self.job(&c.job)? }];
        for (word, _, job) in &c.rest {
            let conn = if *word == "&&" { Conn::And } else { Conn::Or };
            out.push(Stmt { conn, job: self.job(job)? });
        }
        let Some((word, _)) = c.decorator else { return Ok(out) };
        let conn = if word == "and" { Conn::And } else { Conn::Or };
        if out.len() == 1 {
            out[0].conn = conn;
            return Ok(out);
        }
        let line = self.line_at(c.job.span.start);
        let group = Cmd::Begin { body: out, redirs: Vec::new() };
        Ok(vec![Stmt { conn, job: Job { line, at: Loc::default(), negate: false, timed: false, cmds: vec![(group, Pipe::Out)], bg: false, src: String::new() } }])
    }

    fn job(&mut self, j: &syntax::Job) -> PResult<Job> {
        let mut job = Job { line: self.line_at(j.span.start), at: self.loc(j.span.start, j.span.start), negate: false, timed: j.timed, cmds: Vec::new(), bg: j.background, src: if j.background { self.text(j.span) } else { String::new() } };
        for stage in &j.stages {
            // `not` in front of any statement of a pipeline turns the status of the job
            // around, a second one turns it back (`populate_not_process`)
            let mut assigns = stage.assigns.clone();
            let mut statement = &stage.statement;
            while let Statement::Not { timed, assigns: more, inner } = statement {
                job.negate = !job.negate;
                job.timed |= *timed;
                assigns.extend(more);
                statement = inner;
            }
            let pipe = match stage.pipe.map(|p| self.text(p)).as_deref() {
                Some("&|" | "|&") => Pipe::Both,
                Some(p) => match p.trim_end_matches('|').trim_end_matches('>').parse() {
                    Ok(1) | Err(_) => Pipe::Out,
                    Ok(fd) => Pipe::Fd(fd),
                },
                None => Pipe::Out,
            };
            job.cmds.push((self.statement(statement, &assigns)?, pipe));
        }
        Ok(job)
    }

    fn statement(&mut self, st: &Statement, assigns: &[Span]) -> PResult<Cmd> {
        let mut assigns = self.words(assigns)?;
        if let Statement::Command { decoration, span, command, args } = st {
            let mut words = assigns;
            if let Some(d) = decoration {
                words.push(self.word_at(*d)?);
            }
            // (an unknown command's error points at its name, one about a wildcard in it at
            // the whole statement: `report_wildcard_error`)
            let mut name = self.located(*command)?;
            if name.parts.iter().any(|p| matches!(p, Part::Raw(r) if r.starts_with('*'))) || name.bare() == Some("[[") {
                name.loc = Some(Box::new(self.loc(span.start, span.end)));
            }
            words.push(name);
            let mut redirs = Vec::new();
            for a in args {
                match a {
                    Arg::Word(w) => words.push(self.word_at(*w)?),
                    Arg::Redir(op, target) => redirs.push(self.redir(*op, *target)?),
                }
            }
            return Ok(Cmd::Simple { words, redirs });
        }
        let inner = self.block(st)?;
        if assigns.is_empty() {
            return Ok(inner);
        }
        Ok(Cmd::WithEnv { assigns: std::mem::take(&mut assigns), inner: Box::new(inner) })
    }

    fn block(&mut self, st: &Statement) -> PResult<Cmd> {
        let Statement::Block { form, span, header, parts, tail } = st else {
            return Err("fish: Expected a block".to_string());
        };
        let mut redirs = Vec::new();
        for a in tail {
            if let Arg::Redir(op, target) = a {
                redirs.push(self.redir(*op, *target)?);
            }
        }
        // the parts in order: conditions with their `and`/`or` lines, bodies, patterns
        let (mut conds, mut bodies, mut patterns) = (Vec::new(), Vec::new(), Vec::new());
        for p in parts {
            match p {
                syntax::Part::Condition(c) => conds.push(self.conjunction(c)?),
                syntax::Part::Tail(t) => {
                    let more = self.jobs(t)?;
                    if let Some(c) = conds.last_mut() {
                        c.extend(more);
                    }
                }
                syntax::Part::Jobs(j) => bodies.push(self.jobs(j)?),
                syntax::Part::Words(w) => patterns.push(self.words(w)?),
            }
        }
        let mut first_body = || if bodies.is_empty() { Vec::new() } else { bodies.remove(0) };
        Ok(match form {
            Form::For => Cmd::For {
                var: self.located(header[0])?,
                list: self.words(&header[1..])?,
                body: first_body(),
                redirs,
            },
            Form::While => Cmd::While { cond: conds.pop().unwrap_or_default(), body: first_body(), redirs },
            Form::Begin | Form::Brace => Cmd::Begin { body: first_body(), redirs },
            Form::If => {
                let arms = conds.into_iter().map(|c| (c, first_body())).collect();
                Cmd::If { arms, els: bodies.pop(), redirs }
            }
            Form::Switch => Cmd::Switch { subject: self.located(header[0])?, cases: patterns.into_iter().zip(bodies).collect(), redirs },
            Form::Function => {
                let jobs = match parts.first() {
                    Some(syntax::Part::Jobs(j)) => j.as_slice(),
                    _ => &[],
                };
                let recursion = match header.first() {
                    Some(name) => self.recursion(&self.text(*name), jobs)?,
                    None => None,
                };
                let first = self.s[..span.start].iter().rposition(|&c| c == '\n').map_or(0, |n| n + 1);
                let last = self.s[span.end..].iter().position(|&c| c == '\n').map_or(self.s.len(), |n| span.end + n);
                Cmd::Function {
                    header: self.words(header)?,
                    body: first_body(),
                    src: self.text(*span),
                    body_src: self.function_body(header, *span),
                    lines: self.text(Span { start: first, end: last }),
                    line: self.line_at(span.start),
                    loc: self.loc(span.start, header.last().map_or(span.end, |h| h.end + 1)),
                    recursion,
                    body_loc: self.body_loc(jobs),
                }
            }
        })
    }

    /// The statement of the body's first job that runs `name` itself, undecorated
    /// (`infinite_recursive_statement_in_job_list`, src/parse_execution.rs).
    fn recursion(&mut self, name: &str, jobs: &[Conjunction]) -> PResult<Option<Loc>> {
        let Some(first) = jobs.first() else { return Ok(None) };
        for stage in &first.job.stages {
            if let Statement::Command { decoration: None, span, command, .. } = &stage.statement {
                if self.word_at(*command)?.text().as_deref() == Some(name) {
                    return Ok(Some(self.lines_loc(span.start, span.end)));
                }
            }
        }
        Ok(None)
    }

    /// Where the commands of a body are, the separator after the last one included.
    fn body_loc(&self, jobs: &[Conjunction]) -> Loc {
        let (Some(first), Some(last)) = (jobs.first(), jobs.last()) else { return Loc::default() };
        let start = first.decorator.as_ref().map_or(first.job.span.start, |(_, at)| at.start);
        let end = last.rest.last().map_or(last.job.span.end, |(_, _, job)| job.span.end);
        let end = if self.s.get(end) == Some(&';') { end + 1 } else { end };
        self.lines_loc(start, end)
    }

    /// `start..end` with every line it is on. Fish marks only the start of more than one.
    fn lines_loc(&self, start: usize, end: usize) -> Loc {
        let mut at = self.loc(start, end);
        let from = start - at.col;
        let to = self.s[end..].iter().position(|&c| c == '\n').map_or(self.s.len(), |n| end + n);
        at.text = self.s[from..to].iter().collect();
        if at.text.contains('\n') {
            at.len = 1;
        }
        at
    }

    fn redir(&mut self, op: Span, target: Span) -> PResult<Redir> {
        let text = self.text(op);
        let digits = text.chars().take_while(char::is_ascii_digit).count();
        Ok(Redir {
            fd: text[..digits].parse().ok(),
            op: text[digits..].to_string(),
            target: self.word_at(target)?,
            loc: self.loc(op.start, target.end),
        })
    }

    /// The word from the cursor to `limit`, which fish's tokenizer found.
    ///
    /// Brace groups are read as `unescape_string_internal` (crates/common/src/lib.rs) reads
    /// them: a group with no `,` or `$` directly in it is literal text (`{a}`, `{}`, `{a b}`),
    /// its spaces kept; in a live group an unquoted space is a BRACE_SPACE, trimmed from the
    /// ends of each alternative (`expand_braces`, src/expand.rs) and a plain space inside
    /// one. Inside a variable's index a BRACE_SPACE is not whitespace to fish's
    /// `parse_slice`, so `{$x[1 2],z}` is the expansion error "Invalid index value"; the
    /// index keeps the marker for the emitter to report it.
    fn word(&mut self) -> PResult<Word> {
        let mut parts: Vec<Part> = Vec::new();
        let start = self.i;
        let mut lit = String::new();
        // what the tokenizer waits for: `}` for an open `{`, `]` for an open `[`
        let mut expecting: Vec<char> = Vec::new();
        // unescape_string_internal's bookkeeping, as indices into `parts`: the open `{`s,
        // the variables and `,`s that make a group live, the parts holding a BRACE_SPACE
        let mut open: Vec<usize> = Vec::new();
        let mut vars_or_seps: Vec<usize> = Vec::new();
        let mut spaced: Vec<usize> = Vec::new();
        macro_rules! flush {
            () => {
                if !lit.is_empty() {
                    parts.push(Part::Lit(std::mem::take(&mut lit)));
                }
            };
        }
        while let Some(c) = self.peek() {
            match c {
                ' ' if !open.is_empty() => {
                    flush!();
                    spaced.push(parts.len());
                    parts.push(Part::Raw(BRACE_SPACE.to_string()));
                    self.i += 1;
                }
                // `name[1 2]`: a `[` after the start of a word holds its spaces in the word
                '[' => {
                    if self.i != start {
                        expecting.push(']');
                    }
                    lit.push('[');
                    self.i += 1;
                }
                ']' if expecting.last() == Some(&']') => {
                    expecting.pop();
                    lit.push(']');
                    self.i += 1;
                }
                '\\' => {
                    self.i += 1;
                    if let Some(s) = self.escape()? {
                        lit.push_str(&s);
                    }
                }
                '\'' => {
                    flush!();
                    self.i += 1;
                    parts.push(Part::Single(self.single_quoted()?));
                }
                '"' => {
                    flush!();
                    self.i += 1;
                    let d = self.double_quoted(true)?;
                    if d.iter().any(|p| matches!(p, DPart::Var(_))) {
                        vars_or_seps.push(parts.len());
                    }
                    parts.push(Part::Double(d));
                }
                '$' => {
                    if let Some(p) = self.dollar(!open.is_empty(), false)? {
                        flush!();
                        if let Part::Var(v) = &p {
                            vars_or_seps.push(parts.len());
                            if index_has_brace_space(v) {
                                spaced.push(parts.len());
                            }
                        }
                        parts.push(p);
                    } else {
                        // fish: a `$` that names no variable is a parse error
                        return Err("fish: Expected a variable name after this $.".to_string());
                    }
                }
                '(' => {
                    flush!();
                    self.i += 1;
                    parts.push(self.cmd_subst(false)?);
                }
                '*' => {
                    flush!();
                    let mut stars = String::new();
                    while self.peek() == Some('*') {
                        stars.push('*');
                        self.i += 1;
                    }
                    // fish's `**` recurses wherever it stands; zsh's only as a `**/` directory
                    // component, so a bare `**` there becomes `**/*`
                    let component_start = match parts.last() {
                        None => true,
                        Some(Part::Lit(t) | Part::Raw(t)) => t.ends_with('/'),
                        _ => false,
                    };
                    if stars.len() == 2 && component_start && self.peek() != Some('/') {
                        stars.push_str("/*");
                    }
                    parts.push(Part::Raw(stars));
                }
                '~' if self.i == start => {
                    self.i += 1;
                    let mut t = String::from("~");
                    while let Some(n) = self.peek().filter(|n| n.is_alphanumeric() || matches!(n, '_' | '-' | '.')) {
                        t.push(n);
                        self.i += 1;
                    }
                    // fish has no `~+` / `~-` (zsh's PWD and OLDPWD): they stay as written
                    // and a `~name` that is no user is plain text (`expand_home_directory`)
                    if t == "~-" || (t == "~" && self.peek() == Some('+')) || (t != "~" && !is_user(&t[1..])) {
                        parts.push(Part::Lit(t));
                    } else {
                        parts.push(Part::Raw(t));
                    }
                }
                '{' => {
                    flush!();
                    open.push(parts.len());
                    expecting.push('}');
                    parts.push(Part::Raw("{".to_string()));
                    self.i += 1;
                }
                '}' => match expecting.last() {
                    None => return Err("fish: Unexpected '}' for unopened brace".to_string()),
                    Some(']') => return Err("fish: Unexpected '}' found, expecting ']'".to_string()),
                    Some(_) => {
                        expecting.pop();
                        flush!();
                        let b = open.pop().unwrap_or(0);
                        // a group with nothing to vary is literal, its spaces plain again
                        // (lib.rs, the `}` arm: "treat a brace with zero or one items as
                        // literal input")
                        if vars_or_seps.last().is_none_or(|&k| k < b) {
                            parts[b] = Part::Lit("{".to_string());
                            for &k in spaced.iter().filter(|&&k| k > b) {
                                restore_brace_space(&mut parts[k]);
                            }
                            spaced.retain(|&k| k < b);
                            lit.push('}');
                        } else {
                            parts.push(Part::Raw("}".to_string()));
                        }
                        // the `,`s and variables inside count for this group only
                        vars_or_seps.retain(|&k| k < b);
                        self.i += 1;
                    }
                },
                ',' if !open.is_empty() => {
                    flush!();
                    vars_or_seps.push(parts.len());
                    parts.push(Part::Raw(",".to_string()));
                    self.i += 1;
                }
                _ => {
                    lit.push(c);
                    self.i += 1;
                }
            }
        }
        if expecting.last() == Some(&']') {
            return Err("fish: Unexpected end of string, square brackets do not match".to_string());
        }
        // (`%self` alone is the shell's process id, `expand_percent_self`)
        if parts.is_empty() && lit == "%self" && self.s[start] == '%' {
            lit.clear();
            parts.push(Part::Var(VarRef::plain("__fish_pself")));
        }
        flush!();
        let parts = trim_brace_spaces(parts);
        let loc = parts
            .iter()
            .any(|p| matches!(p, Part::Raw(r) if r.starts_with('*')))
            .then(|| Box::new(self.loc(start, self.i)));
        // a command's argument ends at a NUL (`echo a\x00b` writes `a`)
        let mut parts = parts;
        if let Some(n) = parts.iter().position(|p| matches!(p, Part::Lit(t) if t.contains('\0'))) {
            parts.truncate(n + 1);
            if let Some(Part::Lit(t)) = parts.last_mut() {
                t.truncate(t.find('\0').unwrap_or(0));
            }
        }
        let error = self.index_error(&parts);
        Ok(Word { parts, loc, error })
    }

    /// The error of fish's `parse_slice` (src/expand.rs) for an index in the word that can
    /// be judged before anything expands: a literal 0 (`$x[0]`, `$x[-0]`, `$x[1..0]`), text
    /// that is no number (`$x[a]`), or an unquoted space inside a live brace group
    /// (`{$x[1 2],z}`), which reaches it as a BRACE_SPACE.
    fn index_error(&self, parts: &[Part]) -> Option<Box<(&'static str, Loc)>> {
        let mut found: Vec<(Option<&[String]>, &Slice)> = Vec::new();
        for p in parts {
            match p {
                Part::Var(v) => found.extend(v.slices.iter().enumerate().map(|(n, s)| (v.index.as_deref().filter(|_| n == 0), s))),
                Part::Double(ds) => found.extend(ds.iter().flat_map(|d| match d {
                    DPart::Var(v) => v.slices.iter().collect::<Vec<_>>(),
                    DPart::Cmd(_, sub) => sub.slice.iter().collect(),
                    DPart::Lit(_) => Vec::new(),
                }).map(|s| (None, s))),
                Part::Cmd(_, ix, sub) => found.extend(sub.slice.as_ref().map(|s| (ix.as_deref(), s))),
                _ => {}
            }
        }
        found.into_iter().find_map(|(toks, slice)| {
            if slice.word.error.is_some() {
                return slice.word.error.clone();
            }
            // (where a space in braces is, by the text before it)
            if let Some(t) = toks.and_then(|t| t.iter().find(|t| t.contains(BRACE_SPACE))) {
                let word: Vec<char> = t.chars().take_while(|c| *c != BRACE_SPACE).collect();
                let at = self.s[slice.start..].windows(word.len().max(1)).position(|w| w == word).map_or(slice.start, |n| slice.start + n);
                return Some(Box::new(("Invalid index value", self.loc(at, at))));
            }
            let (at, msg) = super::expand::parse_slice(&slice.word.text()?, 1).err()?;
            Some(Box::new((msg, self.loc(slice.start + at, slice.start + at))))
        })
    }

    /// After a backslash outside quotes: the text it stands for, or `None` for a continuation.
    fn escape(&mut self) -> PResult<Option<String>> {
        let Some(c) = self.peek() else {
            return Ok(Some("\\".to_string()));
        };
        self.i += 1;
        let simple = |ch: char| Ok(Some(ch.to_string()));
        match c {
            '\n' => Ok(None),
            'n' => simple('\n'),
            't' => simple('\t'),
            'r' => simple('\r'),
            'e' => simple('\x1b'),
            'a' => simple('\x07'),
            'b' => simple('\x08'),
            'f' => simple('\x0c'),
            'v' => simple('\x0b'),
            '0'..='7' => {
                // `\101`: up to three octal digits
                let mut v = c.to_digit(8).unwrap_or(0);
                let mut n = 1;
                while n < 3 {
                    match self.peek().and_then(|d| d.to_digit(8)) {
                        Some(d) => {
                            v = v * 8 + d;
                            self.i += 1;
                            n += 1;
                        }
                        None => break,
                    }
                }
                Ok(Some(self.bytes_to_text(v, 0o200..=0o377)))
            }
            'x' | 'X' => {
                let at = self.i;
                let text = self.hex_escape(2, c);
                // a byte of 0x80 or more starts a UTF-8 sequence the following escapes finish
                match text.chars().next().map(u32::from) {
                    Some(v) if text.chars().count() == 1 && (0x80..=0xff).contains(&v) && self.i > at => Ok(Some(self.bytes_to_text(v, 0x80..=0xff))),
                    _ => Ok(Some(text)),
                }
            }
            'u' => Ok(Some(self.hex_escape(4, c))),
            'U' => Ok(Some(self.hex_escape(8, c))),
            'c' => match self.peek() {
                Some(l @ '@'..='~') => {
                    self.i += 1;
                    simple(char::from(l as u8 & 0x1f))
                }
                _ => simple('c'),
            },
            other => simple(other),
        }
    }

    /// The byte escape (`\xHH` or `\OOO`) at the cursor, when there is one of 0x80 or more.
    fn next_byte_escape(&mut self) -> Option<u32> {
        let save = self.i;
        if self.peek() != Some('\\') {
            return None;
        }
        self.i += 1;
        let v = match self.peek() {
            Some('x' | 'X') => {
                self.i += 1;
                let mut v = 0u32;
                let mut n = 0;
                while n < 2 {
                    match self.peek().and_then(|d| d.to_digit(16)) {
                        Some(d) => {
                            v = v * 16 + d;
                            self.i += 1;
                            n += 1;
                        }
                        None => break,
                    }
                }
                if n == 0 { None } else { Some(v) }
            }
            Some(d @ '0'..='3') => {
                let mut v = d.to_digit(8).unwrap_or(0);
                self.i += 1;
                let mut n = 1;
                while n < 3 {
                    match self.peek().and_then(|d| d.to_digit(8)) {
                        Some(d) => {
                            v = v * 8 + d;
                            self.i += 1;
                            n += 1;
                        }
                        None => break,
                    }
                }
                Some(v)
            }
            _ => None,
        };
        match v {
            Some(v) if (0x80..=0xff).contains(&v) => Some(v),
            _ => {
                self.i = save;
                None
            }
        }
    }

    /// `first`, a byte escape of 0x80 or more, with the byte escapes that follow it: valid UTF-8
    /// together, they are the character fish writes; a lone byte stays the Latin-1 character.
    fn bytes_to_text(&mut self, first: u32, range: std::ops::RangeInclusive<u32>) -> String {
        if !range.contains(&first) {
            return char::from_u32(first).map(String::from).unwrap_or_default();
        }
        let mut bytes = vec![first as u8];
        while let Some(b) = self.next_byte_escape() {
            bytes.push(b as u8);
        }
        match String::from_utf8(bytes.clone()) {
            Ok(t) => t,
            Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
        }
    }

    fn hex_escape(&mut self, max: usize, lead: char) -> String {
        let mut v = 0u32;
        let mut n = 0;
        while n < max {
            match self.peek().and_then(|d| d.to_digit(16)) {
                Some(d) => {
                    v = v * 16 + d;
                    self.i += 1;
                    n += 1;
                }
                None => break,
            }
        }
        if n == 0 {
            return lead.to_string();
        }
        char::from_u32(v).map(String::from).unwrap_or_default()
    }

    /// After the opening `'`.
    fn single_quoted(&mut self) -> PResult<String> {
        let mut out = String::new();
        loop {
            match self.peek() {
                None => return Err("fish: Unexpected end of string, quotes are not balanced".to_string()),
                Some('\'') => {
                    self.i += 1;
                    return Ok(out);
                }
                Some('\\') if matches!(self.at(1), Some('\\' | '\'')) => {
                    out.push(self.at(1).unwrap_or('\\'));
                    self.i += 2;
                }
                Some(c) => {
                    out.push(c);
                    self.i += 1;
                }
            }
        }
    }

    /// The source between a function's header and its `end` (`get_function_body_source`,
    /// src/function.rs).
    fn function_body(&self, header: &[Span], span: Span) -> String {
        let mut at = header.last().map_or(span.start, |h| h.end);
        while at < span.end && !matches!(self.s[at], ';' | '\n') {
            // (a comment ends with its line, whatever is in it)
            let skipped = if self.s[at] == '#' { self.s[at..span.end].iter().position(|c| *c == '\n').unwrap_or(1) } else { 1 };
            at += skipped;
        }
        let text = self.text(Span { start: (at + 1).min(span.end), end: span.end });
        text.strip_suffix("end").unwrap_or(&text).to_string()
    }

    /// The text of an index inside `"…"`: only variables and `$(…)` expand in it.
    fn quoted_slice(&mut self, span: Span) -> PResult<Word> {
        let outer = (self.i, self.limit);
        (self.i, self.limit) = (span.start, span.end);
        let ds = self.double_quoted(false);
        (self.i, self.limit) = outer;
        Ok(Word { parts: vec![Part::Double(ds?)], ..Word::default() })
    }

    /// After the opening `"`, up to the closing one (`closed`) or the end of the text.
    fn double_quoted(&mut self, closed: bool) -> PResult<Vec<DPart>> {
        let mut out = Vec::new();
        let mut lit = String::new();
        loop {
            match self.peek() {
                None if !closed => break,
                None => return Err("fish: Unexpected end of string, quotes are not balanced".to_string()),
                Some('"') => {
                    self.i += 1;
                    break;
                }
                Some('\\') => match self.at(1) {
                    Some(n @ ('"' | '$' | '\\')) => {
                        lit.push(n);
                        self.i += 2;
                    }
                    Some('\n') => self.i += 2,
                    _ => {
                        lit.push('\\');
                        self.i += 1;
                    }
                },
                Some('$') => match self.dollar(false, true)? {
                    Some(Part::Var(v)) => {
                        if !lit.is_empty() {
                            out.push(DPart::Lit(std::mem::take(&mut lit)));
                        }
                        out.push(DPart::Var(v));
                    }
                    Some(Part::Cmd(s, _, sub)) => {
                        if !lit.is_empty() {
                            out.push(DPart::Lit(std::mem::take(&mut lit)));
                        }
                        out.push(DPart::Cmd(s, sub));
                    }
                    _ => return Err("fish: Expected a variable name after this $.".to_string()),
                },
                Some(c) => {
                    lit.push(c);
                    self.i += 1;
                }
            }
        }
        if !lit.is_empty() {
            out.push(DPart::Lit(lit));
        }
        Ok(out)
    }

    /// At `$`: a variable reference or `$(…)`; `None` when the `$` is a plain character.
    /// `in_brace`: the `$` is unquoted inside an open brace group, where a space in its
    /// index is a BRACE_SPACE.
    fn dollar(&mut self, in_brace: bool, quoted: bool) -> PResult<Option<Part>> {
        let mut j = self.i + 1;
        if self.s.get(j) == Some(&'(') {
            self.i = j + 1;
            return Ok(Some(self.cmd_subst(quoted)?));
        }
        let mut deref = false;
        let mut depth = 0;
        while self.s.get(j) == Some(&'$') {
            deref = true;
            depth += 1;
            j += 1;
        }
        let mut name = String::new();
        while let Some(&c) = self.s.get(j) {
            if c.is_alphanumeric() || c == '_' {
                name.push(c);
                j += 1;
            } else {
                break;
            }
        }
        if name.is_empty() {
            return Ok(None);
        }
        self.i = j;
        let mut index = None;
        let mut slices = Vec::new();
        while slices.len() <= depth {
            let Some((toks, slice)) = self.index_suffix(in_brace, quoted)? else { break };
            index.get_or_insert(toks);
            slices.push(slice);
        }
        Ok(Some(Part::Var(VarRef { name, deref, index, depth, slices })))
    }

    /// `[…]` directly after a variable name or a command substitution. With `brace_space`,
    /// a space outside any `(cmd)` in it is stored as BRACE_SPACE (the substitution's own
    /// text is replaced by its escaped output before fish unescapes the word).
    fn index_suffix(&mut self, brace_space: bool, quoted: bool) -> PResult<Option<(Vec<String>, Slice)>> {
        if self.peek() != Some('[') {
            return Ok(None);
        }
        let mut depth = 0i32;
        let mut j = self.i;
        let mut body = String::new();
        while let Some(&c) = self.s.get(j) {
            match c {
                '[' => {
                    depth += 1;
                    if depth > 1 {
                        body.push(c);
                    }
                }
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        let span = Span { start: self.i + 1, end: j };
                        let at = self.loc(span.start, span.end);
                        let word = if quoted { self.quoted_slice(span)? } else { self.word_at(span)? };
                        let raw = self.s[span.start..span.end].iter().collect();
                        self.i = j + 1;
                        if brace_space {
                            body = mark_brace_spaces(&body);
                        }
                        let toks = split_index_tokens(&body);
                        return Ok(Some((toks, Slice { word, at, start: span.start, raw })));
                    }
                    body.push(c);
                }
                _ => body.push(c),
            }
            j += 1;
        }
        // in quotes an unmatched `[` after a name is an index that has no end
        if quoted {
            let start = self.i + 1;
            let limit = self.limit.min(self.s.len()).max(start);
            let end = self.s[start..limit].iter().position(|c| *c == '"').map_or(limit, |n| start + n);
            let word = Word { parts: vec![Part::Lit(self.s[start..end].iter().chain(['['].iter()).collect())], ..Word::default() };
            self.i = end;
            // (fish's error is at the character after the closing quote)
            return Ok(Some((Vec::new(), Slice { word, at: self.loc(start, end), start: start + 1, raw: String::new() })));
        }
        // elsewhere it is just a character
        Ok(None)
    }

    /// Skip to just past the `)` that closes the substitution whose `(` was consumed:
    /// quotes, nested substitutions (also inside double quotes) and comments are skipped
    /// whole.
    fn scan_close(&mut self) -> bool {
        while let Some(c) = self.peek() {
            match c {
                '\\' => self.i += 2,
                '\'' => {
                    self.i += 1;
                    while let Some(q) = self.peek() {
                        self.i += if q == '\\' { 2 } else { 1 };
                        if q == '\'' {
                            break;
                        }
                    }
                }
                '"' => {
                    self.i += 1;
                    while let Some(q) = self.peek() {
                        if q == '\\' {
                            self.i += 2;
                        } else if q == '"' {
                            self.i += 1;
                            break;
                        } else if q == '$' && self.at(1) == Some('(') {
                            self.i += 2;
                            if !self.scan_close() {
                                return false;
                            }
                        } else {
                            self.i += 1;
                        }
                    }
                }
                '(' => {
                    self.i += 1;
                    if !self.scan_close() {
                        return false;
                    }
                }
                ')' => {
                    self.i += 1;
                    return true;
                }
                '#' if self.i == 0 || matches!(self.s[self.i - 1], ' ' | '\t' | '\n' | '(') => {
                    self.skip_comment();
                }
                _ => self.i += 1,
            }
        }
        false
    }

    /// After `(`: the substitution up to its matching `)`.
    fn cmd_subst(&mut self, quoted: bool) -> PResult<Part> {
        let start = self.i;
        if !self.scan_close() {
            return Err("fish: Unexpected end of string, expecting ')'".to_string());
        }
        self.i -= 1; // back onto the `)`
        let inner: String = self.s[start..self.i].iter().collect();
        self.i += 1;
        let at = self.loc(start - 1, self.i);
        // (fish numbers the lines of a substitution from 1)
        let script = parse(&inner)?;
        let (index, slice) = self.index_suffix(false, quoted)?.unzip();
        Ok(Part::Cmd(script, index, Box::new(Subst { at, src: inner, slice })))
    }
}

/// Is there a user of this name?
fn is_user(name: &str) -> bool {
    let Ok(name) = std::ffi::CString::new(name) else { return false };
    // SAFETY: the name is a valid C string; only whether the result is null is looked at
    unsafe { !libc::getpwnam(name.as_ptr()).is_null() }
}

/// fish's BRACE_SPACE (widestring/src/lib.rs): an unquoted space inside a brace group, kept
/// apart from whitespace until brace expansion. A private-use character, as fish's is.
pub const BRACE_SPACE: char = '\u{F707}';

/// An index body with its spaces outside any `(cmd)` turned into BRACE_SPACE.
fn mark_brace_spaces(body: &str) -> String {
    let mut depth = 0i32;
    body.chars()
        .map(|c| {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                ' ' if depth == 0 => return BRACE_SPACE,
                _ => {}
            }
            c
        })
        .collect()
}

/// True when a variable's index still holds a BRACE_SPACE: fish's `parse_slice` reads it as
/// neither whitespace nor a number, the expansion error "Invalid index value".
pub fn index_has_brace_space(v: &VarRef) -> bool {
    v.index.as_ref().is_some_and(|ix| ix.iter().any(|t| t.contains(BRACE_SPACE)))
}

/// A part inside a literal brace group gets its spaces back.
fn restore_brace_space(p: &mut Part) {
    match p {
        Part::Raw(r) if r.starts_with(BRACE_SPACE) => *p = Part::Lit(" ".to_string()),
        Part::Var(v) => {
            if let Some(ix) = &mut v.index {
                *ix = split_index_tokens(&ix.join(" ").replace(BRACE_SPACE, " "));
            }
        }
        _ => {}
    }
}

/// The BRACE_SPACEs left in a word stand in live brace groups: those at either end of an
/// alternative are dropped (`expand_braces` trims them), the rest are spaces. Adjacent
/// literal parts are joined again.
fn trim_brace_spaces(parts: Vec<Part>) -> Vec<Part> {
    let is_space = |p: &Part| matches!(p, Part::Raw(r) if r.starts_with(BRACE_SPACE));
    let is_edge = |p: Option<&Part>| matches!(p, Some(Part::Raw(r)) if matches!(r.as_str(), "{" | "," | "}"));
    let mut out: Vec<Part> = Vec::with_capacity(parts.len());
    let mut i = 0;
    while i < parts.len() {
        if !is_space(&parts[i]) {
            match (out.last_mut(), &parts[i]) {
                (Some(Part::Lit(a)), Part::Lit(b)) => a.push_str(b),
                _ => out.push(parts[i].clone()),
            }
            i += 1;
            continue;
        }
        let run = parts[i..].iter().take_while(|p| is_space(p)).count();
        let at_edge = is_edge(i.checked_sub(1).and_then(|k| parts.get(k))) || is_edge(parts.get(i + run));
        if !at_edge {
            let spaces = " ".repeat(run);
            match out.last_mut() {
                Some(Part::Lit(a)) => a.push_str(&spaces),
                _ => out.push(Part::Lit(spaces)),
            }
        }
        i += run;
    }
    out
}

/// Whitespace-separated tokens of an index, except inside `( … )`: `$x[(count $x)]`.
fn split_index_tokens(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    for c in body.chars() {
        match c {
            '(' => {
                depth += 1;
                cur.push(c);
            }
            ')' => {
                depth -= 1;
                cur.push(c);
            }
            c if c.is_whitespace() && depth == 0 => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn simple_words(src: &str) -> Vec<Word> {
        match &parse(src).unwrap()[0].job.cmds[0].0 {
            Cmd::Simple { words, .. } => words.clone(),
            other => panic!("not a simple command: {other:?}"),
        }
    }

    #[test]
    fn single_quote_escapes_only_backslash_and_quote() {
        let w = &simple_words(r"echo 'a\'b\\c\n'")[1];
        assert_eq!(w.text().unwrap(), "a'b\\c\\n");
    }

    #[test]
    fn unquoted_escapes_resolve() {
        let w = &simple_words(r"echo a\tb\ c\*")[1];
        assert_eq!(w.text().unwrap(), "a\tb c*");
    }

    #[test]
    fn command_substitution_nests_and_indexes() {
        let w = &simple_words("echo (string split , (echo a,b))[2]")[1];
        match &w.parts[0] {
            Part::Cmd(inner, Some(idx), _) => {
                assert_eq!(idx, &vec!["2".to_string()]);
                assert_eq!(inner.len(), 1);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn brace_needs_a_comma() {
        let w = &simple_words("echo {a,b}{c}")[1];
        assert!(w.parts.contains(&Part::Raw("{".into())));
        assert_eq!(w.parts.iter().filter(|p| **p == Part::Raw("{".into())).count(), 1);
    }

    /// fish's tokenizer rejects a `}` that closes nothing, a `)` inside an open brace group
    /// and an unclosed `[` after the start of a word; a brace group's word runs through its
    /// blanks and separators.
    #[test]
    fn brace_and_bracket_balance() {
        for bad in ["echo a}b", "echo {a,b}}", "echo }", "echo {a,b)}", "echo a[b", "echo $x["] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert_eq!(simple_words("echo {a, b;c|d} x").len(), 3);
        assert_eq!(simple_words("echo a[1 2] x").len(), 3);
        assert!(parse("{ echo a}").is_ok());
    }

    /// A space in a variable's index inside a live brace group stays fish's BRACE_SPACE
    /// (the "Invalid index value" error); a literal group gives the space back.
    #[test]
    fn brace_space_in_an_index() {
        let var = |src: &str| match &simple_words(src)[1].parts[..] {
            [Part::Raw(_), Part::Var(v), ..] | [Part::Lit(_), Part::Var(v), ..] => v.clone(),
            other => panic!("{other:?}"),
        };
        assert!(index_has_brace_space(&var("echo {$x[1 2],z}")));
        assert!(!index_has_brace_space(&var("echo {$x[1\t2],z}")));
        assert!(!index_has_brace_space(&var("echo {$x[(echo 1 2)],z}")));
        let inner = &simple_words("echo {{$x[1 2]}}")[1].parts;
        assert!(inner.iter().any(|p| matches!(p, Part::Var(v) if v.index == Some(vec!["1".into(), "2".into()]))));
    }

    #[test]
    fn if_condition_takes_following_and_or() {
        let s = parse("if a\nand b\n echo x\nend").unwrap();
        match &s[0].job.cmds[0].0 {
            Cmd::If { arms, .. } => {
                assert_eq!(arms[0].0.len(), 2);
                assert_eq!(arms[0].0[1].conn, Conn::And);
                assert_eq!(arms[0].1.len(), 1);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn else_if_chains_and_missing_end_is_an_error() {
        assert!(parse("if a; b; else if c; d; else; e; end").is_ok());
        assert!(parse("if a; b").is_err());
        assert!(parse("end").is_err());
    }

    #[test]
    fn redirect_with_fd_and_dup() {
        match &parse("cmd 2>&1 >out").unwrap()[0].job.cmds[0].0 {
            Cmd::Simple { redirs, .. } => {
                assert_eq!(redirs[0].fd, Some(2));
                assert_eq!(redirs[0].op, ">&");
                assert_eq!(redirs[1].op, ">");
            }
            other => panic!("{other:?}"),
        }
    }
}
