//! !!! RUST-ONLY !!! — no C counterpart. bin_typeset (src/ported/builtin.rs)
//! receives a typeset array assignment (`local -a c=("${a[@]}")`) as ONE word,
//! `NAME=(\u{1f}a\u{1f}b\u{1f})`, packed by fusevm_bridge's
//! BUILTIN_TYPESET_PAREN_PACK; C hands the elements over as a list. These two
//! functions keep an element that itself holds the separator in one piece.

/// The escape of the `\u{1f}` (REJOIN_SEP) packed form of a
/// typeset array assignment (`NAME=(\u{1f}a\u{1f}b\u{1f})`, packed by
/// fusevm_bridge's BUILTIN_TYPESET_PAREN_PACK): inside an element, `\u{1e}` makes
/// the next character literal, so an element holding `\u{1f}` (`$'x\x1fy'`) or
/// `\u{1e}` stays one element. C passes the elements as a list and needs none of this.
pub const PACK_ESC: char = '\u{1e}';

/// One element of the packed form, escaped (see [`PACK_ESC`]).
pub fn pack_elem(out: &mut String, elem: &str) {
    for c in elem.chars() {
        if c == PACK_ESC || c == '\u{1f}' {
            out.push(PACK_ESC);
        }
        out.push(c);
    }
}

/// The elements of a packed body: split on the unescaped `\u{1f}` separators, with
/// the escapes removed (see [`PACK_ESC`]).
pub fn split_packed(inner: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            PACK_ESC => {
                if let Some(n) = chars.next() {
                    out.last_mut().unwrap().push(n);
                }
            }
            '\u{1f}' => out.push(String::new()),
            _ => out.last_mut().unwrap().push(c),
        }
    }
    out
}
