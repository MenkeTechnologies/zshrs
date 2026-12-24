//! fish's `commandline` builtin (src/builtins/commandline.rs): its options, and what it reads
//! from the line being edited. The line itself is the preamble's to change (`__fish_commandline`),
//! as told in `__fish_do`.

use super::complete::{commandline_read, transient};
use super::report;
use crate::ported::params::{setaparam, setsparam};

/// Letters standing for the options that have a long name only.
const LONG: &[(&str, char, bool)] = &[
    ("append", 'a', false),
    ("insert", 'i', false),
    ("insert-smart", 'M', false),
    ("replace", 'r', false),
    ("current-buffer", 'b', false),
    ("current-job", 'j', false),
    ("current-process", 'p', false),
    ("current-selection", 's', false),
    ("current-token", 't', false),
    ("cut-at-cursor", 'c', false),
    ("function", 'f', false),
    ("tokens-expanded", 'x', false),
    ("tokens-raw", 'R', false),
    ("tokenize", 'o', false),
    ("help", 'h', false),
    ("input", 'I', true),
    ("cursor", 'C', false),
    ("selection-start", 'B', false),
    ("selection-end", 'E', false),
    ("line", 'L', false),
    ("column", 'N', false),
    ("search-mode", 'S', false),
    ("paging-mode", 'P', false),
    ("paging-full-mode", 'F', false),
    ("search-field", 'D', false),
    ("is-valid", 'V', false),
    ("showing-suggestion", 'G', false),
    ("forward-jump", '1', true),
    ("backward-jump", '2', true),
    ("forward-jump-till", '3', true),
    ("backward-jump-till", '4', true),
];

/// The line being edited.
struct Line {
    text: Vec<char>,
    cursor: usize,
    /// Is there a line editor to change it in?
    live: bool,
}

/// Where line `n` (from 0) of `text` starts.
fn line_start(text: &[char], n: usize) -> Option<usize> {
    if n == 0 {
        return Some(0);
    }
    text.iter().enumerate().filter(|(_, c)| **c == '\n').nth(n - 1).map(|(i, _)| i + 1)
}

/// `__fish_cmdline BUFFER CURSOR MARK REGION ARG…`. BUFFER is empty and CURSOR -1 outside of the
/// line editor; the selection is between MARK and CURSOR when REGION is not 0.
pub fn run(argv: &[String]) -> i32 {
    setsparam("__fish_do", "");
    let arg = |i: usize| argv.get(i).map(String::as_str).unwrap_or("");
    let cursor: Option<usize> = arg(2).parse().ok();
    let line = Line { text: arg(1).chars().collect(), cursor: cursor.unwrap_or(0), live: cursor.is_some() };
    let mark = arg(3).parse().unwrap_or(0);
    let selection = (line.live && !matches!(arg(4), "" | "0")).then(|| (line.cursor.min(mark), line.cursor.max(mark).min(line.text.len())));
    match answer(argv.get(5..).unwrap_or_default(), line, selection) {
        Ok(status) => status,
        Err((status, msg)) => {
            report::usage("commandline", &msg);
            status
        }
    }
}

fn answer(args: &[String], mut line: Line, selection: Option<(usize, usize)>) -> Result<i32, (i32, String)> {
    let bad = |msg: &str| Err((2, msg.to_string()));
    const COMBINATION: &str = "invalid option combination";
    let mut given = String::new();
    let mut input = None;
    let mut jump = None;
    let operands = super::getopt::getopt(args, "abijpctfxorhI:CBELSsP", LONG, true, |c, value, _| {
        match c {
            'x' | 'R' | 'o' if given.contains(['x', 'R', 'o']) => return Err(format!("{COMBINATION}, --tokens options are mutually exclusive")),
            'I' => input = Some(value),
            '1'..='4' => jump = Some(value),
            _ => {}
        }
        given.push(c);
        Ok(c != 'h')
    })
    .map_err(|e| (2, e))?;
    let has = |letters: &str| given.contains(|c| letters.contains(c));
    let last = |letters: &str| given.chars().rev().find(|c| letters.contains(*c));
    if has("h") {
        let _ = crate::ported::exec::execute_script_zsh_pipeline("__fish_print_help commandline");
        return Ok(0);
    }
    if let Some(target) = jump {
        let (Some(target), Some(how)) = (target.chars().next(), last("1234")) else { return Ok(2) };
        return Ok(jump_to(&line, target, how));
    }
    let scope = last("bjpt");
    let tokens = last("xRo");
    if has("f") {
        if scope.is_some() || tokens.is_some() || has("caiMrCLNSPBE") {
            return bad(COMBINATION);
        }
        if operands.is_empty() {
            return bad("--function: option requires an argument");
        }
        let known = report::var("__fish_bind_functions");
        if let Some(name) = operands.iter().find(|o| !known.lines().any(|k| k == *o)) {
            return bad(&format!("Unknown input function '{name}'"));
        }
        setsparam("__fish_do", "function");
        setaparam("__fish_ga", operands);
        return Ok(0);
    }
    let text = |chars: &[char]| chars.iter().collect::<String>();
    if has("s") {
        if let Some((from, to)) = selection {
            print!("{}", text(&line.text[from..to]));
        }
        return Ok(0);
    }
    if has("BE") && !operands.is_empty() || has("SLNCP") && operands.len() > 1 {
        return bad("too many arguments");
    }
    if (scope.is_some() || tokens.is_some() || has("cD")) && has("CLNSPF") && (scope.is_none() && !has("D") || !has("C")) {
        return bad(COMBINATION);
    }
    if (tokens.is_some() || has("c")) && !operands.is_empty() {
        return bad(&format!("{COMBINATION}, --cut-at-cursor and token options can not be used when setting the commandline"));
    }
    if has("D") && (scope.is_some() || tokens.is_some()) {
        return bad(COMBINATION);
    }
    let how = last("aiMr");
    if how.is_some() && operands.is_empty() {
        return Ok(1);
    }
    let how = how.unwrap_or('r');
    if how == 'M' && (has("D") || scope == Some('t')) {
        return bad(&format!("--insert-smart {}: options cannot be used together", if has("D") { "--search-field" } else { "--current-token" }));
    }
    if has("LN") {
        return position(&line, has("L"), operands.first().map(String::as_str));
    }
    // (the menu's search field and pager are not in the line editor's hands)
    if has("SPF") {
        return Ok(1);
    }
    if has("BE") {
        let Some((from, to)) = selection else { return Ok(1) };
        println!("{}", if last("BE") == Some('B') || has("B") { from } else { to });
        return Ok(0);
    }
    if has("D") {
        return Ok(1);
    }
    let completing = transient().last().cloned();
    if let Some(given) = input.or_else(|| completing.clone()) {
        if completing.is_some() && has("C") && !operands.is_empty() {
            return Err((1, "setting cursor while evaluating 'complete --arguments' is not yet supported".to_string()));
        }
        line.text = given.chars().collect();
        line.cursor = line.text.len();
    } else if !line.live && !crate::ported::zsh_h::interact() {
        return Err((1, "Can not set commandline in non-interactive mode".to_string()));
    }
    line.cursor = line.cursor.min(line.text.len());
    if has("V") {
        return Ok(match super::syntax::check(&line.text) {
            _ if line.text.is_empty() => 1,
            Ok(()) => 0,
            Err(e) if e.incomplete => 2,
            Err(_) => 1,
        });
    }
    if has("G") {
        let showing = crate::autosuggest::with_state(|s| !s.autosuggestion.is_empty());
        return Ok(i32::from(!(line.live && showing)));
    }
    let scope = scope.unwrap_or('b');
    let (from, to) = super::complete::commandline_extent(&line.text, line.cursor, scope);
    if has("C") {
        let Some(at) = operands.first() else {
            println!("{}", line.cursor.saturating_sub(from));
            return Ok(0);
        };
        let n = number(at);
        let at = from.saturating_add_signed(isize::try_from(n).unwrap_or(isize::MAX)).min(line.text.len());
        set_line(line.text, at);
        return Ok(0);
    }
    if operands.is_empty() {
        let mut args = vec![format!("-{scope}")];
        args.extend(has("c").then(|| "-c".to_string()));
        args.extend(tokens.map(|t| if t == 'R' { "--tokens-raw".to_string() } else { format!("-{t}") }));
        return Ok(commandline_read(&args, &text(&line.text), line.cursor));
    }
    // `replace_part`
    let insert: Vec<char> = operands.join("\n").chars().collect();
    let (before, part, after) = (&line.text[..from], &line.text[from..to], &line.text[to..]);
    let (new, cursor) = match how {
        'r' => ([before, &insert, after].concat(), from + insert.len()),
        'a' => ([before, part, &insert, after].concat(), line.cursor),
        _ => {
            let insert = if how == 'M' { without_prompts(&line.text[..line.cursor], &insert) } else { insert };
            let (left, right) = line.text.split_at(line.cursor);
            ([left, &insert, right].concat(), line.cursor + insert.len())
        }
    };
    set_line(new, cursor);
    Ok(0)
}

/// `insert` without the `$ ` some of its lines start with, as pasted from a session.
fn without_prompts(before: &[char], insert: &[char]) -> Vec<char> {
    let mut at_start = before.last().is_none_or(|c| *c == '\n');
    let mut out = Vec::new();
    let mut i = 0;
    while i < insert.len() {
        if at_start && insert[i..].starts_with(&['$', ' ']) {
            i += 2;
        }
        let end = insert[i..].iter().position(|c| *c == '\n').map_or(insert.len(), |p| i + p + 1);
        out.extend(&insert[i..end]);
        i = end;
        at_start = true;
    }
    out
}

fn set_line(text: Vec<char>, cursor: usize) {
    setsparam("__fish_do", "edit");
    setsparam("__fish_cb", &text.into_iter().collect::<String>());
    setsparam("__fish_cc", &cursor.to_string());
}

/// The number `s` is; one that is none is said to be none, and counts as 0.
fn number(s: &str) -> i64 {
    s.trim_start().parse().unwrap_or_else(|_| {
        report::usage("commandline", &format!("{s}: not a number"));
        0
    })
}

/// `--line` and `--column`, which start at 1.
fn position(line: &Line, is_line: bool, to: Option<&str>) -> Result<i32, (i32, String)> {
    let current = line.text[..line.cursor.min(line.text.len())].iter().filter(|c| **c == '\n').count();
    let start = line_start(&line.text, current).unwrap_or(0);
    let Some(to) = to else {
        println!("{}", if is_line { current + 1 } else { line.cursor - start + 1 });
        return Ok(0);
    };
    let Some(n) = usize::try_from(number(to)).ok().and_then(|n| n.checked_sub(1)) else {
        return Err((2, "line/column index starts at 1".to_string()));
    };
    let at = if is_line {
        line_start(&line.text, n).ok_or_else(|| (2, format!("there is no line {to}")))?
    } else {
        if start + n > line_start(&line.text, current + 1).unwrap_or(line.text.len()) {
            return Err((2, format!("column {to} exceeds line length")));
        }
        start + n
    };
    set_line(line.text.clone(), at);
    Ok(0)
}

/// `--forward-jump` and the like: to the next or previous `target`, or just before it.
fn jump_to(line: &Line, target: char, how: char) -> i32 {
    let found = match how {
        '1' | '3' => (line.cursor + 1..line.text.len()).find(|&i| line.text[i] == target).map(|i| i - usize::from(how == '3')),
        _ => (0..line.cursor.min(line.text.len())).rev().find(|&i| line.text[i] == target).map(|i| i + usize::from(how == '4')),
    };
    let Some(at) = found else { return 1 };
    set_line(line.text.clone(), at);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    /// `--insert-smart` drops the prompts of a pasted session, not a `$ ` inside a line.
    #[test]
    fn pasted_prompts_are_dropped() {
        let got: String = without_prompts(&[], &chars("$ echo a $ b\n$ ls\nout")).iter().collect();
        assert_eq!(got, "echo a $ b\nls\nout");
        let inside: String = without_prompts(&chars("echo "), &chars("$ x")).iter().collect();
        assert_eq!(inside, "$ x");
    }

    #[test]
    fn lines_start_after_each_newline() {
        let text = chars("ab\ncd\n");
        let starts: Vec<_> = (0..4).map(|n| line_start(&text, n)).collect();
        assert_eq!(starts, [Some(0), Some(3), Some(6), None]);
    }
}
