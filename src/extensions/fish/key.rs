//! Key names, as `bind` reads and shows them (a port of fish's src/key.rs), and what a
//! terminal sends for each key, which is how the line editor knows it.

const NAMES: &[(&str, Code)] = &[
    ("minus", Code::Char('-')),
    ("comma", Code::Char(',')),
    ("backspace", Code::Backspace),
    ("delete", Code::Tilde(3, "delete")),
    ("escape", Code::Escape),
    ("enter", Code::Enter),
    ("up", Code::Letter('A', "up")),
    ("down", Code::Letter('B', "down")),
    ("left", Code::Letter('D', "left")),
    ("right", Code::Letter('C', "right")),
    ("pageup", Code::Tilde(5, "pageup")),
    ("pagedown", Code::Tilde(6, "pagedown")),
    ("home", Code::Letter('H', "home")),
    ("end", Code::Letter('F', "end")),
    ("insert", Code::Tilde(2, "insert")),
    ("tab", Code::Tab),
    ("space", Code::Space),
    ("menu", Code::Tilde(29, "menu")),
    ("printscreen", Code::Silent("printscreen")),
];

const FUNCTION_KEYS: u32 = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Code {
    Char(char),
    Backspace,
    Escape,
    Enter,
    Tab,
    Space,
    /// Sent as `CSI n ~`.
    Tilde(u32, &'static str),
    /// Sent as `CSI X`.
    Letter(char, &'static str),
    Function(u32),
    /// No terminal sends it without a keyboard protocol.
    Silent(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    ctrl: bool,
    alt: bool,
    shift: bool,
    sup: bool,
    code: Code,
}

impl Key {
    fn plain(code: Code) -> Self {
        Key { ctrl: false, alt: false, shift: false, sup: false, code }
    }

    fn modified(&self) -> bool {
        self.ctrl || self.alt || self.shift || self.sup
    }

    /// A control character is the key that sends it (`canonicalize_key`); a raw escape stays,
    /// to be told from the named one.
    fn canonical(mut self) -> Result<Self, String> {
        let Code::Char(c) = self.code else { return Ok(self) };
        self.code = match c {
            '\r' => Code::Enter,
            '\t' => Code::Tab,
            ' ' => Code::Space,
            c if Some(c) == erase() => Code::Backspace,
            '\x7f' => Code::Tilde(3, "delete"),
            '\x1b' => return Ok(self),
            c if c < ' ' => {
                self.code = Code::Char(match c as u8 {
                    0 => return Ok(Key { ctrl: true, code: Code::Space, ..self }),
                    c @ 1..=26 => char::from(c - 1 + b'a'),
                    c => char::from(c - 1 + b'A'),
                });
                if self.ctrl {
                    return Err(format!("Cannot add control modifier to control character '{}'", self.name()));
                }
                self.ctrl = true;
                return Ok(self);
            }
            c => Code::Char(c),
        };
        Ok(self)
    }

    fn name(&self) -> String {
        let base = match self.code {
            Code::Function(n) => format!("f{n}"),
            code => NAMES.iter().find(|(_, c)| *c == code).map_or_else(
                || if let Code::Char(c) = code { symbol(c, !self.modified()) } else { String::new() },
                |(name, _)| (*name).to_string(),
            ),
        };
        let prefix = [(self.sup, "super-"), (self.ctrl, "ctrl-"), (self.alt, "alt-"), (self.shift, "shift-")];
        prefix.iter().filter(|(on, _)| *on).map(|(_, p)| *p).collect::<String>() + &base
    }

    /// The bytes a terminal sends for it without a keyboard protocol, if it can.
    fn sent(&self) -> Option<String> {
        if self.sup {
            return None;
        }
        let modifiers = 1 + u32::from(self.shift) + 2 * u32::from(self.alt) + 4 * u32::from(self.ctrl);
        let plain = modifiers == 1;
        let base = match self.code {
            Code::Letter(c, _) if plain => return Some(format!("\x1b[{c}")),
            Code::Letter(c, _) => return Some(format!("\x1b[1;{modifiers}{c}")),
            Code::Function(n @ 1..=4) => {
                let c = char::from(b'O' + n as u8);
                return Some(if plain { format!("\x1bO{c}") } else { format!("\x1b[1;{modifiers}{c}") });
            }
            Code::Function(_) | Code::Tilde(..) => {
                let n = match self.code {
                    Code::Function(n) => [15, 17, 18, 19, 20, 21, 23, 24][n as usize - 5],
                    Code::Tilde(n, _) => n,
                    _ => return None,
                };
                return Some(if plain { format!("\x1b[{n}~") } else { format!("\x1b[{n};{modifiers}~") });
            }
            Code::Silent(_) => return None,
            Code::Tab if self.shift && !self.ctrl => "\x1b[Z".to_string(),
            Code::Space if self.ctrl => "\0".to_string(),
            Code::Char(c) if self.ctrl => match c {
                '@'..='_' | 'a'..='z' if !self.shift => char::from(c as u8 & 0x1f).to_string(),
                '/' => "\x1f".to_string(),
                _ => return None,
            },
            Code::Char(c) if self.shift => c.to_uppercase().collect(),
            Code::Char(c) => c.to_string(),
            _ if self.ctrl || self.shift => return None,
            Code::Backspace => erase().unwrap_or('\x7f').to_string(),
            Code::Escape => "\x1b".to_string(),
            Code::Enter => "\r".to_string(),
            Code::Tab => "\t".to_string(),
            Code::Space => " ".to_string(),
        };
        Some(if self.alt { format!("\x1b{base}") } else { base })
    }
}

/// What the terminal sends for backspace.
fn erase() -> Option<char> {
    let mut mode = std::mem::MaybeUninit::<libc::termios>::uninit();
    (unsafe { libc::tcgetattr(0, mode.as_mut_ptr()) } == 0).then(|| char::from(unsafe { mode.assume_init() }.c_cc[libc::VERASE]))
}

/// One character as `bind` shows it (`char_to_symbol`).
fn symbol(c: char, first: bool) -> String {
    match c {
        '\t' => "\\t".into(),
        '\r' => "\\r".into(),
        '\x1b' => "\\e".into(),
        c if c <= ' ' || c == '\x7f' => format!("\\x{:02x}", c as u32),
        c if "[]()<>{}*\\$;&|'\"".contains(c) || first && "~#".contains(c) => format!("\\{c}"),
        c if c.is_ascii() => c.to_string(),
        c if ('\u{e000}'..='\u{f8ff}').contains(&c) => format!("\\u{:04X}", c as u32),
        c if unicode_width::UnicodeWidthChar::width(c).is_some_and(|w| w != 0) => c.to_string(),
        c if c <= '\u{ffff}' => format!("\\u{:04X}", c as u32),
        c => format!("\\U{:06X}", c as u32),
    }
}

/// Text in a message, its control characters written out (`escape_nonprintables`).
fn printable(s: &str) -> String {
    s.chars().map(|c| if c < ' ' { format!("\\c{}", char::from(c as u8 | 0x60)) } else { c.to_string() }).collect()
}

/// `parse_keys`
fn parse(value: &str) -> Result<Vec<Key>, String> {
    let chars: Vec<char> = value.chars().collect();
    let Some(&first) = chars.first() else { return Ok(Vec::new()) };
    let named = NAMES.iter().any(|(name, _)| *name == value);
    let is_function = first == 'F' || first == 'f' && chars.get(1).is_some_and(char::is_ascii_digit);
    // (not separated by commas: too short for a name, or it starts with a control character)
    let short = (2..=3).contains(&chars.len()) && !value.contains(['-', ',']) && !named && !is_function;
    let keys: Vec<Key> = if chars.len() == 1 || short || first < ' ' {
        chars.iter().map(|c| Key::plain(Code::Char(*c)).canonical()).collect::<Result<_, _>>()?
    } else {
        value.split(',').map(parse_one).collect::<Result<_, _>>()?
    };
    Ok(join_escapes(keys))
}

fn parse_one(full: &str) -> Result<Key, String> {
    if full == "-" {
        return Ok(Key::plain(Code::Char('-')));
    }
    let mut key = Key::plain(Code::Space);
    let mut parts: Vec<&str> = full.split('-').collect();
    let name = parts.pop().unwrap_or_default();
    for modifier in parts {
        match modifier {
            "ctrl" => key.ctrl = true,
            "alt" => key.alt = true,
            "shift" => key.shift = true,
            "super" => key.sup = true,
            _ => return Err(format!("unknown modifier '{modifier}' in '{}'", printable(full))),
        }
    }
    let mut chars = name.chars();
    if let Some((_, code)) = NAMES.iter().find(|(n, _)| *n == name) {
        key.code = *code;
        return Ok(key);
    }
    if let (Some(c), None) = (chars.next(), chars.next()) {
        key.code = Code::Char(c);
        return key.canonical();
    }
    if let Some(n) = name.strip_prefix('f').filter(|_| name.len() <= 3) {
        return match n.parse() {
            Ok(n) if (1..=FUNCTION_KEYS).contains(&n) => {
                key.code = Code::Function(n);
                Ok(key)
            }
            _ => Err(format!("only f1 through f{FUNCTION_KEYS} are supported, not 'f{n}'")),
        };
    }
    Err(format!("cannot parse key '{}'", printable(full)))
}

/// `\ek` is alt-k (`canonicalize_raw_escapes`).
fn join_escapes(keys: Vec<Key>) -> Vec<Key> {
    let raw = Code::Char('\x1b');
    let mut out = Vec::new();
    let mut escaped = false;
    for mut key in keys {
        if escaped {
            escaped = false;
            if key.alt {
                out.push(Key::plain(Code::Escape));
            } else {
                key.alt = true;
                if key.code == raw {
                    key.code = Code::Escape;
                }
            }
        } else if key.code == raw {
            escaped = true;
            continue;
        }
        out.push(key);
    }
    if escaped {
        out.push(Key::plain(Code::Escape));
    }
    out
}

/// The sequence as `bind` lists it: a longer one given as raw escapes keeps that form.
fn shown(value: &str, keys: &[Key]) -> String {
    if keys.is_empty() {
        return "''".into();
    }
    if value.starts_with('\x1b') && value.chars().count() > 2 {
        // (fish shows its own code for a key it has a name for)
        let one = |(i, c): (usize, char)| match c {
            ' ' => "\\uF50E".to_string(),
            '\r' => "\\uF503".to_string(),
            '\t' => "\\uF50D".to_string(),
            '\x7f' if erase() == Some(c) => "\\uF500".to_string(),
            '\x7f' => "\\uF501".to_string(),
            c => symbol(c, i == 0),
        };
        return value.chars().enumerate().map(one).collect();
    }
    keys.iter().map(Key::name).collect::<Vec<_>>().join(",")
}

/// The sequence for `bindkey`, which reads `^` and `\` itself.
fn sent(value: &str, keys: &[Key]) -> String {
    let bytes = if value.starts_with('\x1b') { Some(value.to_string()) } else { keys.iter().map(Key::sent).collect::<Option<String>>() };
    bytes.unwrap_or_default().chars().flat_map(|c| matches!(c, '^' | '\\').then_some('\\').into_iter().chain([c])).collect()
}

/// `__fish_key KEY`: how the key is listed in `__fish_kn`, how a message names it in
/// `__fish_ks`, and what is sent for it in `__fish_kb`, empty for one no terminal sends.
pub(super) fn run(argv: &[String]) -> i32 {
    let value = argv.get(1).map_or("", String::as_str);
    match parse(value) {
        Ok(keys) => {
            crate::ported::params::setsparam("__fish_kn", &shown(value, &keys));
            let named = match &keys[..] {
                [key] => format!(" '{}'", key.name()),
                _ => format!(" sequence '{}'", super::builtins::escape(value, "script")),
            };
            crate::ported::params::setsparam("__fish_ks", &named);
            crate::ported::params::setsparam("__fish_kb", &sent(value, &keys));
            0
        }
        Err(msg) => {
            eprintln!("bind: {msg}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn both(value: &str) -> (String, String) {
        let keys = parse(value).unwrap();
        (shown(value, &keys), sent(value, &keys))
    }

    #[test]
    fn names_and_bytes_of_a_sequence() {
        let is = |value: &str, name: &str, bytes: &str| assert_eq!(both(value), (name.to_string(), bytes.to_string()), "{value:?}");
        is("ctrl-a", "ctrl-a", "\x01");
        is("jj", "j,j", "jj");
        is("\x18,", "ctrl-x,comma", "\x18,");
        is("\x1bx", "alt-x", "\x1bx");
        is("\x1b[A", "\\e\\[A", "\x1b[A");
        is("g,^", "g,^", "g\\^");
        is("alt-ctrl-up", "ctrl-alt-up", "\x1b[1;7A");
        is("f5", "f5", "\x1b[15~");
        is("shift-tab", "shift-tab", "\x1b[Z");
        is("super-a", "super-a", "");
    }

    #[test]
    fn what_is_no_key_says_why() {
        let why = |value: &str| parse(value).unwrap_err();
        assert_eq!(why("nope"), "cannot parse key 'nope'");
        assert_eq!(why("f13"), "only f1 through f12 are supported, not 'f13'");
        assert_eq!(why("ctrl-a-b"), "unknown modifier 'a' in 'ctrl-a-b'");
    }
}
