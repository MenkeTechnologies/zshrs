//! fish's `set_color`, for the `--fish` drop-in.
//!
//! !!! RUST-ONLY: zsh has no counterpart. The spec is fish's own code
//! (vendor/fish): builtins/set_color.rs, the option and colour parsing of
//! text_face.rs, the SGR writer of terminal.rs (`set_text_face_internal`,
//! `OutputterStyleWriter`), the colour support rules of env_dispatch.rs, and the
//! colour table and nearest-colour search of fish's color module.

/// A colour as fish parses one (`Color::from_wstr`).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Color {
    Normal,
    Reset,
    Named(u8),
    Rgb(u8, u8, u8),
}

/// fish's named colours, sorted by name: (name, palette index, main
/// name for that index rather than an alias of it).
const NAMED: &[(&str, u8, bool)] = &[
    ("black", 0, true),
    ("blue", 4, true),
    ("brblack", 8, true),
    ("brblue", 12, true),
    ("brbrown", 11, false),
    ("brcyan", 14, true),
    ("brgreen", 10, true),
    ("brgrey", 8, false),
    ("brmagenta", 13, true),
    ("brown", 3, false),
    ("brpurple", 13, false),
    ("brred", 9, true),
    ("brwhite", 15, true),
    ("bryellow", 11, true),
    ("cyan", 6, true),
    ("green", 2, true),
    ("grey", 7, false),
    ("magenta", 5, true),
    ("purple", 5, false),
    ("red", 1, true),
    ("white", 7, true),
    ("yellow", 3, true),
];

impl Color {
    fn parse(s: &str) -> Option<Color> {
        let lower = s.to_ascii_lowercase();
        match lower.as_str() {
            "normal" => return Some(Color::Normal),
            "reset" => return Some(Color::Reset),
            _ => {}
        }
        if let Some(&(_, idx, _)) = NAMED.iter().find(|(n, _, _)| *n == lower) {
            return Some(Color::Named(idx));
        }
        let hex = s.strip_prefix('#').unwrap_or(s);
        let digit = |i: usize| hex.chars().nth(i).and_then(|c| c.to_digit(16)).map(|d| d as u8);
        match hex.chars().count() {
            3 => Some(Color::Rgb(digit(0)? * 17, digit(1)? * 17, digit(2)? * 17)),
            6 => Some(Color::Rgb(digit(0)? * 16 + digit(1)?, digit(2)? * 16 + digit(3)?, digit(4)? * 16 + digit(5)?)),
            _ => None,
        }
    }
}

/// The palette entry nearest to `rgb` (`convert_color`): the 16 named colours,
/// or the 240 entries of the 256-colour cube and grey ramp.
fn nearest(rgb: (u8, u8, u8), palette: &[u32]) -> usize {
    let d = |a: u8, b: u32| (i64::from(a) - i64::from(b & 0xff)).pow(2);
    palette
        .iter()
        .enumerate()
        .min_by_key(|(_, &c)| d(rgb.0, c >> 16) + d(rgb.1, c >> 8) + d(rgb.2, c))
        .map_or(0, |(i, _)| i)
}

const TERM16: [u32; 16] = [
    0x000000, 0x800000, 0x008000, 0x808000, 0x000080, 0x800080, 0x008080, 0xc0c0c0, 0x808080, 0xFF0000, 0x00FF00,
    0xFFFF00, 0x0000FF, 0xFF00FF, 0x00FFFF, 0xFFFFFF,
];

/// The 256-colour palette from index 16: the 6×6×6 cube, then the grey ramp.
fn term256() -> Vec<u32> {
    const LEVELS: [u32; 6] = [0x00, 0x5f, 0x87, 0xaf, 0xd7, 0xff];
    let mut v = Vec::with_capacity(240);
    for r in LEVELS {
        for g in LEVELS {
            for b in LEVELS {
                v.push(r << 16 | g << 8 | b);
            }
        }
    }
    v.extend((0..24).map(|i| {
        let g = 8 + 10 * i;
        g << 16 | g << 8 | g
    }));
    v
}

/// (256 colours, 24-bit colour), as env_dispatch.rs settles them.
fn color_support() -> (bool, bool) {
    let var = |n: &str| crate::ported::params::getsparam(n);
    let truthy = |v: String| matches!(v.as_str(), "1" | "true" | "yes" | "on" | "y");
    let xterm16 = var("TERM").as_deref() == Some("xterm-16color");
    let term256 = var("fish_term256").map_or(!xterm16, truthy);
    let term24 = if let Some(v) = var("fish_term24bit") {
        truthy(v)
    } else if var("STY").is_some() {
        false
    } else if let Some(ct) = var("COLORTERM") {
        ct == "truecolor" || ct == "24bit"
    } else {
        !xterm16 && var("TERM_PROGRAM").filter(|t| !t.is_empty()).as_deref() != Some("Apple_Terminal")
    };
    (term256, term24)
}

/// fish `best_color`: the first RGB colour when 256 colours are supported (or no
/// named one was given), else the first named one, else the first.
fn best(colors: &[Color]) -> Option<Color> {
    let rgb = colors.iter().find(|c| matches!(c, Color::Rgb(..))).copied();
    let named = colors.iter().find(|c| matches!(c, Color::Named(_))).copied();
    if (rgb.is_some() && color_support().0) || named.is_none() { rgb } else { named }.or(colors.first().copied())
}

/// The SGR parameters of a colour for the foreground (`base` 30), background (40)
/// or underline colour (`None`).
fn color_params(c: Color, base: Option<u8>) -> String {
    let (has256, term24) = color_support();
    let idx = match c {
        Color::Rgb(r, g, b) if term24 => {
            return match base {
                Some(base) => format!("{};2;{r};{g};{b}", base + 8),
                None => format!("58:2::{r}:{g}:{b}"),
            };
        }
        Color::Rgb(r, g, b) if has256 => 16 + nearest((r, g, b), &term256()) as u8,
        Color::Rgb(r, g, b) => nearest((r, g, b), &TERM16) as u8,
        Color::Named(i) => i,
        Color::Normal | Color::Reset => return String::new(),
    };
    match (base, idx) {
        (None, i) => format!("58:5:{i}"),
        (Some(base), 0..=7) => format!("{}", base + idx),
        (Some(base), 8..=15) => format!("{}", base + 60 + idx - 8),
        (Some(base), i) => format!("{};5;{i}", base + 8),
    }
}

/// On / off for the styles that have an off switch (`ResettableStyle`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Switch {
    Unchanged,
    On(u8),
    Off,
}

/// The words of a `set_color` call (or of a `fish_color_*` variable) as fish parses
/// them (text_face.rs `parse_text_face_and_options`).
#[derive(Default)]
struct Spec {
    fg: Vec<Color>,
    bg: Vec<Color>,
    ul_color: Vec<Color>,
    bold: bool,
    dim: bool,
    reset: bool,
    print: bool,
    italics: Option<Switch>,
    reverse: Option<Switch>,
    strike: Option<Switch>,
    underline: Option<Switch>,
    operands: Vec<String>,
}

/// Why the words did not parse: an error message (status 2), an unknown option (fish
/// adds the call's trailer), or a status to return quietly.
enum ParseErr {
    Fail(String),
    Unknown(String),
    Status(i32),
}

fn parse(args: &[String]) -> Result<Spec, ParseErr> {
    let mut sp = Spec::default();
    let color = |v: &str, into: &mut Vec<Color>| match Color::parse(v) {
        Some(c) => {
            into.push(c);
            Ok(())
        }
        None => Err(ParseErr::Fail(format!("Unknown color '{v}'"))),
    };
    let switch = |name: &str, arg: Option<&str>, on: u8| -> Result<Switch, ParseErr> {
        match arg {
            None | Some("on") => Ok(Switch::On(on)),
            Some("off") => Ok(Switch::Off),
            Some(v) => Err(ParseErr::Fail(format!("--{name}: invalid option argument: {v}"))),
        }
    };
    let underline_style = |arg: Option<&str>| -> Result<Switch, ParseErr> {
        Ok(match arg.unwrap_or("single") {
            "single" => Switch::On(1),
            "double" => Switch::On(2),
            "curly" => Switch::On(3),
            "dotted" => Switch::On(4),
            "dashed" => Switch::On(5),
            "off" => Switch::Off,
            v => return Err(ParseErr::Fail(format!("invalid underline style: {v}"))),
        })
    };
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        i += 1;
        if a == "--" {
            sp.operands.extend(args[i..].iter().cloned());
            break;
        }
        if let Some(long) = a.strip_prefix("--") {
            let (name, value) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (long, None),
            };
            // (required arguments may follow as the next word)
            let mut required = || -> Option<String> {
                value.map(str::to_string).or_else(|| {
                    let v = args.get(i).cloned();
                    i += 1;
                    v
                })
            };
            match name {
                "foreground" | "background" | "underline-color" | "theme" => {
                    let Some(v) = required() else { return Err(ParseErr::Status(2)) };
                    match name {
                        "foreground" => color(&v, &mut sp.fg)?,
                        "background" => color(&v, &mut sp.bg)?,
                        "underline-color" => color(&v, &mut sp.ul_color)?,
                        _ => {}
                    }
                }
                "bold" => sp.bold = true,
                "dim" => sp.dim = true,
                "reset" => sp.reset = true,
                "print-colors" => sp.print = true,
                "help" => return Err(ParseErr::Status(0)),
                "italics" => sp.italics = Some(switch("italics", value, 3)?),
                "reverse" => sp.reverse = Some(switch("reverse", value, 7)?),
                "strikethrough" => sp.strike = Some(switch("strikethrough", value, 9)?),
                "underline" => sp.underline = Some(underline_style(value)?),
                _ => return Err(ParseErr::Unknown(a.to_string())),
            }
            continue;
        }
        if a.len() > 1 && a.starts_with('-') {
            let chars: Vec<char> = a[1..].chars().collect();
            let mut k = 0;
            while k < chars.len() {
                let c = chars[k];
                k += 1;
                // an optional argument is only one attached to the letter
                let attached: Option<String> = (k < chars.len()).then(|| chars[k..].iter().collect());
                match c {
                    'f' | 'b' => {
                        let v = match attached {
                            Some(v) => v,
                            None => match args.get(i) {
                                Some(v) => {
                                    i += 1;
                                    v.clone()
                                }
                                None => return Err(ParseErr::Status(2)),
                            },
                        };
                        if c == 'f' {
                            color(&v, &mut sp.fg)?
                        } else {
                            color(&v, &mut sp.bg)?
                        }
                        break;
                    }
                    'o' => sp.bold = true,
                    'd' => sp.dim = true,
                    'c' => sp.print = true,
                    'h' => return Err(ParseErr::Status(0)),
                    'i' => {
                        sp.italics = Some(switch("italics", attached.as_deref(), 3)?);
                        break;
                    }
                    'r' => {
                        sp.reverse = Some(switch("reverse", attached.as_deref(), 7)?);
                        break;
                    }
                    's' => {
                        sp.strike = Some(switch("strikethrough", attached.as_deref(), 9)?);
                        break;
                    }
                    'u' => {
                        sp.underline = Some(underline_style(attached.as_deref())?);
                        break;
                    }
                    _ => return Err(ParseErr::Unknown(format!("-{c}"))),
                }
            }
            continue;
        }
        sp.operands.push(a.to_string());
    }
    Ok(sp)
}

/// A text face: what the colour and style words resolve to (fish `TextFace`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Face {
    fg: Color,
    bg: Color,
    ul_color: Color,
    bold: bool,
    dim: bool,
    italics: Switch,
    reverse: Switch,
    strike: Switch,
    underline: Switch,
}

impl Face {
    /// The terminal's own face (fish `TextFace::terminal_default`): every style that
    /// can be switched off is off.
    pub(crate) const DEFAULT: Face = Face {
        fg: Color::Normal,
        bg: Color::Normal,
        ul_color: Color::Normal,
        bold: false,
        dim: false,
        italics: Switch::Off,
        reverse: Switch::Off,
        strike: Switch::Off,
        underline: Switch::Off,
    };

    /// The face a `fish_color_*` value names (fish `parse_text_face_for_highlight`),
    /// `None` when it names nothing (so the next variable in the fallback chain is
    /// tried). Words that do not parse name nothing.
    pub(crate) fn from_words(words: &[String]) -> Option<Face> {
        let sp = parse(words).ok()?;
        let mut fg = sp.fg;
        for o in &sp.operands {
            fg.extend(Color::parse(o));
        }
        let named = sp.reset
            || sp.bold
            || sp.dim
            || !fg.is_empty()
            || !sp.bg.is_empty()
            || !sp.ul_color.is_empty()
            || sp.italics.is_some()
            || sp.reverse.is_some()
            || sp.strike.is_some()
            || sp.underline.is_some();
        if !named {
            return None;
        }
        let pick = |c: Option<Color>| match c {
            Some(Color::Reset) | None => Color::Normal,
            Some(c) => c,
        };
        Some(Face {
            fg: pick(best(&fg)),
            bg: pick(best(&sp.bg)),
            ul_color: pick(best(&sp.ul_color)),
            bold: sp.bold,
            dim: sp.dim,
            // (what the words leave unsaid is the terminal default's: off)
            italics: sp.italics.unwrap_or(Switch::Off),
            reverse: sp.reverse.unwrap_or(Switch::Off),
            strike: sp.strike.unwrap_or(Switch::Off),
            underline: sp.underline.unwrap_or(Switch::Off),
        })
    }

    /// This face with the background set to the terminal's (fish's `colorize`).
    pub(crate) fn without_background(mut self) -> Face {
        self.bg = Color::Normal;
        self
    }

    /// This face's background and reverse taken from `other` (fish
    /// `resolve_spec_uncached` for a background role).
    pub(crate) fn with_background_of(mut self, other: Face) -> Face {
        self.bg = other.bg;
        if self.reverse != Switch::On(7) {
            self.reverse = other.reverse;
        }
        self
    }
}

/// The escape sequence that turns the terminal from face `last` to `face`, and the
/// face it is in afterwards (fish terminal.rs `set_text_face_internal` through one
/// SGR): bold and dim have no off switch, so leaving them resets everything first.
pub(crate) fn transition(last: Face, face: Face) -> (String, Face) {
    let mut params: Vec<String> = Vec::new();
    let mut now = last;
    if (now.bold && !face.bold) || (now.dim && !face.dim) {
        params.push(String::new());
        now = Face::DEFAULT;
    }
    if face.fg != now.fg {
        params.push(if face.fg == Color::Normal { "39".into() } else { color_params(face.fg, Some(30)) });
        now.fg = face.fg;
    }
    if face.bg != now.bg {
        params.push(if face.bg == Color::Normal { "49".into() } else { color_params(face.bg, Some(40)) });
        now.bg = face.bg;
    }
    if face.ul_color != now.ul_color {
        params.push(if face.ul_color == Color::Normal { "59".into() } else { color_params(face.ul_color, None) });
        now.ul_color = face.ul_color;
    }
    if face.bold && !now.bold {
        params.push("1".into());
        now.bold = true;
    }
    if face.underline != now.underline {
        match face.underline {
            Switch::On(1) => params.push("4".into()),
            Switch::On(n) => params.push(format!("4:{n}")),
            Switch::Off => params.push("24".into()),
            Switch::Unchanged => {}
        }
        if face.underline != Switch::Unchanged {
            now.underline = face.underline;
        }
    }
    if face.dim && !now.dim {
        params.push("2".into());
        now.dim = true;
    }
    for (want, have, off) in [
        (face.italics, &mut now.italics, "23"),
        (face.reverse, &mut now.reverse, "27"),
        (face.strike, &mut now.strike, "29"),
    ] {
        if want != *have {
            match want {
                Switch::On(n) => params.push(n.to_string()),
                Switch::Off => params.push(off.into()),
                Switch::Unchanged => continue,
            }
            *have = want;
        }
    }
    if params.is_empty() || crate::ported::params::getsparam("TERM").as_deref() == Some("dumb") {
        return (String::new(), now);
    }
    (format!("\x1b[{}m", params.join(";")), now)
}

pub fn run(argv: &[String]) -> i32 {
    let args = &argv[1..];
    // "Some code passes variables to set_color that don't exist": no arguments is a quiet failure
    if args.is_empty() {
        return 1;
    }
    let sp = match parse(args) {
        Ok(sp) => sp,
        Err(ParseErr::Fail(msg)) => {
            eprintln!("set_color: {msg}");
            return 2;
        }
        Err(ParseErr::Unknown(opt)) => {
            eprint!("set_color: {opt}: unknown option\n\n{}", super::report::trailer("set_color"));
            return 2;
        }
        Err(ParseErr::Status(st)) => return st,
    };
    let Spec { fg: fg_opts, bg, ul_color, bold, dim, mut reset, print, italics, reverse, strike, underline, operands } = sp;
    let (italics, reverse, strike, underline) = (
        italics.unwrap_or(Switch::Unchanged),
        reverse.unwrap_or(Switch::Unchanged),
        strike.unwrap_or(Switch::Unchanged),
        underline.unwrap_or(Switch::Unchanged),
    );
    if !operands.is_empty() && !fg_opts.is_empty() {
        eprintln!("set_color: --foreground: option cannot be used with a non-option argument");
        return 2;
    }
    if print {
        if !fg_opts.is_empty() {
            eprintln!("set_color: --foreground --print-colors: options cannot be used together");
            return 2;
        }
        let names: Vec<String> = if operands.is_empty() {
            // a colour with its other names: `yellow or brown`
            let with_aliases = |main: &(&str, u8, bool)| {
                let aliases = NAMED.iter().filter(|n| !n.2 && n.1 == main.1).map(|n| n.0);
                std::iter::once(main.0).chain(aliases).collect::<Vec<_>>().join(" or ")
            };
            NAMED.iter().filter(|n| n.2).map(with_aliases).chain(std::iter::once("normal".to_string())).collect()
        } else {
            operands
        };
        let mut out = String::new();
        for n in names {
            out.push_str(&n);
            out.push('\n');
        }
        print!("{out}");
        return 0;
    }
    // "for historical reasons" `reset` only resets as the first argument
    let mut fg = fg_opts;
    if operands.first().map(String::as_str) == Some("reset") {
        print!("\x1b[m");
        return 0;
    }
    for o in &operands {
        if o == "reset" {
            continue;
        }
        match Color::parse(o) {
            Some(c) => {
                if c == Color::Normal {
                    reset = true;
                }
                fg.push(c);
            }
            None => {
                eprintln!("set_color: Unknown color '{o}'");
                return 2;
            }
        }
    }
    let fg = best(&fg);
    let bg = best(&bg);
    let ul_color = best(&ul_color);
    if crate::ported::params::getsparam("TERM").as_deref() == Some("dumb") {
        return 0;
    }
    // the SGR fish writes (set_text_face_internal): after a reset everything is the
    // terminal's default, so `normal` adds nothing
    let mut params: Vec<String> = Vec::new();
    if reset {
        params.push(String::new());
    }
    let default = |c: Option<Color>| reset && matches!(c, Some(Color::Normal));
    match fg {
        Some(Color::Normal) if !default(fg) => params.push("39".into()),
        Some(c @ (Color::Named(_) | Color::Rgb(..))) => params.push(color_params(c, Some(30))),
        _ => {}
    }
    match bg {
        Some(Color::Normal) if !reset => params.push("49".into()),
        Some(c @ (Color::Named(_) | Color::Rgb(..))) => params.push(color_params(c, Some(40))),
        _ => {}
    }
    match ul_color {
        Some(Color::Normal) if !reset => params.push("59".into()),
        Some(c @ (Color::Named(_) | Color::Rgb(..))) => params.push(color_params(c, None)),
        _ => {}
    }
    if bold {
        params.push("1".into());
    }
    match underline {
        Switch::On(1) => params.push("4".into()),
        Switch::On(n) => params.push(format!("4:{n}")),
        Switch::Off if !reset => params.push("24".into()),
        _ => {}
    }
    if dim {
        params.push("2".into());
    }
    for (s, off) in [(italics, "23"), (reverse, "27"), (strike, "29")] {
        match s {
            Switch::On(n) => params.push(n.to_string()),
            Switch::Off if !reset => params.push(off.into()),
            _ => {}
        }
    }
    if !params.is_empty() {
        print!("\x1b[{}m", params.join(";"));
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_and_hex_colours_parse_as_fish_parses_them() {
        assert_eq!(Color::parse("RED"), Some(Color::Named(1)));
        assert_eq!(Color::parse("brgrey"), Some(Color::Named(8)));
        assert_eq!(Color::parse("f80"), Some(Color::Rgb(0xff, 0x88, 0x00)));
        assert_eq!(Color::parse("#FF8800"), Some(Color::Rgb(0xff, 0x88, 0x00)));
        assert_eq!(Color::parse("wavy"), None);
    }

    #[test]
    fn nearest_palette_entries() {
        // fish (no 24-bit colour, 256 colours): FF8800 is index 208
        assert_eq!(16 + nearest((0xff, 0x88, 0x00), &term256()), 208);
        // and with 16 colours, bright yellow
        assert_eq!(nearest((0xff, 0x88, 0x00), &TERM16), 11);
    }
}
