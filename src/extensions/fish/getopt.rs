//! fish's option parser (`WGetopter`), shared by the command line and the builtins.

/// `__fish_getopt CMD SHORT LONG… -- ARG…`: `getopt` for a command the preamble defines.
///
/// Each LONG is `name=letter`, or `name:=letter` when it takes an argument. The options go
/// to the array `__fish_go` as their letters, an argument following its letter, and the
/// operands to `__fish_ga`; with a `+` before SHORT the first operand ends the options. A
/// usage error is reported as CMD's, with status 2; with a `+` before CMD, the place and the
/// hint that fish adds for some commands follow it.
pub fn for_function(args: &[String]) -> i32 {
    let Some(split) = args.iter().position(|a| a == "--") else { return 2 };
    let (Some(cmd), Some(short)) = (args.first(), args.get(1)) else { return 2 };
    let long: Vec<(&str, char, bool)> = args[2..split]
        .iter()
        .filter_map(|spec| {
            let (name, letter) = spec.split_once('=')?;
            let bare = name.strip_suffix(':');
            Some((bare.unwrap_or(name), letter.chars().next()?, bare.is_some()))
        })
        .collect();
    let takes_argument = |c: char| {
        long.iter().any(|&(_, letter, arg)| letter == c && arg) || short.contains(&format!("{c}:"))
    };
    let mut options = Vec::new();
    let (short, permute) = short.strip_prefix('+').map_or((short.as_str(), true), |s| (s, false));
    let parsed = getopt(&args[split + 1..], short, &long, permute, |c, value, _| {
        options.push(c.to_string());
        if takes_argument(c) {
            options.push(value);
        }
        Ok(true)
    });
    match parsed {
        Ok(operands) => {
            crate::ported::params::setaparam("__fish_go", options);
            crate::ported::params::setaparam("__fish_ga", operands);
            0
        }
        Err(msg) => {
            match cmd.strip_prefix('+') {
                Some(cmd) => super::report::usage(cmd, &msg),
                None => eprintln!("{cmd}: {msg}"),
            }
            2
        }
    }
}

/// Parse the options of `args`.
///
/// Letters group, an argument may be attached, and a long name may be abbreviated
/// while unambiguous. `short` lists the letters, a `:` after one that takes an
/// argument; `long` gives (name, letter, takes an argument). With `permute`,
/// operands may come before options; without it the first operand ends them.
///
/// `set` gets the letter, its value and the argument it was in; returning `false`
/// ends the parsing. The result is the operands; an error is worded as fish words it.
pub fn getopt(
    args: &[String],
    short: &str,
    long: &[(&str, char, bool)],
    permute: bool,
    mut set: impl FnMut(char, String, &str) -> Result<bool, String>,
) -> Result<Vec<String>, String> {
    let mut operands = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg == "--" {
            break;
        }
        let missing = || format!("{arg}: option requires an argument");
        let unknown = || format!("{arg}: unknown option");
        // (`-list` is `--list` when there is no `-l`)
        let by_name = |t: &&str| !long.is_empty() && t.chars().next().is_some_and(|c| !short.contains(c));
        if let Some(text) = arg.strip_prefix("--").or_else(|| arg.strip_prefix('-').filter(by_name)) {
            let (name, value) = match text.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (text, None),
            };
            let exact = long.iter().find(|(n, ..)| *n == name);
            let mut close = long.iter().filter(|(n, ..)| n.starts_with(name));
            let &(_, letter, takes) = match (exact, close.next(), close.next()) {
                (Some(x), ..) | (None, Some(x), None) => x,
                _ => return Err(unknown()),
            };
            let value = match (takes, value) {
                (false, Some(_)) => return Err(format!("{arg}: option does not take an argument")),
                (true, None) => rest.next().cloned().ok_or_else(missing)?,
                (_, v) => v.unwrap_or_default(),
            };
            if !set(letter, value, arg)? {
                break;
            }
        } else if arg.len() > 1 && arg.starts_with('-') {
            let mut letters = arg[1..].chars();
            while let Some(c) = letters.next() {
                let Some(at) = short.find(c).filter(|_| c != ':') else {
                    return Err(unknown());
                };
                if !short[at + c.len_utf8()..].starts_with(':') {
                    if !set(c, String::new(), arg)? {
                        operands.extend(rest.cloned());
                        return Ok(operands);
                    }
                    continue;
                }
                let value = match letters.as_str() {
                    "" => rest.next().cloned().ok_or_else(missing)?,
                    attached => attached.to_string(),
                };
                if !set(c, value, arg)? {
                    operands.extend(rest.cloned());
                    return Ok(operands);
                }
                break;
            }
        } else {
            operands.push(arg.clone());
            if !permute {
                break;
            }
        }
    }
    operands.extend(rest.cloned());
    Ok(operands)
}
