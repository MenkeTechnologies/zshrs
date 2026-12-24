//! fish's `path` (fish 4.10 `src/builtins/path.rs`) and `builtin realpath`
//! (`src/builtins/realpath.rs`).

use super::builtins::{inputs_detecting_nul, stdin_redirected, Out};
use super::getopt::getopt;
use std::borrow::Cow;

/// (name, letter, takes an argument); `--key` and `--all` have no letter of their own.
const LONG: &[(&str, char, bool)] = &[
    ("quiet", 'q', false),
    ("null-in", 'z', false),
    ("null-out", 'Z', false),
    ("perm", 'p', true),
    ("type", 't', true),
    ("invert", 'v', false),
    ("relative", 'R', false),
    ("reverse", 'r', false),
    ("unique", 'u', false),
    ("key", '\u{1}', true),
    ("no-extension", 'E', false),
    ("all", '\u{2}', false),
];

const TYPES: &[&str] = &["file", "dir", "block", "char", "fifo", "socket", "link"];
const PERMISSIONS: &[&str] = &["read", "write", "exec", "suid", "sgid", "user", "group"];

#[derive(Default)]
struct Options {
    /// The letters given that carry no value.
    flags: Vec<char>,
    key: Option<String>,
    types: Option<Vec<&'static str>>,
    perms: Option<Vec<&'static str>>,
}

impl Options {
    fn has(&self, letter: char) -> bool {
        self.flags.contains(&letter)
    }
}

/// Add the comma-separated names of `value` to `set`.
fn add_names(set: &mut Option<Vec<&'static str>>, known: &[&'static str], what: &str, value: &str) -> Result<(), String> {
    let set = set.get_or_insert_default();
    for name in value.split(',') {
        set.push(known.iter().find(|k| **k == name).ok_or_else(|| format!("Invalid {what} '{name}'"))?);
    }
    Ok(())
}

fn parse(sub: &str, args: &[String]) -> Result<(Options, Vec<String>), String> {
    let filter = matches!(sub, "filter" | "is");
    // (every subcommand takes z, Z and q)
    let short = match sub {
        _ if filter => "zZqp:rwxt:fldv",
        "mtime" => "zZqR",
        "sort" => "zZqru",
        "basename" => "zZqE",
        _ => "zZq",
    };
    let mut o = Options::default();
    let operands = getopt(args, short, LONG, true, |letter, value, arg| {
        match letter {
            '\u{1}' => o.key = Some(value),
            '\u{2}' if filter => o.flags.push(letter),
            _ if !short.contains(letter) => return Err(format!("{arg}: unknown option")),
            't' => add_names(&mut o.types, TYPES, "type", &value)?,
            'p' => add_names(&mut o.perms, PERMISSIONS, "permission", &value)?,
            'f' => add_names(&mut o.types, TYPES, "type", "file")?,
            'l' => add_names(&mut o.types, TYPES, "type", "link")?,
            'd' => add_names(&mut o.types, TYPES, "type", "dir")?,
            'r' if filter => add_names(&mut o.perms, PERMISSIONS, "permission", "read")?,
            'w' => add_names(&mut o.perms, PERMISSIONS, "permission", "write")?,
            'x' => add_names(&mut o.perms, PERMISSIONS, "permission", "exec")?,
            _ => o.flags.push(letter),
        }
        Ok(true)
    })?;
    Ok((o, operands))
}

/// `/` collapsed, `.` dropped and `..` applied, without looking at the files.
pub fn normalize(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|l| *l != "..") => {
                parts.pop();
            }
            ".." if absolute => {}
            _ => parts.push(part),
        }
    }
    let joined = parts.join("/");
    match (absolute, joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".into(),
        (false, false) => joined,
    }
}

fn basename(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rfind('/') {
        _ if path.is_empty() => ".",
        _ if trimmed.is_empty() => "/",
        Some(slash) => &trimmed[slash + 1..],
        None => trimmed,
    }
}

fn dirname(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rfind('/') {
        _ if path == "//" => path,
        _ if trimmed.is_empty() && !path.is_empty() => "/",
        None => ".",
        Some(slash) => match trimmed[..slash].trim_end_matches('/') {
            "" => "/",
            dir => dir,
        },
    }
}

/// Where the extension starts, its dot included. `.` and `..` have none, and neither
/// does a name whose only dot is its first character.
fn find_extension(path: &str) -> Option<usize> {
    let name = basename(path);
    if matches!(name, "." | "..") {
        return None;
    }
    let dot = name.rfind('.').filter(|dot| *dot > 0)?;
    Some(path.len() - name.len() + dot)
}

/// `$PWD` with a slash at its end.
fn pwd_slash() -> String {
    let pwd = crate::ported::params::getsparam("PWD").unwrap_or_default();
    format!("{}/", pwd.trim_end_matches('/'))
}

/// fish `wrealpath`: the path with its links resolved; its last component need not exist.
pub fn realpath(path: &str) -> std::io::Result<String> {
    use std::io::{Error, ErrorKind};
    if path.is_empty() {
        return Err(Error::new(ErrorKind::InvalidInput, "empty path"));
    }
    let path = match path.trim_end_matches('/') {
        "" => "/",
        trimmed => trimmed,
    };
    let resolve = |p: &str| std::fs::canonicalize(p).map(|p| p.to_string_lossy().into_owned());
    if let Ok(real) = resolve(path) {
        return Ok(real);
    }
    let (dir, name) = match path.rfind('/') {
        Some(0) => return Ok(path.to_string()),
        Some(slash) => (&path[..slash], &path[slash + 1..]),
        None => (".", path),
    };
    let dir = resolve(dir)?;
    let slash = if dir.len() > 1 { "/" } else { "" };
    Ok(format!("{dir}{slash}{name}"))
}

/// `path resolve`: as much of the path as exists with its links resolved, the rest
/// appended.
fn resolve(path: &str) -> Option<String> {
    if let Ok(real) = realpath(path) {
        return Some(normalize(&real));
    }
    let full = if path.is_empty() || path.starts_with('/') { path.to_string() } else { format!("{}{}", pwd_slash(), path.strip_prefix("./").unwrap_or(path)) };
    let mut next = full.as_str();
    let mut rest = basename(next).to_string();
    while !next.is_empty() && next != "/" {
        next = dirname(next);
        if let Ok(real) = realpath(next) {
            return Some(normalize(&format!("{real}/{rest}")));
        }
        rest = format!("{}/{rest}", basename(next));
    }
    None
}

/// Whether `path` is of one of the types and has all the permissions asked for.
fn passes(o: &Options, path: &str) -> bool {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let metadata = std::fs::metadata(path);
    if let Some(types) = &o.types {
        let Ok(md) = &metadata else { return false };
        let kind = md.file_type();
        let ok = types.iter().any(|t| match *t {
            "link" => std::fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink()),
            "file" => kind.is_file(),
            "dir" => kind.is_dir(),
            "block" => kind.is_block_device(),
            "char" => kind.is_char_device(),
            "fifo" => kind.is_fifo(),
            _ => kind.is_socket(),
        });
        if !ok {
            return false;
        }
    }
    let access = |mode| std::ffi::CString::new(path).is_ok_and(|c| unsafe { libc::access(c.as_ptr(), mode) } == 0);
    let has = |check: &dyn Fn(&std::fs::Metadata) -> bool| metadata.as_ref().is_ok_and(check);
    o.perms.iter().flatten().all(|perm| match *perm {
        "read" => access(libc::R_OK),
        "write" => access(libc::W_OK),
        "exec" => access(libc::X_OK),
        "suid" => has(&|m| m.mode() & u32::from(libc::S_ISUID) != 0),
        "sgid" => has(&|m| m.mode() & u32::from(libc::S_ISGID) != 0),
        "user" => has(&|m| m.uid() == unsafe { libc::geteuid() }),
        _ => has(&|m| m.gid() == unsafe { libc::getegid() }),
    })
}

/// The words after `path`.
pub fn run(args: &[String]) -> i32 {
    let Some((sub, args)) = args.split_first() else {
        super::report::usage("path", "missing subcommand");
        return 2;
    };
    let transform: Option<fn(&str) -> Cow<str>> = match sub.as_str() {
        "basename" => Some(|p| basename(p).into()),
        "dirname" => Some(|p| dirname(p).into()),
        "normalize" => Some(|p| match normalize(p) {
            n if n.starts_with('-') => format!("./{n}").into(),
            n => n.into(),
        }),
        "change-extension" | "extension" | "filter" | "is" | "mtime" | "resolve" | "sort" => None,
        _ => {
            super::report::usage_of("path", &format!("path {sub}"), "invalid subcommand");
            return 2;
        }
    };
    let fail = |msg: &str| {
        eprintln!("path {sub}: {msg}");
        2
    };
    let (o, mut operands) = match parse(sub, args) {
        Ok(parsed) => parsed,
        Err(e) if e.ends_with("unknown option") => {
            super::report::usage_of("path", &format!("path {sub}"), &e);
            return 2;
        }
        Err(e) => return fail(&e),
    };
    let new_extension = match sub.as_str() {
        "change-extension" if operands.is_empty() => return fail("missing argument"),
        "change-extension" => operands.remove(0),
        _ => String::new(),
    };
    if stdin_redirected() && !operands.is_empty() {
        return fail("too many arguments");
    }
    let paths = if stdin_redirected() { inputs_detecting_nul(o.has('z')) } else { operands };
    let quiet = o.has('q') || sub == "is";
    let mut out = Out::new(quiet, o.has('Z'));
    // each arm says whether the command succeeded; a quiet one stops at the first that does
    let mut done = false;
    match sub.as_str() {
        "extension" => {
            for path in &paths {
                let extension = find_extension(path).map_or("", |at| &path[at..]);
                out.line(extension);
                done |= !extension.is_empty();
                if quiet && done {
                    break;
                }
            }
        }
        "change-extension" => {
            let dot = if new_extension.is_empty() || new_extension.starts_with('.') { "" } else { "." };
            for path in &paths {
                let stem = &path[..find_extension(path).unwrap_or(path.len())];
                out.line(&format!("{stem}{dot}{new_extension}"));
            }
            done = !paths.is_empty();
        }
        "mtime" => {
            use std::os::unix::fs::MetadataExt;
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
            for md in paths.iter().filter_map(|p| std::fs::metadata(p).ok()) {
                let time = if o.has('R') { now - md.mtime() } else { md.mtime() };
                out.line(&time.to_string());
                done = true;
                if quiet {
                    break;
                }
            }
        }
        "resolve" => {
            for real in paths.iter().filter_map(|p| resolve(p)) {
                out.line(&real);
                done = true;
                if quiet {
                    break;
                }
            }
        }
        "sort" => {
            let key: fn(&str) -> &str = match o.key.as_deref() {
                None | Some("path") => |p| p,
                Some("basename") => basename,
                Some("dirname") => dirname,
                Some(k) => return fail(&format!("Invalid sort key '{k}'")),
            };
            let mut paths = paths;
            paths.sort_by(|a, b| {
                let order = super::complete::wcsfilecmp_glob(key(a), key(b));
                if o.has('r') { order.reverse() } else { order }
            });
            if o.has('u') {
                paths.dedup_by(|a, b| key(a) == key(b));
            }
            for path in &paths {
                out.line(path);
            }
            done = true;
        }
        "filter" | "is" => {
            let all = o.has('\u{2}');
            let checks = o.types.is_some() || o.perms.is_some();
            let exists = |p: &str| std::ffi::CString::new(p).is_ok_and(|c| unsafe { libc::access(c.as_ptr(), libc::F_OK) } == 0);
            let mut passed = 0;
            for path in &paths {
                let ok = if checks { passes(&o, path) } else { exists(path) };
                if ok == o.has('v') {
                    continue;
                }
                passed += 1;
                if all {
                    continue;
                }
                // (a name that starts with a dash is made one no command takes for an option)
                out.line(&if path.starts_with('-') { Cow::from(format!("./{path}")) } else { path.into() });
                if quiet {
                    break;
                }
            }
            done = passed > 0 && !(all && passed != paths.len());
        }
        _ => {
            let transform = transform.unwrap_or(|p| p.into());
            for path in paths.iter().filter(|p| !p.is_empty()) {
                let mut new = transform(path);
                if o.has('E') {
                    if let Some(at) = find_extension(&new) {
                        new.to_mut().truncate(at);
                    }
                }
                out.line(&new);
                done |= new != path.as_str();
                if quiet && done {
                    break;
                }
            }
        }
    }
    out.flush();
    i32::from(!done)
}

/// `builtin realpath [-s] PATH…`.
pub fn realpath_command(args: &[String]) -> i32 {
    let mut keep_links = false;
    let parsed = getopt(args, "sh", &[("no-symlinks", 's', false), ("help", 'h', false)], false, |letter, _, _| {
        keep_links |= letter == 's';
        Ok(true)
    });
    let paths = match parsed {
        Ok(paths) => paths,
        Err(e) => {
            super::report::usage("realpath", &e);
            return 2;
        }
    };
    if paths.is_empty() {
        return 2;
    }
    let mut status = 0;
    let mut out = Out::new(false, false);
    for path in &paths {
        let real = if keep_links {
            realpath(&pwd_slash()).map(|pwd| if path.starts_with('/') { normalize(path) } else { normalize(&format!("{pwd}/{path}")) }).map_err(|e| format!("realpath failed: {e}"))
        } else {
            realpath(path).map_err(|e| format!("{path}: {e}"))
        };
        match real {
            Ok(real) => out.line(&real),
            Err(e) => {
                eprintln!("realpath: {e}");
                status = 1;
            }
        }
    }
    out.flush();
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_split_as_fish_splits_them() {
        let split = |p| (basename(p), dirname(p), find_extension(p).map(|at| &p[at..]));
        assert_eq!(split("./foo.wmv"), ("foo.wmv", ".", Some(".wmv")));
        assert_eq!(split("/a.d/b"), ("b", "/a.d", None));
        assert_eq!(split("/usr//bin//"), ("bin", "/usr", None));
        assert_eq!(split("/.."), ("..", "/", None));
        assert_eq!(split(".foo."), (".foo.", ".", Some(".")));
        assert_eq!(split("//"), ("/", "//", None));
        assert_eq!(split(""), (".", ".", None));
    }

    #[test]
    fn normalizing_applies_dots() {
        assert_eq!(normalize("/../../x/./y/.."), "/x");
        assert_eq!(normalize("../a/../../b"), "../../b");
        assert_eq!(normalize("a/.."), ".");
    }
}
