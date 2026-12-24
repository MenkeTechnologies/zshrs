//! The indentation `functions` and `type` give a function defined at the prompt, by `-c` or
//! `eval` (fish's `parse_util_compute_indents` and `apply_indents`). One that came from a file
//! is shown as written.

use super::complete::matching_paren;
use super::syntax::{tokenize, Kind};

const SPACES: usize = 4;

/// A block the text is in.
struct Block {
    /// Its header is not over, and whether that is commands (`if`, `while`), which are inside
    /// the block already, or words (`for`, `switch`, `function`).
    header: Option<bool>,
    switch: Switch,
    /// The job it started in had gone on to another line.
    continued: bool,
}

#[derive(PartialEq)]
enum Switch {
    No,
    /// before the first `case`
    Open,
    /// in a `case` that has no command yet
    Empty,
    Case,
}

struct Walk<'a> {
    s: &'a [char],
    base: usize,
    blocks: Vec<Block>,
    continued: bool,
    /// The indent of the character after each newline that gets one.
    out: &'a mut Vec<(usize, usize)>,
}

impl Walk<'_> {
    /// The indent of a job that starts here.
    fn level(&self) -> usize {
        let of = |b: &Block| usize::from(b.header != Some(false)) + usize::from(b.continued) + usize::from(matches!(b.switch, Switch::Empty | Switch::Case));
        self.base + self.blocks.iter().map(of).sum::<usize>()
    }

    /// The newlines of `s[from..to]`, what lies between two tokens; `keyword` is the one after.
    fn gap(&mut self, from: usize, to: usize, keyword: &str, offset: usize) {
        let mut comment = false;
        for i in from..to {
            match self.s[i] {
                '#' => comment = true,
                '\n' => {
                    self.continued |= !comment && i > from && self.s[i - 1] == '\\';
                    comment = false;
                    // the line `end`, `else` or `case` is on is the block's own
                    let own = self.s[i + 1..to].iter().all(|c| matches!(c, ' ' | '\t')) && i + 1 <= to;
                    let mut level = self.level() + usize::from(self.continued);
                    let last = self.blocks.last();
                    let case = last.is_some_and(|b| matches!(b.switch, Switch::Empty | Switch::Case));
                    match keyword {
                        "end" | "else" | "}" if own => level -= 1 + usize::from(case) + usize::from(self.continued),
                        "case" if case && (own || last.is_some_and(|b| b.switch == Switch::Empty)) => level -= 1,
                        _ => {}
                    }
                    self.out.push((offset + i, level));
                }
                _ => {}
            }
        }
    }

    /// The newlines inside the word `s[from..to]`: those in quotes stay as they are.
    fn word(&mut self, from: usize, to: usize, offset: usize) {
        let level = self.level();
        let mut quote = None;
        let mut i = from;
        while i < to {
            match (self.s[i], quote) {
                ('\\', _) if self.s.get(i + 1) != Some(&'\n') => i += 1,
                (c @ ('\'' | '"'), None) => quote = Some(c),
                (c, Some(q)) if c == q => quote = None,
                // (in double quotes `$(` starts one as well)
                ('(', None | Some('"')) if quote.is_none() || i > from && self.s[i - 1] == '$' => {
                    let close = matching_paren(self.s, i).min(to);
                    walk(&self.s[i + 1..close], level + 1, offset + i + 1, self.out);
                    // (a `)` on a line of its own is where the job is, or in quotes stays)
                    if let Some(at) = (i + 1..close).rev().take_while(|&k| self.s[k].is_whitespace()).find(|&k| self.s[k] == '\n') {
                        self.out.retain(|(p, _)| *p != offset + at);
                        if quote.is_none() {
                            self.out.push((offset + at, level));
                        }
                    }
                    i = close;
                }
                ('\n', None) => self.out.push((offset + i, level)),
                _ => {}
            }
            i += 1;
        }
    }
}

/// Collect the indents of `s`, which starts at `offset` and `base` levels deep.
fn walk(s: &[char], base: usize, offset: usize, out: &mut Vec<(usize, usize)>) {
    let mut w = Walk { s, base, blocks: Vec::new(), continued: false, out };
    let (mut at, mut command, mut joined, mut after_else) = (0, true, false, false);
    for t in tokenize(s) {
        let (from, to) = (t.span.start.min(s.len()), t.span.end.min(s.len()));
        let word = if command && t.kind == Kind::Str { t.keyword } else { "" };
        w.gap(at, from, if t.kind == Kind::RightBrace { "}" } else { word }, offset);
        at = to;
        let starts = |header, switch, w: &Walk| Block { header, switch, continued: w.continued };
        match t.kind {
            Kind::Terminate | Kind::Error(_) => break,
            // (the newlines after `|`, `&&` and `||` end nothing)
            Kind::End if joined && t.newline => (w.continued, at) = (true, from),
            Kind::End | Kind::Background => {
                after_else = false;
                w.continued = false;
                if let Some(b) = w.blocks.last_mut() {
                    b.header = None;
                }
                command = true;
                if t.newline {
                    at = from;
                }
            }
            Kind::Pipe | Kind::AndAnd | Kind::OrOr => (command, joined) = (true, true),
            Kind::LeftBrace => {
                let block = starts(None, Switch::No, &w);
                w.blocks.push(block);
                w.continued = false;
                command = true;
            }
            Kind::RightBrace => {
                w.continued = w.blocks.pop().is_some_and(|b| b.continued);
                command = false;
            }
            Kind::Redirect => {}
            Kind::Str => {
                w.word(from, to, offset);
                if let Some(b) = w.blocks.last_mut().filter(|b| command && b.switch == Switch::Empty && !matches!(word, "end" | "case")) {
                    b.switch = Switch::Case;
                }
                let block = match word {
                    // (`else if` goes on with the block it is in)
                    "if" if after_else => None,
                    "if" | "while" => Some(starts(Some(true), Switch::No, &w)),
                    "for" | "function" => Some(starts(Some(false), Switch::No, &w)),
                    "switch" => Some(starts(Some(false), Switch::Open, &w)),
                    "begin" => Some(starts(None, Switch::No, &w)),
                    _ => None,
                };
                match word {
                    "end" => w.continued = w.blocks.pop().is_some_and(|b| b.continued),
                    "case" => {
                        if let Some(b) = w.blocks.last_mut() {
                            (b.switch, b.header) = (Switch::Empty, Some(false));
                        }
                    }
                    _ => {}
                }
                if let Some(block) = block {
                    w.blocks.push(block);
                    w.continued = false;
                }
                let goes_on = matches!(word, "if" | "while" | "else" | "begin" | "and" | "or" | "not" | "!" | "time" | "command" | "builtin" | "exec");
                command = command && (goes_on || t.equals.is_some());
                after_else = word == "else";
            }
        }
        if !matches!(t.kind, Kind::Pipe | Kind::AndAnd | Kind::OrOr | Kind::End) {
            joined = false;
        }
    }
    w.gap(at, s.len(), "", offset);
}

/// A function's body as fish shows it, between its header line and `end`.
fn body(text: &str) -> String {
    let s: Vec<char> = text.chars().collect();
    let mut indents = Vec::new();
    walk(&s, 1, 0, &mut indents);
    let mut out = String::new();
    if s.first().is_some_and(|c| *c != '\n') {
        out.push_str(&" ".repeat(SPACES));
    }
    for (i, c) in s.iter().enumerate() {
        out.push(*c);
        if let Some((_, level)) = indents.iter().find(|(at, _)| *at == i) {
            out.push_str(&" ".repeat(SPACES * level));
        }
    }
    out
}

/// `__fish_indent DEFINITION`: the definition (header, body, `end`) with its body indented, in
/// `__fish_ind`.
pub(super) fn run(argv: &[String]) -> i32 {
    let Some(text) = argv.get(1) else { return 1 };
    let shown = match (text.split_once('\n'), text.rfind('\n')) {
        (Some((head, _)), Some(last)) if last > head.len() => {
            // (the newline before `end` is the body's own when it ends in one)
            format!("{head}\n{}\n{}", body(&text[head.len() + 1..last]), &text[last + 1..])
        }
        _ => text.clone(),
    };
    crate::ported::params::setsparam("__fish_ind", &shown);
    0
}

#[cfg(test)]
mod tests {
    use super::body;

    #[test]
    fn continued_jobs_and_nested_blocks() {
        assert_eq!(body("if test a &&\ntest b\necho d\nend"), "    if test a &&\n            test b\n        echo d\n    end");
        assert_eq!(body("echo a |\nbegin\necho z\nend | \\\ncat"), "    echo a |\n        begin\n            echo z\n        end | \\\n        cat");
        assert_eq!(body("switch x\n\ncase a\n\ncase b\n# c\nend"), "    switch x\n        \n        case a\n        \n        case b\n            # c\n    end");
    }

    #[test]
    fn substitutions_indent_and_quotes_do_not() {
        assert_eq!(body("echo (if true\necho x\nend\n)\necho \"a(b\nc)\nd\""), "    echo (if true\n            echo x\n        end\n    )\n    echo \"a(b\nc)\nd\"");
    }
}
