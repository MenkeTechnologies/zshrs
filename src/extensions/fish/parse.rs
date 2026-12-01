//! fish source → AST.
//!
//! One pass over the characters: fish has no separate token stream because
//! its quoting is context sensitive (`(` starts a command substitution in a
//! bare word but not inside `'…'` or `"…"`; `[` is an index only directly
//! after `$name`). Everything here follows the fish 4 grammar as documented
//! in `fish-doc` (`language`, `cmds/*`) and checked against /opt/homebrew/bin/fish.

/// `$name`, `$$name`, `$name[idx…]`.
#[derive(Debug, Clone, PartialEq)]
pub struct VarRef {
    pub name: String,
    /// `$$name`: the value of the variable named by `$name`.
    pub deref: bool,
    /// Whitespace-separated tokens between `[` and `]`, raw (`1`, `-1`, `2..4`, `$i`).
    pub index: Option<Vec<String>>,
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
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Word {
    pub parts: Vec<Part>,
    /// Where the word is, kept for a command name and a word with a wildcard: the
    /// words fish's errors point at.
    pub loc: Option<Box<Loc>>,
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
        /// The whole lines the definition is on, as written: what an error inside the
        /// function shows its line from.
        lines: String,
        /// Line the definition starts on.
        line: usize,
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
    /// `2>|`: standard error only.
    Err,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    /// Source line the job starts on (1-based, within the file or `eval` string).
    pub line: usize,
    pub negate: bool,
    /// Prefixed with `time`.
    pub timed: bool,
    /// Each command and the pipe that follows it (the last one's is unused).
    pub cmds: Vec<(Cmd, Pipe)>,
    pub bg: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub conn: Conn,
    pub job: Job,
}

pub type Script = Vec<Stmt>;

type PResult<T> = Result<T, String>;

pub struct Parser {
    s: Vec<char>,
    i: usize,
    /// Positions of the newlines, for line numbers.
    nl: Vec<usize>,
    /// Line number of the first line (a command substitution starts partway down).
    base: usize,
    /// Open `{ … }` blocks; a `}` at statement start closes one.
    braces: usize,
    /// Open `while` / `for` loops in the function (or script) being read; `break` and
    /// `continue` need one.
    loops: usize,
}

/// Parse a whole fish script.
pub fn parse(src: &str) -> PResult<Script> {
    parse_at(src, 1)
}

/// [`parse`] for text that starts on line `first` of its file.
pub fn parse_at(src: &str, first: usize) -> PResult<Script> {
    let s: Vec<char> = src.chars().collect();
    let nl = s.iter().enumerate().filter(|(_, &c)| c == '\n').map(|(i, _)| i).collect();
    let mut p = Parser {
        s,
        i: 0,
        nl,
        base: first - 1,
        braces: 0,
        loops: 0,
    };
    let script = p.script(&[]).map_err(|e| format!("{e} (line {})", p.line_at(p.i)))?;
    match p.peek_kw() {
        Some(kw) => Err(format!("fish: '{kw}' outside of a block")),
        None if p.i < p.s.len() => Err("fish: Expected a command, but found ')'".to_string()),
        None => Ok(script),
    }
}

const WORD_END: &[char] = &[' ', '\t', '\n', ';', '|', '&', '<', '>', ')'];

impl Parser {
    fn line_at(&self, i: usize) -> usize {
        self.base + self.nl.partition_point(|&p| p < i) + 1
    }

    /// Where `start..end` is: its line, column and width (cut off at the end of the line)
    /// and the text of the line.
    fn loc(&self, start: usize, end: usize) -> Loc {
        let n = self.nl.partition_point(|&p| p < start);
        let from = if n == 0 { 0 } else { self.nl[n - 1] + 1 };
        let to = self.nl.get(n).copied().unwrap_or(self.s.len());
        Loc {
            line: self.base + n + 1,
            col: start - from,
            len: end.min(to).saturating_sub(start),
            text: self.s[from..to].iter().collect(),
        }
    }

    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }

    fn at(&self, off: usize) -> Option<char> {
        self.s.get(self.i + off).copied()
    }

    fn starts_with(&self, lit: &str) -> bool {
        lit.chars().enumerate().all(|(k, c)| self.at(k) == Some(c))
    }

    /// Spaces, tabs and `\<newline>` continuations.
    fn skip_blank(&mut self) {
        loop {
            match self.peek() {
                Some(' ' | '\t') => self.i += 1,
                Some('\\') if self.at(1) == Some('\n') => {
                    self.i += 2;
                    // comment lines (and blank ones) inside a continuation are skipped
                    // and the command goes on after them
                    loop {
                        let mut j = self.i;
                        while matches!(self.s.get(j), Some(' ' | '\t')) {
                            j += 1;
                        }
                        if self.s.get(j) == Some(&'#') {
                            while !matches!(self.s.get(j), None | Some('\n')) {
                                j += 1;
                            }
                            self.i = (j + 1).min(self.s.len());
                        } else {
                            break;
                        }
                    }
                }
                _ => break,
            }
        }
    }

    fn skip_comment(&mut self) {
        while !matches!(self.peek(), None | Some('\n')) {
            self.i += 1;
        }
    }

    /// Blank space, newlines, `;` and comments between statements.
    fn skip_separators(&mut self) {
        loop {
            self.skip_blank();
            match self.peek() {
                Some('\n' | ';') => self.i += 1,
                Some('#') => self.skip_comment(),
                _ => break,
            }
        }
    }

    /// The bare word at the cursor, without consuming it.
    fn peek_kw(&self) -> Option<String> {
        let mut j = self.i;
        let mut w = String::new();
        while let Some(&c) = self.s.get(j) {
            if WORD_END.contains(&c) || matches!(c, '(' | '\'' | '"' | '$' | '\\' | '#') {
                break;
            }
            w.push(c);
            j += 1;
        }
        let kw = matches!(
            w.as_str(),
            "if" | "else" | "end" | "for" | "while" | "switch" | "case" | "function" | "begin"
        );
        kw.then_some(w)
    }

    fn eat_kw(&mut self, kw: &str) {
        self.i += kw.chars().count();
    }

    /// Statements until EOF or one of the `terms` keywords (left unconsumed).
    fn script(&mut self, terms: &[&str]) -> PResult<Script> {
        let mut out = Vec::new();
        let mut conn = Conn::Seq;
        loop {
            self.skip_separators();
            if self.peek().is_none() || self.peek() == Some(')') {
                break;
            }
            if self.braces > 0 && self.peek() == Some('}') {
                break;
            }
            if let Some(kw) = self.peek_kw() {
                if terms.contains(&kw.as_str()) {
                    break;
                }
            }
            match self.peek_word_text().as_deref() {
                Some(kw @ ("and" | "or")) => {
                    self.i += kw.len();
                    conn = if kw == "and" { Conn::And } else { Conn::Or };
                    // the command follows on the same line
                    self.skip_blank();
                    if matches!(self.peek(), None | Some('\n' | ';' | '#')) {
                        return Err("fish: Expected a command, but found end of the input".to_string());
                    }
                    continue;
                }
                _ => {}
            }
            let job = self.job()?;
            out.push(Stmt { conn, job });
            conn = Conn::Seq;
            // `a && b || c` on one line.
            self.skip_blank();
            if self.starts_with("&&") {
                self.i += 2;
                conn = Conn::And;
                self.skip_blank_nl();
            } else if self.starts_with("||") {
                self.i += 2;
                conn = Conn::Or;
                self.skip_blank_nl();
            }
        }
        // `a &&` / `a; and` with nothing after it
        if conn != Conn::Seq {
            return Err("fish: Expected a command, but found end of the input".to_string());
        }
        Ok(out)
    }

    fn skip_blank_nl(&mut self) {
        loop {
            self.skip_blank();
            match self.peek() {
                Some('\n') => self.i += 1,
                Some('#') => self.skip_comment(),
                _ => break,
            }
        }
    }

    /// The unquoted literal word at the cursor (`and`, `or`, `not`, `in`), unconsumed.
    fn peek_word_text(&self) -> Option<String> {
        let mut j = self.i;
        let mut w = String::new();
        while let Some(&c) = self.s.get(j) {
            if WORD_END.contains(&c) || matches!(c, '(' | '\'' | '"' | '$' | '\\') {
                // a word like `and` ends only at a real delimiter
                if w.is_empty() || matches!(c, '(' | '\'' | '"' | '$' | '\\') {
                    return None;
                }
                break;
            }
            w.push(c);
            j += 1;
        }
        (!w.is_empty()).then_some(w)
    }

    /// `and` / `or` chained onto a condition (`if a; and b`).
    fn condition(&mut self) -> PResult<Vec<Stmt>> {
        let mut out = vec![Stmt {
            conn: Conn::Seq,
            job: self.job()?,
        }];
        loop {
            let save = self.i;
            // `if a && b` / `while a || b`: the operator form on the same line
            self.skip_blank();
            let op = if self.starts_with("&&") {
                Some(Conn::And)
            } else if self.starts_with("||") {
                Some(Conn::Or)
            } else {
                None
            };
            if let Some(conn) = op {
                self.i += 2;
                self.skip_blank_nl();
                out.push(Stmt {
                    conn,
                    job: self.job()?,
                });
                continue;
            }
            self.i = save;
            self.skip_separators();
            let conn = match self.peek_word_text().as_deref() {
                Some("and") => Conn::And,
                Some("or") => Conn::Or,
                _ => {
                    self.i = save;
                    return Ok(out);
                }
            };
            self.i += if conn == Conn::And { 3 } else { 2 };
            self.skip_blank();
            out.push(Stmt {
                conn,
                job: self.job()?,
            });
        }
    }

    fn job(&mut self) -> PResult<Job> {
        self.skip_blank();
        let line = self.line_at(self.i);
        let mut negate = false;
        let mut timed = false;
        loop {
            self.skip_blank();
            match self.peek_word_text().as_deref() {
                Some("not" | "!") => {
                    negate = !negate;
                    self.i += if self.peek() == Some('!') { 1 } else { 3 };
                }
                Some("time") if !timed => {
                    timed = true;
                    self.i += 4;
                }
                _ => break,
            }
        }
        let mut cmds = Vec::new();
        let bg;
        loop {
            // `x | not y`: the status of the pipeline is the negated status of its last stage
            self.skip_blank();
            if !cmds.is_empty() {
                if let Some("not" | "!") = self.peek_word_text().as_deref() {
                    negate = !negate;
                    self.i += if self.peek() == Some('!') { 1 } else { 3 };
                    self.skip_blank();
                }
            }
            let cmd = self.command()?;
            self.skip_blank();
            let mut pipe = self.pipe_operator();
            if pipe.is_none() {
                // a pipe may start the next line, with comment lines between
                let save = self.i;
                self.skip_blank_nl();
                pipe = self.pipe_operator();
                if pipe.is_none() {
                    self.i = save;
                }
            }
            match pipe {
                Some(p) => {
                    cmds.push((cmd, p));
                    self.skip_blank_nl();
                }
                None => {
                    cmds.push((cmd, Pipe::Out));
                    bg = self.peek() == Some('&')
                        && !matches!(self.at(1), Some('&' | '>' | '|'));
                    if bg {
                        self.i += 1;
                    }
                    break;
                }
            }
        }
        Ok(Job { line, negate, timed, cmds, bg })
    }

    /// `|`, `&|` (both streams) or `2>|` (stderr only), consumed.
    fn pipe_operator(&mut self) -> Option<Pipe> {
        if self.starts_with("&|") {
            self.i += 2;
            Some(Pipe::Both)
        } else if self.starts_with("2>|") {
            self.i += 3;
            Some(Pipe::Err)
        } else if self.peek() == Some('|') && self.at(1) != Some('|') {
            self.i += 1;
            Some(Pipe::Out)
        } else {
            None
        }
    }

    fn command(&mut self) -> PResult<Cmd> {
        self.skip_blank();
        if let Some(c) = self.env_prefixed_compound()? {
            return Ok(c);
        }
        // fish 4.1 brace block: `{ cmd; cmd }`. A `{` in command position always opens one
        // (tokenizer.rs, `'{' if … at_command_position`), so `{echo a}` is a block too.
        if self.peek() == Some('{') {
            self.i += 1;
            self.braces += 1;
            let body = self.script(&[]);
            self.braces -= 1;
            let body = body?;
            self.skip_separators();
            if self.peek() != Some('}') {
                return Err("fish: Missing end to balance this brace".to_string());
            }
            self.i += 1;
            return Ok(Cmd::Begin {
                body,
                redirs: self.trailing_redirs()?,
            });
        }
        let kw = self.peek_kw();
        match kw.as_deref() {
            Some("if") => self.cmd_if(),
            Some("while") => {
                self.eat_kw("while");
                let cond = self.condition()?;
                self.loops += 1;
                let body = self.script(&["end"]);
                self.loops -= 1;
                let body = body?;
                self.expect_end()?;
                Ok(Cmd::While {
                    cond,
                    body,
                    redirs: self.trailing_redirs()?,
                })
            }
            Some("for") => self.cmd_for(),
            Some("switch") => self.cmd_switch(),
            Some("function") => {
                let start = self.i;
                let line = self.line_at(start);
                self.eat_kw("function");
                let header = self.words_to_eol()?;
                if header.is_empty() {
                    return Err("fish: function: Expected exactly one function name".to_string());
                }
                // a function body is its own place: a loop around the definition does not count
                let outer_loops = std::mem::take(&mut self.loops);
                let body = self.script(&["end"]);
                self.loops = outer_loops;
                let body = body?;
                self.expect_end()?;
                let src: String = self.s[start..self.i].iter().collect();
                let first = self.s[..start].iter().rposition(|&c| c == '\n').map_or(0, |n| n + 1);
                let last = self.s[self.i..].iter().position(|&c| c == '\n').map_or(self.s.len(), |n| self.i + n);
                let lines: String = self.s[first..last].iter().collect();
                Ok(Cmd::Function {
                    header,
                    body,
                    src,
                    lines,
                    line,
                })
            }
            Some("begin") => {
                self.eat_kw("begin");
                let body = self.script(&["end"])?;
                self.expect_end()?;
                Ok(Cmd::Begin {
                    body,
                    redirs: self.trailing_redirs()?,
                })
            }
            Some(other) => Err(format!("fish: '{other}' outside of a block")),
            None => self.simple(),
        }
    }

    /// `NAME=value … if|while|for|switch|begin|function …`.
    fn env_prefixed_compound(&mut self) -> PResult<Option<Cmd>> {
        let save = self.i;
        let mut assigns = Vec::new();
        loop {
            self.skip_blank();
            let before = self.i;
            let is_assign = self.s[before..]
                .iter()
                .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
                .count();
            if is_assign == 0 || self.s.get(before + is_assign) != Some(&'=') {
                break;
            }
            match self.word()? {
                Some(w) => assigns.push(w),
                None => break,
            }
        }
        if !assigns.is_empty() && self.peek_kw().is_some() {
            let inner = Box::new(self.command()?);
            return Ok(Some(Cmd::WithEnv { assigns, inner }));
        }
        self.i = save;
        Ok(None)
    }

    fn expect_end(&mut self) -> PResult<()> {
        self.skip_separators();
        if self.peek_kw().as_deref() == Some("end") {
            self.eat_kw("end");
            Ok(())
        } else {
            Err("fish: Missing end to balance this block".to_string())
        }
    }

    fn cmd_if(&mut self) -> PResult<Cmd> {
        self.eat_kw("if");
        let mut arms = Vec::new();
        let mut els = None;
        let mut cond = self.condition()?;
        loop {
            let body = self.script(&["else", "end"])?;
            arms.push((cond, body));
            self.skip_separators();
            if self.peek_kw().as_deref() == Some("else") {
                self.eat_kw("else");
                self.skip_blank();
                if self.peek_kw().as_deref() == Some("if") {
                    self.eat_kw("if");
                    cond = self.condition()?;
                    continue;
                }
                els = Some(self.script(&["end"])?);
            }
            break;
        }
        self.expect_end()?;
        Ok(Cmd::If {
            arms,
            els,
            redirs: self.trailing_redirs()?,
        })
    }

    fn cmd_for(&mut self) -> PResult<Cmd> {
        self.eat_kw("for");
        self.skip_blank();
        let var = self.word()?.ok_or("fish: for: Expected a variable name")?;
        self.skip_blank();
        if self.peek_word_text().as_deref() != Some("in") {
            return Err("fish: for: Expected the word 'in'".to_string());
        }
        self.i += 2;
        let list = self.words_to_eol()?;
        self.loops += 1;
        let body = self.script(&["end"]);
        self.loops -= 1;
        let body = body?;
        self.expect_end()?;
        Ok(Cmd::For {
            var,
            list,
            body,
            redirs: self.trailing_redirs()?,
        })
    }

    fn cmd_switch(&mut self) -> PResult<Cmd> {
        self.eat_kw("switch");
        self.skip_blank();
        let at = self.i;
        let mut subject = self.word()?.ok_or("fish: switch: Expected exactly one argument")?;
        // (its errors point at it)
        if subject.loc.is_none() {
            subject.loc = Some(Box::new(self.loc(at, self.i)));
        }
        let mut cases = Vec::new();
        loop {
            self.skip_separators();
            match self.peek_kw().as_deref() {
                Some("case") => {
                    self.eat_kw("case");
                    let pats = self.words_to_eol()?;
                    let body = self.script(&["case", "end"])?;
                    cases.push((pats, body));
                }
                Some("end") => break,
                _ => return Err("fish: switch: Expected a 'case' or 'end'".to_string()),
            }
        }
        self.expect_end()?;
        Ok(Cmd::Switch {
            subject,
            cases,
            redirs: self.trailing_redirs()?,
        })
    }

    /// Words up to the end of the statement (newline or `;`), used by `for`, `case` and
    /// `function` headers.
    fn words_to_eol(&mut self) -> PResult<Vec<Word>> {
        let mut out = Vec::new();
        loop {
            self.skip_blank();
            if matches!(self.peek(), None | Some('\n' | ';')) {
                return Ok(out);
            }
            if self.peek() == Some('#') {
                self.skip_comment();
                continue;
            }
            match self.word()? {
                Some(w) => out.push(w),
                None => return Err("fish: Expected a word".to_string()),
            }
        }
    }

    fn trailing_redirs(&mut self) -> PResult<Vec<Redir>> {
        let mut redirs = Vec::new();
        loop {
            self.skip_blank();
            match self.redirect()? {
                Some(r) => redirs.push(r),
                None => return Ok(redirs),
            }
        }
    }

    fn simple(&mut self) -> PResult<Cmd> {
        let mut words = Vec::new();
        let mut redirs = Vec::new();
        loop {
            self.skip_blank();
            match self.peek() {
                None | Some('\n' | ';' | ')') => break,
                Some('2') if self.starts_with("2>|") => break,
                // a `}` outside a word closes a `{ … }` block, or is an error (tokenizer.rs,
                // ClosingUnopenedBrace)
                Some('}') if self.braces > 0 => break,
                Some('}') => return Err("fish: Unexpected '}' for unopened brace".to_string()),
                Some('#') if words.is_empty() || self.at_word_start() => {
                    self.skip_comment();
                    break;
                }
                Some('|') => break,
                Some('&') if !matches!(self.at(1), Some('>')) => break,
                _ => {}
            }
            if let Some(r) = self.redirect()? {
                redirs.push(r);
                continue;
            }
            let at = self.i;
            match self.word()? {
                Some(mut w) => {
                    // (the command name, after any `NAME=value` words: an unknown
                    // command's error points at it)
                    let assigns = words.iter().all(|p: &Word| matches!(p.parts.first(), Some(Part::Lit(s)) if s.contains('=')));
                    if assigns && w.loc.is_none() {
                        w.loc = Some(Box::new(self.loc(at, self.i)));
                    }
                    words.push(w)
                }
                None => break,
            }
        }
        if words.is_empty() && redirs.is_empty() {
            return Err("fish: Expected a command".to_string());
        }
        if self.loops == 0 {
            if let Some(name @ ("break" | "continue")) = words.first().and_then(|w| w.bare()) {
                return Err(format!("fish: {name}: Not inside of loop"));
            }
        }
        Ok(Cmd::Simple { words, redirs })
    }

    /// True when the cursor is at the start of a word (the previous char is blank).
    fn at_word_start(&self) -> bool {
        self.i == 0 || matches!(self.s[self.i - 1], ' ' | '\t' | '\n')
    }

    /// `[N]>`, `>>`, `<`, `>&`, `<&`, `>?`, `&>`, `&>>` and their target.
    fn redirect(&mut self) -> PResult<Option<Redir>> {
        let save = self.i;
        let mut fd = None;
        let mut j = self.i;
        let mut digits = String::new();
        while let Some(c) = self.s.get(j).filter(|c| c.is_ascii_digit()) {
            digits.push(*c);
            j += 1;
        }
        if !digits.is_empty() && matches!(self.s.get(j), Some('<' | '>')) {
            fd = digits.parse().ok();
            self.i = j;
        }
        let op = ["&>>", "&>", ">>", ">&", ">?", ">", "<&", "<"]
            .into_iter()
            .find(|op| self.starts_with(op));
        let Some(op) = op else {
            self.i = save;
            return Ok(None);
        };
        if fd.is_some() && op.starts_with('&') {
            self.i = save;
            return Ok(None);
        }
        self.i += op.len();
        self.skip_blank();
        let target = self.word()?.ok_or("fish: Expected a string, but found end of the statement")?;
        Ok(Some(Redir {
            fd,
            op: op.to_string(),
            target,
        }))
    }

    /// One word, or `None` at a delimiter.
    ///
    /// The extent of a word is the one fish's tokenizer gives it (`read_string`,
    /// src/tokenizer.rs): while a `{`, or a `[` that does not start the word, is open,
    /// blanks, `;`, `|`, `&`, `<` and `>` belong to the word; a `}` that closes nothing ends
    /// it, and a `)` inside an open one is an error.
    ///
    /// Brace groups are read as `unescape_string_internal` (crates/common/src/lib.rs) reads
    /// them: a group with no `,` or `$` directly in it is literal text (`{a}`, `{}`, `{a b}`),
    /// its spaces kept; in a live group an unquoted space is a BRACE_SPACE, trimmed from the
    /// ends of each alternative (`expand_braces`, src/expand.rs) and a plain space inside
    /// one. Inside a variable's index a BRACE_SPACE is not whitespace to fish's
    /// `parse_slice`, so `{$x[1 2],z}` is the expansion error "Invalid index value"; the
    /// index keeps the marker for the emitter to report it.
    fn word(&mut self) -> PResult<Option<Word>> {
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
            if expecting.is_empty() && WORD_END.contains(&c) {
                break;
            }
            match c {
                ')' => {
                    let want = expecting.last().copied().unwrap_or('}');
                    return Err(format!("fish: Unexpected ')' found, expecting '{want}'"));
                }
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
                    let d = self.double_quoted()?;
                    if d.iter().any(|p| matches!(p, DPart::Var(_))) {
                        vars_or_seps.push(parts.len());
                    }
                    parts.push(Part::Double(d));
                }
                '$' => {
                    if let Some(p) = self.dollar(!open.is_empty())? {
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
                    parts.push(self.cmd_subst()?);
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
                    if t == "~-" || (t == "~" && self.peek() == Some('+')) {
                        parts.push(Part::Lit(t));
                    } else {
                        parts.push(Part::Raw(t));
                    }
                }
                '{' if self.brace_unclosed() => {
                    return Err("fish: Unexpected end of string, incomplete parameter expansion".to_string());
                }
                '{' => {
                    flush!();
                    open.push(parts.len());
                    expecting.push('}');
                    parts.push(Part::Raw("{".to_string()));
                    self.i += 1;
                }
                '}' => match expecting.last() {
                    None => break,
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
        flush!();
        let parts = trim_brace_spaces(parts);
        let loc = parts
            .iter()
            .any(|p| matches!(p, Part::Raw(r) if r.starts_with('*')))
            .then(|| Box::new(self.loc(start, self.i)));
        Ok((!parts.is_empty() || self.i > start).then_some(Word { parts, loc }))
    }

    /// At `{`: true when no `}` closes it anywhere in the rest of the input (the braces of
    /// `{a b}` or `{a;b}` are literal text once closed, but an open one is an error).
    fn brace_unclosed(&self) -> bool {
        self.brace_close().is_none()
    }

    /// The index of the `}` that closes the `{` at the cursor.
    fn brace_close(&self) -> Option<usize> {
        let mut depth = 0i32;
        let mut j = self.i;
        while let Some(&c) = self.s.get(j) {
            match c {
                '\\' => j += 1,
                '\'' | '"' => {
                    j += 1;
                    while let Some(&q) = self.s.get(j) {
                        if q == '\\' {
                            j += 1;
                        } else if q == c {
                            break;
                        }
                        j += 1;
                    }
                }
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(j);
                    }
                }
                _ => {}
            }
            j += 1;
        }
        None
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
                Some(l) if l.is_ascii_alphabetic() => {
                    self.i += 1;
                    simple(char::from((l.to_ascii_lowercase() as u8) - b'a' + 1))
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

    /// After the opening `"`.
    fn double_quoted(&mut self) -> PResult<Vec<DPart>> {
        let mut out = Vec::new();
        let mut lit = String::new();
        loop {
            match self.peek() {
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
                Some('$') => match self.dollar(false)? {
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
    fn dollar(&mut self, in_brace: bool) -> PResult<Option<Part>> {
        let mut j = self.i + 1;
        if self.s.get(j) == Some(&'(') {
            self.i = j + 1;
            return Ok(Some(self.cmd_subst()?));
        }
        let mut deref = false;
        while self.s.get(j) == Some(&'$') {
            deref = true;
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
        let index = self.index_suffix(in_brace)?;
        Ok(Some(Part::Var(VarRef { name, deref, index })))
    }

    /// `[…]` directly after a variable name or a command substitution. With `brace_space`,
    /// a space outside any `(cmd)` in it is stored as BRACE_SPACE (the substitution's own
    /// text is replaced by its escaped output before fish unescapes the word).
    fn index_suffix(&mut self, brace_space: bool) -> PResult<Option<Vec<String>>> {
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
                        self.i = j + 1;
                        if brace_space {
                            body = mark_brace_spaces(&body);
                        }
                        let toks = split_index_tokens(&body);
                        return Ok(Some(toks));
                    }
                    body.push(c);
                }
                '\n' => break,
                _ => body.push(c),
            }
            j += 1;
        }
        // an unmatched `[` after a name is just a character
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
    fn cmd_subst(&mut self) -> PResult<Part> {
        let start = self.i;
        if !self.scan_close() {
            return Err("fish: Unexpected end of string, parentheses do not match".to_string());
        }
        self.i -= 1; // back onto the `)`
        let inner: String = self.s[start..self.i].iter().collect();
        self.i += 1;
        let at = self.loc(start - 1, self.i);
        // (fish numbers the lines of a substitution from 1)
        let script = parse(&inner)?;
        let index = self.index_suffix(false)?;
        Ok(Part::Cmd(script, index, Box::new(Subst { at, src: inner })))
    }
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

/// An index fish's `parse_slice` cannot read: a literal that is not a number or a `..` range
/// (`$x[a]`, `$x[1,2]`); one that names a variable is judged by what it expands to.
pub fn index_is_invalid(v: &VarRef) -> bool {
    let number = |t: &str| {
        let t = t.strip_prefix('-').unwrap_or(t);
        t.chars().all(|c| c.is_ascii_digit())
    };
    v.index.as_ref().is_some_and(|ix| {
        ix.iter().any(|t| {
            if t.contains('(') || t.contains(BRACE_SPACE) {
                return false;
            }
            if t.contains('$') {
                return false;
            }
            !t.split("..").all(number)
        })
    })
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
