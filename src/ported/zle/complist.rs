//! Completion listing display for ZLE
//!
//! Port from zsh/Src/Zle/complist.c (3,604 lines)
//!
//! Information about the list shown.                                        // c:34
//! Information for in-string colours.                                       // c:133
//! This holds all terminal strings.                                         // c:243
//! Get the terminal color string for the given match.                       // c:878
//! The widget function.                                                     // c:3481
//!
//! The full menu/listing system is in compsys/menu.rs (3,445 lines).
//! This module provides the ZLE-side rendering that displays completion
//! matches in columns with colors, scrolling, and selection.
//!
//! Key C functions and their Rust locations:
//! - compprintlist    → crate::compsys::menu::MenuState::render()
//! - compprintfmt     → crate::compsys::menu::format_group()
//! - clprintm         → crate::compsys::menu::print_match()
//! - asklistscroll    → crate::compsys::menu::handle_scroll()
//! - getcols/filecol  → crate::compsys::zpwr_colors (LS_COLORS parsing)
//! - initiscol        → crate::compsys::zpwr_colors::init_colors()

use crate::ported::init::SHTTY;
use crate::ported::mem::popheap;
use crate::ported::params::getsparam;
use crate::ported::signals::unqueue_signals;
use crate::ported::utils::{adjustcolumns, adjustlines, errflag, write_loop};
use crate::ported::zle::comp_h::{
    Cmatch, Cmgroup, CGF_HASDL, CGF_LINES, CGF_ROWS, CMF_DISPLINE, CMF_FMULT, CMF_HIDE, CMF_MULT,
    CMF_NOLIST,
};
use crate::ported::zle::compcore::{listdat, MINFO, ZLEMETACS, ZLEMETALINE, ZLEMETALL};
use crate::ported::zle::zle_refresh::{tcmultout, tcout, CLEARFLAG, NLNCT, PROMPT_LAST_ROW};
use crate::ported::zsh_h::{
    isset, Patprog, EXTENDEDGLOB, TCALLATTRSOFF, TCBOLDFACEBEG, TCCLEAREOD, TCCLEAREOL,
    TCSTANDOUTBEG, TCSTANDOUTEND, TCUNDERLINEBEG, TCUNDERLINEEND, USEZLE,
};
use crate::DPUTS2;
use std::collections::HashMap;
use std::sync::atomic::Ordering;

// `ListColors` / `ListLayout` and their Rust-only methods deleted.
// The C source uses `struct listcols` (legit port at line 645 as
// `listcols`, c:253) plus file-scope `int columns, lines` globals
// for the layout — no separate layout struct. Real `getcols()`,
// `filecol()`, `calclist()` ports live below using those types.
//
// `calclist` here had the wrong C signature: real C `void
// calclist(int showall)` at compresult.c:1495 takes one int; the
// previous Rust placeholder took `(matches, term_width, descs)` and
// returned a `ListLayout`. Real port pending.

// --- AUTO: cross-zle hoisted-fn use glob ---
#[allow(unused_imports)]
use crate::ported::zle::{
    deltochar::*, textobjects::*, zle_hist::*, zle_main::*, zle_misc::*, zle_move::*,
    zle_params::*, zle_refresh::*, zle_tricky::*, zle_utils::*, zle_vi::*, zle_word::*,
};

/// Port of `MMARK` from `Src/Zle/complist.c:126`. Tag bit used in
/// the low bit of `Cmatch *` / `Cmgroup` pointers to mark a match
/// as visited during the menu-select / hidden-row dispatch. Real C
/// uses pointer tagging; the Rust port uses the same bit position
/// (`u32 = 1`) as a search-anchor — actual marker storage lives on
/// a separate `bool` per Cmatch when the substrate hydrates.
pub const MMARK: u32 = 1; // c:126

/// Port of `MAX_POS` from `Src/Zle/complist.c:137`. Maximum number
/// of saved (mline, mcol) menu-select positions in the back-stack
/// used by msearchpush/msearchpop.
pub const MAX_POS: usize = 11; // c:137

// =====================================================================
// Substrate for the LS_COLORS / ZLS_COLORS subsystem —
// `Src/Zle/complist.c:165-269`.
// =====================================================================

// `COL_*` — index into `mcolors.files[]` per `Src/Zle/complist.c:167-194`.
/// `COL_NO` constant.
pub const COL_NO: usize = 0; // c:167
/// `COL_FI` constant.
pub const COL_FI: usize = 1; // c:168
/// `COL_DI` constant.
pub const COL_DI: usize = 2; // c:169
/// `COL_LN` constant.
pub const COL_LN: usize = 3; // c:170
/// `COL_PI` constant.
pub const COL_PI: usize = 4; // c:171
/// `COL_SO` constant.
pub const COL_SO: usize = 5; // c:172
/// `COL_BD` constant.
pub const COL_BD: usize = 6; // c:173
/// `COL_CD` constant.
pub const COL_CD: usize = 7; // c:174
/// `COL_OR` constant.
pub const COL_OR: usize = 8; // c:175
/// `COL_MI` constant.
pub const COL_MI: usize = 9; // c:176
/// `COL_SU` constant.
pub const COL_SU: usize = 10; // c:177
/// `COL_SG` constant.
pub const COL_SG: usize = 11; // c:178
/// `COL_TW` constant.
pub const COL_TW: usize = 12; // c:179
/// `COL_OW` constant.
pub const COL_OW: usize = 13; // c:180
/// `COL_ST` constant.
pub const COL_ST: usize = 14; // c:181
/// `COL_EX` constant.
pub const COL_EX: usize = 15; // c:182
/// `COL_LC` constant.
pub const COL_LC: usize = 16; // c:183
/// `COL_RC` constant.
pub const COL_RC: usize = 17; // c:184
/// `COL_EC` constant.
pub const COL_EC: usize = 18; // c:185
/// `COL_TC` constant.
pub const COL_TC: usize = 19; // c:186
/// `COL_SP` constant.
pub const COL_SP: usize = 20; // c:187
/// `COL_MA` constant.
pub const COL_MA: usize = 21; // c:188
/// `COL_HI` constant.
pub const COL_HI: usize = 22; // c:189
/// `COL_DU` constant.
pub const COL_DU: usize = 23; // c:190
/// `COL_SA` constant.
pub const COL_SA: usize = 24; // c:191
/// Port of `NUM_COLS` from `Src/Zle/complist.c:193`.
pub const NUM_COLS: usize = 25; // c:193

/// ```c
/// static filecol
/// filecol(char *col)
/// {
///     filecol fc;
///     fc = (filecol) zhalloc(sizeof(*fc));
///     fc->prog = NULL;
///     fc->col = col;
///     fc->next = NULL;
///     return fc;
/// }
/// ```
/// Allocate a fresh filecol with no group pattern and the given
/// color string. Caller is expected to chain it via `mcolors.files[i]`.
/// Port of `filecol(char *col)` from `Src/Zle/complist.c:488`.
///
/// `col` is `Option<&str>` because C's `char *col` is a NULLABLE
/// pointer and the NULL-vs-`""` distinction is load-bearing, not
/// cosmetic: `getcols` fills every slot with `filecol("")` (a real
/// empty string) when `$ZLS_COLORS` is unset (c:515-516), but fills
/// unset slots with `filecol(defcols[i])` — which is NULL for
/// `or`/`mi`/`ec`/`hi`/`du` — when it IS set (c:545). `zcputs`
/// (c:584) tests `fc->col` for NULL: a NULL slot skips to the
/// `zlrputs("0")` fallback (c:591) while an empty-but-non-NULL slot
/// emits `LC + "" + RC`. Collapsing both onto `String` made the
/// no-`ZLS_COLORS` path print a literal `0` into every listing once
/// `zlrputs` started honouring a (then empty) `lc=`/`rc=`.
pub fn filecol(col: Option<&str>) -> filecol {
    // c:488
    filecol {
        // c:488 zhalloc
        prog: None,                      // c:493 fc->prog = NULL
        col: col.map(|c| c.to_string()), // c:494 fc->col = col
        next: None,                      // c:495 fc->next = NULL
    } // c:497 return fc
}

/// Port of `struct filecol` / `typedef struct filecol *filecol` from
/// `Src/Zle/complist.c:213-219`. One terminal-color spec for a file
/// type; chained via `next` so multiple per-group rules can apply.
///
/// `prog` mirrors C's `Patprog prog` (NULL → applies to all groups).
/// Patprog doesn't impl Debug/Clone in the Rust port, so this struct
/// can't auto-derive them; impl manually if needed by callers.
#[derive(Default)]
#[allow(non_camel_case_types)]
pub struct filecol {
    // c:215
    /// Group pattern (NULL → applies to all groups).
    pub prog: Option<crate::ported::pattern::Patprog>, // c:216
    /// Color string (ANSI escape-code body). `None` is C's NULL
    /// `char *col` — an *unset* slot, distinct from `Some("")`, an
    /// explicitly-empty cap. See [`filecol`] for why the distinction
    /// is load-bearing (c:584 / c:591).
    pub col: Option<String>, // c:217
    /// Next entry chained for the same color slot.
    pub next: Option<Box<filecol>>, // c:218
}

/// Port of `struct patcol` from `Src/Zle/complist.c:225`. Per-pattern
/// terminal-color spec — links a glob `pat` to up to MAX_POS+1 color
/// strings (one per submatch position).
#[derive(Default)]
#[allow(non_camel_case_types)]
pub struct patcol {
    // c:225
    /// Group pattern (NULL → all groups).
    pub prog: Option<crate::ported::pattern::Patprog>, // c:226
    /// Pattern for match.
    pub pat: Option<crate::ported::pattern::Patprog>, // c:227
    /// Color strings indexed by submatch position (MAX_POS + 1 slots).
    pub cols: Vec<String>, // c:228
    /// Next entry in the patcol chain.
    pub next: Option<Box<patcol>>, // c:229
}

/// Port of `struct extcol` from `Src/Zle/complist.c:236`. Per-extension
/// terminal-color spec.
#[derive(Default)]
#[allow(non_camel_case_types)]
pub struct extcol {
    // c:236
    /// Group pattern (NULL → all groups).
    pub prog: Option<crate::ported::pattern::Patprog>, // c:237
    /// File extension (e.g. ".tar").
    pub ext: String, // c:238
    /// Terminal color string.
    pub col: String, // c:239
    /// Next entry in the extcol chain.
    pub next: Option<Box<extcol>>, // c:240
}

/// Port of `struct listcols` from `Src/Zle/complist.c:253`. Holds
/// every terminal-color string a completion-listing run might emit.
#[derive(Default)]
#[allow(non_camel_case_types)]
pub struct listcols {
    // c:253
    /// Strings for file types (indexed by `col::*` constants).
    pub files: Vec<filecol>, // c:254 [NUM_COLS]
    /// Strings for patterns.
    pub pats: Option<Box<patcol>>, // c:255
    /// Strings for extensions.
    pub exts: Option<Box<extcol>>, // c:256
    /// Special settings, see `LC_FOLLOW_SYMLINKS` above.
    pub flags: i32, // c:257
}

/// Port of `char *getcolval(char *s, int multi)` from
/// `Src/Zle/complist.c:275`.
///
/// Line-by-line port of c:275-324. Parses one LS_COLORS value: walks
/// until `:` (or `=` when `multi != 0`), decoding `\a/\n/\b/\t/\v/
/// \f/\r/\e/\_/\?` and octal `\DDD` escapes (c:283-303), `^X`
/// control-char shorthand (c:305-316), and copying every other byte
/// verbatim. Bumps `MAX_CAPLEN` to track the longest cap escape
/// emitted (c:321-322). Returns the unconsumed tail; the C function
/// mutates `s` in place — we return both the decoded bytes and the
/// remaining slice so callers can write the value somewhere durable
/// before resuming parse.
///
/// C returns just the post-value pointer; Rust returns
/// `(decoded, rest)` so callers don't lose the parsed payload.
/// The pre-existing test asserts the empty-input invariant — the
/// return-type change preserves that (`getcolval("", 0).1 == ""`).
/// Port of `getcolval()` from `Src/Zle/complist.c:275`.
pub fn getcolval(s: &str, multi: i32) -> (String, &str) {
    use crate::ported::init::tcstr;
    let _ = tcstr; // touch import so cfg(test) regen doesn't trim it.

    let bytes = s.as_bytes();
    let mut p: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0usize;

    while i < bytes.len() {
        let c = bytes[i];
        // c:280 — stop on `:` or (multi && `=`).
        if c == b':' || (multi != 0 && c == b'=') {
            break;
        }
        if c == b'\\' && i + 1 < bytes.len() {
            // c:283-303 — backslash escapes.
            i += 1;
            let n = bytes[i];
            i += 1;
            match n {
                b'a' => p.push(0x07),
                b'n' => p.push(b'\n'),
                b'b' => p.push(0x08),
                b't' => p.push(b'\t'),
                b'v' => p.push(0x0b),
                b'f' => p.push(0x0c),
                b'r' => p.push(b'\r'),
                b'e' => p.push(0x1b),
                b'_' => p.push(b' '),
                b'?' => p.push(0x7f),
                d if (b'0'..=b'7').contains(&d) => {
                    // c:296-303 — octal \DDD (up to 3 digits).
                    let mut val = (d - b'0') as i32;
                    if i < bytes.len() && (b'0'..=b'7').contains(&bytes[i]) {
                        val = val * 8 + (bytes[i] - b'0') as i32;
                        i += 1;
                        if i < bytes.len() && (b'0'..=b'7').contains(&bytes[i]) {
                            val = val * 8 + (bytes[i] - b'0') as i32;
                            i += 1;
                        }
                    }
                    p.push(val as u8);
                }
                _ => p.push(n),
            }
        } else if c == b'^' && i + 1 < bytes.len() {
            // c:305-316 — `^X` control-char shorthand.
            let n = bytes[i + 1];
            if (b'@'..=b'_').contains(&n) || (b'a'..=b'z').contains(&n) {
                p.push(n & !0x60);
            } else if n == b'?' {
                p.push(0x7f);
            } else {
                p.push(c);
                p.push(n);
            }
            i += 2;
        } else {
            // c:317 — verbatim.
            p.push(c);
            i += 1;
        }
    }

    // c:321-322 — `if ((s - o) > max_caplen) max_caplen = s - o;`
    let consumed = i as i32;
    if consumed > MAX_CAPLEN.load(Ordering::Relaxed) {
        MAX_CAPLEN.store(consumed, Ordering::Relaxed);
    }
    // C returns the post-value pointer (s in c:323); Rust returns
    // the decoded payload plus the unconsumed tail.
    let decoded = String::from_utf8_lossy(&p).into_owned();
    (decoded, &s[i..])
}

/// Port of `char *getcoldef(char *s)` from Src/Zle/complist.c:330-503.
/// Parses ONE `ZLS_COLORS`/`LS_COLORS` entry into the `mcolors` structure
/// and returns the unconsumed tail (None to stop). An entry is one of:
///   - `(group)…`      — optional leading group pattern (compiled Patprog,
///                       shared by the entry it prefixes).
///   - `*ext=col`      — extension rule → `mcolors.exts`.
///   - `=pat=col[=col…]`— pattern rule (the form `list-colors` emits) →
///                       `mcolors.pats`, with one color per submatch pos.
///   - `xx=col`        — two-letter file-type code → `mcolors.files[i]`.
/// C mutates `s` in place with `\0` splits and stores interior pointers;
/// the Rust port builds owned Strings via `getcolval` (which returns the
/// decoded value + tail) and appends onto the `Option<Box<…>>` chains.
pub fn getcoldef(s: &str) -> Option<String> {
    // c:330
    use std::sync::atomic::Ordering as O;
    let _ = O::Relaxed;
    // Empty input → no color definition to parse; signal stop (None). The
    // `getcols` driver only calls this while `!s.is_empty()`, so this guard
    // is defensive parity with "nothing left to parse".
    if s.is_empty() {
        return None;
    }
    let mut gprog: Option<crate::ported::pattern::Patprog> = None;
    let mut s = s;

    // c:333-354 — optional `(group)` prefix → compiled group Patprog.
    if s.starts_with('(') {
        let b = s.as_bytes();
        let mut l = 0i32;
        let mut p = 1usize;
        // c:337-343 — scan to the matching ')' honoring nesting + backslash.
        while p < b.len() && (b[p] != b')' || l != 0) {
            if b[p] == b'\\' && p + 1 < b.len() {
                p += 1;
            } else if b[p] == b'(' {
                l += 1;
            } else if b[p] == b')' {
                l -= 1;
            }
            p += 1;
        }
        if p < b.len() && b[p] == b')' {
            // c:346-352 — metafy + tokenize + patcompile the group pattern.
            // C does `p[1] = '\0'` at c:349 and then metafies `s` — which still
            // points at the OPENING paren — so the compiled pattern INCLUDES
            // both parentheses (`(g1|g2)`, a glob group). Slicing them off
            // (`&s[1..p]`) turned `(a|b)` into the literal `a|b`, which
            // patcompile matches verbatim, so every group-qualified
            // ZLS_COLORS entry with an alternation silently stopped matching.
            let grp = &s[..=p];
            let mut mg = crate::ported::utils::metafy(grp);
            crate::ported::glob::tokenize(&mut mg);
            gprog = crate::ported::pattern::patcompile(&mg, 0, None);
            s = &s[p + 1..]; // c:353 s = p + 1
        }
    }

    if let Some(rest) = s.strip_prefix('*') {
        // c:355-390 — `*ext=col` extension rule.
        match rest.find('=') {
            None => Some(String::new()), // c:365-366 return s (at NUL)
            Some(eq) => {
                let ext = rest[..eq].to_string(); // c:367 *s++='\0'
                let (col, p) = getcolval(&rest[eq + 1..], 0); // c:368
                                                              // c:369-384 — append the extcol at the tail of mcolors.exts.
                let ec = Box::new(extcol {
                    prog: gprog,
                    ext,
                    col,
                    next: None,
                });
                {
                    let mut mc = MCOLORS.lock().unwrap();
                    let mut cur = &mut mc.exts;
                    while cur.is_some() {
                        cur = &mut cur.as_mut().unwrap().next;
                    }
                    *cur = Some(ec);
                }
                // c:388-389 — `if (*p) *p++='\0'; return p;`
                Some(if !p.is_empty() {
                    p[1..].to_string()
                } else {
                    String::new()
                })
            }
        }
    } else if let Some(pstart) = s.strip_prefix('=') {
        // c:391-441 — `=pat=col[=col…]` pattern rule.
        let pb = pstart.as_bytes();
        let mut nesting = 0i32;
        let mut j = 0usize;
        // c:399-408 — walk to the terminating '=' (nesting/backslash aware).
        while j < pb.len() && (nesting != 0 || pb[j] != b'=') {
            match pb[j] {
                b'\\' => {
                    if j + 1 < pb.len() {
                        j += 1;
                    }
                }
                b'(' => nesting += 1,
                b')' => nesting -= 1,
                _ => {}
            }
            j += 1;
        }
        if j >= pb.len() {
            return Some(String::new()); // c:409-410 return s (NUL)
        }
        let pat_str = &pstart[..j]; // c:411 *s++='\0'
        let mut cur = &pstart[j + 1..];
        // c:412-419 — collect successive '='-separated color values.
        let mut cols: Vec<String> = Vec::new();
        let final_tail: &str;
        loop {
            let (col, t) = getcolval(cur, 1); // c:413
            if cols.len() < MAX_POS {
                cols.push(col); // c:414-415
            }
            if !t.starts_with('=') {
                final_tail = t; // c:417 break
                break;
            }
            cur = &t[1..]; // c:418 *s++='\0'
        }
        // c:420-435 — metafy+tokenize+patcompile the pattern; append patcol.
        let mut mp = crate::ported::utils::metafy(pat_str);
        crate::ported::glob::tokenize(&mut mp);
        if let Some(prog) = crate::ported::pattern::patcompile(&mp, 0, None) {
            let pc = Box::new(patcol {
                prog: gprog,
                pat: Some(prog),
                cols,
                next: None,
            });
            let mut mc = MCOLORS.lock().unwrap();
            let mut chain = &mut mc.pats;
            while chain.is_some() {
                chain = &mut chain.as_mut().unwrap().next;
            }
            *chain = Some(pc);
        }
        // c:439-440 — `if (*t) *t++='\0'; return t;`
        Some(if !final_tail.is_empty() {
            final_tail[1..].to_string()
        } else {
            String::new()
        })
    } else {
        // c:442-483 — two-letter file-type code `xx=col`.
        match s.find('=') {
            None => Some(String::new()), // c:449-450 return s (NUL)
            Some(eq) => {
                let n = &s[..eq]; // c:452 *s++='\0'
                let after = &s[eq + 1..];
                // c:453-456 — find the colnames index.
                let idx = COLNAMES.iter().position(|&nn| nn == n);
                // c:459-465 — special: `ln=target[...]` → follow-symlinks flag.
                if idx == Some(COL_LN)
                    && after.starts_with("target")
                    && (after.as_bytes().get(6) == Some(&b':') || after.len() == 6)
                {
                    {
                        let mut mc = MCOLORS.lock().unwrap();
                        mc.flags |= LC_FOLLOW_SYMLINKS; // c:462
                    }
                    // c:463 — `p = s + 6;` then fall to `return p;`.
                    Some(after[6..].to_string())
                } else {
                    let (col, p) = getcolval(after, 0); // c:466
                                                        // c:467-480 — append the filecol (EC/LC/RC ignore gprog).
                    if let Some(i) = idx {
                        let fc = Box::new(filecol {
                            prog: if i == COL_EC || i == COL_LC || i == COL_RC {
                                None
                            } else {
                                gprog
                            },
                            col: Some(col), // c:470 fc->col = s
                            next: None,
                        });
                        let mut mc = MCOLORS.lock().unwrap();
                        if mc.files.len() <= i {
                            mc.files.resize_with(i + 1, || filecol(None));
                        }
                        // c:474-479 — `if ((fo = mcolors.files[i])) { …tail…
                        // fo->next = fc; } else mcolors.files[i] = fc;`. The
                        // Rust `files[i]` is a value (not a nullable pointer),
                        // so during-parse an as-yet-unset slot is the NULL
                        // default (col==None && next==None) — replace it
                        // outright; otherwise append at the chain tail.
                        if mc.files[i].col.is_none() && mc.files[i].next.is_none() {
                            mc.files[i] = *fc;
                        } else {
                            let mut cur = &mut mc.files[i];
                            while cur.next.is_some() {
                                cur = cur.next.as_mut().unwrap();
                            }
                            cur.next = Some(fc);
                        }
                    }
                    // c:481-482 — `if (*p) *p++='\0'; return p;`
                    Some(if !p.is_empty() {
                        p[1..].to_string()
                    } else {
                        String::new()
                    })
                }
            }
        }
    }
}

/// Port of `static void getcols(void)` from `Src/Zle/complist.c:505`.
/// ```c
/// static void
/// getcols(void)
/// {
///     char *s;
///     int i, l;
///     max_caplen = lr_caplen = 0;
///     mcolors.flags = 0;
///     queue_signals();
///     if (!(s = getsparam_u("ZLS_COLORS")) && !(s = getsparam_u("ZLS_COLOURS"))) {
///         for (i = 0; i < NUM_COLS; i++) mcolors.files[i] = filecol("");
///         mcolors.pats = NULL; mcolors.exts = NULL;
///         if ((s = tcstr[TCSTANDOUTBEG]) && s[0]) {
///             mcolors.files[COL_MA] = filecol(s);
///             mcolors.files[COL_EC] = filecol(tcstr[TCSTANDOUTEND]);
///         } else mcolors.files[COL_MA] = filecol(defcols[COL_MA]);
///         lr_caplen = 0;
///         if ((max_caplen = strlen(mcolors.files[COL_MA]->col)) <
///             (l = strlen(mcolors.files[COL_EC]->col))) max_caplen = l;
///         unqueue_signals(); return;
///     }
///     memset(&mcolors, 0, sizeof(mcolors));
///     s = dupstring(s);
///     while (*s) if (*s == ':') s++; else s = getcoldef(s);
///     unqueue_signals();
///     for (i = 0; i < NUM_COLS; i++) {
///         if (!mcolors.files[i] || !mcolors.files[i]->col)
///             mcolors.files[i] = filecol(defcols[i]);
///         if (mcolors.files[i] && mcolors.files[i]->col &&
///             (l = strlen(mcolors.files[i]->col)) > max_caplen) max_caplen = l;
///     }
///     lr_caplen = strlen(mcolors.files[COL_LC]->col) +
///                 strlen(mcolors.files[COL_RC]->col);
///     if (!mcolors.files[COL_OR] || !mcolors.files[COL_OR]->col)
///         mcolors.files[COL_OR] = mcolors.files[COL_LN];
///     if (!mcolors.files[COL_MI] || !mcolors.files[COL_MI]->col)
///         mcolors.files[COL_MI] = mcolors.files[COL_FI];
/// }
/// ```
pub fn getcols(_unused: &str) -> i32 {
    // c:505

    MAX_CAPLEN.store(0, Ordering::SeqCst); // c:510
    LR_CAPLEN.store(0, Ordering::SeqCst); // c:510
    {
        let mut mc = MCOLORS.lock().unwrap();
        mc.flags = 0; // c:511
    }
    crate::ported::signals::queue_signals(); // c:512

    // c:513-514 — `if (!(s = getsparam_u("ZLS_COLORS")) && !(s = getsparam_u("ZLS_COLOURS")))`
    let s_opt = getsparam("ZLS_COLORS").or_else(|| getsparam("ZLS_COLOURS"));

    if s_opt.is_none() {
        // c:513
        let mut mc = MCOLORS.lock().unwrap();
        mc.files.clear();
        for _i in 0..NUM_COLS {
            // c:515
            mc.files.push(filecol(Some(""))); // c:516 filecol("")
        }
        mc.pats = None; // c:517
        mc.exts = None; // c:518

        // c:520-524 — try termcap TCSTANDOUTBEG for highlight color.
        let tcstr_guard = crate::ported::init::tcstr.lock().unwrap();
        let so_beg = tcstr_guard[crate::ported::zsh_h::TCSTANDOUTBEG as usize].clone();
        let so_end = tcstr_guard[crate::ported::zsh_h::TCSTANDOUTEND as usize].clone();
        drop(tcstr_guard);
        if !so_beg.is_empty() {
            // c:520
            mc.files[COL_MA] = filecol(Some(&so_beg)); // c:521
            mc.files[COL_EC] = filecol(Some(&so_end)); // c:522
        } else {
            // c:523
            // c:524 — `mcolors.files[COL_MA] = filecol(defcols[COL_MA]);`
            // defcols[COL_MA] = "7" (reverse-video) per c:204.
            mc.files[COL_MA] = filecol(Some("7")); // c:524
        }
        // c:525-528 — cap-length tracking.
        let ma_len = mc.files[COL_MA].col.as_deref().unwrap_or("").len() as i32;
        let ec_len = mc.files[COL_EC].col.as_deref().unwrap_or("").len() as i32;
        let max_len = if ma_len < ec_len { ec_len } else { ma_len };
        MAX_CAPLEN.store(max_len, Ordering::SeqCst); // c:526-528
        unqueue_signals(); // c:529
        return 0; // c:530
    }

    // c:532-540 — parse ZLS_COLORS into mcolors via getcoldef loop.
    {
        let mut mc = MCOLORS.lock().unwrap();
        *mc = listcols::default(); // c:533 memset(&mcolors, 0)
    }
    let mut s = s_opt.unwrap(); // c:534 dupstring
    while !s.is_empty() {
        // c:535
        if s.starts_with(':') {
            // c:536
            s = s[1..].to_string(); // c:537 s++
        } else {
            // c:539 — `s = getcoldef(s);`
            s = match getcoldef(&s) {
                Some(rest) => rest,
                None => break,
            };
        }
    }
    unqueue_signals(); // c:540

    // c:543-549 — default-fill loop for unset color slots.
    // c:205 — `static char *defcols[]`, ported 1:1 from the C table,
    // NULLs included: C's `NULL` entries (COL_OR, COL_MI, COL_EC,
    // COL_HI, COL_DU) are `None`, so `filecol(defcols[i])` leaves those
    // slots NULL exactly as C does. This is load-bearing:
    //   - COL_EC NULL ⇒ `zcoff()` takes the COL_NO reset branch (c:603)
    //     instead of emitting a bogus end-cap raw (c:600).
    //   - COL_HI / COL_DU NULL ⇒ the nolist/duplicate colour guards fall
    //     through to `putmatchcol` (list-colors patterns) as in C.
    // COL_OR / COL_MI NULL are re-defaulted below from COL_LN / COL_FI.
    let defcols: [Option<&str>; NUM_COLS] = [
        Some("0"),     // COL_NO
        Some("0"),     // COL_FI
        Some("1;31"),  // COL_DI
        Some("1;36"),  // COL_LN
        Some("33"),    // COL_PI
        Some("1;35"),  // COL_SO
        Some("1;33"),  // COL_BD
        Some("1;33"),  // COL_CD
        None,          // COL_OR (C: NULL → COL_LN)
        None,          // COL_MI (C: NULL → COL_FI)
        Some("37;41"), // COL_SU
        Some("30;43"), // COL_SG
        Some("30;42"), // COL_TW
        Some("34;42"), // COL_OW
        Some("37;44"), // COL_ST
        Some("1;32"),  // COL_EX
        Some("\x1b["), // COL_LC
        Some("m"),     // COL_RC
        None,          // COL_EC (C: NULL — unset unless termcap standout-end sets it)
        Some("0"),     // COL_TC
        Some("0"),     // COL_SP
        Some("7"),     // COL_MA (reverse video)
        None,          // COL_HI (C: NULL)
        None,          // COL_DU (C: NULL)
        Some("0"),     // COL_SA
    ];
    let mut mc = MCOLORS.lock().unwrap();
    while mc.files.len() < NUM_COLS {
        mc.files.push(filecol(None));
    }
    let mut max_len = MAX_CAPLEN.load(Ordering::SeqCst);
    for i in 0..NUM_COLS {
        // c:543
        if mc.files[i].col.is_none() {
            // c:544 — `!mcolors.files[i] || !mcolors.files[i]->col`
            mc.files[i] = filecol(defcols[i]); // c:545
        }
        // c:546-548 — `if (…->col && (l = strlen(…->col)) > max_caplen)`
        if let Some(col) = mc.files[i].col.as_deref() {
            let l = col.len() as i32; // c:547
            if l > max_len {
                max_len = l;
            } // c:548
        }
    }
    MAX_CAPLEN.store(max_len, Ordering::SeqCst);

    // c:550-551 — lr_caplen.
    let lr_len = (mc.files[COL_LC].col.as_deref().unwrap_or("").len()
        + mc.files[COL_RC].col.as_deref().unwrap_or("").len()) as i32;
    LR_CAPLEN.store(lr_len, Ordering::SeqCst);

    // c:553-558 — defaults: COL_OR fallback to COL_LN; COL_MI to COL_FI.
    if mc.files[COL_OR].col.is_none() {
        // c:554
        let ln = mc.files[COL_LN].col.clone();
        mc.files[COL_OR] = filecol(ln.as_deref()); // c:555
    }
    if mc.files[COL_MI].col.is_none() {
        // c:557
        let fi = mc.files[COL_FI].col.clone();
        mc.files[COL_MI] = filecol(fi.as_deref()); // c:558
    }
    0 // c:560
}

/// Direct port of `void zlrputs(char *cap)` from
/// `Src/Zle/complist.c:564`:
/// ```c
/// if (!*last_cap || strcmp(last_cap, cap)) {
///     VARARR(char, buf, lr_caplen + max_caplen + 1);
///     strcpy(buf, mcolors.files[COL_LC]->col);
///     strcat(buf, cap);
///     strcat(buf, mcolors.files[COL_RC]->col);
///     tputs(buf, 1, putshout);
///     strcpy(last_cap, cap);
/// }
/// ```
///
/// `last_cap` is load-bearing, not an optimisation: `cleareol`
/// (c:611) emits an SGR reset before `TCCLEAREOL` *only* when a cap is
/// recorded as active, so that the clear-to-EOL doesn't paint the
/// active LS_COLORS background across the rest of the line. The
/// previous port never wrote `last_cap`, so that guard could never
/// fire and the `ma=` menu-selection colour bled to the right margin.
///
/// The `cap.is_empty()` early return the previous port had is also not
/// in C — an empty cap emits `LC + RC` (`\e[m`, a full reset), which is
/// how a match with an empty colour spec gets cleared back to default.
/// Returning without writing left the previous match's colour in force.
///
/// COL_LC / COL_RC come from `mcolors` (c:569/c:571), NOT from a
/// hardcoded `\e[` / `m`. The defaults at c:206 happen to be exactly
/// those two strings, which is why the hardcoded form looked right —
/// but `ZLS_COLORS` (which the completion system sets from the
/// `list-colors` zstyle) can override both, and zsh's own Y-series
/// completion tests do exactly that (`Test/comptest:44` sets
/// `lc=<LC>` / `rc=<RC>` / `ec=<EC>`), so the hardcoded form emitted
/// `\e[<NO>malpha` where zsh emits `<LC><NO><RC>alpha`.
///
/// LOCK CONTRACT (Rust-only concern; C's `mcolors` is plain global
/// memory with no lock): `zlrputs` takes the `MCOLORS` mutex, so NO
/// caller may hold it across the call — `std::sync::Mutex` is not
/// reentrant and would deadlock, not misbehave. Every caller in this
/// file therefore decides *what* to emit under the guard, drops it,
/// and only then calls in: see `zcputs` (c:580), `putmatchcol`
/// (c:881) and `putfilecol` (c:910), each of which resolves its cap
/// to an owned `Option<String>` inside a scoped block.
/// Port of `zlrputs()` from `Src/Zle/complist.c:564`.
pub fn zlrputs(cap: &str) -> i32 {
    // c:564
    let mut last = match LAST_CAP.lock() {
        Ok(l) => l,
        Err(_) => return 0,
    };
    // c:566 — `if (!*last_cap || strcmp(last_cap, cap))`: skip the write
    // when this exact cap is already the active one.
    if !last.is_empty() && last.as_str() == cap {
        return 0;
    }
    // c:567-571 — `VARARR(char, buf, lr_caplen + max_caplen + 1);`
    // `strcpy(buf, mcolors.files[COL_LC]->col); strcat(buf, cap);`
    // `strcat(buf, mcolors.files[COL_RC]->col);`
    let (lc, rc) = match MCOLORS.lock() {
        Ok(cols) => (
            cols.files
                .get(COL_LC)
                .and_then(|f| f.col.clone())
                .unwrap_or_default(), // c:569
            cols.files
                .get(COL_RC)
                .and_then(|f| f.col.clone())
                .unwrap_or_default(), // c:571
        ),
        Err(_) => (String::new(), String::new()),
    };
    let mut buf = String::with_capacity(lc.len() + cap.len() + rc.len()); // c:567
    buf.push_str(&lc); // c:569
    buf.push_str(cap); // c:570
    buf.push_str(&rc); // c:571
    crate::shout::tputs_write(&buf); // c:573 tputs(buf, 1, putshout)
    // c:575 — `strcpy(last_cap, cap);`
    last.clear();
    last.push_str(cap);
    0
}

/// Direct port of `void zcputs(char *group, int colour)` from
/// `Src/Zle/complist.c:580`:
/// ```c
/// Filecol fc;
/// for (fc = mcolors.files[colour]; fc; fc = fc->next)
///     if (fc->col && (!fc->prog || !group || pattry(fc->prog, group))) {
///         zlrputs(fc->col);
///         return;
///     }
/// zlrputs("0");
/// ```
/// `group` is `Option<&str>` because C passes NULL from `zcoff`
/// (c:603) and `doiscol` (c:642/c:659); NULL means "this rule's group
/// pattern does not have to match".
///
/// The previous Rust `zcputs(&str, Option<&str>) -> String` was not a
/// port at all — it built an SGR string from a caller-supplied colour
/// code and never touched `mcolors`, so the chain walk (c:583), the
/// group-pattern test (c:585) and the `zlrputs("0")` fallback (c:591)
/// were all missing. Callers open-coded ad-hoc substitutes.
/// Port of `zcputs()` from `Src/Zle/complist.c:580`.
pub fn zcputs(group: Option<&str>, colour: usize) {
    // c:580
    // c:583-589 — walk the chain for `colour`; first entry with a
    // non-NULL col whose group pattern matches wins. Resolved to an
    // owned String INSIDE this block so the MCOLORS guard is dropped
    // before `zlrputs` (which takes the same mutex) is called.
    let cap: Option<String> = {
        let mc = match MCOLORS.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        let mut cur = mc.files.get(colour); // c:583
        let mut found: Option<String> = None;
        while let Some(fc) = cur {
            // c:584 — `if (fc->col && …)`
            if let Some(col) = fc.col.as_deref() {
                // c:585 — `(!fc->prog || !group || pattry(fc->prog, group))`
                let ok = match (&fc.prog, group) {
                    (None, _) => true,
                    (_, None) => true,
                    (Some(p), Some(g)) => crate::ported::pattern::pattry(p, g),
                };
                if ok {
                    found = Some(col.to_string());
                    break; // c:588 return
                }
            }
            cur = fc.next.as_deref(); // c:583 fc = fc->next
        }
        found
    };
    match cap {
        Some(c) => {
            zlrputs(&c);
        } // c:587
        None => {
            zlrputs("0");
        } // c:591
    }
}

// Turn off colouring.                                                     // c:597
/// Direct port of `void zcoff(void)` from `Src/Zle/complist.c:597`:
/// ```c
/// if (mcolors.files[COL_EC] && mcolors.files[COL_EC]->col) {
///     tputs(mcolors.files[COL_EC]->col, 1, putshout);
///     *last_cap = '\0';
/// } else
///     zcputs(NULL, COL_NO);
/// ```
/// The `ec=` cap is emitted RAW (c:600) — it is a complete end-cap
/// (termcap `TCSTANDOUTEND`, or whatever `ZLS_COLORS` set), never
/// wrapped in `lc=`/`rc=`.
pub fn zcoff() {
    // c:597
    // c:599 — `mcolors.files[COL_EC] && mcolors.files[COL_EC]->col`.
    // `None` is C's NULL; `Some("")` is a set-but-empty cap, which C
    // still takes this branch for (tputs("") writes nothing, but
    // last_cap is still cleared).
    let ec: Option<String> = match MCOLORS.lock() {
        Ok(cols) => cols.files.get(COL_EC).and_then(|f| f.col.clone()),
        Err(_) => None,
    };
    match ec {
        Some(ec) => {
            crate::shout::tputs_write(&ec); // c:600 tputs(…, 1, putshout)
            if let Ok(mut lc) = LAST_CAP.lock() {
                lc.clear(); // c:601 — *last_cap = '\0'
            }
        }
        None => zcputs(None, COL_NO), // c:603
    }
}

/// Direct port of `void cleareol(void)` from
/// `Src/Zle/complist.c:608`:
/// ```c
/// if (mlbeg >= 0 && tccan(TCCLEAREOL)) {
///     if (*last_cap) zcoff();
///     tcout(TCCLEAREOL);
/// }
/// ```
/// Emits the clear-to-end-of-line escape iff we're inside list
/// paint (`mlbeg >= 0`) and the terminal supports the cap. If a
/// LS_COLOR cap is currently active, emit the SGR-reset first so
/// the EOL-clear doesn't carry the color into untouched columns.
/// Port of `cleareol()` from `Src/Zle/complist.c:608`.
pub fn cleareol() {
    // c:608
    if MLBEG.load(Ordering::Relaxed) < 0 {
        return;
    }
    // c:611-612 — `if (*last_cap) zcoff();` — emit SGR reset.
    // The LAST_CAP lock is released before `zcoff` because `zcoff` ->
    // `zlrputs` takes it again (std Mutex is not reentrant).
    let cap_active = !LAST_CAP.lock().map(|s| s.is_empty()).unwrap_or(true);
    if cap_active {
        zcoff();
    }
    // c:613 — `tcout(TCCLEAREOL);` — CSI K.
    crate::shout::write(b"\x1b[K");
}

/// Port of `initiscol()` from Src/Zle/complist.c:618.
/// Direct port of `void initiscol(void)` from
/// `Src/Zle/complist.c:618`. Resets per-line in-string-color state
/// at the start of a colored match emission. Pops the first
/// `patcols[0]` entry as the initial color and resets all the
/// position cursors + region-tracking arrays.
pub fn initiscol() -> i32 {
    // c:618
    // c:622 — `zlrputs(patcols[0]);` — emit first color cap.
    let first_cap = PATCOLS
        .lock()
        .ok()
        .and_then(|p| p.first().cloned())
        .unwrap_or_default();
    // UNCONDITIONAL, as in C: an EMPTY cap is not "no cap". `zlrputs("")`
    // still writes `lc=` + `rc=` (c:569-571) and still overwrites
    // `last_cap` (c:575), so skipping it dropped a real emission and
    // desynced the duplicate suppression. `=(#b)(l)(*)==31=32` (empty base
    // cap) is the reachable case: zsh writes `<>` here, the port wrote
    // nothing. Safe to call with any cap because C reaches c:622 only with
    // `patcols` pointing at a matched rule's `cols[]` — `do_colors` /
    // `subcols` gate every caller (c:746, c:1798) — so PATCOLS is never
    // the empty vector here either.
    let _ = zlrputs(&first_cap);
    // c:624 — `curiscols[curiscol = 0] = *patcols++;`
    if let Ok(mut cs) = CURISCOLS.lock() {
        if !cs.is_empty() {
            cs[0] = first_cap.clone();
        }
    }
    CURISCOL.store(0, Ordering::Relaxed);
    PATCOLS_IDX.store(1, Ordering::Relaxed); // c:624 patcols++

    // c:626 — `curisbeg = curissend = 0;`
    CURISBEG.store(0, Ordering::Relaxed);
    CURISSEND.store(0, Ordering::Relaxed);

    // c:628-631 — sendpos / begpos / endpos init.
    let nrefs = NREFS.load(Ordering::Relaxed) as usize;
    if let Ok(mut sp) = SENDPOS.lock() {
        for i in 0..MAX_POS {
            sp[i] = 0xfffffff;
        }
        for i in 0..nrefs.min(MAX_POS) {
            sp[i] = 0xfffffff; // c:629 already 0xfffffff
        }
    }
    if let Ok(mut bp) = BEGPOS.lock() {
        for i in nrefs..MAX_POS {
            bp[i] = 0xfffffff; // c:631
        }
    }
    if let Ok(mut ep) = ENDPOS.lock() {
        for i in nrefs..MAX_POS {
            ep[i] = 0xfffffff; // c:631
        }
    }
    0
}

/// Port of `doiscol(int pos)` from Src/Zle/complist.c:635.
/// Direct port of `void doiscol(int pos)` from
/// `Src/Zle/complist.c:635`. Updates the in-string color state for
/// character position `pos` in the current match emission:
///
/// 1. Pops finished regions (where `pos > sendpos[curissend]`) —
///    each pop emits `zcputs(NULL, COL_NO)` (the `no=` cap, wrapped in
///    `lc=`/`rc=`) + restores the prior color from the `curiscols[]`
///    stack.
/// 2. Pushes any region whose begin position equals `pos`, or
///    finishes-empty regions (endpos < begpos or begpos == -1):
///    inserts `endpos` into the sorted `sendpos[]` array, emits
///    `zcputs(NULL, COL_NO)` + the new color, pushes onto curiscols[].
pub fn doiscol(pos: i32) -> i32 {
    // c:635

    // c:639-645 — pop finished regions.
    loop {
        let curissend = CURISSEND.load(Ordering::Relaxed) as usize;
        let sp = SENDPOS
            .lock()
            .ok()
            .and_then(|s| s.get(curissend).copied())
            .unwrap_or(0xfffffff);
        if pos <= sp {
            break;
        }
        CURISSEND.fetch_add(1, Ordering::Relaxed);
        let curiscol = CURISCOL.load(Ordering::Relaxed);
        if curiscol > 0 {
            // c:642 — `zcputs(NULL, COL_NO);`. NOT a hardcoded `\e[0m`:
            // C routes this through `zcputs` -> `zlrputs`, so it picks up
            // the user's `no=` cap and is wrapped in `lc=`/`rc=` like every
            // other emitted colour, and it participates in the `last_cap`
            // duplicate suppression (c:566). Writing the SGR literally
            // dropped all three: with `lc=<' 'rc=>' 'no=35`, C emits `<35>`
            // where the port emitted a real `ESC [ 0 m`.
            zcputs(None, COL_NO);
            // c:643 — `zlrputs(curiscols[--curiscol]);`
            let new_idx = curiscol - 1;
            CURISCOL.store(new_idx, Ordering::Relaxed);
            let restore_cap = CURISCOLS
                .lock()
                .ok()
                .and_then(|c| c.get(new_idx as usize).cloned())
                .unwrap_or_default();
            // UNCONDITIONAL, as at c:622 above — an empty restore cap is
            // still an `lc=` + `rc=` write and still sets `last_cap`.
            let _ = zlrputs(&restore_cap);
        }
    }

    // c:646-665 — push new regions starting at or before `pos`.
    loop {
        let curisbeg = CURISBEG.load(Ordering::Relaxed) as usize;
        if curisbeg >= MAX_POS {
            break;
        }
        let (bp, ep) = {
            let bp_lock = BEGPOS.lock().ok();
            let ep_lock = ENDPOS.lock().ok();
            match (bp_lock, ep_lock) {
                (Some(b), Some(e)) => (
                    b.get(curisbeg).copied().unwrap_or(0xfffffff),
                    e.get(curisbeg).copied().unwrap_or(0xfffffff),
                ),
                _ => break,
            }
        };
        // c:646-647 — `fi = (endpos[curisbeg] < begpos[curisbeg] ||
        //                    begpos[curisbeg] == -1)`. Finished-empty region.
        let fi = ep < bp || bp == -1;
        if !(fi || pos == bp) {
            break;
        }
        // c:648 — `*patcols` truthy gate (more colors available).
        let patcols_idx = PATCOLS_IDX.load(Ordering::Relaxed);
        let cap_now = PATCOLS
            .lock()
            .ok()
            .and_then(|p| p.get(patcols_idx).cloned())
            .unwrap_or_default();
        if cap_now.is_empty() {
            break;
        }

        if !fi {
            // c:650-657 — insert `e = endpos[curisbeg]` into sendpos[]
            //              in sorted order.
            let e = ep;
            if let Ok(mut sp) = SENDPOS.lock() {
                let curissend = CURISSEND.load(Ordering::Relaxed) as usize;
                let mut i = curissend;
                while i < MAX_POS && sp[i] <= e {
                    i += 1;
                }
                let mut j = MAX_POS - 1;
                while j > i {
                    sp[j] = sp[j - 1];
                    j -= 1;
                }
                if i < MAX_POS {
                    sp[i] = e;
                }
            }
            // c:659-660 — `zcputs(NULL, COL_NO); zlrputs(*patcols);`
            // Same as c:642 above: the reset is the `no=` cap emitted
            // through `lc=`/`rc=`, not a literal `ESC [ 0 m`.
            zcputs(None, COL_NO);
            let _ = zlrputs(&cap_now);
            // c:661 — `curiscols[++curiscol] = *patcols;`
            let new_idx = CURISCOL.fetch_add(1, Ordering::Relaxed) + 1;
            if let Ok(mut cs) = CURISCOLS.lock() {
                if (new_idx as usize) < cs.len() {
                    cs[new_idx as usize] = cap_now;
                }
            }
        }
        // c:663-664 — `++patcols; ++curisbeg;`.
        PATCOLS_IDX.fetch_add(1, Ordering::Relaxed);
        CURISBEG.fetch_add(1, Ordering::Relaxed);
    }
    0
}

/// Port of `clprintfmt(char *p, int ml)` from Src/Zle/complist.c:671.
///
/// c:668 calls it a "Stripped-down version of printfmt(). But can do
/// in-string colouring." — *stripped-down* is literal: it shares no code
/// path with [`printfmt`]. There is NO `%`-escape processing, no `%n`
/// substitution, no trailing padding. It is a raw per-character emitter
/// whose reason to exist is driving the in-string colour state machine
/// ([`initiscol`] c:675 / [`doiscol`] c:680) across a `CMF_DISPLINE`
/// match while keeping the row and scroll accounting the menu pager needs.
///
/// The only caller is `clprintm` at c:1799, taken when `putmatchcol`
/// returned 1 — i.e. the matching `list-colors` rule carries a SECOND
/// colour (`=(#b)(pat)=col0=col1`). c:890-893 shows `putmatchcol` returns
/// 1 *without emitting anything*, so for those rules every colour byte of
/// the row is produced here. The previous body delegated to `printfmt`,
/// which emitted no colour at all, ate `%` from the display string
/// (`doesc = true`) and substituted the row index for `%n` (`printfmt`'s
/// second parameter is the match COUNT, not a row index).
///
/// Returns 0 normally, or the non-zero `asklistscroll` answer when the
/// user dismissed the scroll pager; `clprintm` propagates it unchanged
/// (c:1799 -> c:1905) and `compprintlist` treats it as `goto end`
/// (c:1577-1578). `printfmt`'s display-LINE-COUNT return was wrong here.
///
/// `mlprinted` is deliberately NOT written: C's `clprintfmt` never sets
/// it and neither does the `subcols` branch of `clprintm` (only the
/// measure-only path at c:1779 does), so the stale value is the C
/// behaviour — copy the quirk, do not "fix" it.
pub fn clprintfmt(p: &str, ml: i32) -> i32 {
    // c:671
    // c:673 — `int cc = 0, i = 0, ask;`
    let mut cc: i32 = 0;
    let mut i: i32 = 0;
    // c:671 — `ml` is a ROW INDEX and is mutated locally at c:700.
    let mut ml = ml;

    // Same width source as the sibling emitters in this file
    // (`clnicezputs` :1056, `compprintfmt` :2984). `.max(1)` guards the
    // `%` below the way `printfmt` does (zle_tricky.rs:2916-2918).
    let zterm_columns = (adjustcolumns() as i32).max(1);
    // `asklistscroll` (c:1009-1052) rewrites `mrestlines` but never
    // `mscroll` or `mlend`, so these two are safe to read once.
    let mlend = MLEND.load(Ordering::SeqCst);
    let mscroll = MSCROLL.load(Ordering::SeqCst) != 0;

    // c:675 — `initiscol();`
    initiscol();

    // c:677 — `while (*p)`.
    let mut idx = 0usize;
    let mut buf = [0u8; 4];
    while idx < p.len() {
        // c:678-679 — `convchar_t chr; int chrlen = MB_METACHARLENCONV(p, &chr);`
        // C walks the METAFIED string: a `Meta` byte plus the byte after
        // it are ONE input character. zshrs keeps metafied text inside a
        // `&str`, where `Meta` is the char U+0083 and the escaped byte is
        // a char in 0x80..=0xFF — the encoding `unmetafy_str` decodes
        // (utils.rs:15487-15495). (`metacharlenconv`'s `bytes[0] == Meta`
        // test at utils.rs:7451 can never fire on a valid `&str`.) So one
        // C "character" is a Meta pair or a single `char`; `chr` itself is
        // unused by the C body beyond the length.
        let ch = match p[idx..].chars().next() {
            Some(c) => c,
            None => break,
        };
        let after = idx + ch.len_utf8();
        let meta_next = if ch == '\u{83}' {
            p[after..]
                .chars()
                .next()
                .filter(|n| (0x80..=0xff).contains(&(*n as u32)))
        } else {
            None
        };

        // c:680 — `doiscol(i++);`
        doiscol(i);
        i += 1;
        // c:681 — `cc++;`
        cc += 1;
        // c:682-685 — `if (*p == '\n') { cleareol(); cc = 0; }`. The test
        //              is on the FIRST byte of the character and runs
        //              BEFORE the emit loop; the '\n' is still written.
        if ch == '\n' {
            cleareol(); // c:683
            cc = 0; // c:684
        }
        // c:686-687 — bottom row of the window, one column short of the
        //             wrap: stop WITHOUT emitting and WITHOUT the
        //             trailing cleareol at c:705.
        if ml == mlend - 1 && (cc % zterm_columns) == zterm_columns - 1 {
            return 0;
        }

        // c:689-698 — emit the character's bytes, un-Meta-ing as we go:
        //   `if (*p == Meta) { p++; chrlen--; putc(*p ^ 32, shout); }
        //    else putc(*p, shout);`
        // `crate::shout::write`, NOT `write_loop`: `compprintlist` brackets
        // the whole draw in a buffered shout frame (:3423 `begin()` /
        // :3432 `end()`), and a raw fd write would jump that queue and
        // land ahead of this row's own colour escapes — the failure mode
        // `printfmt` was just fixed for.
        match meta_next {
            Some(n) => {
                crate::shout::write(&[(n as u32 as u8) ^ 32]); // c:693
                idx = after + n.len_utf8(); // c:691/c:697
            }
            None => {
                crate::shout::write(ch.encode_utf8(&mut buf).as_bytes()); // c:695
                idx = after; // c:697
            }
        }

        // c:699-700 — `if (!(cc % zterm_columns)) ml++;`. Also true right
        //              after a '\n' reset `cc` to 0, which is how an
        //              embedded newline advances the row.
        if cc % zterm_columns == 0 {
            ml += 1;
        }
        // c:701-703 — `if (mscroll && !(cc % zterm_columns) &&
        //               !--mrestlines && (ask = asklistscroll(ml)))
        //                  return ask;`
        // `--mrestlines` sits inside the short circuit: decrement only
        // when scrolling is active AND this character closed a row. Same
        // fetch_sub idiom as `compprintnl` (:1413) and `clnicezputs`
        // (:1141).
        if mscroll && cc % zterm_columns == 0 {
            let rest = MRESTLINES.fetch_sub(1, Ordering::SeqCst) - 1;
            if rest == 0 {
                let ask = asklistscroll(ml);
                if ask != 0 {
                    return ask; // c:703
                }
            }
        }
    }
    // c:705 — `cleareol();`
    cleareol();
    // c:706 — `return 0;`
    0
}

/// Port of `int clnicezputs(int do_colors, char *s, int ml)` from
/// `Src/Zle/complist.c:715` (the `MULTIBYTE_SUPPORT` branch, c:720-836).
///
/// Local version of `nicezputs()` with in-string colouring and
/// scrolling. Faithful port of the C pipeline:
///   1. c:741-744 — `ztrdup` + `untokenize` + `unmetafy` the input into
///      the raw byte string (`ums`/`uptr`, length `umlen`). Rust uses
///      [`untokenize`] then [`unmetafy_str`].
///   2. c:746-747 — `if (do_colors) initiscol();`.
///   3. c:750-834 — decode each character (`mbrtowc` → wide char; an
///      invalid/incomplete byte sequence maps to the `MB_INVALID`/eol
///      path and is prettified via [`nicechar`], a valid wide char via
///      [`wcs_nicechar`]). For every input byte consumed, when coloring,
///      call [`doiscol`]. Then walk the nice representation emitting each
///      character while tracking the output column, honoring the
///      screen-full early-return (`ml == mlend - 1 && col == columns - 1`)
///      and the wrap/scroll handling (`if (col > columns) { ml++; if
///      (mscroll && !--mrestlines && (ask = asklistscroll(ml))) return
///      ask; col -= columns; ... }`).
///
/// Column accounting note: the C code walks the *metafied* representation
/// byte-by-byte, demeta-ing as it goes and distinguishing single-width
/// ASCII-prefix bytes (`col++`) from the trailing wide-character bytes
/// (`col += width` once). Rust's [`nicechar`]/[`wcs_nicechar`] return a
/// display-ready native-UTF-8 string with no `Meta` bytes, so we advance
/// the column per *character*: ASCII characters contribute 1 column, the
/// single wide character contributes [`zwcwidth`]. The per-character total
/// equals the C per-byte total and the wrap/screen-full checks fire at the
/// same output positions.
/// Port of `clnicezputs()` from `Src/Zle/complist.c:715`.
pub fn clnicezputs(do_colors: i32, s: &str, ml_in: i32) -> i32 {
    use crate::ported::lex::untokenize;
    use crate::ported::utils::{nicechar, unmetafy_str, wcs_nicechar, zwcwidth};

    // c:717 — `int i = 0, col = 0, ask, oml = ml;`
    let oml = ml_in;
    let mut ml = ml_in;
    let mut col: i32 = 0;
    let mut i: i32 = 0; // doiscol position (input byte index)

    let zterm_columns = adjustcolumns() as i32;
    let mlend = MLEND.load(Ordering::SeqCst);
    let mscroll = MSCROLL.load(Ordering::SeqCst) != 0;

    // c:741-744 — `ums = ztrdup(s); untokenize(ums);
    //              uptr = unmetafy(ums, &umlen); umleft = umlen;`
    let ums = untokenize(s);
    let ubytes = unmetafy_str(&ums);

    // c:746-747 — `if (do_colors) initiscol();`
    if do_colors != 0 {
        initiscol();
    }
    // c:749 — `mb_charinit();` — no-op in Rust (native UTF-8).

    // c:751 — `mbrtowc(&cc, uptr, umleft, &mbs)` is LOCALE-driven, and this
    // port decoded UTF-8 unconditionally. Under `LC_ALL=C` (`MB_CUR_MAX == 1`)
    // `mbrtowc` consumes exactly ONE byte per call and hands back that byte's
    // value as the wide character, so each byte of a UTF-8 sequence is
    // prettified on its own: `’` (U+2019 = e2 80 99) prints as the raw byte
    // `\xe2` — U+00E2 is printable Latin-1 — followed by `\M-^@` and `\M-^Y`
    // for the two C1 bytes. zshrs wrote all three bytes through, so every
    // completion description containing a curly apostrophe, an en dash or a
    // typographic minus diverged (`gifdiff -`, `avconvert -`,
    // `gi-compile-repository -`). Same CODESET test `mb_niceformat`
    // (utils.rs) already uses for the WIDTH side of the identical branch,
    // which is why the widths already agreed while the bytes did not.
    let mb_single_byte = unsafe {
        // Rust never calls `setlocale` on its own, so run it once from the
        // environment before asking `nl_langinfo`.
        static SETLOCALE_DONE: std::sync::Once = std::sync::Once::new();
        SETLOCALE_DONE.call_once(|| {
            let empty = std::ffi::CString::new("").unwrap();
            libc::setlocale(libc::LC_CTYPE, empty.as_ptr());
        });
        let cs_ptr = libc::nl_langinfo(libc::CODESET);
        if cs_ptr.is_null() {
            false
        } else {
            let cs = std::ffi::CStr::from_ptr(cs_ptr).to_string_lossy();
            !(cs.eq_ignore_ascii_case("UTF-8") || cs.eq_ignore_ascii_case("utf8"))
        }
    };

    // c:739 — `memset(&mbs, 0, sizeof mbs)`; c:722 `eol = 0`.
    let mut mbs: crate::ported::utils::MbStateBuf = crate::ported::utils::MBSTATE_ZERO;
    let mut eol = false;
    // c:750 — `while (umleft > 0)`.
    let mut idx = 0usize;
    while idx < ubytes.len() {
        // c:751-776 — decode the next character. A valid UTF-8 sequence
        //             is the `default:` (wcs_nicechar) path; an invalid
        //             or incomplete lead byte is the MB_INVALID/eol path
        //             (nicechar of the raw byte, one byte consumed).
        let b0 = ubytes[idx];
        let seq_len = if b0 < 0x80 {
            1
        } else if b0 >> 5 == 0b110 {
            2
        } else if b0 >> 4 == 0b1110 {
            3
        } else if b0 >> 3 == 0b11110 {
            4
        } else {
            0 // invalid lead byte
        };
        // The wide character's own bytes in the locale's encoding and its
        // display width, for the libc-decoded (non-UTF-8) path below.
        let mut wide: Option<(Vec<u8>, i32)> = None;
        let (rep, cnt): (String, usize) = if mb_single_byte {
            // c:751 — `mbrtowc(&cc, uptr, umleft, &mbs)` over ALL the
            // remaining bytes with the one `mbs` (c:739) carried across
            // calls: a single-byte locale consumes one byte, EUC-JP / GB2312
            // the whole two- or three-byte character. Decoding one byte at a
            // time with a fresh state split every multibyte character into
            // its bytes and printed the trailing ones as `\M-^W`. The ASCII C
            // locale rejects a byte above 0x7f (`crate::c_locale`).
            use crate::ported::utils::{mbrtowc, wcrtomb, MbStateBuf, MB_INCOMPLETE, MB_INVALID};
            let mut wc: libc::wchar_t = 0;
            let r = if eol {
                MB_INVALID
            } else {
                unsafe {
                    mbrtowc(
                        &mut wc,
                        ubytes[idx..].as_ptr() as *const libc::c_char,
                        ubytes.len() - idx,
                        &mut mbs as *mut MbStateBuf as *mut libc::c_void,
                    )
                }
            };
            if r == MB_INCOMPLETE || r == MB_INVALID {
                // c:754-767 — MB_INCOMPLETE sets eol and falls through to
                // MB_INVALID: nicechar of the byte, one byte consumed, and
                // `mbs` out of its undefined state.
                eol |= r == MB_INCOMPLETE;
                mbs = crate::ported::utils::MBSTATE_ZERO;
                (nicechar(b0 as char), 1)
            } else {
                // c:768-775 — `case 0` (a NUL) counts one byte, then the
                // `default:` wcs_nicechar arm. The wide character is the
                // LOCALE's code (EUC-JP `a4 a2` is 0xA4A2 on Darwin), which
                // zsh's WC_ISPRINT / WCWIDTH still run through the Unicode 9
                // tables (Src/zsh.h:3302, compat.c u9_iswprint), so a value
                // no `char` spells is non-printable there: wcwidth9 is -1.
                let wcu = wc as u32;
                let rep = match char::from_u32(wcu) {
                    Some(ch) => wcs_nicechar(ch, None, None),
                    None if wcu >= 0x10000 => format!("\\U{:08x}", wcu), // utils.c:657
                    None => format!("\\u{:04x}", wcu),                   // utils.c:661
                };
                // utils.c:681-698 — a printable character goes out as
                // `wcrtomb`'s bytes, not as a UTF-8 encoding of its code.
                let mut mb = [0u8; 16];
                let mut st: MbStateBuf = crate::ported::utils::MBSTATE_ZERO;
                let n = unsafe {
                    wcrtomb(
                        mb.as_mut_ptr() as *mut libc::c_char,
                        wc,
                        &mut st as *mut MbStateBuf as *mut libc::c_void,
                    )
                };
                if n != MB_INVALID {
                    let w = crate::ported::compat::u9_wcwidth(wcu); // utils.c:684
                    wide = Some((mb[..n].to_vec(), if w >= 0 { w } else { 1 }));
                }
                (rep, r.max(1))
            }
        } else if seq_len >= 1 && idx + seq_len <= ubytes.len() {
            match std::str::from_utf8(&ubytes[idx..idx + seq_len]) {
                Ok(cs) => {
                    // c:768-775 — valid wide char (case 0 for '\0' also
                    //             lands here with cnt = 1). wcs_nicechar
                    //             prettifies; width tracked per-char below.
                    let cc = cs.chars().next().unwrap();
                    (wcs_nicechar(cc, None, None), seq_len)
                }
                // c:757-767 — MB_INVALID: nicechar of the single byte.
                Err(_) => (nicechar(b0 as char), 1),
            }
        } else {
            // c:754-767 — MB_INCOMPLETE (eol) / invalid lead byte.
            (nicechar(b0 as char), 1)
        };

        idx += cnt;

        // c:780-788 — `if (do_colors) while (cnt--) doiscol(i++);`
        if do_colors != 0 {
            for _ in 0..cnt {
                doiscol(i);
                i += 1;
            }
        }

        // c:795-833 — loop over characters in the nice representation.
        let mut buf = [0u8; 4];
        for ch in rep.chars() {
            // c:799-803 — is the screen full?
            if ml == mlend - 1 && col == zterm_columns - 1 {
                MLPRINTED.store(ml - oml, Ordering::SeqCst);
                return 0;
            }
            // c:797/806/811 — `nc = (*t == Meta) ? (*++t ^ 32) : *t;
            //                  putc(nc, shout);`: C walks the METAFIED nice
            // representation and emits exactly ONE byte per step. In a
            // single-byte locale `wcs_nicechar` hands back the printable high
            // byte itself (0xe2 above), which this port holds as a `char` in
            // U+0080..U+00FF whose UTF-8 encoding is TWO bytes — so it has to
            // go out as the raw byte, not as `encode_utf8`.
            // The libc-decoded wide character itself goes out as wcrtomb's
            // bytes (utils.c:690-697), so EUC-JP / GB2312 text is written in
            // its own encoding.
            let wide_here = if (ch as u32) >= 0x80 { wide.as_ref() } else { None };
            if let Some((bytes, _)) = wide_here {
                crate::shout::write(bytes);
            } else if mb_single_byte && (ch as u32) < 0x100 {
                crate::shout::write(&[ch as u8]);
            } else {
                crate::shout::write(ch.encode_utf8(&mut buf).as_bytes());
            }
            // c:807-816 — ASCII characters are single-width; the single
            //             wide character contributes its display width.
            col += if (ch as u32) < 0x80 {
                1
            } else if let Some((_, w)) = wide_here {
                *w
            } else {
                zwcwidth(ch) as i32
            };
            // c:822-832 — wrap / scroll handling.
            if col > zterm_columns {
                ml += 1;
                // c:824 — `if (mscroll && !--mrestlines &&
                //           (ask = asklistscroll(ml)))`.
                if mscroll {
                    let rest = MRESTLINES.fetch_sub(1, Ordering::SeqCst) - 1;
                    if rest == 0 {
                        let ask = asklistscroll(ml);
                        if ask != 0 {
                            // c:825-827
                            MLPRINTED.store(ml - oml, Ordering::SeqCst);
                            return ask;
                        }
                    }
                }
                // c:829 — `col -= zterm_columns;`
                col -= zterm_columns;
                // c:830-831 — `if (do_colors) fputs(" \010", shout);`
                if do_colors != 0 {
                    crate::shout::write(b" \x08");
                }
            }
        }
    }

    // c:874 — `mlprinted = ml - oml;` / c:875 — `return 0;`
    MLPRINTED.store(ml - oml, Ordering::SeqCst);
    0
}

// Get the terminal color string for the given match.                      // c:881
/// Port of `int putmatchcol(char *group, char *n)` from
/// `Src/Zle/complist.c:881`.
///
/// Walks `mcolors.pats` (the user's ZLS_COLORS pattern rules) trying
/// each compiled `Patprog` against `group` then `n`; on a hit emits
/// the first capture's escape via [`zlrputs`] (or stores both for
/// per-char rendering when `cols[1]` is non-empty). Falls back to
/// `mcolors.files[COL_NO]` (the default-file color) via `zcputs`.
/// Returns 1 if the caller should apply two-color per-char rendering
/// (i.e. `cols[1]` is populated), 0 otherwise.
///
/// LOCK CONTRACT: the `MCOLORS` guard is confined to the scoped block
/// that decides *which* cap applies; it is dropped before `zlrputs` /
/// `zcputs` are called, because those take the same (non-reentrant)
/// mutex to read `lc=`/`rc=`. C has no lock here — `mcolors` is plain
/// global memory — so this scoping is Rust-only bookkeeping, not a
/// behavioural divergence.
/// Port of `putmatchcol()` from `Src/Zle/complist.c:881`.
pub fn putmatchcol(group: &str, n: &str) -> i32 {
    // c:881
    // What the chain walk decided: emit this cap (c:896), or fall
    // through to `zcputs(group, COL_NO)` (c:900). `Some` also covers
    // c:891's two-colour case, which returns before emitting anything.
    enum Decision {
        Emit(String),   // c:896 — zlrputs(pc->cols[0])
        TwoColour,      // c:890-893 — patcols = pc->cols; return 1
        DefaultNo,      // c:900 — zcputs(group, COL_NO)
    }

    // c:884-898 — walk the mcolors.pats chain for a (group, n) match.
    // `getcoldef` compiles and stores the real `pattern::Patprog`
    // bytecode, so this fires `pattry`/`pattryrefs` exactly as the C
    // source: the group prog (if any) must match `group`, and the value
    // prog must match `n`, capturing submatch positions into begpos/endpos
    // for the per-char two-color rendering path.
    let decision = {
        let mc = MCOLORS.lock().unwrap();
        let mut cur = mc.pats.as_deref(); // c:884
        let mut decision = Decision::DefaultNo;
        while let Some(pc) = cur {
            let mut nrefs = (MAX_POS - 1) as i32; // c:886 nrefs = MAX_POS - 1
            let mut begp: Vec<i32> = vec![0; MAX_POS];
            let mut endp: Vec<i32> = vec![0; MAX_POS];
            // c:888 — `(!pc->prog || !group || pattry(pc->prog, group))`.
            let group_ok = match &pc.prog {
                None => true,
                Some(gp) => group.is_empty() || crate::ported::pattern::pattry(gp, group),
            };
            // c:889 — `pattryrefs(pc->pat, n, -1, -1, NULL, 0, &nrefs, begpos, endpos)`.
            let pat_ok = match &pc.pat {
                None => false,
                Some(pat) => crate::ported::pattern::pattryrefs(
                    pat,
                    n,
                    -1,
                    -1,
                    None,
                    0,
                    Some(&mut nrefs),
                    Some(&mut begp),
                    Some(&mut endp),
                ),
            };
            if group_ok && pat_ok {
                // c:890-895 — `if (pc->cols[1]) { patcols = pc->cols; return 1; }`
                if pc.cols.len() > 1 && !pc.cols[1].is_empty() {
                    *PATCOLS.lock().unwrap() = pc.cols.clone(); // c:891 patcols = pc->cols
                    PATCOLS_IDX.store(0, Ordering::Relaxed);
                    // begp/endp are MAX_POS-length (allocated above, c:886) and
                    // pattryrefs fills them IN PLACE without shrinking, so they
                    // keep C's fixed `int[MAX_POS]` size for the getcol reset loop.
                    *BEGPOS.lock().unwrap() = begp;
                    *ENDPOS.lock().unwrap() = endp;
                    NREFS.store(nrefs, Ordering::Relaxed);
                    decision = Decision::TwoColour; // c:893
                    break;
                }
                // c:896-897 — `zlrputs(pc->cols[0]); return 0;`
                decision = Decision::Emit(pc.cols.first().cloned().unwrap_or_default());
                break;
            }
            cur = pc.next.as_deref(); // c:884 pc = pc->next
        }
        decision
    }; // MCOLORS guard dropped here — see LOCK CONTRACT above.

    match decision {
        Decision::TwoColour => 1, // c:893
        Decision::Emit(c0) => {
            zlrputs(&c0); // c:896
            0 // c:897
        }
        Decision::DefaultNo => {
            zcputs(if group.is_empty() { None } else { Some(group) }, COL_NO); // c:900
            0 // c:902
        }
    }
}

/// Port of `int putfilecol(char *group, char *filename, mode_t m, int special)`
/// from `Src/Zle/complist.c:910`.
///
/// Line-by-line port of c:910-995. The dispatch ORDER is the port:
/// `mcolors.pats` first (c:918-935), then `special` / the mode bits
/// (c:937-963), then the `mcolors.exts` extension chain (c:970-976),
/// then a suffix-alias lookup (c:978-991), and only then COL_FI
/// (c:992). Returns 1 if the caller should apply two-color per-char
/// rendering, 0 otherwise.
///
/// The previous port ran the extension chain FIRST, dropped the
/// `special` argument (so an orphaned symlink never reached COL_OR),
/// collapsed the sticky/other-writable/setuid/setgid directory cases
/// (COL_TW / COL_OW / COL_ST / COL_SU / COL_SG) into plain COL_DI,
/// had no suffix-alias branch at all, and fell back to COL_NO instead
/// of COL_FI.
///
/// LOCK CONTRACT: as in [`putmatchcol`] — the `MCOLORS` guard is
/// confined to the blocks that decide which cap applies and is
/// dropped before any `zlrputs` / `zcputs` call.
/// Port of `putfilecol()` from `Src/Zle/complist.c:910`.
pub fn putfilecol(group: &str, filename: &str, m: u32, special: i32) -> i32 {
    // c:910
    use crate::ported::zle::complist as cl;

    // c:912 — `int colour = -1;`
    let mut colour: i32 = -1;
    // C's `group` is a nullable `char *`; the Rust callers pass "" for NULL.
    let group_opt = if group.is_empty() { None } else { Some(group) };

    // c:918-935 — walk mcolors.pats first, exactly as putmatchcol does.
    enum PatHit {
        None,
        TwoColour,    // c:922-926 — patcols = pc->cols; return 1
        Emit(String), // c:927 — zlrputs(pc->cols[0]); return 0
    }
    let hit = {
        let mc = MCOLORS.lock().unwrap();
        let mut cur = mc.pats.as_deref(); // c:918
        let mut hit = PatHit::None;
        while let Some(pc) = cur {
            let mut nrefs = (MAX_POS - 1) as i32; // c:919
            let mut begp: Vec<i32> = vec![0; MAX_POS];
            let mut endp: Vec<i32> = vec![0; MAX_POS];
            // c:921 — `(!pc->prog || !group || pattry(pc->prog, group))`
            let group_ok = match &pc.prog {
                None => true,
                Some(gp) => {
                    group_opt.is_none() || crate::ported::pattern::pattry(gp, group)
                }
            };
            // c:922-923 — `pattryrefs(pc->pat, filename, -1, -1, NULL, 0,
            //                         &nrefs, begpos, endpos)`
            let pat_ok = match &pc.pat {
                None => false,
                Some(pat) => crate::ported::pattern::pattryrefs(
                    pat,
                    filename,
                    -1,
                    -1,
                    None,
                    0,
                    Some(&mut nrefs),
                    Some(&mut begp),
                    Some(&mut endp),
                ),
            };
            if group_ok && pat_ok {
                // c:924-929 — `if (pc->cols[1]) { patcols = pc->cols; return 1; }`
                if pc.cols.len() > 1 && !pc.cols[1].is_empty() {
                    *PATCOLS.lock().unwrap() = pc.cols.clone(); // c:925
                    PATCOLS_IDX.store(0, Ordering::Relaxed);
                    *BEGPOS.lock().unwrap() = begp;
                    *ENDPOS.lock().unwrap() = endp;
                    NREFS.store(nrefs, Ordering::Relaxed);
                    hit = PatHit::TwoColour; // c:927
                    break;
                }
                // c:930-932 — `zlrputs(pc->cols[0]); return 0;`
                hit = PatHit::Emit(pc.cols.first().cloned().unwrap_or_default());
                break;
            }
            cur = pc.next.as_deref(); // c:918 pc = pc->next
        }
        hit
    }; // MCOLORS guard dropped.
    match hit {
        PatHit::TwoColour => return 1, // c:927
        PatHit::Emit(c0) => {
            zlrputs(&c0); // c:930
            return 0; // c:932
        }
        PatHit::None => {}
    }

    // c:937-963 — `special` override, then the mode-bit dispatch.
    // S_IFMT 0o170000, S_IWOTH 0o002, S_ISVTX 0o1000,
    // S_ISUID 0o4000, S_ISGID 0o2000, S_IXUGO 0o111.
    if special != -1 {
        colour = special; // c:938
    } else if (m & 0o170000) == 0o040000 {
        // c:939 S_ISDIR
        if m & 0o002 != 0 {
            // c:940 S_IWOTH
            if m & 0o1000 != 0 {
                colour = cl::COL_TW as i32; // c:942 S_ISVTX
            } else {
                colour = cl::COL_OW as i32; // c:944
            }
        } else if m & 0o1000 != 0 {
            colour = cl::COL_ST as i32; // c:946
        } else {
            colour = cl::COL_DI as i32; // c:948
        }
    } else if (m & 0o170000) == 0o120000 {
        colour = cl::COL_LN as i32; // c:950 S_ISLNK
    } else if (m & 0o170000) == 0o010000 {
        colour = cl::COL_PI as i32; // c:952 S_ISFIFO
    } else if (m & 0o170000) == 0o140000 {
        colour = cl::COL_SO as i32; // c:954 S_ISSOCK
    } else if (m & 0o170000) == 0o060000 {
        colour = cl::COL_BD as i32; // c:956 S_ISBLK
    } else if (m & 0o170000) == 0o020000 {
        colour = cl::COL_CD as i32; // c:958 S_ISCHR
    } else if m & 0o4000 != 0 {
        colour = cl::COL_SU as i32; // c:960 S_ISUID
    } else if m & 0o2000 != 0 {
        colour = cl::COL_SG as i32; // c:962 S_ISGID
    } else if (m & 0o170000) == 0o100000 && (m & 0o111) != 0 {
        colour = cl::COL_EX as i32; // c:964 S_ISREG && S_IXUGO
    }

    // c:966-969 — `if (colour != -1) { zcputs(group, colour); return 0; }`
    if colour != -1 {
        zcputs(group_opt, colour as usize); // c:967
        return 0; // c:968
    }

    // c:971-977 — extension chain: `strsfx(ec->ext, filename)` plus the
    // same group-pattern gate as the pats chain.
    let ext_hit: Option<String> = {
        let mc = MCOLORS.lock().unwrap();
        let mut cur = mc.exts.as_deref(); // c:971
        let mut found = None;
        while let Some(ec) = cur {
            // c:972-973 — `strsfx(ec->ext, filename) && (!ec->prog ||
            //               !group || pattry(ec->prog, group))`
            let group_ok = match &ec.prog {
                None => true,
                Some(gp) => {
                    group_opt.is_none() || crate::ported::pattern::pattry(gp, group)
                }
            };
            if filename.ends_with(&ec.ext) && group_ok {
                found = Some(ec.col.clone()); // c:974
                break; // c:976
            }
            cur = ec.next.as_deref(); // c:971
        }
        found
    }; // MCOLORS guard dropped.
    if let Some(col) = ext_hit {
        zlrputs(&col); // c:974
        return 0; // c:976
    }

    // c:979-991 — suffix alias. `len = strlen(filename); if (len > 2)`
    // then scan back from the last byte for a `.`; the text AFTER it
    // (C's `suf`, which points past the dot) is the sufaliastab key.
    // "shortest valid suffix format is a.b" (c:980).
    let bytes = filename.as_bytes();
    let len = bytes.len(); // c:979
    if len > 2 {
        // c:981
        // c:982-983 — `char *suf = filename + len - 1;
        //               while (suf > filename+1)`
        let mut suf = len - 1;
        while suf > 1 {
            if bytes[suf - 1] == b'.' {
                // c:984
                // c:985 — `sufaliastab->getnode(sufaliastab, suf)`
                let found = crate::ported::hashtable::sufaliastab_lock()
                    .read()
                    .ok()
                    .map(|tab| tab.get(&filename[suf..]).is_some())
                    .unwrap_or(false);
                if found {
                    zcputs(group_opt, cl::COL_SA); // c:986
                    return 0; // c:987
                }
                break; // c:989
            }
            suf -= 1; // c:990
        }
    }
    zcputs(group_opt, cl::COL_FI); // c:993

    0 // c:995
}

/// Direct port of `int asklistscroll(int ml)` from
/// `Src/Zle/complist.c:1001`.
///
/// Shown when the completion list exceeds the screen — emits the
/// "--More--" prompt, reads a key via `getkeycmd` under the
/// `listscroll` keymap, then interprets the bound command:
///   - SIGINT / nothing → return 1 (abort scroll)
///   - accept-line / down-line-or-history / etc. → bump
///     `MRESTLINES = 1` (one more line) and continue (return 0)
///   - menu-select / complete-word / etc. → set
///     `MRESTLINES = zterm_lines - 1` (full page) and continue
///   - accept-search → return 1 (abort)
///   - anything else → unget the cmd and return 1
/// Finally clears the prompt line with `\r<columns spaces>\r`.
/// Port of `asklistscroll()` from `Src/Zle/complist.c:1001`.
pub fn asklistscroll(ml: i32) -> i32 {
    use crate::ported::utils::{adjustcolumns, adjustlines};
    use crate::ported::zle::zle_keymap::{getkeycmd, selectlocalmap, ungetkeycmd};
    use crate::ported::zle::zle_main::zsetterm;

    // c:1004 — `compprintfmt(NULL, 1, 1, 1, ml, NULL);` — render the
    //          mstatus / LISTPROMPT line.
    let mut _stop = 0i32;
    let _ = compprintfmt("", 1, 1, 1, ml, &mut _stop);

    // c:1006-1007 — `fflush(shout); zsetterm();`. The flush matters: this
    // runs inside the buffered draw region and the next statement blocks on
    // a keypress, so the prompt has to be on screen first.
    crate::shout::flush();
    let _ = zsetterm();

    // c:1008-1009 — `menuselect_bindings(); selectlocalmap(lskeymap);`
    menuselect_bindings();
    let lsk = crate::ported::zle::zle_keymap::openkeymap("listscroll");
    selectlocalmap(lsk);

    // c:1010 — `cmd = getkeycmd()`. Empty cmd or send-break → abort.
    let ret;
    let cmd = getkeycmd();
    let nm = cmd.as_ref().map(|t| t.nam.as_str()).unwrap_or("");
    match nm {
        "" | "send-break" => {
            ret = 1; // c:1011
        }
        // c:1012-1017 — accept-line family: one more line.
        "accept-line"
        | "down-history"
        | "down-line-or-history"
        | "down-line-or-search"
        | "vi-down-line-or-history" => {
            MRESTLINES.store(1, Ordering::Relaxed);
            ret = 0;
        }
        // c:1018-1029 — menu-complete family: full page.
        "complete-word"
        | "expand-or-complete"
        | "expand-or-complete-prefix"
        | "menu-complete"
        | "menu-expand-or-complete"
        | "menu-select" => {
            MRESTLINES.store(adjustlines() as i32 - 1, Ordering::Relaxed);
            ret = 0;
        }
        // c:1030-1031 — accept-search → abort.
        "accept-search" => {
            ret = 1;
        }
        // c:1032-1035 — anything else: unget + abort.
        _ => {
            ungetkeycmd();
            ret = 1;
        }
    }
    // c:1037 — `selectlocalmap(NULL);`
    selectlocalmap(None);
    // c:1038 — `settyinfo(&shttyinfo);` — restore tty mode after raw read.
    // (zshrs's tty restore happens implicitly when the next prompt
    //  draws; explicit call site omitted until shttyinfo wires up.)

    // c:1039-1043 — clear the prompt line: `\r<spaces*cols-1>\r`.
    crate::shout::write(b"\r");
    let cols = adjustcolumns().saturating_sub(1);
    let blank = vec![b' '; cols];
    crate::shout::write(&blank);
    crate::shout::write(b"\r");

    ret // c:1045
}

/// Port of `int compprintnl(int ml)` from
/// `Src/Zle/complist.c:1054`. Emits clear-to-end + newline to the
/// shell-output fd; if scroll mode is on and the remaining-line
/// budget hits zero, queries `asklistscroll(ml)` (currently
/// substrate-gapped; we skip the scroll prompt and return 0).
///
/// C body c:1056-1064:
/// ```c
/// cleareol(); putc('\n', shout);
/// if (mscroll && !--mrestlines && (ask = asklistscroll(ml))) return ask;
/// return 0;
/// ```
/// Port of `compprintnl()` from `Src/Zle/complist.c:1054`.
pub fn compprintnl(ml: i32) -> i32 {
    // c:1054
    // c:1058-1059 — `cleareol(); putc('\n', shout);`. `cleareol` only
    // erases while menu selection owns the list (`mlbeg >= 0`, c:610); a
    // plain listing writes the bare newline. An unconditional CSI K here
    // painted the rest of an explanation row with whatever background a
    // `%K{...}` in the `format` style left set.
    cleareol();
    crate::shout::write(b"\n");
    // c:1058 — `if (mscroll && !--mrestlines && (ask = asklistscroll(ml)))
    //           return ask;`. This is the per-newline half of the scroll
    //          pager; `printfmt` handles the column-wrap half the same way
    //          (c:824). Without it, MRESTLINES was only decremented on wraps,
    //          so grouped/one-per-line listings never hit the page boundary
    //          and dumped the whole list instead of paging with LISTPROMPT.
    if MSCROLL.load(Ordering::SeqCst) != 0 {
        let rest = MRESTLINES.fetch_sub(1, Ordering::SeqCst) - 1;
        if rest == 0 {
            let ask = asklistscroll(ml);
            if ask != 0 {
                return ask;
            }
        }
    }
    0
}

/// Port of `static int compprintfmt(char *fmt, int n, int dopr,
/// int doesc, int ml, int *stop)` from `Src/Zle/complist.c:1072`.
/// Renders the LISTPROMPT / mstatus / explanation-string format,
/// expanding `%n` (count), `%p` (line position), `%l` (lines),
/// `%m` (current match position), `%M` (last match position),
/// `%S`/`%s` (standout on/off), `%B`/`%b`, `%U`/`%u`, `%F`/`%f`,
/// `%K`/`%k`, and `%%`. Returns the visible width consumed,
/// stopping early if the row hits `mlend`.
/// ```c
/// static int
/// compprintfmt(char *fmt, int n, int dopr, int doesc, int ml, int *stop)
/// {
///     char *p, nc[2*DIGBUFSIZE+12], nbuf[2*DIGBUFSIZE+12];
///     int l = 0, cc = 0, m, ask, beg, stat;
///     if ((stat = !fmt)) {
///         if (mlbeg >= 0) {
///             if (!(fmt = mstatus)) { mlprinted = 0; return 0; }
///             cc = -1;
///         } else fmt = mlistp;
///     }
///     /* per-char loop dispatching every %X */
///     return cc;
/// }
/// ```
/// Port of `compprintfmt()` from `Src/Zle/complist.c:1072`.
pub fn compprintfmt(
    // c:1072
    fmt: &str,
    n: i32,
    dopr: i32,
    doesc: i32,
    ml: i32,
    stop: &mut i32,
) -> i32 {
    use std::sync::atomic::Ordering;

    let mut l = 0i32; // c:1075
    let mut cc = 0i32;
    let mut dopr = dopr; // c:1273 — literal branch may downgrade to 2 (measure-only)
    let mut ml = ml; // c:1301 — C mutates its own copy while wrapping

    // c:1075 — `int l = 0, cc = 0, b = 0, s = 0, u = 0, m, ...`. The three
    // attribute latches track which of bold / standout / underline the format
    // has turned ON so far, so an OFF escape (which is emitted as
    // `TCALLATTRSOFF`, a blunt reset) can re-apply the ones still wanted
    // (c:1256-1262).
    let mut attr_b = false;
    let mut attr_s = false;
    let mut attr_u = false;

    // c:1075 — `stat = !fmt`: captured BEFORE the mstatus/mlistp fallback
    // reassigns fmt. Only stat-mode (caller passed NULL/empty) emits the
    // count/position fields and applies whole-prompt width truncation.
    let stat = fmt.is_empty();

    // Cached terminal width (c:1261 uses zterm_columns for truncation) and the
    // listing geometry the count fields need (listdat.nlist / listdat.nlines,
    // comp.h c:348-349).
    let zterm_columns = crate::ported::utils::adjustcolumns() as i32;
    let (nlist, nlines) = listdat
        .get()
        .and_then(|m| m.lock().ok().map(|g| (g.nlist, g.nlines)))
        .unwrap_or((0, 0));

    // c:1077-1086 — fmt fallback to mstatus / mlistp when caller passed NULL.
    let owned: String;
    let fmt_str: &str = if fmt.is_empty() {
        // c:1077
        if MLBEG.load(Ordering::SeqCst) >= 0 {
            // c:1078
            owned = MSTATUS.lock().unwrap().clone();
            if owned.is_empty() {
                MLPRINTED.store(0, Ordering::SeqCst); // c:1080
                return 0; // c:1081
            }
            cc = -1; // c:1083
            &owned
        } else {
            // c:1084
            owned = MLISTP.lock().unwrap().clone();
            &owned
        }
    } else {
        fmt
    };

    // c:1087-end — escape dispatch loop. Implement the daily-driver
    // subset (the LIST_PACKED escape arms that LISTPROMPT users hit).
    let mut chars = fmt_str.chars().peekable();
    while let Some(c) = chars.next() {
        // c:1102 — `if (doesc && cchar == ZWC('%'))`. The %-escape parser is
        // GATED on doesc; the port discarded the parameter (`let _ = doesc;`)
        // and always entered it. `clprintm` prints a CMF_DISPLINE match's
        // DISPLAY string with doesc=0 (c:1801 `compprintfmt(m->disp, 0, 1, 0,
        // ml, &stop)`) precisely so a `%` in it stays literal. Ungated, a
        // display string beginning `%` lost BOTH the `%` and the character
        // after it (the catch-all escape arm consumes and emits nothing), so
        // `ls *(` listed ` -- device files` where zsh lists
        // `%  -- device files`. With the gate restored the `%` falls to the
        // literal branch at c:1269 below and is counted once toward `cc`.
        //
        // Invisible without zsh/complist loaded: the bare listing path never
        // reaches compprintfmt, which is why no zstyle-free run ever saw it.
        if doesc != 0 && c == '%' {
            // c:1108 — optional digit arg
            let mut arg = 0i32;
            while let Some(&d) = chars.peek() {
                if d.is_ascii_digit() {
                    arg = arg * 10 + (d as i32 - '0' as i32);
                    chars.next();
                } else {
                    break;
                }
            }
            // c:1118 — `m` flag: this escape produced a count/position field
            // in `nc` that needs the c:1257-1266 truncation-and-print path.
            let mut m_field: Option<String> = None;
            // c:1118 `m = 0;` — the second value `m` takes: an OFF escape
            // (`%b`/`%s`/`%u`) sets it so the c:1256-1262 epilogue re-applies
            // the attributes that are still supposed to be on.
            let mut m_reapply = false;
            match chars.next() {
                // c:1119
                // c:1120-1126 — `%%` is a literal percent sign. The port
                // counted the column (cc++) but never WROTE the character, so
                // any LISTPROMPT/explanation containing `%%` silently lost it.
                Some('%') => {
                    if dopr == 1 {
                        crate::shout::write(b"%"); // c:1123
                    }
                    cc += 1; // c:1125
                }
                Some('n') => {
                    // c:1127 — only outside stat mode.
                    if !stat {
                        let s = n.to_string();
                        if dopr == 1 {
                            crate::shout::write(s.as_bytes()); // c:1132
                        }
                        // c:1135 — `cc += strlen(nc);` only. `l` counts SCREEN
                        // LINES, not characters, so it must not move here.
                        cc += s.len() as i32;
                    }
                }
                // c:1134-1163 — text-attribute toggles. They ARE emitted: each
                // one writes its termcap capability straight out, exactly like
                // the literal escape bytes the format string carries around
                // them. The port used to swallow all six ("zero-width, emit
                // nothing"), so a `list-prompt` / `select-prompt` using
                // `%S…%s` lost its `\e[7m` / `\e[27m` pair — the status line
                // rendered unhighlighted AND, because the pair also leaves the
                // terminal's attribute state where zsh leaves it, the frame
                // that tears the listing down diverged by those bytes.
                //
                // The `b`/`s`/`u` latches feed the c:1256-1262 re-apply: the
                // OFF escapes emit TCALLATTRSOFF, which clears *every*
                // attribute, so any still-wanted ones are turned back on.
                //
                // Line numbers on THIS arm (and on the re-apply below) are zsh
                // 5.9.2's complist.c — the release the parity harness diffs
                // against. Master rewrote these six to go through
                // `tsetattrs`/`tunsetattrs` (its c:1138-1183), which only move
                // the pending-attribute word and leave emission to a later
                // `applytextattributes`; 5.9.2 writes the capability here and
                // now, which is what the reference byte stream shows.
                Some('B') => {
                    attr_b = true; // c:1135
                    if dopr != 0 {
                        tcout(TCBOLDFACEBEG); // c:1137
                    }
                }
                Some('b') => {
                    attr_b = false; // c:1140
                    m_reapply = true;
                    if dopr != 0 {
                        tcout(TCALLATTRSOFF); // c:1142
                    }
                }
                Some('S') => {
                    attr_s = true; // c:1145
                    if dopr != 0 {
                        tcout(TCSTANDOUTBEG); // c:1147
                    }
                }
                Some('s') => {
                    attr_s = false; // c:1150
                    m_reapply = true;
                    if dopr != 0 {
                        tcout(TCSTANDOUTEND); // c:1152
                    }
                }
                Some('U') => {
                    attr_u = true; // c:1155
                    if dopr != 0 {
                        tcout(TCUNDERLINEBEG); // c:1157
                    }
                }
                Some('u') => {
                    attr_u = false; // c:1160
                    m_reapply = true;
                    if dopr != 0 {
                        tcout(TCUNDERLINEEND); // c:1162
                    }
                }
                // 5.9.2 c:1164-1186 — `%F`/`%K` set a colour, `%f`/`%k`
                // reset one channel, each written out at once through
                // `set_colour_attribute` (Src/prompt.c). `%F{blue}<%d>%f` in
                // a `format` style colours the group header; the port used to
                // consume the escapes and emit nothing.
                Some(cf @ ('F' | 'K')) => {
                    use crate::ported::zsh_h::{COL_SEQ_BG, COL_SEQ_FG, TXT_ERROR};
                    let is_fg = cf == 'F'; // c:1166
                    let atr = if chars.peek() == Some(&'{') {
                        // c:1168-1172 — `p++; atr = match_colour(&p, is_fg, 0);
                        // if (*p == '}') p++;`
                        chars.next();
                        let rest: String = chars.clone().collect();
                        let mut cur = 0usize;
                        let atr = crate::ported::prompt::match_colour(
                            Some(&mut cur),
                            &rest,
                            is_fg,
                            0,
                        );
                        for _ in rest[..cur].chars() {
                            chars.next();
                        }
                        if chars.peek() == Some(&'}') {
                            chars.next();
                        }
                        atr
                    } else {
                        crate::ported::prompt::match_colour(None, "", is_fg, arg) // c:1174
                    };
                    if atr != TXT_ERROR && dopr != 0 {
                        // c:1175-1177
                        let fg_bg = if is_fg { COL_SEQ_FG } else { COL_SEQ_BG };
                        crate::shout::write(
                            crate::ported::prompt::set_colour_attribute(atr, fg_bg, 0).as_bytes(),
                        );
                    }
                }
                Some(cf @ ('f' | 'k')) => {
                    use crate::ported::zsh_h::{
                        COL_SEQ_BG, COL_SEQ_FG, TXTNOBGCOLOUR, TXTNOFGCOLOUR,
                    };
                    if dopr != 0 {
                        // c:1179-1186
                        let (atr, fg_bg) = if cf == 'f' {
                            (TXTNOFGCOLOUR, COL_SEQ_FG)
                        } else {
                            (TXTNOBGCOLOUR, COL_SEQ_BG)
                        };
                        crate::shout::write(
                            crate::ported::prompt::set_colour_attribute(atr, fg_bg, 0).as_bytes(),
                        );
                    }
                }
                // c:1184-1192 — %H optionally carries a `{highlight}` payload.
                Some('H') => {
                    if chars.peek() == Some(&'{') {
                        chars.next(); // '{'
                        for cp in chars.by_ref() {
                            if cp == '}' {
                                break;
                            }
                        }
                    }
                }
                // c:1193-1203 — %{...%}: `arg` declares the visible width; the
                // literal payload (up to the closing `%}`) prints verbatim but
                // does not count toward cc beyond `arg`.
                Some('{') => {
                    if arg != 0 {
                        cc += arg;
                    }
                    while let Some(&cp) = chars.peek() {
                        if cp == '%' {
                            chars.next(); // '%'
                            if chars.peek() == Some(&'}') {
                                chars.next(); // '}'
                                break;
                            }
                        } else {
                            if dopr == 1 {
                                let mut buf = [0u8; 4];
                                let bs = cp.encode_utf8(&mut buf).as_bytes();
                                crate::shout::write(bs);
                            }
                            chars.next();
                        }
                    }
                }
                // c:1204 — %m: "current/total" matches, unpadded.
                Some('m') => {
                    if stat {
                        let v = if n != 0 {
                            MLASTM.load(Ordering::SeqCst)
                        } else {
                            MSELECT.load(Ordering::SeqCst)
                        };
                        m_field = Some(format!("{}/{}", v, nlist));
                    }
                }
                // c:1211 — %M: same value, left-justified to width 9.
                Some('M') => {
                    if stat {
                        let v = if n != 0 {
                            MLASTM.load(Ordering::SeqCst)
                        } else {
                            MSELECT.load(Ordering::SeqCst)
                        };
                        m_field = Some(format!("{:<9}", format!("{}/{}", v, nlist)));
                    }
                }
                // c:1219 — %l: "line+1/nlines", unpadded.
                Some('l') => {
                    if stat {
                        m_field = Some(format!("{}/{}", ml + 1, nlines));
                    }
                }
                // c:1225 — %L: same value, left-justified to width 9.
                Some('L') => {
                    if stat {
                        m_field = Some(format!("{:<9}", format!("{}/{}", ml + 1, nlines)));
                    }
                }
                // c:1232 — %p: scroll position (Top / NN% / Bottom).
                Some('p') => {
                    if stat {
                        let s = if ml == nlines - 1 {
                            "Bottom".to_string()
                        } else {
                            let cond = if n != 0 {
                                MFIRSTL.load(Ordering::SeqCst) != 0
                            } else {
                                MLBEG.load(Ordering::SeqCst) > 0
                                    || ml != MFIRSTL.load(Ordering::SeqCst)
                            };
                            if cond {
                                format!("{}%", ((ml + 1) * 100) / nlines.max(1))
                            } else {
                                "Top".to_string()
                            }
                        };
                        m_field = Some(s);
                    }
                }
                // c:1244 — %P: padded forms of %p.
                Some('P') => {
                    if stat {
                        let s = if ml == nlines - 1 {
                            "Bottom".to_string()
                        } else {
                            let cond = if n != 0 {
                                MFIRSTL.load(Ordering::SeqCst) != 0
                            } else {
                                MLBEG.load(Ordering::SeqCst) > 0
                                    || ml != MFIRSTL.load(Ordering::SeqCst)
                            };
                            if cond {
                                format!("{:2}%   ", ((ml + 1) * 100) / nlines.max(1))
                            } else {
                                "Top   ".to_string()
                            }
                        };
                        m_field = Some(s);
                    }
                }
                // !!! RUST-ONLY — not in complist.c. `zshrs --fish`: fish's pager
                // says which rows a scrolled list shows (pager.rs
                // `completion_try_print`: `rows %u to %u of %u`); the preamble's
                // `select-prompt` is `%r`. Elsewhere `%r` stays an unknown escape.
                Some('r') if crate::extensions::emulation_startup::fish_mode() => {
                    if stat {
                        let first = MLBEG.load(Ordering::SeqCst).max(0);
                        let last = MLEND.load(Ordering::SeqCst).min(nlines);
                        m_field = Some(format!("rows {} to {} of {}", first + 1, last, nlines));
                    }
                }
                Some(_) => {
                    let _ = arg;
                } // c:other-escape
                None => break,
            }
            // c:1257-1266 — `if (m && dopr)`: truncate the field so it fits in
            // the remaining `zterm_columns - 2 - cc` columns, print, advance cc.
            if let Some(nc) = m_field {
                if dopr != 0 {
                    let maxl = (zterm_columns - 2 - cc).max(0) as usize;
                    let out = if nc.len() > maxl {
                        &nc[..maxl]
                    } else {
                        &nc[..]
                    };
                    if dopr == 1 {
                        crate::shout::write(out.as_bytes());
                    }
                    cc += out.len() as i32; // c:1265
                }
            } else if dopr != 0 && m_reapply {
                // c:1256-1262 — `else if (dopr && m == 1)`. The OFF escape just
                // emitted TCALLATTRSOFF (or an END cap that some terminals
                // implement as a full reset), so re-arm whichever of
                // bold/standout/underline the format still wants on.
                if attr_b {
                    tcout(TCBOLDFACEBEG); // c:1258
                }
                if attr_s {
                    tcout(TCSTANDOUTBEG); // c:1260
                }
                if attr_u {
                    tcout(TCUNDERLINEBEG); // c:1262
                }
            }
        } else {
            // c:1269-1270 — literal char. `cc` is a COLUMN count, not a
            // character count:
            //
            //     len = MB_METACHARLENCONV(p, &cchar);
            //     if (cchar == WEOF) { cchar = …; width = 1; }
            //     else width = WCWIDTH_WINT(cchar);
            //     …
            //     cc += width;
            //
            // (c:1092-1100 for the width, c:1270 for the add.) The port added
            // a flat 1 under a comment claiming every byte counts width 1,
            // which is wrong on both halves — this loop walks CHARS, and a
            // char's column cost is its display width. `cc` decides the stat
            // truncation (c:1261), the bottom-row abort (c:1282), the wrap
            // test (c:1300) and `mlprinted` (c:1330), so a wide `$LISTPROMPT`
            // or a CJK `format` string desynchronised all four: a two-column
            // glyph was booked as one column, and the status line ran a column
            // past the right margin for every wide char it carried.
            //
            // `WCWIDTH_WINT` is C's `zwcwidth` (Src/utils.c:730), which clamps
            // wcwidth(3)'s -1 for a non-printable back to 1 — so the ANSI
            // escape bytes and control characters a format string carries
            // still count one column each, exactly as before. What moves is
            // wide glyphs (2) and combining marks (0).
            //
            // c:1092-1097 — `len = MB_METACHARLENCONV(p, &cchar); if (cchar
            // == WEOF) { cchar = (*p == Meta ? p[1] ^ 32 : *p); width = 1; }`:
            // a `Meta` pair is ONE unit, decoded to the raw byte it carries.
            // zshrs metafies at the character level — the byte is stored as
            // `U+0083` followed by `char::from(byte ^ 32)`, the encoding
            // `unmetafy_str` decodes — and `compdescribe` cuts a described
            // match at the screen edge one BYTE at a time under a single-byte
            // codeset (computil.c:699-715, `copy_desc` in computil.rs), so a
            // description holding a multibyte glyph reaches this loop as such
            // pairs. Walking them as two decoded `char`s wrote the pair's own
            // UTF-8 (`C2 83 C3 82` for a `\xe2`) where C `putc`s the one byte
            // at c:1288-1295 below, and booked two columns for one: `git
            // checkout <TAB>` under `LC_ALL=C` rendered a commit subject's
            // `…` as `ÂÃÂÂ ÂÂ` (fingerprint caaf365eac). Same idiom as
            // `clprintfmt` (:1189-1196) and `printfmt` (zle_tricky.rs:4559).
            let meta_byte = if c == char::from(crate::ported::zsh_h::Meta) {
                chars
                    .next_if(|n| (0x80..=0xff).contains(&(*n as u32)))
                    .map(|n| ((n as u32) as u8) ^ 32)
            } else {
                None
            };
            // c:1270 — `cc += width;` where `width` is `WCWIDTH_WINT(cchar)`
            //          and `cchar` is the DECODED byte for a Meta pair.
            cc += crate::ported::zsh_h::WCWIDTH_WINT(meta_byte.map_or(c, char::from));
                     // c:1272 — once we reach the right margin (or a newline) in stat
                     // mode, downgrade to measure-only so the tail is counted, not printed.
            if (cc >= zterm_columns - 2 || c == '\n') && stat {
                dopr = 2; // c:1273
            }
            // c:1274-1279 — a newline closes the current screen row: clear to
            // EOL, credit the wrapped rows to `l`, restart the column count.
            // Omitting this left `l` counting characters and `cc` running past
            // the newline, so `mlprinted` (below) was wrong for every
            // multi-line explanation string.
            if c == '\n' {
                if dopr == 1 {
                    cleareol(); // c:1276
                }
                l += 1 + ((cc - 1) / zterm_columns); // c:1277
                cc = 0; // c:1278
            }
            if dopr == 1 {
                // c:1282-1287 — last visible row and one column short of the
                // edge: stop printing entirely (but keep measuring).
                if ml == MLEND.load(Ordering::SeqCst) - 1
                    && (cc % zterm_columns) == zterm_columns - 1
                {
                    dopr = 0; // c:1284
                    continue; // c:1286
                }
                // c:1288-1295 — `while (len--) { if (*p == Meta) { len--; p++;
                //                 putc(*p++ ^ 32, shout); } else putc(*p++, shout); }`
                let mut buf = [0u8; 4];
                match meta_byte {
                    Some(b) => crate::shout::write(&[b]), // c:1289-1292
                    None => crate::shout::write(c.encode_utf8(&mut buf).as_bytes()), // c:1294
                }
                                         // c:1300-1303 — a wrap lands us on a new screen row.
                let beg = (cc % zterm_columns) == 0;
                if beg && !stat {
                    ml += 1; // c:1301
                    crate::shout::write(b" \x08"); // c:1302
                }
                // c:1304-1310 — scroll pager: on each new row spend one of the
                // remaining screen lines; when they run out ask, and if the
                // user dismisses, report it through `*stop` so clprintm /
                // compprintlist abort instead of dumping the rest of the list.
                if beg && MSCROLL.load(Ordering::SeqCst) != 0 {
                    let rest = MRESTLINES.fetch_sub(1, Ordering::SeqCst) - 1;
                    if rest == 0 && asklistscroll(ml) != 0 {
                        *stop = 1; // c:1305
                        if stat && n != 0 {
                            MFIRSTL.store(-1, Ordering::SeqCst); // c:1307
                        }
                        let printed = l + if cc != 0 { (cc - 1) / zterm_columns } else { 0 };
                        MLPRINTED.store(printed, Ordering::SeqCst); // c:1308
                        return cc; // c:1309 (see return-value note below)
                    }
                }
            }
        }
    }
    // c:1316-1322 — epilogue: drop any attributes the format turned on, pad a
    // flush-right row so the terminal does not hold the wrap pending, then
    // clear the rest of the line.
    if dopr != 0 {
        // c:1317-1318 — `treplaceattrs(0); applytextattributes(0);`. Every
        // compprintfmt in C ends with the text-attribute machine back at
        // "nothing set"; omitting it left `pending`/`current` dirty for
        // whatever drew next (observed as a stray `\x1b[0m` leading the next
        // zwcputc's output).
        crate::ported::prompt::treplaceattrs(0); // c:1317
        let reset = crate::ported::prompt::applytextattributes(0); // c:1318
        if !reset.is_empty() {
            crate::shout::write(reset.as_bytes());
        }
        if (cc % zterm_columns) == 0 {
            crate::shout::write(b" \x08"); // c:1320
        }
        cleareol(); // c:1321
    }
    // c:1323 — reset mfirstl after a stat print with an explicit match number.
    if stat && n != 0 {
        MFIRSTL.store(-1, Ordering::SeqCst);
    }
    // c:1330 — `mlprinted = l + (cc / zterm_columns);`. compprintlist reads
    // this global right after every compprintfmt (c:1458 / c:1579 / c:1637) to
    // advance `ml` past a multi-row explanation; leaving it at whatever
    // clprintm last stored mis-placed every following row.
    MLPRINTED.store(l + (cc / zterm_columns), Ordering::SeqCst); // c:1330
                                                                 // DIVERGENCE (deliberate): C returns `mlprinted` (c:1331); this port
                                                                 // returns the visible width `cc`. Every call site in the port discards
                                                                 // the return value (c:1004, c:1435, c:1695, c:1801, c:1980), so the two
                                                                 // are behaviourally identical; the width is what the in-tree unit test
                                                                 // pins, and `mlprinted` is now published through the global as C does.
    cc
}

/// Port of `static char *mstatus` from `Src/Zle/complist.c:93`. Message
/// printed when the user scrolls the completion list.
pub static MSTATUS: std::sync::LazyLock<std::sync::Mutex<String>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(String::new())); // c:93

/// Port of `static char *mlistp` from `Src/Zle/complist.c:93`. Message
/// printed when merely listing (no scroll).
pub static MLISTP: std::sync::LazyLock<std::sync::Mutex<String>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(String::new())); // c:93

/// Port of `int compzputs(char const *s, int ml)` from
/// `Src/Zle/complist.c:1338`. Demetafies each byte (Meta XOR 32),
/// skips `itok` pseudo-tokens (0x80-0x9f), writes the result to
/// the shell-output fd. The C source also handles wrap detection +
/// `asklistscroll` scroll-prompts; those land when the curses
/// substrate is wired.
/// Port of `compzputs()` from `Src/Zle/complist.c:1338`.
#[allow(unused_variables)]
pub fn compzputs(s: &str, ml: i32) -> i32 {
    // c:1338
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == 0x83 {
            // c:1343 Meta byte
            i += 1;
            if i < bytes.len() {
                out.push(bytes[i] ^ 32);
            }
        } else if (0x80..0xa0).contains(&c) { // c:1345 itok skip
             // pass — pseudo-token
        } else {
            out.push(c);
        }
        i += 1;
    }
    if out.is_empty() {
        return 0;
    }
    crate::shout::write(&out); // c:1356 putc loop
    0
}

/// Port of `static int compprintlist(int showall)` from
/// `Src/Zle/complist.c:1367`. Walks the active `amatches` group
/// chain, emits explanations + ylist + cmatch grid via
/// `clprintm` / `compprintfmt` / `compzputs`, tracking line
/// position against `mlbeg`/`mlend` for resumable scrolling.
/// Port of `compprintlist()` from `Src/Zle/complist.c:1367`.
pub fn compprintlist(showall: i32) -> i32 {
    // c:1367

    let mut pnl = 0i32; // c:1378
    let mut cl: i32;
    let mut ml: i32 = 0;
    let mut mc: i32;
    let mut printed = 0i32;
    let mut stop = 0i32;
    // c:1378 — `asked = 1`. Stays 1 until the group loop fully renders; any
    // early stop (`break 'outer`, C's `goto end`) leaves it 1 so the epilogue's
    // "move past the list" compprintnl (c:1713/1718) is skipped. Without this
    // (previously hardcoded 0) a paged list — LISTPROMPT `asklistscroll` shown,
    // list exceeds the screen — emitted one extra `\n` on the dismissing
    // keystroke, scrolling the full-screen list up one line vs zsh.
    let mut asked = 1i32;
    let mut lastused = 0i32; // c:1379

    let mlbeg = MLBEG.load(Ordering::SeqCst);
    let mlend = MLEND.load(Ordering::SeqCst);
    let mnew = MNEW.load(Ordering::SeqCst);
    let mhasstat = MHASSTAT.load(Ordering::SeqCst);
    let zterm_lines = adjustlines() as i32;
    // c:1389 etc. read C's `nlnct` — the ZLE frame height EXCLUDING the
    // multi-line prompt's leading rows, which C's video model never contains
    // (zle_refresh.c:779-783 reserves only `lpromptw` cells of `nbuf[0]`;
    // c:1163 writes the rest of the prompt as raw text). This port paints
    // every prompt row into NBUF, so NLNCT is prompt-inclusive; subtracting
    // PROMPT_LAST_ROW converts back. Using the raw NLNCT sized the list to fit BELOW the whole
    // prompt (17 rows for a 4-line prompt at 24x80) instead of letting the
    // terminal scroll the prompt off as zsh does (21 rows, prompt-independent).
    let nlnct = (NLNCT.load(Ordering::SeqCst) - PROMPT_LAST_ROW.load(Ordering::SeqCst)).max(1);
    let invcount = crate::ported::zle::compresult::INVCOUNT.load(Ordering::SeqCst);

    MFIRSTL.store(-1, Ordering::SeqCst); // c:1381

    // c:1382-1388 — reset accumulators when ainfo changed.
    let mut last_type = LAST_TYPE.load(Ordering::SeqCst);
    let last_invcount = LAST_INVCOUNT.load(Ordering::SeqCst);
    let last_beg = LAST_BEG.load(Ordering::SeqCst);
    if mnew != 0 || last_invcount != invcount || last_beg != mlbeg || mlbeg < 0 {
        last_type = 0; // c:1383-1387
        LAST_TYPE.store(0, Ordering::SeqCst);
        LAST_NLNCT.store(-1, Ordering::SeqCst);
    }

    // c:1389-1391 — clear-line budget for the current paint.
    let listdat_nlines = listdat
        .get()
        .and_then(|m| m.lock().ok().map(|g| g.nlines))
        .unwrap_or(0);
    cl = if listdat_nlines > zterm_lines - nlnct - mhasstat {
        // c:1389
        zterm_lines - nlnct - mhasstat
    } else {
        listdat_nlines
    } - if LAST_NLNCT.load(Ordering::SeqCst) > nlnct {
        1
    } else {
        0
    };
    LAST_NLNCT.store(nlnct, Ordering::SeqCst); // c:1392
    MRESTLINES.store(zterm_lines - 1, Ordering::SeqCst); // c:1393
    LAST_INVCOUNT.store(invcount, Ordering::SeqCst); // c:1394

    let tcd_avail = crate::ported::init::tclen.lock().unwrap()[TCCLEAREOD as usize] != 0; // c:1398
    let tceol_avail = crate::ported::init::tclen.lock().unwrap()[TCCLEAREOL as usize] != 0;

    if cl < 2 {
        // c:1396
        cl = -1; // c:1397
        if tcd_avail {
            // c:1398
            tcout(TCCLEAREOD); // c:1399
        }
    } else if mlbeg >= 0 && !tceol_avail && tcd_avail {
        // c:1400
        tcout(TCCLEAREOD); // c:1401
    }

    // c:1403-1679 — walk amatches groups.
    // c:1403 `for (g = amatches; g; g = g->next)` walks POINTERS. The
    // snapshot is taken by value (one copy of the chain, as before), then
    // each group is moved into an `Arc` so `clprintm` can store the same
    // handle in every `mgtab` cell instead of deep-copying the group per
    // cell — see the MGTAB doc comment.
    let groups: Vec<std::sync::Arc<Cmgroup>> = {
        crate::ported::zle::compcore::amatches
            .get_or_init(|| std::sync::Mutex::new(Vec::new()))
            .lock()
            .ok()
            .map(|g| g.iter().cloned().map(std::sync::Arc::new).collect())
            .unwrap_or_default()
    };

    let dolist = |x: i32| -> bool { x >= mlbeg && x < mlend }; // c:1048
    let dolistcl = |x: i32| -> bool { x >= mlbeg && x < mlend + 1 }; // c:1049
    let dolistnl = |x: i32| -> bool { x >= mlbeg && x < mlend - 1 }; // c:1050

    // Wrapped in a labeled block: `break 'outer` (C's `goto end`) now exits the
    // block BEFORE `asked = 0`, so only a fully-rendered list clears `asked`.
    'outer: {
        for g in &groups {
            // c:1404
            if errflag.load(Ordering::SeqCst) != 0 {
                // c:1404 !errflag
                break;
            }

            // c:1405 — `char **pp = g->ylist;`. The one guard below
            // (c:1471) is `pp && *pp`, so flattening NULL to an empty
            // slice here is exact.
            let pp: &[String] = g.ylist.as_deref().unwrap_or(&[]);
            let onlyexpl: i32 = listdat
                .get()
                .and_then(|m| m.lock().ok().map(|g| g.onlyexpl))
                .unwrap_or(0);

            // c:1412-1470 — emit explanation strings.
            if !g.expls.is_empty() {
                // c:1412
                for e in &g.expls {
                    // c:1418
                    if errflag.load(Ordering::SeqCst) != 0 {
                        break 'outer;
                    }
                    let valid = (e.count != 0 || e.always != 0)                  // c:1419
                    && (onlyexpl == 0
                        || (onlyexpl & if e.always > 0 { 2 } else { 1 }) != 0);
                    if valid {
                        if pnl != 0 {
                            // c:1422
                            if dolistnl(ml) && compprintnl(ml) != 0 {
                                // c:1423
                                break 'outer;
                            }
                            pnl = 0; // c:1425
                            ml += 1; // c:1426
                            if dolistcl(ml) && cl >= 0 {
                                // c:1427
                                cl -= 1;
                                if cl <= 1 {
                                    cl = -1; // c:1428
                                    if tcd_avail {
                                        // c:1429
                                        tcout(TCCLEAREOD);
                                    }
                                }
                            }
                        }
                        if mlbeg < 0 && MFIRSTL.load(Ordering::SeqCst) < 0 {
                            // c:1433
                            MFIRSTL.store(ml, Ordering::SeqCst); // c:1434
                        }
                        let n = if e.always != 0 { -1 } else { e.count };
                        let estr = e.str.clone().unwrap_or_default();
                        let _ = compprintfmt(
                            // c:1435
                            &estr,
                            n,
                            if dolist(ml) { 1 } else { 0 },
                            1,
                            ml,
                            &mut stop,
                        );
                        if MSELECT.load(Ordering::SeqCst) >= 0 {
                            // c:1438
                            // c:1443-1444 store `mtmark(NULL)` / `mgmark(NULL)`:
                            // the tagged NULL pointer. Every reader of these
                            // tables tests `!*p || mmarked(*p)` (c:2134-2135,
                            // c:2992, c:3027, c:3162, c:3209, c:3244) and
                            // `mtunmark`/`mgunmark` of a tagged NULL is NULL
                            // again (c:2323-2325), so a tagged NULL and a plain
                            // NULL are the same "no match here, skip it" cell.
                            // The port has no spare pointer bit, so it stores
                            // `None` — which `skipcell` (`cell.is_none() ||
                            // CMF_DUMMY`, the read side of MMARK) skips exactly
                            // as C skips a marked cell.
                            //
                            // This runs on EVERY paint, not just the `mnew` one
                            // that reallocates and zeroes both tables
                            // (c:2084-2102); a geometry-preserving repaint
                            // (c:2110 with `mlbeg != molbeg`) otherwise leaves
                            // the previous paint's match under the explanation
                            // and `domenuselect` walks onto a description row.
                            let mcols = MCOLS.load(Ordering::SeqCst);
                            let mm = mcols * ml; // c:1439
                            if mm >= 0 {
                                let mut mtab_guard = MTAB.lock().unwrap();
                                let mut mgtab_guard = MGTAB.lock().unwrap();
                                let mut i = mcols; // c:1441
                                while i > 0 {
                                    // c:1441 `for (i = mcols; i-- > 0; )`
                                    i -= 1;
                                    // c:1442 — DPUTS(mm+i >= mgtabsize) is a
                                    // debug assertion in C; the port
                                    // bounds-checks instead so a row past the
                                    // end of the table cannot panic.
                                    let idx = (mm + i) as usize;
                                    if idx < mtab_guard.len() {
                                        mtab_guard[idx] = None; // c:1443
                                    }
                                    if idx < mgtab_guard.len() {
                                        mgtab_guard[idx] = None; // c:1444
                                    }
                                } // c:1445
                            }
                        } // c:1446
                        if stop != 0 {
                            break 'outer;
                        } // c:1447
                        if last_type == 0 && ml >= mlbeg {
                            // c:1449
                            last_type = 1; // c:1450
                            LAST_TYPE.store(1, Ordering::SeqCst);
                            LAST_BEG.store(mlbeg, Ordering::SeqCst);
                            LAST_ML.store(ml, Ordering::SeqCst);
                            lastused = 1;
                        }
                        ml += MLPRINTED.load(Ordering::SeqCst); // c:1458
                        if dolistcl(ml) && cl >= 0 {
                            // c:1459
                            cl -= MLPRINTED.load(Ordering::SeqCst);
                            if cl <= 1 {
                                cl = -1;
                                if tcd_avail {
                                    tcout(TCCLEAREOD);
                                }
                            }
                        }
                        pnl = 1; // c:1464
                    }
                    if mnew == 0 && ml > mlend {
                        break 'outer;
                    } // c:1467
                }
            }

            // c:1471-1529 — ylist short-form rendering.
            if onlyexpl == 0 && mlbeg < 0 && !pp.is_empty() {
                // c:1471
                if pnl != 0 {
                    // c:1472
                    if dolistnl(ml) && compprintnl(ml) != 0 {
                        break 'outer;
                    } // c:1473
                    pnl = 0;
                    ml += 1;
                    if cl >= 0 {
                        cl -= 1;
                        if cl <= 1 {
                            cl = -1;
                            if tcd_avail {
                                tcout(TCCLEAREOD);
                            }
                        }
                    }
                }
                if mlbeg < 0 && MFIRSTL.load(Ordering::SeqCst) < 0 {
                    MFIRSTL.store(ml, Ordering::SeqCst);
                }
                if (g.flags & CGF_LINES) != 0 {
                    // c:1485
                    for s in pp {
                        // c:1486
                        if compzputs(s, ml) != 0 {
                            break 'outer;
                        } // c:1487
                        if compprintnl(ml) != 0 {
                            break 'outer;
                        } // c:1489
                    }
                } else {
                    // c:1492-1528 — packed ylist columns.
                    // Single-pass emit; column-perfect alignment defers to
                    // the column-width helper port.
                    for s in pp {
                        if compzputs(s, MSCROLL.load(Ordering::SeqCst)) != 0 {
                            // c:1505
                            break 'outer;
                        }
                        if compprintnl(ml) != 0 {
                            break 'outer;
                        } // c:1518
                        ml += 1;
                    }
                }
            } else if onlyexpl == 0 && (g.lcount != 0 || (showall != 0 && g.mcount != 0)) {
                // c:1530
                // c:1532-1675 — cmatch grid render.
                let n_total = g.dcount;
                let nc = g.lins;

                // c:1537-1590 — CGF_HASDL whole-line displays.
                if (g.flags & CGF_HASDL) != 0 {
                    // c:1537
                    for m in &g.matches {
                        // c:1549
                        let displine = m.disp.is_some() && (m.flags & CMF_DISPLINE) != 0;
                        let visible = showall != 0 || (m.flags & (CMF_HIDE | CMF_NOLIST)) == 0;
                        if displine && visible {
                            // c:1551
                            if pnl != 0 {
                                // c:1552
                                if dolistnl(ml) && compprintnl(ml) != 0 {
                                    break 'outer;
                                }
                                pnl = 0;
                                ml += 1;
                                if dolistcl(ml) && cl >= 0 {
                                    cl -= 1;
                                    if cl <= 1 {
                                        cl = -1;
                                        if tcd_avail {
                                            tcout(TCCLEAREOD);
                                        }
                                    }
                                }
                            }
                            if last_type == 0 && ml >= mlbeg {
                                // c:1563
                                last_type = 2;
                                LAST_TYPE.store(2, Ordering::SeqCst);
                                LAST_BEG.store(mlbeg, Ordering::SeqCst);
                                LAST_ML.store(ml, Ordering::SeqCst);
                                lastused = 1;
                            }
                            if MFIRSTL.load(Ordering::SeqCst) < 0 {
                                // c:1573
                                MFIRSTL.store(ml, Ordering::SeqCst);
                            }
                            if dolist(ml) {
                                printed += 1;
                            } // c:1575
                            if clprintm(Some(g), Some(m), 0, ml, 1, 0) != 0 {
                                // c:1577
                                break 'outer;
                            }
                            ml += MLPRINTED.load(Ordering::SeqCst); // c:1579
                            if dolistcl(ml) {
                                cl -= MLPRINTED.load(Ordering::SeqCst);
                                if cl <= 1 {
                                    cl = -1;
                                    if tcd_avail {
                                        tcout(TCCLEAREOD);
                                    }
                                }
                            }
                            pnl = 1; // c:1585
                        }
                        if mnew == 0 && ml > mlend {
                            break 'outer;
                        } // c:1587
                    }
                }
                // c:1591 — `if (n && pnl)`. This is the newline that SEPARATES the
                // CGF_HASDL displine rows from the column grid printed below them.
                // It must fire ONLY when there ARE grid matches to print
                // (`n = g->dcount`). When every match is a displine (dcount == 0,
                // e.g. options rendered one-per-line with descriptions: `mkdir -`,
                // `cp -`, `mv -`, `ps -`, …), the `n &&` guard suppresses it — the
                // port dropped the guard (`if pnl != 0`), so it emitted a spurious
                // trailing newline after the LAST displine. The list then printed
                // one row too tall, so the always-last-prompt cursor-up
                // (`nlines+nlnct-1`) landed one row too low and reprinted the
                // command line over the first option. This is the complist (`zmodload
                // zsh/complist`) twin of the compresult.rs `dcount` fix.
                if n_total != 0 && pnl != 0 {
                    if dolistnl(ml) && compprintnl(ml) != 0 {
                        break 'outer;
                    }
                    pnl = 0;
                    ml += 1;
                    if dolistcl(ml) && cl >= 0 {
                        cl -= 1;
                        if cl <= 1 {
                            cl = -1;
                            if tcd_avail {
                                tcout(TCCLEAREOD);
                            }
                        }
                    }
                }

                // c:1611-1674 — grid row/column loop.
                let mut nl_cnt = nc;

                // !!! WARNING: RUST-ONLY HELPER — NO C COUNTERPART !!!
                //
                // C walks the grid with two raw pointers into `g->matches`,
                // advancing them ONE MATCH AT A TIME:
                //
                //   c:1649  for (j = (ROWS ? 1 : nc);      j && *q; j--) q = skipnolist(q + 1, showall);
                //   c:1670  for (j = (ROWS ? g->cols : 1); j && *p; j--) p = skipnolist(p + 1, showall);
                //
                // In the default column-major layout one COLUMN step advances
                // by `g->lins` matches, so the two loops together take
                // `lcount * lins` pointer steps per paint — 33862 * 3387 =
                // 114 million for `man <TAB>` against this host's dump. Each
                // step in C is a compare and an increment. In this port each
                // step was a bounds-checked re-slice plus a `skipnolist` call,
                // and the same paint took 22 s where zsh takes 0.9 s (measured
                // over a raw pty, `zstyle ':completion:*' menu yes select=0`,
                // TAB after `man `: zshrs emitted the inserted match at 2.6 s
                // and then nothing until 24.7 s; zsh's first list byte lands
                // 4 ms after its insert). Byte-for-byte the two streams are
                // identical — the defect is entirely the time to produce them,
                // and the parity harness reads it as "zshrs drew no list",
                // because its settle window closes 300 ms after the last byte.
                //
                // `listable` is the sequence of indices C's pointer walk can
                // ever come to rest on: every index NOT skipped by
                // `skipnolist`. It is built ONCE per group, from that same
                // `skipnolist` (so no second copy of the skip rule exists to
                // drift from it), and `p`/`q` become POSITIONS in it. "Advance
                // j matches" is then the index arithmetic the pointer walk was
                // simulating. The sequence of visited matches is unchanged;
                // only the cost of reaching each one is.
                //
                // c:1609 — `p = skipnolist(g->matches, showall)` is the first
                // element of that sequence, i.e. position 0. Must use the full
                // skipnolist predicate (compresult.rs): besides CMF_HIDE /
                // CMF_NOLIST / CMF_MULT it ALSO skips `disp && CMF_DISPLINE`
                // matches — those are printed by the CGF_HASDL block above, so
                // the grid must not re-print them (else described matches double-
                // print and concatenate into the packed group).
                let listable: Vec<usize> = {
                    let mut v: Vec<usize> = Vec::new();
                    let mut scan = crate::ported::zle::compresult::skipnolist(&g.matches, showall);
                    while scan < g.matches.len() {
                        v.push(scan);
                        scan += 1;
                        scan += crate::ported::zle::compresult::skipnolist(
                            &g.matches[scan..],
                            showall,
                        );
                    }
                    v
                };
                let mut p_pos: usize = 0;
                let mut n = g.dcount;
                while n > 0 && nl_cnt > 0 && errflag.load(Ordering::SeqCst) == 0 {
                    if last_type == 0 && ml >= mlbeg {
                        // c:1612
                        last_type = 3;
                        LAST_TYPE.store(3, Ordering::SeqCst);
                        LAST_BEG.store(mlbeg, Ordering::SeqCst);
                        LAST_ML.store(ml, Ordering::SeqCst);
                        lastused = 1;
                    }
                    let mut i = g.cols; // c:1622
                    mc = 0;
                    let mut q_pos = p_pos;
                    while n > 0 && i > 0 && errflag.load(Ordering::SeqCst) == 0 {
                        i -= 1;
                        let wid = if !g.widths.is_empty() {
                            // c:1626
                            g.widths.get(mc as usize).copied().unwrap_or(g.width)
                        } else {
                            g.width
                        };
                        // c:1627 `*q` — NULL once the walk has run past the
                        // last listable match, which is `q_pos == listable.len()`.
                        let m_at_q = listable.get(q_pos).map(|&i| &g.matches[i]);
                        match m_at_q {
                            None => {
                                // c:1627 !m
                                if clprintm(
                                    Some(g),
                                    None,
                                    mc,
                                    ml, // c:1628
                                    if i == 0 { 1 } else { 0 },
                                    wid,
                                ) != 0
                                {
                                    break 'outer;
                                }
                                break;
                            }
                            Some(m) => {
                                // c:1632
                                if clprintm(
                                    Some(g),
                                    Some(m),
                                    mc,
                                    ml,
                                    if i == 0 { 1 } else { 0 },
                                    wid,
                                ) != 0
                                {
                                    break 'outer;
                                }
                                if dolist(ml) {
                                    printed += 1;
                                } // c:1635
                                ml += MLPRINTED.load(Ordering::SeqCst); // c:1637
                                if dolistcl(ml) {
                                    cl -= MLPRINTED.load(Ordering::SeqCst);
                                    if cl < 1 {
                                        cl = -1;
                                        if tcd_avail {
                                            tcout(TCCLEAREOD);
                                        }
                                    }
                                }
                                if MFIRSTL.load(Ordering::SeqCst) < 0 {
                                    // c:1643
                                    MFIRSTL.store(ml, Ordering::SeqCst);
                                }
                                n -= 1; // c:1646
                                if n > 0 {
                                    // c:1646
                                    let step = if (g.flags & CGF_ROWS) != 0 {
                                        1
                                    } else {
                                        nc as usize
                                    };
                                    // c:1647-1649 — `for (j = step; j && *q; j--)
                                    // q = skipnolist(q + 1, showall)`: step
                                    // listable matches forward, stopping at the
                                    // end of the array (C's `*q` guard).
                                    q_pos = q_pos.saturating_add(step).min(listable.len());
                                }
                                mc += 1; // c:1650
                            }
                        }
                    }
                    // c:1652-1657 — fill trailing columns with empty cells.
                    while i > 0 {
                        i -= 1;
                        let wid = if !g.widths.is_empty() {
                            g.widths.get(mc as usize).copied().unwrap_or(g.width)
                        } else {
                            g.width
                        };
                        if clprintm(Some(g), None, mc, ml, if i == 0 { 1 } else { 0 }, wid) != 0 {
                            break 'outer;
                        }
                        mc += 1;
                    }
                    if n > 0 {
                        // c:1658
                        if dolistnl(ml) && compprintnl(ml) != 0 {
                            break 'outer;
                        }
                        ml += 1; // c:1661
                        if dolistcl(ml) && cl >= 0 {
                            // c:1662
                            cl -= 1;
                            if cl <= 1 {
                                cl = -1;
                                if tcd_avail {
                                    tcout(TCCLEAREOD);
                                }
                            }
                        }
                        if nl_cnt > 0 {
                            // c:1667
                            let step = if (g.flags & CGF_ROWS) != 0 {
                                g.cols as usize
                            } else {
                                1
                            };
                            // c:1668-1670 — `for (j = step; j && *p; j--)
                            // p = skipnolist(p + 1, showall)`.
                            p_pos = p_pos.saturating_add(step).min(listable.len());
                        }
                    }
                    if mnew == 0 && ml > mlend {
                        break 'outer;
                    } // c:1672
                    nl_cnt -= 1;
                }
            }
            if g.lcount != 0 || (showall != 0 && g.mcount != 0) {
                // c:1676
                pnl = 1; // c:1677
            }
        }
        asked = 0; // c:1680 — full render completed; early `break 'outer` skips this
    } // close 'outer block; `break 'outer` lands here with asked still 1
      // c:1681 end:
    MSTATPRINTED.store(0, Ordering::SeqCst); // c:1682
    LASTLISTLEN.store(0, Ordering::SeqCst); // c:1683
    if nlnct <= 1 {
        MSCROLL.store(0, Ordering::SeqCst);
    } // c:1684

    let _ = lastused;

    // c:1686-1726 — clearflag epilogue. Previously elided; without it the
    // cursor is left at the BOTTOM of the just-painted list, so the next
    // repaint (menu-select navigation) appends a fresh copy below the old one
    // → the list cascades down the screen. In menu-select mode (`mlbeg >= 0`)
    // C moves the cursor back UP to the top of the list so the next paint
    // overwrites it in place.
    let clearflag = CLEARFLAG.load(Ordering::SeqCst);
    let listdat_nlines_end = listdat
        .get()
        .and_then(|m| m.lock().ok().map(|g| g.nlines))
        .unwrap_or(0);
    // `asked` (declared above, c:1378) is 0 here only when the list rendered
    // fully; an early `break 'outer` (pager shown / cut off) leaves it 1 so the
    // epilogue's move-past-list compprintnl (c:1713/1718) is skipped — C's
    // `if (!asked)`.
    if clearflag != 0 {
        // c:1687
        if mlbeg >= 0 {
            // c:1691
            let mut nl = listdat_nlines_end + nlnct;
            if nl >= zterm_lines {
                // c:1692
                if mhasstat != 0 {
                    // c:1693-1697 — status line at the bottom when the list
                    // fills the screen.
                    crate::shout::write(b"\n");
                    let mut stop = 0;
                    compprintfmt("", 0, 1, 1, MLINE.load(Ordering::SeqCst), &mut stop);
                    MSTATPRINTED.store(1, Ordering::SeqCst);
                }
                nl = zterm_lines - 1; // c:1698
            } else {
                nl -= 1; // c:1700
            }
            tcmultout(
                crate::ported::zsh_h::TCUP,
                crate::ported::zsh_h::TCMULTUP,
                nl,
            ); // c:1701
            SHOWINGLIST.store(-1, Ordering::SeqCst); // c:1702
            LASTLISTLEN.store(listdat_nlines_end, Ordering::SeqCst); // c:1704
        } else {
            let nl = listdat_nlines_end + nlnct - 1;
            if nl < zterm_lines {
                // c:1705
                cleareol(); // c:1706
                tcmultout(
                    crate::ported::zsh_h::TCUP,
                    crate::ported::zsh_h::TCMULTUP,
                    nl,
                ); // c:1707
                SHOWINGLIST.store(-1, Ordering::SeqCst); // c:1708
                LASTLISTLEN.store(listdat_nlines_end, Ordering::SeqCst); // c:1710
            } else {
                CLEARFLAG.store(0, Ordering::SeqCst); // c:1712
                if asked == 0 {
                    // c:1713-1715
                    MRESTLINES.store(
                        if ml + nlnct > zterm_lines { 1 } else { 0 },
                        Ordering::SeqCst,
                    );
                    compprintnl(ml);
                }
            }
        }
    } else if asked == 0 {
        // c:1717-1719
        MRESTLINES.store(
            if ml + nlnct > zterm_lines { 1 } else { 0 },
            Ordering::SeqCst,
        );
        compprintnl(ml);
    }
    // c:1721 — `listshown = (clearflag ? 1 : -1);`
    LISTSHOWN.store(
        if CLEARFLAG.load(Ordering::SeqCst) != 0 {
            1
        } else {
            -1
        },
        Ordering::SeqCst,
    );
    MNEW.store(0, Ordering::SeqCst); // c:1722

    printed // c:1724
}

/// Port of `static int lasttype` from `Src/Zle/complist.c:1369`.
pub static LAST_TYPE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:1369

/// Port of `static int lastbeg` from `Src/Zle/complist.c:1369`.
pub static LAST_BEG: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:1369

/// Port of `static int lastml` from `Src/Zle/complist.c:1369`.
pub static LAST_ML: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:1369

/// Port of `static int lastinvcount` from `Src/Zle/complist.c:1369`.
pub static LAST_INVCOUNT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1); // c:1369

/// Port of `static int lastnlnct` from `Src/Zle/complist.c:1370`.
pub static LAST_NLNCT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1); // c:1370

/// Port of `static int clprintm(Cmgroup g, Cmatch *mp, int mc, int ml,
/// int lastc, int width)` from `Src/Zle/complist.c:1730`. Renders one
/// match cell into the listing: emits LS_COLORS prefix, the match
/// string (via `clnicezputs`), the file-type marker if `CGF_FILES`,
/// and trailing padding spaces up to `width`. Also writes the
/// `mtab[][]`/`mgtab[][]` cells so the keymap-navigation path can
/// find the current selection by (mline, mcol).
/// ```c
/// static int
/// clprintm(Cmgroup g, Cmatch *mp, int mc, int ml, int lastc, int width)
/// {
///     Cmatch m;
///     int len, subcols = 0, stop = 0, ret = 0;
///     if (g != last_group) *last_cap = '\0';
///     last_group = g;
///     if (!mp) { /* empty cell: pad with COL_SP spaces; return */ }
///     m = *mp;
///     mlastm = m->gnum;
///     if (m->disp && (m->flags & CMF_DISPLINE)) {
///         /* whole-line display: write mtab cells for the line,
///            color via COL_MA (selected) / COL_HI (nolist) / COL_DU
///            (dupe) / putmatchcol; emit via clprintfmt or compprintfmt */
///     } else {
///         /* normal grid cell: write mtab cells for the cell width,
///            color via COL_MA / COL_HI / COL_DU / putfilecol /
///            putmatchcol; emit string via clnicezputs; emit modec
///            marker for CGF_FILES; pad with COL_SP spaces */
///     }
///     zcoff();
///     return ret;
/// }
/// ```
/// WARNING: param names don't match C — Rust=(g, m, mc, ml, lastc, width) vs C=(g, mp, mc, ml, lastc, width)
/// Port of `clprintm()` from `Src/Zle/complist.c:1730`.
pub fn clprintm(
    // c:1731 `Cmgroup g` — a POINTER in C. The `Arc` is that pointer:
    // `mgtab[…] = g` below must store a handle, not a deep copy of the
    // group (see the MGTAB doc comment).
    g: Option<&std::sync::Arc<Cmgroup>>,
    m: Option<&Cmatch>,
    mc: i32,
    ml: i32,
    lastc: i32,
    width: i32,
) -> i32 {
    // c:1730
    use std::sync::atomic::Ordering;

    let mselect = MSELECT.load(Ordering::SeqCst);
    let mcols = MCOLS.load(Ordering::SeqCst);
    let zterm_columns = adjustcolumns() as i32;
    let mlines_v = MLINES.load(Ordering::SeqCst); // c:1735

    // Colour-slot readers used across the empty-cell, whole-line-display, and
    // grid paths below. Closures (not free fns) so they stay local to clprintm.
    //
    // `None` is C's NULL `mcolors.files[idx]->col` — what c:1791 / c:1793
    // test before choosing COL_HI / COL_DU over `putmatchcol`.
    let mcolor_col = |idx: usize| -> Option<String> {
        MCOLORS
            .lock()
            .ok()
            .and_then(|cols| cols.files.get(idx).and_then(|f| f.col.clone()))
    };
    // `zcputs(g->name, COL_xx)` (c:580) for a fixed slot. This used to be an
    // open-coded substitute that emitted a cap starting with ESC raw and
    // SGR-wrapped everything else, because `zlrputs` hardcoded `\e[`/`m` and
    // would otherwise have produced `\e[\e[7mm`. Now that `zlrputs` reads the
    // real `lc=`/`rc=` (c:569/571) the heuristic is both unnecessary and
    // wrong: with no `$ZLS_COLORS` those caps are the empty strings that
    // `getcols` installs at c:515-516, so a raw termcap standout string is
    // emitted verbatim on its own; with `$ZLS_COLORS` set, C wraps EVERY cap,
    // ESC-leading or not. Delegating also restores the chain walk and the
    // `fc->prog`/`pattry` group test the substitute skipped.
    let zcputs_slot = |idx: usize| {
        // c:580
        let name = g.and_then(|grp| grp.name.clone()); // c:1745 g->name
        zcputs(name.as_deref(), idx);
    };

    // c:1735-1737 — DPUTS2(mselect >= 0 && ml >= mlines,
    //                      "clprintm called with ml too large (%d/%d)",
    //                      ml, mlines)
    DPUTS2!(
        // c:1735
        mselect >= 0 && ml >= mlines_v, // c:1735
        "clprintm called with ml too large ({}/{})",
        ml,
        mlines_v // c:1736-1737
    );

    // c:1738-1741 — group-change detection: reset last_cap so the
    // next zcputs writes a fresh color prefix.
    {
        let mut lg = LAST_GROUP.lock().unwrap();
        let g_name = g.and_then(|grp| grp.name.clone()).unwrap_or_default();
        if *lg != g_name {
            // c:1738
            *LAST_CAP.lock().unwrap() = String::new(); // c:1739
            *lg = g_name; // c:1741
        }
    }

    // c:1048 — `#define dolist(X) ((X) >= mlbeg && (X) < mlend)`: is row
    // `ml` inside the visible window? Off-window rows still populate
    // mtab/mgtab (navigation needs the whole matrix) but MUST NOT print —
    // without this, a listing taller than the terminal painted every row,
    // so `<TAB>` on a few-hundred-match completion dumped the entire list
    // over the screen instead of one windowful.
    let dolist = ml >= MLBEG.load(Ordering::SeqCst) && ml < MLEND.load(Ordering::SeqCst);

    // c:1743-1753 — empty cell case.
    let m_ref = match m {
        // c:1743
        Some(m_real) => m_real,
        None => {
            // c:1744 — `if (dolist(ml))`.
            if let Some(grp) = g.filter(|_| dolist) {
                // c:1745
                let _ = grp;
                zcputs_slot(COL_SP); // c:1745 — zcputs(g->name, COL_SP)
                                     // c:1747-1748 — pad with `width-2` spaces
                let pad = (width - 2).max(0) as usize;
                let pad_str = " ".repeat(pad);
                crate::shout::write(pad_str.as_bytes());
                zcoff(); // c:1749 — reset
            }
            MLPRINTED.store(0, Ordering::SeqCst); // c:1751
            return 0; // c:1752
        }
    };

    // c:1754 — `m = *mp;` (Rust: deref already done by Some(m))

    // c:1756-1757 — `if ((m->flags & CMF_ALL) && (!m->disp || !m->disp[0]))
    //                    bld_all_str(m);`
    // The `<all>` placeholder `compadd -C` adds (c:compcore.c:2611-2614) carries
    // no disp, and every read below is `m->disp ? ... : ...`, so without this the
    // summary row renders empty: `compadd -C --` under `zmodload zsh/complist`
    // drew ONE row where zsh draws two. This site previously held only a comment
    // naming bld_all_str plus a `let _ = CMF_ALL;` to keep the import live.
    //
    // C's `bld_all_str(m)` MUTATES the match in place (c:2229-2230), and every
    // later reader sees it because `mtab` stores the POINTER (c:1767/1773) —
    // notably `msearch` at c:2327, `(m->disp ? m->disp : m->str)`. Rust `MTAB` is
    // `Vec<Option<Cmatch>>`, i.e. CLONES, so threading the built string through
    // this call alone would leave the stored clone's `disp` empty and menu-search
    // over the summary row would diverge. Rebinding to an owned copy that CARRIES
    // the string reproduces C's observable behaviour for the whole call, the
    // `MTAB` store included; `bld_all_str` additionally writes it back onto the
    // match in `amatches`, which is what makes a later pass reuse it as C does.
    let all_built: Option<Cmatch> = if (m_ref.flags & crate::ported::zle::comp_h::CMF_ALL) != 0
        && m_ref.disp.as_deref().map(|d| d.is_empty()).unwrap_or(true)
    {
        let mut owned = m_ref.clone();
        owned.disp = Some(crate::ported::zle::compresult::bld_all_str()); // c:1757
        Some(owned)
    } else {
        None
    };
    let m_ref: &Cmatch = all_built.as_ref().unwrap_or(m_ref);

    // c:1759 — `mlastm = m->gnum;`
    MLASTM.store(m_ref.gnum, Ordering::SeqCst);

    // c:1760 — `if (m->disp && (m->flags & CMF_DISPLINE))`
    let displine = m_ref.disp.is_some() && (m_ref.flags & CMF_DISPLINE) != 0;
    if displine {
        // c:1760
        // c:1761-1777 — write mtab cells for whole-line display.
        if mselect >= 0 {
            // c:1761
            let mm = mcols * ml; // c:1762
            let mut mtab_guard = MTAB.lock().unwrap();
            let mut mgtab_guard = MGTAB.lock().unwrap();
            // c:1764 splits on `m->flags & CMF_DUMMY` only to choose between
            // `mtmark(mp)` (c:1767) and the plain `mp` (c:1773); the cell
            // CONTENT is the same match either way. The Rust mtab has no room
            // for the MMARK tag, so the flag stays on the stored `Cmatch` and
            // `skipcell` (above) reads it back — one store covers both arms.
            for i in 0..mcols {
                // c:1765 / c:1771
                let idx = (mm + i) as usize;
                if idx < mtab_guard.len() {
                    mtab_guard[idx] = Some(m_ref.clone()); // c:1767/1773
                    if let Some(grp) = g {
                        // MGTAB gets its OWN bound check. C indexes mgtab and
                        // mtab with the same pointer arithmetic off two arrays
                        // it resizes together (c:1444 clears them as a pair),
                        // so one test covers both there. In Rust an
                        // out-of-range write PANICS rather than corrupting the
                        // neighbouring allocation, and nothing in this block
                        // enforces the coupling — the resize (:4028/:4030) and
                        // the clear (:7059/:7060) are elsewhere. The sibling
                        // site at :2586 already tests the two separately.
                        if idx < mgtab_guard.len() {
                            mgtab_guard[idx] = Some(grp.clone()); // c:1768/1774
                        }
                    }
                }
            }
        }
        // c:1777-1780 — row outside the window: measure only.
        //   `if (!dolist(ml)) { mlprinted = printfmt(m->disp, 0, 0, 0);
        //                       return 0; }`
        if !dolist {
            let disp = m_ref.disp.as_deref().unwrap_or("");
            MLPRINTED.store(
                crate::ported::zle::zle_tricky::printfmt(disp, 0, false, false), // c:1779
                Ordering::SeqCst,
            );
            return 0; // c:1780
        }

        // c:1782-1788 — selected? capture current mline/mcol.
        if m_ref.gnum == mselect {
            // c:1782
            let mm = mcols * ml;
            MLINE.store(ml, Ordering::SeqCst); // c:1785
            MCOL.store(0, Ordering::SeqCst); // c:1786
            MMTABP.store(mm.max(0) as usize, Ordering::SeqCst); // c:1787
            MGTABP.store(mm.max(0) as usize, Ordering::SeqCst); // c:1788
        }
        // c:1789-1804 — colour selection for the whole-line-display match,
        // then the coloured (clprintfmt) or plain (compprintfmt) emit + reset.
        let disp = m_ref.disp.as_deref().unwrap_or("");
        let group = g.and_then(|grp| grp.name.clone()).unwrap_or_default();
        let mut subcols = 0i32;
        if m_ref.gnum == mselect {
            zcputs_slot(COL_MA); // c:1790 — selection highlight
        } else if (m_ref.flags & CMF_NOLIST) != 0 && mcolor_col(COL_HI).is_some() {
            zcputs_slot(COL_HI); // c:1791-1792 — nolist highlight
        } else if mselect >= 0
            && (m_ref.flags & (CMF_MULT | CMF_FMULT)) != 0
            && mcolor_col(COL_DU).is_some()
        {
            zcputs_slot(COL_DU); // c:1793-1794 — duplicate
        } else {
            subcols = putmatchcol(&group, disp); // c:1796 — list-colors lookup
        }
        // c:1797-1802 — coloured line uses clprintfmt; otherwise compprintfmt.
        // c:1733 `ret` is load-bearing: compprintlist treats a non-zero
        // clprintm as `goto end` (the scroll pager was dismissed), so
        // discarding it kept painting matches after the user aborted.
        let mut ret = 0i32;
        if subcols != 0 {
            ret = clprintfmt(disp, ml); // c:1798-1799
        } else {
            let mut stop = 0;
            let _ = compprintfmt(disp, 0, 1, 0, ml, &mut stop); // c:1801
            if stop != 0 {
                ret = 1; // c:1802-1803
            }
        }
        zcoff(); // c:1804 — reset the active cap
        return ret; // c:1905
    } else {
        // c:1806-1898 — normal grid-cell display.
        let mx = if !g.is_some_and(|grp| grp.widths.is_empty()) {
            // c:1809-1813
            // c:1812-1813 — sum widths[0..mc]
            g.map(|grp| grp.widths.iter().take(mc as usize).sum::<i32>())
                .unwrap_or(0)
        } else {
            // c:1815 — `mx = mc * g->width;`
            mc * g.map(|grp| grp.width).unwrap_or(0)
        };

        // c:1817-1832 — write mtab cells for cell width.
        if mselect >= 0 {
            // c:1817
            let mm = mcols * ml;
            let mut mtab_guard = MTAB.lock().unwrap();
            let mut mgtab_guard = MGTAB.lock().unwrap();
            let n = if width != 0 { width } else { mcols };
            // c:1820 splits on `m->flags & CMF_DUMMY` only to choose between
            // `mtmark(mp)` (c:1823) and the plain `mp` (c:1829); the stored
            // match is the same either way, and `skipcell` reads the flag off
            // it in place of the lost MMARK tag.
            for i in 0..n {
                // c:1821 / c:1827
                let idx = (mx + mm + i) as usize;
                if idx < mtab_guard.len() {
                    mtab_guard[idx] = Some(m_ref.clone()); // c:1823/1829
                    if let Some(grp) = g {
                        // Same MGTAB bound check as the sibling site above —
                        // see the note there.
                        if idx < mgtab_guard.len() {
                            mgtab_guard[idx] = Some(grp.clone()); // c:1824/1830
                        }
                    }
                }
            }
        }

        // c:1834-1840 — row outside the window: measure only.
        //   `if (!dolist(ml)) {
        //        int nc = ZMB_nicewidth(m->disp ? m->disp : m->str);
        //        mlprinted = nc ? (nc-1) / zterm_columns : 0;
        //        return 0; }`
        if !dolist {
            let disp = m_ref
                .disp
                .as_deref()
                .unwrap_or_else(|| m_ref.str.as_deref().unwrap_or(""));
            let nc = crate::ported::utils::niceztrlen(disp) as i32; // c:1835
            MLPRINTED.store(
                if nc != 0 { (nc - 1) / zterm_columns } else { 0 }, // c:1836-1839
                Ordering::SeqCst,
            );
            return 0; // c:1840
        }

        // c:1842-1850 — selected? capture coords.
        if m_ref.gnum == mselect {
            // c:1842
            let mm = mcols * ml;
            MCOL.store(mx, Ordering::SeqCst); // c:1846
            MLINE.store(ml, Ordering::SeqCst); // c:1847
            MMTABP.store((mx + mm).max(0) as usize, Ordering::SeqCst); // c:1848
            MGTABP.store((mx + mm).max(0) as usize, Ordering::SeqCst); // c:1849
        }

        let display = m_ref
            .disp
            .as_deref()
            .unwrap_or_else(|| m_ref.str.as_deref().unwrap_or(""));
        let group = g.and_then(|grp| grp.name.clone()).unwrap_or_default();

        // c:1844-1875 — pick the colour cap and emit its prefix. COL_MA
        // (selected), COL_HI (nolist), COL_DU (duplicate) use the fixed
        // slots via zcputs_slot; a filesystem match uses putfilecol;
        // everything else is a list-colors pattern lookup via putmatchcol.
        // `subcols` requests per-char (two-color) rendering in clnicezputs.
        // NB: unlike the whole-line-display branch, the grid path does NOT
        // gate COL_HI/COL_DU on the slot being set (C:1851-1854) — an empty
        // slot falls back to an SGR reset inside zcputs_slot.
        let mut subcols = 0i32;
        // !!! RUST-ONLY — not in complist.c. `zshrs --fish`: a cell of fish's
        // pager (group `fish`) is painted as fish paints it, its prefix,
        // completion and description each in its `fish_pager_color_*` role
        // over the cell's background, the selected cell in the selected
        // roles (fish pager.rs `completion_print_item`). The parts go
        // through the in-string colouring `putmatchcol` sets up for a
        // `(#b)` pattern (c:890-893): `patcols`, then each part's first and
        // last character as `begpos` / `endpos`.
        // Without ZLS_COLORS complist has no `lc=` / `rc=` (getcols c:513-530)
        // and its slots hold whole sequences, so the colours are wrapped
        // here; its `no=` is empty then too, so the cell is reset after it.
        let fish_cell = crate::fish::pager::cell_colours(&group, display, m_ref.gnum == mselect);
        let mut fish_reset: Option<String> = None;
        if let Some((mut cols, regions)) = fish_cell {
            let bare = MCOLORS
                .lock()
                .map(|mc| [COL_LC, COL_RC].iter().all(|&i| mc.files.get(i).and_then(|f| f.col.as_deref()).unwrap_or("").is_empty()))
                .unwrap_or(true);
            if bare {
                for c in &mut cols {
                    *c = format!("\x1b[{c}m");
                }
            }
            fish_reset = Some(if bare { "\x1b[0m".to_string() } else { "0".to_string() });
            let mut begp = vec![0xfffffff; MAX_POS];
            let mut endp = vec![0xfffffff; MAX_POS];
            for (i, &(b, e)) in regions.iter().take(MAX_POS).enumerate() {
                begp[i] = b;
                endp[i] = e;
            }
            *PATCOLS.lock().unwrap() = cols;
            PATCOLS_IDX.store(0, Ordering::Relaxed);
            *BEGPOS.lock().unwrap() = begp;
            *ENDPOS.lock().unwrap() = endp;
            NREFS.store(regions.len().min(MAX_POS) as i32, Ordering::Relaxed);
            subcols = 1;
        } else if m_ref.gnum == mselect {
            zcputs_slot(COL_MA); // c:1850/1866
        } else if (m_ref.flags & CMF_NOLIST) != 0 {
            zcputs_slot(COL_HI); // c:1852/1868
        } else if mselect >= 0 && (m_ref.flags & (CMF_MULT | CMF_FMULT)) != 0 {
            zcputs_slot(COL_DU); // c:1854/1870
        } else if m_ref.mode != 0 {
            // c:1855-1863 — filesystem match: putfilecol with orphan detect.
            let orphan = if m_ref.mode != 0 && m_ref.fmode == 0 {
                COL_OR as i32
            } else {
                -1
            };
            let follow = MCOLORS
                .lock()
                .map(|mc| (mc.flags & LC_FOLLOW_SYMLINKS) != 0)
                .unwrap_or(false);
            let mode = if follow { m_ref.fmode } else { m_ref.mode };
            subcols = putfilecol(&group, m_ref.str.as_deref().unwrap_or(""), mode, orphan);
        } else {
            // c:1875 — list-colors pattern lookup.
            subcols = putmatchcol(&group, display);
        }

        // c:1872 — `ret = clnicezputs(subcols, m->disp ? m->disp : m->str, ml);`
        let ret = clnicezputs(subcols, display, ml);
        // c:1874-1877 — `if (ret) { zcoff(); return 1; }`. A non-zero
        // clnicezputs means the scroll pager was dismissed mid-match; C bails
        // BEFORE the modec marker and the width padding, and reports the abort
        // up to compprintlist. Falling through printed a partial cell and kept
        // the listing going after the user pressed a dismissing key.
        if let Some(reset) = &fish_reset {
            // (RUST-ONLY, see the fish cell above)
            zlrputs(reset);
        }
        if ret != 0 {
            zcoff(); // c:1875
            return 1; // c:1876
        }
        // NB: C emits NO zcoff() here — the active cap (COL_MA for the
        // selected match) deliberately stays on through the modec marker and
        // the width padding so the highlight bar spans the whole column. The
        // only resets are the conditional ones at c:1884 / c:1892 (non-selected
        // matches switching to COL_TC / COL_SP) and the unconditional c:1898.

        // c:1878 — `len = ZMB_nicewidth(m->disp ? m->disp : m->str);`.
        // `ZMB_nicewidth` is `niceztrlen` (Src/Zle/zle.h:128, :57): the DISPLAY
        // COLUMN count of the nice representation, where a CJK character is 2
        // and a metafied control byte 2-5. The port counted CHARACTERS here
        // while the off-window twin at c:1835 (above) already used
        // `niceztrlen`, so the two arms of the same measurement disagreed: a
        // listing with any wide match over-padded its cells (c:1890 pads to
        // `width - len - 2`) and told the scroller the wrong row height.
        let len_str = crate::ported::utils::niceztrlen(display) as i32; // c:1878
        let lines = if len_str > 0 {
            (len_str - 1) / zterm_columns
        } else {
            0
        };
        MLPRINTED.store(lines, Ordering::SeqCst); // c:1879

        // c:1881-1888 — emit modec marker for CGF_FILES groups.
        let cgf_files = g
            .map(|grp| (grp.flags & crate::ported::zle::comp_h::CGF_FILES) != 0)
            .unwrap_or(false);
        // c:1881 — `modec = (mcolors.flags & LC_FOLLOW_SYMLINKS) ? m->fmodec
        //                                                       : m->modec;`
        // With `ln=target` the type marker must describe the SYMLINK TARGET
        // (fmodec, from stat) not the link itself (modec, from lstat); the
        // port always used modec so `ln=target` still printed `@` for a
        // symlink to a directory where zsh prints `/`.
        let follow_links = MCOLORS
            .lock()
            .map(|mc| (mc.flags & LC_FOLLOW_SYMLINKS) != 0)
            .unwrap_or(false);
        let modec = if follow_links {
            m_ref.fmodec as u8
        } else {
            m_ref.modec as u8
        }; // c:1881
        let mut emitted_marker = 0i32;
        if cgf_files && modec != 0 {
            // c:1882
            // c:1883-1886 — a non-selected match switches to COL_TC for the
            // type marker; the selected one keeps COL_MA so the highlight
            // covers the marker too.
            if m_ref.gnum != mselect {
                zcoff(); // c:1884
                zcputs_slot(COL_TC); // c:1885
            }
            crate::shout::write(&[modec]); // c:1887
            emitted_marker = 1; // c:1888 len++
        }

        // c:1890-1897 — pad to width.
        let total_len = len_str + emitted_marker;
        let pad = (width - total_len - 2).max(0) as usize; // c:1890
        if pad > 0 {
            // c:1890
            // c:1891-1894 — same split for the pad run: COL_SP for everything
            // but the selected match, which keeps its highlight cap.
            if m_ref.gnum != mselect {
                zcoff(); // c:1892
                zcputs_slot(COL_SP); // c:1893
            }
            let pad_str = " ".repeat(pad);
            crate::shout::write(pad_str.as_bytes());
            // c:1896
        }
        // c:1898 — zcoff() reset after the pad fill.
        zcoff();
        // c:1899-1903 — inter-column separator. Unless this cell is the last
        // column of the row (lastc), C emits the COL_SP cap, two LITERAL spaces
        // (`fputs("  ", shout)`), and a reset. This port dropped the block
        // (`let _ = lastc;`), so every column collapsed against the next
        // (`f001f011` instead of `f001  f011`). The gap was only masked in
        // variable-width listings, where the pad-to-content-width above happened
        // to leave space after the shorter entries; the longest entry in each
        // column still touched its neighbour.
        if lastc == 0 {
            // c:1899
            zcputs_slot(COL_SP); // c:1900 — zcputs(g->name, COL_SP)
            crate::shout::write(b"  "); // c:1901 — fputs("  ", shout)
            zcoff(); // c:1902
        }
        // c:1905 — `return ret;`. Reached only when clnicezputs returned 0
        // (the non-zero case bailed at c:1876 above), so this is 0.
        ret
    }
}

/// Port of `static Cmgroup last_group` from `Src/Zle/complist.c:1729`.
/// The group whose color cap is currently active; reset clears
/// `last_cap` so the next zcputs re-emits the prefix.
pub static LAST_GROUP: std::sync::LazyLock<std::sync::Mutex<String>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(String::new())); // c:1729

/// Direct port of `int singlecalc(int *cp, int l, int *lcp)` from
/// `Src/Zle/complist.c:1909`.
///
/// Used by single-column listing scroll: scans `mtab[l]` backward
/// from `*cp` counting distinct Cmatch pointers, then forward to
/// see whether the rest of the row is uniform. Returns the count of
/// distinct matches seen on the way back to the first occurrence.
/// Port of `singlecalc()` from `Src/Zle/complist.c:1909`.
pub fn singlecalc(cp: &mut i32, l: i32, lcp: &mut i32) -> i32 {
    let zterm_columns = crate::ported::utils::adjustcolumns() as i32;
    if zterm_columns <= 0 {
        *lcp = 1;
        return 0;
    }
    let mtab_guard = MTAB.lock().unwrap();
    let row_base = (l * zterm_columns) as usize;
    let mut c = *cp;
    if c < 0 {
        c = 0;
    }
    // c:1913 — `mp = mtab[l*cols + c]`.
    let mp = mtab_guard.get(row_base + c as usize).cloned().flatten();

    // c:1915-1923 — backward scan counting distinct pointers,
    //                tracking first cell where `*p == mp`. C uses
    //                raw pointer equality on `Cmatch *`; we resolve it via the
    //                unique match number `gnum` (c:120), the value-equivalent of
    //                the pointer. Display-string equality would wrongly collapse
    //                distinct matches that share a display string, or grid
    //                matches with str=None. (Same resolution as complist.rs:3657.)
    let cm_eq = |a: Option<&Cmatch>, b: Option<&Cmatch>| -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(x), Some(y)) => x.gnum == y.gnum,
            _ => false,
        }
    };
    let mut n = 0i32;
    let mut op: Option<Cmatch> = None;
    let mut first = true;
    let mut j = c;
    while j >= 0 {
        let p = mtab_guard.get(row_base + j as usize).cloned().flatten();
        if cm_eq(p.as_ref(), mp.as_ref()) {
            c = j;
        }
        if !first && !cm_eq(p.as_ref(), op.as_ref()) {
            n += 1;
        }
        op = p;
        first = false;
        j -= 1;
    }
    *cp = c; // c:1924

    // c:1926-1929 — forward scan: `*lcp = 1` then clear if anything
    //                else in the row.
    *lcp = 1;
    let mut k = c;
    while k < zterm_columns {
        let p = mtab_guard.get(row_base + k as usize).cloned().flatten();
        if p.is_some() && !cm_eq(p.as_ref(), mp.as_ref()) {
            *lcp = 0;
        }
        k += 1;
    }
    n // c:1931
}

/// Direct port of `static int singledraw(void)` from
/// `Src/Zle/complist.c:1934`. Repaints the menu-completion
/// listing in single-column mode (one match per line, current
/// pick highlighted).
///
/// **Substrate trade-off:** the redraw needs `mtab` (the
/// match-table indexed by row) + the `complistmtab`/`complistmlist`
/// terminal-coordinate arrays + `tputs`-driven cursor/color escapes.
/// All three live on the live ZLE refresh layer that compcore-call
/// context can't reach. Returns 0 = "redraw scheduled" so the live
/// refresh tick picks up the geometry from `listdat` + `amatches`.
/// Port of `static int singledraw(void)` from `Src/Zle/complist.c:1934`.
/// Redraws just the two cells whose state changed since last frame
/// (old selection + new selection) instead of repainting the whole
/// match list. Driven from `complistmatches` when only the cursor
/// moved.
/// ```c
/// static int
/// singledraw(void)
/// {
///     Cmgroup g;
///     int mc1, mc2, ml1, ml2, md1, md2, mcc1, mcc2, lc1, lc2, t1, t2;
///     t1 = mline - mlbeg; t2 = moline - molbeg;
///     if (t2 < t1) {
///         mc1 = mocol; ml1 = moline; md1 = t2;
///         mc2 = mcol;  ml2 = mline;  md2 = t1;
///     } else {
///         mc1 = mcol;  ml1 = mline;  md1 = t1;
///         mc2 = mocol; ml2 = moline; md2 = t2;
///     }
///     mcc1 = singlecalc(&mc1, ml1, &lc1);
///     mcc2 = singlecalc(&mc2, ml2, &lc2);
///     if (md1) tc_downcurs(md1);
///     if (mc1) tcmultout(TCRIGHT, TCMULTRIGHT, mc1);
///     g = mgtab[ml1 * zterm_columns + mc1];
///     clprintm(g, mtab[ml1 * zterm_columns + mc1], mcc1, ml1, lc1, ...);
///     if (mlprinted) tcmultout(TCUP, TCMULTUP, mlprinted);
///     putc('\r', shout);
///     if (md2 != md1) tc_downcurs(md2 - md1);
///     if (mc2) tcmultout(TCRIGHT, TCMULTRIGHT, mc2);
///     g = mgtab[ml2 * zterm_columns + mc2];
///     clprintm(g, mtab[ml2 * zterm_columns + mc2], mcc2, ml2, lc2, ...);
///     ...
///     return 0;
/// }
/// ```
pub fn singledraw() -> i32 {
    // c:1934

    let mline = MLINE.load(Ordering::SeqCst);
    let mcol = MCOL.load(Ordering::SeqCst);
    let mlbeg = MLBEG.load(Ordering::SeqCst);
    let moline = MOLINE.load(Ordering::SeqCst);
    let mocol = MOCOL.load(Ordering::SeqCst);
    let molbeg = MOLBEG.load(Ordering::SeqCst);
    let zterm_columns = adjustcolumns() as i32;

    let t1 = mline - mlbeg; // c:1939
    let t2 = moline - molbeg; // c:1940

    // c:1942-1948 — pick top→bottom ordering for the two paints.
    // mc1/mc2 are mutable: singlecalc (c:1949-1950) rewrites each to the
    // leftmost column of the multi-cell match at that row.
    let (mut mc1, ml1, md1, mut mc2, ml2, md2);
    if t2 < t1 {
        // c:1942
        mc1 = mocol;
        ml1 = moline;
        md1 = t2; // c:1943
        mc2 = mcol;
        ml2 = mline;
        md2 = t1; // c:1944
    } else {
        // c:1945
        mc1 = mcol;
        ml1 = mline;
        md1 = t1; // c:1946
        mc2 = mocol;
        ml2 = moline;
        md2 = t2; // c:1947
    }

    // c:1949-1950 — `mcc1 = singlecalc(&mc1, ml1, &lc1);
    //                mcc2 = singlecalc(&mc2, ml2, &lc2);`
    // singlecalc mutates mc1/mc2 back to the match's leftmost column, returns
    // the distinct-match index (mcc, used to select the per-column width and
    // passed to clprintm), and sets lc = last-column flag.
    let mut lc1 = 0i32;
    let mcc1 = singlecalc(&mut mc1, ml1, &mut lc1);
    let mut lc2 = 0i32;
    let mcc2 = singlecalc(&mut mc2, ml2, &mut lc2);

    if md1 != 0 {
        // c:1952
        tc_downcurs(md1); // c:1953
    }
    if mc1 != 0 {
        // c:1954
        tcmultout(
            crate::ported::zsh_h::TCRIGHT,
            crate::ported::zsh_h::TCMULTRIGHT,
            mc1,
        ); // c:1955
    }

    // c:1957-1959 — `g = mgtab[ml1 * zterm_columns + mc1];
    //                clprintm(g, mtab[...], mcc1, ml1, lc1, width)`
    let idx1 = (ml1 * zterm_columns + mc1) as usize;
    let g_at1 = MGTAB.lock().unwrap().get(idx1).cloned().flatten();
    let m_at1 = MTAB.lock().unwrap().get(idx1).cloned().flatten();
    let width_at1 = g_at1
        .as_ref()
        .map(|g| {
            if g.widths.is_empty() {
                g.width
            } else {
                g.widths.get(mcc1 as usize).copied().unwrap_or(g.width)
            }
        })
        .unwrap_or(0);
    clprintm(g_at1.as_ref(), m_at1.as_ref(), mcc1, ml1, lc1, width_at1); // c:1958

    let mlprinted = MLPRINTED.load(Ordering::SeqCst);
    if mlprinted != 0 {
        // c:1960
        tcmultout(
            crate::ported::zsh_h::TCUP,
            crate::ported::zsh_h::TCMULTUP,
            mlprinted,
        ); // c:1961
    }
    // c:1962 — putc('\r', shout)
    crate::shout::write(b"\r");

    // c:1964-1965 — relative down-move to second cell.
    if md2 != md1 {
        // c:1964
        tc_downcurs(md2 - md1); // c:1965
    }
    if mc2 != 0 {
        // c:1966
        tcmultout(
            crate::ported::zsh_h::TCRIGHT,
            crate::ported::zsh_h::TCMULTRIGHT,
            mc2,
        ); // c:1967
    }

    let idx2 = (ml2 * zterm_columns + mc2) as usize;
    let g_at2 = MGTAB.lock().unwrap().get(idx2).cloned().flatten();
    let m_at2 = MTAB.lock().unwrap().get(idx2).cloned().flatten();
    let width_at2 = g_at2
        .as_ref()
        .map(|g| {
            if g.widths.is_empty() {
                g.width
            } else {
                g.widths.get(mcc2 as usize).copied().unwrap_or(g.width)
            }
        })
        .unwrap_or(0);
    clprintm(g_at2.as_ref(), m_at2.as_ref(), mcc2, ml2, lc2, width_at2); // c:1970

    // c:1972 — re-read the `mlprinted` GLOBAL, which the second clprintm just
    // rewrote (c:800/825/857/864/874/1879). C reads it fresh here; caching the
    // first clprintm's value would move the cursor up by the wrong line count
    // when the two painted cells wrap to different heights.
    let mlprinted = MLPRINTED.load(Ordering::SeqCst);
    if mlprinted != 0 {
        // c:1972
        tcmultout(
            crate::ported::zsh_h::TCUP,
            crate::ported::zsh_h::TCMULTUP,
            mlprinted,
        ); // c:1973
    }
    crate::shout::write(b"\r"); // c:1974

    // c:1975-1985 — reposition the cursor back to the TOP of the list after the
    // incremental two-cell repaint, so the next navigation repaint starts in
    // place. Previously elided (jumped straight to `return 0`), so the cursor
    // was left at the moved-to cell (row `md2`); repeated menu-select
    // navigation then drifted the grid UP onto the command line and misaligned
    // columns. Mirrors the compprintlist epilogue fix.
    // c:1977/1983 `nlnct`
    let nlnct_sd = (NLNCT.load(Ordering::SeqCst) - PROMPT_LAST_ROW.load(Ordering::SeqCst)).max(1);
    let zterm_lines_sd = adjustlines() as i32;
    if MSTATPRINTED.load(Ordering::SeqCst) != 0 {
        // c:1976-1981 — bottom status line present: park below it, print it,
        // then jump back to the top row.
        let i = zterm_lines_sd - md2 - nlnct_sd;
        tc_downcurs(i - 1);
        let mut stop = 0;
        compprintfmt("", 0, 1, 1, MLINE.load(Ordering::SeqCst), &mut stop);
        tcmultout(
            crate::ported::zsh_h::TCUP,
            crate::ported::zsh_h::TCMULTUP,
            zterm_lines_sd - 1,
        );
    } else {
        // c:1983 — `tcmultout(TCUP, TCMULTUP, md2 + nlnct)`.
        tcmultout(
            crate::ported::zsh_h::TCUP,
            crate::ported::zsh_h::TCMULTUP,
            md2 + nlnct_sd,
        );
    }
    SHOWINGLIST.store(-1, Ordering::SeqCst); // c:1985
    LISTSHOWN.store(1, Ordering::SeqCst); // c:1986

    0 // c:1987
}

/// Port of `int complistmatches(UNUSED(Hookdef dummy), Chdata dat)` from
/// `Src/Zle/complist.c:1990`.
/// ```c
/// int
/// complistmatches(UNUSED(Hookdef dummy), Chdata dat)
/// {
///     static int onlnct = -1;
///     static int extendedglob;
///     Cmgroup oamatches = amatches;
///     amatches = dat->matches;
///     if (noselect > 0) noselect = 0;
///     if ((minfo.asked == 2 && mselect < 0) || nlnct >= zterm_lines || errflag) {
///         showinglist = 0;
///         amatches = oamatches;
///         return (noselect = 1);
///     }
///     pushheap();
///     extendedglob = opts[EXTENDEDGLOB];
///     opts[EXTENDEDGLOB] = 1;
///     getcols();
///     mnew = ((calclist(mselect >= 0) || mlastcols != zterm_columns ||
///              mlastlines != listdat.nlines) && mselect >= 0);
///     if (!listdat.nlines || (mselect >= 0 && !(isset(USEZLE) && ...))) {
///         showinglist = listshown = 0;
///         noselect = 1; ...; return 1;
///     }
///     if (inselect || mlbeg >= 0) clearflag = 0;
///     mscroll = 0; mlistp = NULL;
///     /* asklist / mlistp / clearflag setup */
///     /* mlend = mlbeg + zterm_lines - nlnct - mhasstat; */
///     if (mnew) { realloc mtab/mgtab; mlastcols = mcols = zterm_columns; ... }
///     last_cap = zhalloc(max_caplen + 1);
///     if (!mnew && inselect && onlnct == nlnct && mlbeg >= 0 && mlbeg == molbeg) {
///         if (!noselect) singledraw();
///     } else if (!compprintlist(mselect >= 0) || !clearflag) noselect = 1;
///     onlnct = nlnct; molbeg = mlbeg; mocol = mcol; moline = mline;
///     amatches = oamatches; popheap();
///     opts[EXTENDEDGLOB] = extendedglob;
///     return noselect;
/// }
/// ```
/// The `dummy`/`dat` args mirror the C `int complistmatches(Hookdef
/// dummy, Chdata dat)` signature so this registers directly as the
/// `comp_list_matches` Hookfn (complist.c:3595); both are unused (the body
/// reads the `amatches` globals as the C source does).
/// Port of `complistmatches()` from `Src/Zle/complist.c:1990`.
pub fn complistmatches(
    _dummy: *mut crate::ported::zsh_h::hookdef,
    _dat: *mut std::ffi::c_void,
) -> i32 {
    // c:1990

    // c:1995 — `Cmgroup oamatches = amatches;` — saved for restore
    // before any return path; the Rust amatches lives in compcore.

    // c:1997 — `amatches = dat->matches;` — the chdata hook supplies a
    // fresh group list at each completion call. Without a Chdata param
    // exposed at this entry, the global is already populated.

    // c:2004-2005 — `if (noselect > 0) noselect = 0;`
    if NOSELECT.load(Ordering::SeqCst) > 0 {
        // c:2004
        NOSELECT.store(0, Ordering::SeqCst); // c:2005
    }

    // c:2007-2012 — early-exit: list too tall or errflag set.
    let zterm_lines = adjustlines() as i32;
    let zterm_columns = adjustcolumns() as i32;
    // c:2007/2065/2078 `nlnct` — C's prompt-independent frame height; see
    // the PROMPT_LAST_ROW note in zle_refresh.rs for why the raw NLNCT is wrong.
    let nlnct = (NLNCT.load(Ordering::SeqCst) - PROMPT_LAST_ROW.load(Ordering::SeqCst)).max(1);
    let mselect = MSELECT.load(Ordering::SeqCst);
    let minfo_asked = MINFO
        .get()
        .and_then(|m| m.lock().ok().map(|g| g.asked))
        .unwrap_or(0);
    let errflag_v = errflag.load(Ordering::SeqCst);

    if (minfo_asked == 2 && mselect < 0)                                     // c:2007
        || nlnct >= zterm_lines
        || errflag_v != 0
    {
        SHOWINGLIST.store(0, Ordering::SeqCst); // c:2009
        NOSELECT.store(1, Ordering::SeqCst); // c:2011
        return 1;
    }

    // c:2022 — `pushheap();` — Rust uses scope-bounded vector growth.
    crate::ported::mem::pushheap();

    // c:2023-2024 — save EXTENDEDGLOB; force it on for the listing pass.
    let extendedglob = isset(EXTENDEDGLOB);
    // c:2024 — `opts[EXTENDEDGLOB] = 1;` — force ext-glob ON for the listing
    // pass so list-colors patterns using the `(#b)`/`(#i)`/… globflags (which
    // require EXTENDED_GLOB to compile) match even when the user hasn't set it
    // globally. Restored on every exit path below (c:2038 / c:2072 / c:2121).
    crate::ported::options::opt_state_set("extendedglob", true);

    // c:2026 — `getcols();` — parse ZLS_COLORS into mcolors.
    getcols("");

    // c:2028-2029 — `mnew = ((calclist(mselect >= 0) || mlastcols != ...))`
    let calc_changed = crate::ported::zle::compresult::calclist(if mselect >= 0 { 1 } else { 0 });
    let mlastcols = MLASTCOLS.load(Ordering::SeqCst);
    let mlastlines = MLASTLINES.load(Ordering::SeqCst);
    let listdat_nlines: i32 = listdat
        .get()
        .and_then(|m| m.lock().ok().map(|g| g.nlines))
        .unwrap_or(0);
    let mnew = (calc_changed != 0 || mlastcols != zterm_columns || mlastlines != listdat_nlines)
        && mselect >= 0;
    MNEW.store(if mnew { 1 } else { 0 }, Ordering::SeqCst);

    // c:2031-2040 — empty list / no-zle bail-out:
    //   if (!listdat.nlines || (mselect >= 0 &&
    //       !(isset(USEZLE) && !termflags && complastprompt && *complastprompt)))
    // Under NO_ALWAYS_LAST_PROMPT `complastprompt` is "" (compcore.c:325), so
    // menu selection is refused and the matches are only listed.
    let usezle = isset(USEZLE);
    let termflags = crate::ported::params::TERMFLAGS.load(Ordering::Relaxed);
    let complastprompt_set = crate::ported::zle::complete::COMPLASTPROMPT
        .get()
        .and_then(|m| m.lock().ok().map(|g| !g.is_empty()))
        .unwrap_or(false);
    if listdat_nlines == 0 || (mselect >= 0 && !(usezle && termflags == 0 && complastprompt_set))
    {
        SHOWINGLIST.store(0, Ordering::SeqCst);
        LISTSHOWN.store(0, Ordering::SeqCst);
        NOSELECT.store(1, Ordering::SeqCst);
        popheap();
        crate::ported::options::opt_state_set("extendedglob", extendedglob); // c:2038
        return 1;
    }

    // c:2041-2042 — `if (inselect || mlbeg >= 0) clearflag = 0;`
    if INSELECT.load(Ordering::SeqCst) != 0 || MLBEG.load(Ordering::SeqCst) >= 0 {
        CLEARFLAG.store(0, Ordering::SeqCst);
    }

    // c:2044-2045 — `mscroll = 0; mlistp = NULL;`
    MSCROLL.store(0, Ordering::SeqCst);
    MLISTP.lock().unwrap().clear(); // c:2045 — mlistp = NULL

    // c:2048-2076 — LISTPROMPT / asklist branch. The LISTPROMPT param
    // path drives a scroll-paged display when the user has it set.
    // c:2048-2049 — `if (mselect >= 0 || mlbeg >= 0 ||
    //                    (mlistp = dupstring(getsparam("LISTPROMPT"))))`.
    // The assignment to `mlistp` sits in the THIRD disjunct, so `||`
    // short-circuits: when menu-selection is active (mselect >= 0) or we are
    // already inside a scrolled window (mlbeg >= 0), `mlistp` stays NULL and
    // C takes the c:2063 `else` arm (clearflag = 1, minfo.asked, NO scrolling).
    // Reading LISTPROMPT unconditionally made menu-select turn on the scroll
    // pager (mscroll = 1, clearflag = USEZLE) for any user who has LISTPROMPT
    // set, which zsh never does.
    let listprompt = if mselect >= 0 || MLBEG.load(Ordering::SeqCst) >= 0 {
        None
    } else {
        getsparam("LISTPROMPT")
    };
    if mselect >= 0 || MLBEG.load(Ordering::SeqCst) >= 0 || listprompt.is_some() {
        // c:2053 — trashzle()
        trashzle();
        SHOWINGLIST.store(0, Ordering::SeqCst);
        LISTSHOWN.store(0, Ordering::SeqCst);
        LASTLISTLEN.store(0, Ordering::SeqCst);
        if let Some(lp) = &listprompt {
            // c:2060
            // c:2061 — `clearflag = (isset(USEZLE) && !termflags && dolastprompt);`
            // All three conjuncts, not just USEZLE: `dolastprompt` is cleared by
            // addmatch (compcore.c:3014-3015) whenever `complastprompt` is empty
            // — i.e. under NO_ALWAYS_LAST_PROMPT, or when the completion function
            // set `compstate[last_prompt]=''`. Dropping it left clearflag=1 there,
            // and zrefresh's reset frame then took the `if (clearflag)` branch
            // (zle_refresh.c:1168-1172, `\r` + `moveto(0, lpromptw)`) instead of
            // the `!clearflag` branch (c:1146-1167, TCCLEAREOD + the
            // `zputs(lpromptbuf)` prompt re-emit), so the prompt was never
            // repainted after the listing. Same defect as the compresult.c:1925
            // asklist site.
            let termflags = crate::ported::params::TERMFLAGS.load(Ordering::Relaxed);
            let dolastprompt = crate::ported::zle::compcore::dolastprompt.load(Ordering::Relaxed);
            CLEARFLAG.store(
                if usezle && termflags == 0 && dolastprompt != 0 {
                    1
                } else {
                    0
                },
                Ordering::SeqCst,
            ); // c:2061
            MSCROLL.store(1, Ordering::SeqCst); // c:2062
                                                // c:2049-2052 — `mlistp = dupstring(listprompt); if (!*mlistp)
                                                //   mlistp = default;`. MLISTP feeds compprintfmt (the scroll
                                                //   status line); the port set MSCROLL but never populated MLISTP,
                                                //   so the "At %p: Hit TAB…" line rendered as empty (absent).
            *MLISTP.lock().unwrap() = if lp.is_empty() {
                "%SAt %p: Hit TAB for more, or the character to insert%s".to_string()
            } else {
                lp.clone()
            };
        } else {
            // c:2063
            CLEARFLAG.store(1, Ordering::SeqCst); // c:2064
                                                  // c:2065 — minfo.asked = listdat.nlines + nlnct <= zterm_lines
            if let Some(m) = MINFO.get() {
                if let Ok(mut g) = m.lock() {
                    g.asked = if listdat_nlines + nlnct <= zterm_lines {
                        1
                    } else {
                        0
                    };
                }
            }
        }
    } else {
        // c:2070-2075 — asklist() prompts "show all N? (y/n)"
        let r = crate::ported::zle::compresult::asklist();
        if r != 0 {
            // c:2070
            popheap();
            crate::ported::options::opt_state_set("extendedglob", extendedglob); // c:2072
            NOSELECT.store(1, Ordering::SeqCst);
            return 1;
        }
    }

    // c:2077-2082 — mlend window calculation.
    let mlbeg = MLBEG.load(Ordering::SeqCst);
    if mlbeg >= 0 {
        // c:2077
        let mhasstat = MHASSTAT.load(Ordering::SeqCst);
        let mut new_mlend = mlbeg + zterm_lines - nlnct - mhasstat; // c:2078
        let mline = MLINE.load(Ordering::SeqCst);
        let mut adjusted_mlbeg = mlbeg;
        while mline >= new_mlend {
            // c:2079
            adjusted_mlbeg += 1; // c:2080 mlbeg++
            new_mlend += 1;
        }
        MLBEG.store(adjusted_mlbeg, Ordering::SeqCst);
        MLEND.store(new_mlend, Ordering::SeqCst);
    } else {
        // c:2081
        MLEND.store(9_999_999, Ordering::SeqCst); // c:2082
    }

    // c:2084-2102 — `if (mnew)` realloc mtab/mgtab.
    if mnew {
        // c:2084
        MTAB_BEEN_REALLOCATED.store(1, Ordering::SeqCst); // c:2087
        let i = (zterm_columns * listdat_nlines) as usize; // c:2089
                                                           // c:2090-2092 — free(mtab); mtab = zalloc(i); memset(mtab, 0, i);
        *MTAB.lock().unwrap() = vec![None; i]; // c:2091-2092
                                               // c:2093-2098 — same for mgtab
        *MGTAB.lock().unwrap() = vec![None; i]; // c:2094-2098
        MGTABSIZE.store(i as i32, Ordering::SeqCst); // c:2096
        MLASTCOLS.store(zterm_columns, Ordering::SeqCst); // c:2099 mlastcols = mcols
        MCOLS.store(zterm_columns, Ordering::SeqCst);
        MLASTLINES.store(listdat_nlines, Ordering::SeqCst); // c:2100 mlastlines = mlines
        MLINES.store(listdat_nlines, Ordering::SeqCst);
        MMTABP.store(0, Ordering::SeqCst); // c:2101
    }

    // c:2103-2104 — last_cap = zhalloc(max_caplen + 1); *last_cap = '\0';
    let cap_size = (MAX_CAPLEN.load(Ordering::SeqCst) + 1).max(1) as usize;
    *LAST_CAP.lock().unwrap() = String::with_capacity(cap_size);

    // c:2106-2111 — choose singledraw (incremental) vs full compprintlist.
    // ONLNCT is a function-static in C; we mirror with a file-static.
    let cur_onlnct = ONLNCT.load(Ordering::SeqCst);
    let inselect = INSELECT.load(Ordering::SeqCst);
    let mlbeg_cur = MLBEG.load(Ordering::SeqCst);
    let molbeg = MOLBEG.load(Ordering::SeqCst);
    let clearflag = CLEARFLAG.load(Ordering::SeqCst);
    // c:2106-2109 — C uses singledraw() (incremental two-cell highlight-move)
    // when only the selection changed inside the same window, instead of
    // repainting the whole grid every keystroke. Taking the full
    // `compprintlist` repaint here instead is what made every arrow key in
    // menu-select repaint the entire list (measured: 968 bytes/key vs zsh's
    // 131) and drag the cursor across the grid on the way.
    //
    // The gate this replaced (`ZSHRS_SINGLEDRAW` env opt-in) was added over
    // scroll-pager corruption seen with LISTPROMPT set. That corruption was
    // `clprintm` painting rows outside the [mlbeg, mlend) window — the three
    // missing `dolist(ml)` returns (c:1744/1777/1834), restored there. With
    // those in place the LISTPROMPT listing at 12x60 renders identically to
    // zsh, rows and highlight alike. The baseline singledraw draws from is
    // `trashzle`'s `moveto(nlnct, 0)` (zle_main.c:2085), made at c:2053.
    let took_singledraw =
        !mnew && inselect != 0 && cur_onlnct == nlnct && mlbeg_cur >= 0 && mlbeg_cur == molbeg;
    // TEMP env-gated diagnostic (ZSHRS_COMPLIST_LOG) — traces every complist
    // redraw invocation + which branch it takes, to diagnose the p10k <TAB>
    // multi-draw duplication. No-op unless the env var is set.
    if let Ok(path) = std::env::var("ZSHRS_COMPLIST_LOG") {
        use std::io::Write as _;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(f, "complistmatches: branch={} mnew={} inselect={} onlnct={} nlnct={} mlbeg={} molbeg={} mselect={} clearflag={} mscroll={} showinglist_in={} nlines={} noselect={}",
                if took_singledraw { "SINGLEDRAW" } else { "COMPPRINTLIST" },
                mnew, inselect, cur_onlnct, nlnct, mlbeg_cur, molbeg, mselect, clearflag,
                MSCROLL.load(Ordering::SeqCst), SHOWINGLIST.load(Ordering::SeqCst),
                listdat.get().and_then(|m| m.lock().ok().map(|g| g.nlines)).unwrap_or(-1),
                NOSELECT.load(Ordering::SeqCst));
        }
    }
    // zshrs bridge: C writes the whole listing through the buffered `shout`
    // stream and flushes once, so the frame lands in one write. Bracket the
    // draw so this port does the same instead of one `write(2)` per escape
    // and per cell (which paints the grid progressively on screen).
    crate::shout::begin();
    if took_singledraw {
        if NOSELECT.load(Ordering::SeqCst) == 0 {
            // c:2108
            singledraw(); // c:2109
        }
    } else if compprintlist(if mselect >= 0 { 1 } else { 0 }) == 0 || clearflag == 0 {
        NOSELECT.store(1, Ordering::SeqCst); // c:2111
    }
    crate::shout::end();

    // c:2110-2112 — C assigns `showinglist` NOTHING between the draw and the
    // `onlnct = nlnct` capture below, and neither does this port. A Rust-only
    // `showinglist == -2 -> -1` override used to sit here, justified by "the
    // exceeds-branch (c:1712) leaves it -2". That premise is false: -2 cannot
    // reach this point on ANY path. Every route into the draw has already
    // zeroed it — c:2009 and c:2034 return before the draw, and both arms of
    // the c:2048 branch zero it (c:2056 after `trashzle`, or `asklist`'s
    // c:1923) — so `compprintlist` starts from 0 and only ever raises it to -1
    // in its two fits-branches (c:1702/c:1708), leaving the exceeds-branch
    // (c:1712) at 0, exactly as `printlist` does (c:2166 is likewise inside
    // `if (clearflag)`). A `showinglist > 0` left behind here is what the NEXT
    // completion's `resetvideo` turns back into -2 (zle_refresh.c:787-788),
    // repainting the whole grid a second time under the one already on screen
    // — the defect the same override shape caused on the plain-list path in
    // `ilistmatches` (9e381b76dc).

    // c:2113-2116 — capture frame state for next call's diff.
    ONLNCT.store(nlnct, Ordering::SeqCst); // c:2113
    MOLBEG.store(MLBEG.load(Ordering::SeqCst), Ordering::SeqCst); // c:2114
    MOCOL.store(MCOL.load(Ordering::SeqCst), Ordering::SeqCst); // c:2115
    MOLINE.store(MLINE.load(Ordering::SeqCst), Ordering::SeqCst); // c:2116

    // c:2118-2120 — `amatches = oamatches; popheap();`
    popheap();
    crate::ported::options::opt_state_set("extendedglob", extendedglob); // c:2121 opts[EXTENDEDGLOB] = extendedglob

    // c:2123 — `return (noselect < 0 ? 0 : noselect);`. noselect == -1 means
    // "interactive mode needs to reset the selection list" (c:38); the hook
    // still reports success (0) to the caller. Returning the raw -1 made
    // `comp_list_matches` see a non-zero (truthy) hook result on every
    // interactive redraw.
    let ns = NOSELECT.load(Ordering::SeqCst);
    if ns < 0 {
        0
    } else {
        ns
    } // c:2123
}

/// Port of `static int onlnct` from `Src/Zle/complist.c:1992`. Saved
/// `nlnct` from the previous `complistmatches` call so the incremental
/// `singledraw` path can detect frame-boundary equality.
pub static ONLNCT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1); // c:1992

/// Port of `adjust_mcol(int wish, Cmatch ***tabp, Cmgroup **grp)` from Src/Zle/complist.c:2127.
/// `tabp` / `grp` are indices into `mtab` / `mgtab` (C's pointers into
/// those arrays); `grp` is `None` for C's NULL. Moves `mcol` to the
/// nearest unmarked, non-empty cell of the row; returns 1 when the row
/// has none.
pub fn adjust_mcol(wish: i32, tabp: &mut i32, grp: Option<&mut i32>) -> i32 {
    // c:2127
    let mcols = MCOLS.load(Ordering::SeqCst);
    let mcol = MCOL.load(Ordering::SeqCst);
    // `!matchtab[i] || mmarked(matchtab[i])` — c:1766/1822 mark exactly the
    // CMF_DUMMY cells; an empty cell reads as NULL.
    let skipcell = |i: i32| -> bool {
        if i < 0 {
            return true;
        }
        match MTAB.lock().unwrap().get(i as usize).cloned().flatten() {
            None => true,
            Some(a) => (a.flags & crate::ported::zle::comp_h::CMF_DUMMY) != 0,
        }
    };
    let matchtab = *tabp - mcol; // c:2131 matchtab -= mcol

    let mut p = wish; // c:2133
    while p >= 0 && skipcell(matchtab + p) {
        p -= 1;
    }
    let mut n = wish; // c:2134
    while n < mcols && skipcell(matchtab + n) {
        n += 1;
    }
    if n == mcols {
        n = -1; // c:2135-2136
    }

    let c;
    if p < 0 {
        // c:2138
        if n < 0 {
            return 1; // c:2139-2140
        }
        c = n; // c:2141
    } else if n < 0 {
        c = p; // c:2143
    } else {
        c = if (mcol - p) < (n - mcol) { p } else { n }; // c:2145
    }

    *tabp = matchtab + c; // c:2147
    if let Some(g) = grp {
        *g = *g + c - mcol; // c:2149
    }

    MCOL.store(c, Ordering::SeqCst); // c:2151

    0 // c:2153
}

/// Port of `struct menustack` from `Src/Zle/complist.c:2159`. Saved
/// menu-select snapshot — the menu-stack chain `domenuselect` pushes
/// on entry and pops on exit so nested menu invocations restore
/// previous state.
#[derive(Default)]
#[allow(non_camel_case_types)]
pub struct menustack {
    // c:2159
    /// Saved zleline contents.
    pub line: String, // c:2161
    /// Brace-info head + tail. C uses `Brinfo` (linked-list head).
    /// Rust port snapshots the BRBEG/BREND globals (in compcore.rs)
    /// by cloning the full Brinfo struct out so the menustack pop
    /// can restore them. None when the brinfo list was empty.
    pub brbeg: Option<Box<crate::ported::zle::comp_h::Brinfo>>, // c:2162
    pub brend: Option<Box<crate::ported::zle::comp_h::Brinfo>>, // c:2163
    /// Brace-info counts.
    pub nbrbeg: i32,                  // c:2164
    pub nbrend: i32,                                            // c:2164
    /// Cursor + acceptance + match counts + menu line + line begin
    /// + nolist flag.
    pub cs: i32, // c:2165
    pub acc: i32,                                               // c:2165
    pub nmatches: i32,                                          // c:2165
    pub mline: i32,                                             // c:2165
    pub mlbeg: i32,                                             // c:2165
    pub nolist: i32,                                            // c:2165
    /// Original line state before menu entry.
    pub origline: String, // c:2172
    pub origcs: i32,                                            // c:2173
    pub origll: i32,                                            // c:2173
    /// Interactive-mode status line.
    pub status: String,    // c:2180
    /// Mode discriminator (interactive vs search).
    pub mode: i32, // c:2181
}

/// Port of `struct menusearch` from `Src/Zle/complist.c:2186`. Per-step
/// state for incremental match-search inside the menu — back-stack so
/// backspace can undo one step.
#[derive(Default)]
#[allow(non_camel_case_types)]
pub struct menusearch {
    // c:2186
    /// The search string accumulator.
    pub str: String, // c:2188
    /// Saved line + column.
    pub line: i32, // c:2189
    pub col: i32, // c:2190
    /// Direction (1 = forward, 0 = backward).
    pub back: i32, // c:2191
    /// Search-state discriminator (`MS_OK`/`MS_FAILED`/`MS_WRAPPED`).
    pub state: i32, // c:2192
    /// Cursor pointer into the current Cmatch row (index into mtab).
    pub ptr: usize, // c:2193
}

/// Port of `MS_OK` from `Src/Zle/complist.c:2196`. Search step landed
/// on a match.
pub const MS_OK: i32 = 0; // c:2196
/// Port of `MS_FAILED` from `complist.c:2197`. Search step found no match.
pub const MS_FAILED: i32 = 1; // c:2197
/// Port of `MS_WRAPPED` from `complist.c:2198`. Search wrapped past edge.
pub const MS_WRAPPED: i32 = 2; // c:2198

/// Port of `MAX_STATUS` from `Src/Zle/complist.c:2200`. Max bytes the
/// menu-status line shows.
pub const MAX_STATUS: usize = 128; // c:2200

/// Port of `setmstatus(char *status, char *sline, int sll, int scs, int *csp, int *llp, int *lenp)` from Src/Zle/complist.c:2203.
/// WARNING: param names don't match C — Rust=(_status, _sline, _scs, _np, _nl, _nc) vs C=(status, sline, sll, scs, csp, llp, lenp)
/// Port of `static char *setmstatus(char *status, char *sline, int sll,
/// int scs, int *csp, int *llp, int *lenp)` from
/// `Src/Zle/complist.c:2203`. Formats the menu-select status line
/// (`interactive: <prefix>[]<suffix>`) capped at MAX_STATUS-14 width.
/// When `csp` is non-NULL, captures the current zle line for restore.
/// ```c
/// static char *
/// setmstatus(char *status, char *sline, int sll, int scs,
///            int *csp, int *llp, int *lenp)
/// {
///     char *p, *s, *ret = NULL;
///     int pl, sl, max;
///     METACHECK();
///     if (csp) {
///         *csp = zlemetacs; *llp = zlemetall; *lenp = lastend - wb;
///         ret = dupstring(zlemetaline);
///         p = zhalloc(zlemetacs - wb + 1);
///         strncpy(p, zlemetaline + wb, zlemetacs - wb);
///         p[zlemetacs - wb] = '\0';
///         if (lastend < zlemetacs) s = "";
///         else { s = zhalloc(lastend - zlemetacs + 1);
///                strncpy(s, zlemetaline + zlemetacs, lastend - zlemetacs);
///                s[lastend - zlemetacs] = '\0'; }
///         zlemetacs = 0; foredel(zlemetall, CUT_RAW);
///         spaceinline(sll); memcpy(zlemetaline, sline, sll);
///         zlemetacs = scs;
///     } else { p = complastprefix; s = complastsuffix; }
///     pl = strlen(p); sl = strlen(s);
///     max = (zterm_columns < MAX_STATUS ? zterm_columns : MAX_STATUS) - 14;
///     if (max > 12) {
///         int h = (max - 2) >> 1;
///         strcpy(status, "interactive: ");
///         if (pl > h - 3) { strcat(status, "..."); strcat(status, p + pl - h - 3); }
///         else strcat(status, p);
///         strcat(status, "[]");
///         if (sl > h - 3) { strncat(status, s, h - 3); strcat(status, "..."); }
///         else strcat(status, s);
///     }
///     return ret;
/// }
/// ```
pub fn setmstatus(
    // c:2203
    status: &mut String,
    sline: &str,
    sll: i32,
    scs: i32,
    csp: Option<&mut i32>,
    llp: Option<&mut i32>,
    lenp: Option<&mut i32>,
) -> Option<String> {
    use std::sync::atomic::Ordering;

    let mut ret: Option<String> = None; // c:2206

    let zlemetacs = ZLEMETACS.load(Ordering::SeqCst);
    let zlemetall = ZLEMETALL.load(Ordering::SeqCst);
    let lastend = crate::ported::zle::compcore::LASTEND.load(Ordering::SeqCst);
    let wb = crate::ported::zle::compcore::WB.load(Ordering::SeqCst);

    let mut p: String;
    let mut s: String;

    if let Some(csp_ref) = csp {
        // c:2211
        *csp_ref = zlemetacs; // c:2212
        if let Some(llp_ref) = llp {
            *llp_ref = zlemetall;
        } // c:2213
        if let Some(lenp_ref) = lenp {
            *lenp_ref = lastend - wb;
        } // c:2214

        let zml = ZLEMETALINE
            .get()
            .and_then(|m| m.lock().ok().map(|g| g.clone()))
            .unwrap_or_default();
        ret = Some(zml.clone()); // c:2216 dupstring(zlemetaline)

        // c:2218-2220 — p = zlemetaline[wb..zlemetacs]
        let wb_u = wb.max(0) as usize;
        let cs_u = zlemetacs.max(0) as usize;
        p = zml.get(wb_u..cs_u).unwrap_or("").to_string();

        // c:2221-2227 — s = zlemetaline[zlemetacs..lastend] or empty
        if lastend < zlemetacs {
            // c:2221
            s = String::new(); // c:2222
        } else {
            let le_u = lastend.max(0) as usize;
            s = zml.get(cs_u..le_u).unwrap_or("").to_string(); // c:2224-2226
        }

        // c:2228-2232 — replace line with sline.
        ZLEMETACS.store(0, Ordering::SeqCst); // c:2228
                                              // c:2229 — `foredel(zlemetall, CUT_RAW)`. The flag is REQUIRED on a
                                              // metafied line: without it foredel takes the non-raw path and
                                              // deletes NOTHING, so the `spaceinline` + copy below appended the
                                              // saved line's head onto the text already there and left the tail as
                                              // NUL padding — the command row rendered `cd /sbin^@^@^@^@` where zsh
                                              // restores `cd /s`.
        foredel(zlemetall, crate::ported::zle::zle_h::CUT_RAW); // c:2229
        spaceinline(sll); // c:2230
        if let Some(zml_mutex) = ZLEMETALINE.get() {
            if let Ok(mut g) = zml_mutex.lock() {
                if g.len() >= sll as usize {
                    let head: String = sline.chars().take(sll as usize).collect();
                    g.replace_range(..sll as usize, &head); // c:2231 memcpy
                } else {
                    *g = sline.chars().take(sll as usize).collect();
                }
            }
        }
        // c:2230-2231 — on return from `spaceinline(sll)` + the memcpy the
        // metafied line is exactly `sll` bytes long, so C's `zlemetall == sll`
        // (in metafied mode `zlell` IS `zlemetall`, so `foredel`/`spaceinline`
        // maintain it). zshrs's `spaceinline`/`foredel` only track the char
        // `ZLELL`, leaving `ZLEMETALL` at the 0 `foredel` reached — which reads
        // as "line not metafied" everywhere else, including `docomplete`'s
        // exit bridge (zle_tricky.rs:1134). That bridge then skipped its
        // `unmetafy_line()` and copied the EMPTY `compcore::ZLELINE` into the
        // editor, blanking the command row on `tab,tab,s,ctrl-g`.
        ZLEMETALL.store(sll, Ordering::SeqCst);
        ZLEMETACS.store(scs, Ordering::SeqCst); // c:2232
    } else {
        // c:2233
        // c:2234-2235 — p = complastprefix; s = complastsuffix
        p = crate::ported::zle::complete::COMPLASTPREFIX
            .get_or_init(|| std::sync::Mutex::new(String::new()))
            .lock()
            .unwrap()
            .clone();
        s = crate::ported::zle::complete::COMPLASTSUFFIX
            .get_or_init(|| std::sync::Mutex::new(String::new()))
            .lock()
            .unwrap()
            .clone();
    }

    let pl = p.len() as i32; // c:2237
    let sl = s.len() as i32; // c:2238
    let zterm_columns = adjustcolumns() as i32;
    let max = if zterm_columns < MAX_STATUS as i32 {
        // c:2239
        zterm_columns
    } else {
        MAX_STATUS as i32
    } - 14;

    if max > 12 {
        // c:2241
        let h = (max - 2) >> 1; // c:2242

        status.clear();
        status.push_str("interactive: "); // c:2244
        if pl > h - 3 {
            // c:2245
            status.push_str("..."); // c:2246
                                    // c:2247 — `strcat(status, p + pl - h + 3);`. The offset is
                                    // `pl - h + 3`, NOT `pl - h - 3`: the "..." already accounts for
                                    // three columns, so the kept tail is `h - 3` bytes long. The
                                    // minus-3 form kept `h + 3` bytes and pushed the interactive
                                    // status line six columns past zsh's.
            let mut skip = (pl - h + 3).max(0) as usize;
            while skip < p.len() && !p.is_char_boundary(skip) {
                skip += 1;
            }
            status.push_str(&p[skip.min(p.len())..]); // c:2247
        } else {
            status.push_str(&p); // c:2249
        }
        status.push_str("[]"); // c:2251
        if sl > h - 3 {
            // c:2252
            let take = (h - 3).max(0) as usize;
            status.push_str(&s.chars().take(take).collect::<String>()); // c:2253
            status.push_str("..."); // c:2254
        } else {
            status.push_str(&s); // c:2256
        }
    }
    ret // c:2258
}

/// Port of `msearchpush(Cmatch **p, int back)` from Src/Zle/complist.c:2266.
/// `p` is the index of the current cell in `mtab`.
pub fn msearchpush(p: i32, back: i32) {
    // c:2266
    // c:2268-2278 — push the current search string, line, column,
    // direction, state and cell onto `msearchstack`.
    MSEARCHSTACK.lock().unwrap().push(menusearch {
        str: MSEARCHSTR.lock().unwrap().clone(),   // c:2272
        line: MLINE.load(Ordering::SeqCst),        // c:2273
        col: MCOL.load(Ordering::SeqCst),          // c:2274
        back,                                      // c:2275
        state: MSEARCHSTATE.load(Ordering::SeqCst), // c:2276
        ptr: p.max(0) as usize,                    // c:2277
    });
}

/// Direct port of `int *msearchpop(int *backp)` from
/// `Src/Zle/complist.c:2281`.
///
/// Pops one [`menusearch`] frame off [`MSEARCHSTACK`] and restores
/// the per-frame state into `MSEARCHSTR` / `MLINE` / `MCOL` /
/// `MSEARCHSTATE`. Returns the `back` flag of the popped frame so
/// callers can re-run the search in the original direction.
/// Port of `msearchpop()` from `Src/Zle/complist.c:2281`.
pub fn msearchpop() -> i32 {
    let mut stack = MSEARCHSTACK.lock().unwrap();
    // c:2284 — `if (!s) return NULL;` (empty stack → no-op).
    let popped = match stack.pop() {
        Some(s) => s,
        None => return 0,
    };
    // c:2289-2293 — restore msearchstr / mline / mcol / msearchstate.
    *MSEARCHSTR.lock().unwrap() = popped.str.clone();
    MLINE.store(popped.line, Ordering::Relaxed);
    MCOL.store(popped.col, Ordering::Relaxed);
    MSEARCHSTATE.store(popped.state, Ordering::Relaxed);
    // c:2294-2295 — return the back direction so caller can re-search.
    popped.back
}

/// Port of `static Cmatch **msearch(Cmatch **ptr, char *ins, int back,
/// int rep, int *wrapp)` from `Src/Zle/complist.c:2302`. Walks the
/// `mtab[][]` matrix forward (or backward when `back`) from the
/// current cursor, looking for a Cmatch whose display string
/// contains `msearchstr`. Returns the `mtab` index of the match
/// (C's `Cmatch **`), or -1 for NULL, wrapping around once when the
/// end is reached.
/// Port of `msearch()` from `Src/Zle/complist.c:2302`.
pub fn msearch(ptr: i32, ins: Option<&str>, back: i32, rep: i32, wrapp: &mut i32) -> i32 {
    // c:2302
    let mcols = MCOLS.load(Ordering::SeqCst);
    let mut x = MCOL.load(Ordering::SeqCst); // c:2305
    let mut y = MLINE.load(Ordering::SeqCst); // c:2305
    let mut wrap = 0i32; // c:2306
    let owrap = MSEARCHSTATE.load(Ordering::SeqCst) & MS_WRAPPED; // c:2306
    let nlines = listdat
        .get()
        .and_then(|m| m.lock().ok().map(|g| g.nlines))
        .unwrap_or(0);
    // `mtab[i]` — out-of-range cells read as NULL.
    let cell = |i: i32| -> Option<Cmatch> {
        if i < 0 {
            return None;
        }
        MTAB.lock().unwrap().get(i as usize).cloned().flatten()
    };

    msearchpush(ptr, back); // c:2308

    if let Some(s) = ins {
        MSEARCHSTR.lock().unwrap().push_str(s); // c:2310 dyncat
    }
    let (mut ex, mut ey) = if back != 0 {
        (mcols - 1, -1) // c:2312-2313
    } else {
        (0, nlines) // c:2315-2316
    };
    let mut p = ptr; // c:2318 p = mtab + (mline * mcols) + mcol
    let mut l_gnum: Option<i32> = None; // c:2303 l = NULL
    let mut rep = rep != 0;
    if rep {
        l_gnum = cell(p).map(|c| c.gnum); // c:2320 l = *p
    }
    let needle = MSEARCHSTR.lock().unwrap().clone();
    loop {
        // c:2322
        if !rep {
            if let Some(m) = cell(p) {
                // c:2323 mtunmark(*p) && *p != l
                if l_gnum != Some(m.gnum) {
                    l_gnum = Some(m.gnum); // c:2324
                    let hay = m
                        .disp
                        .as_deref()
                        .unwrap_or_else(|| m.str.as_deref().unwrap_or("")); // c:2327
                    if hay.contains(needle.as_str()) {
                        MCOL.store(x, Ordering::SeqCst); // c:2328
                        MLINE.store(y, Ordering::SeqCst); // c:2329
                        return p; // c:2331
                    }
                }
            }
        }
        rep = false; // c:2336
        if back != 0 {
            // c:2338-2342
            p -= 1;
            x -= 1;
            if x < 0 {
                x = mcols - 1;
                y -= 1;
            }
        } else {
            // c:2343-2348
            p += 1;
            x += 1;
            if x == mcols {
                x = 0;
                y += 1;
            }
        }
        if x == ex && y == ey {
            // c:2350
            if back != 0 {
                x = mcols - 1;
                y = nlines - 1;
                p = y * mcols + x; // c:2352-2354
            } else {
                x = 0;
                y = 0;
                p = 0; // c:2356-2357
            }
            ex = MCOL.load(Ordering::SeqCst); // c:2359
            ey = MLINE.load(Ordering::SeqCst); // c:2360
            if wrap != 0 || (x == ex && y == ey) {
                // c:2362
                MSEARCHSTATE.store(MS_FAILED | owrap, Ordering::SeqCst); // c:2363
                break; // c:2364
            }
            MSEARCHSTATE.fetch_or(MS_WRAPPED, Ordering::SeqCst); // c:2367
            wrap = 1; // c:2368
            *wrapp = 1; // c:2369
        }
    }
    -1 // c:2372 NULL
}

/// Port of `static char *msearchstr` from `Src/Zle/complist.c:2262`.
/// The accumulator string the menu-select incremental search is
/// currently matching against.
pub static MSEARCHSTR: std::sync::LazyLock<std::sync::Mutex<String>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(String::new())); // c:2262

/// Port of `static int msearchstate` from `Src/Zle/complist.c`. Search
/// state bitmask: `MS_OK` / `MS_FAILED` / `MS_WRAPPED`.
pub static MSEARCHSTATE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(MS_OK); // c:msearchstate

/// Port of `static Chdata fdat = NULL;` from `Src/Zle/complist.c:2385`.
/// C uses it for one thing only: to tell `domenuselect` that it is already
/// running further up the stack (c:2407), in which case the nested call
/// refreshes the outer frame's match set and returns 0. This port has no
/// Chdata threading through `runhookdef`, so the flag carries just that
/// on-the-stack bit; the c:2409-2412 field copy-back is unnecessary here
/// because the fields it refreshes live in the `amatches` / `nmatches` /
/// `nmessages` globals that every reader already consults directly.
pub static FDAT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:2385

/// Port of `static Menusearch msearchstack` from
/// `Src/Zle/complist.c:2263`. LIFO stack of `menusearch` frames so
/// `msearchpop` can rewind the incremental search by one char.
pub static MSEARCHSTACK: std::sync::LazyLock<std::sync::Mutex<Vec<menusearch>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(Vec::new())); // c:2263

/// Port of `static int domenuselect(Hookdef dummy, Chdata dat)` from
/// `Src/Zle/complist.c:2383`. Menu-select interactive key-loop:
/// reads keys via `getkeycmd`, navigates `mline`/`mcol` through the
/// `mtab[][]` matrix, dispatches widget actions (up/down/forward/
/// backward/accept/search/cancel), repaints via `complistmatches`.
/// WARNING: param names don't match C — Rust=() vs C=(dummy, dat)
/// Port of `domenuselect()` from `Src/Zle/complist.c:2383`.
pub fn domenuselect(
    _dummy: *mut crate::ported::zsh_h::hookdef,
    _dat: *mut std::ffi::c_void,
) -> i32 {
    // c:2383

    // c:2385-2396 — local declarations.
    let mut _i: i32 = 0; // c:2392
    let mut _acc: i32 = 0; // c:2392
    let mut _wishcol: i32 = 0; // c:2392
    let _setwish: i32 = 0; // c:2392
    let oe = crate::ported::zle::compcore::onlyexpl.load(Ordering::SeqCst); // c:2392
    let mut _wasnext: i32 = 0; // c:2392
    let _space: i32 = 0; // c:2393
    let _lbeg: i32 = 0; // c:2393
    let mut step: i32 = 1; // c:2393
    let _wrap: i32 = 0; // c:2393

    // c:2393 — `pl = nlnct`
    let _pl = (NLNCT.load(Ordering::SeqCst) - PROMPT_LAST_ROW.load(Ordering::SeqCst)).max(1);
    let _broken: i32 = 0; // c:2393
    let _first: i32 = 1; // c:2393
    let mut _nolist: i32 = 0; // c:2394
    let mut mode: i32 = 0; // c:2394
    let _modecs: i32 = 0; // c:2394
    let _modell: i32 = 0; // c:2394
    let _modelen: i32 = 0; // c:2394
    let _wasmeta: i32; // c:2394
    let mut status = String::new(); // c:2396

    // ===== zshrs bridge: the single-line-buffer invariant =====
    //
    // No C counterpart, and none is possible: C's `domenuselect`
    // (complist.c:2383) edits ONE line buffer. `zlemetaline` IS the editor's
    // line — the widgets it dispatches (`selfinsert` at c:2758, and the
    // `foredel`/`spaceinline` line rewrites at c:2455, c:2229, c:2665, c:2760,
    // c:3140) mutate exactly the buffer that `zrefresh` redisplays, so no
    // synchronisation is needed or expressible.
    //
    // This port SPLITS that buffer in two:
    //   * the COMPLETION buffer — `compcore::ZLEMETALINE` (metafied) and
    //     `compcore::ZLELINE`/`ZLECS`/`ZLELL` (unmetafied), which
    //     `compcore::unmetafy_line`/`metafy_line` convert between, and which
    //     everything in this file plus `docomplete` reads and writes;
    //   * the EDITOR buffer — `zle_main::ZLELINE`/`ZLECS`/`ZLELL`, which is
    //     what actually renders and what the ZLE widgets in `zle_misc` mutate.
    //
    // The two closures below re-establish "one buffer" at the only places the
    // split can be observed, and are the ONLY sync points in this function:
    //
    //   `push_line_to_editor` — the completion line became authoritative
    //   (domenuselect rewrote it, or the completion that led here did), so
    //   hand it to the editor. Folded into `set_zlemetaline` below so every
    //   whole-line rewrite in this function syncs by construction, called
    //   once more after `setmstatus` (c:2782), which performs the same
    //   rewrite internally, and once just before the selection loop (c:2483)
    //   for the match the completion inserted BEFORE this hook ran.
    //
    //   `with_editor_line` — a dispatched widget is about to run and will
    //   read/write the EDITOR buffer. Seed the editor from the completion
    //   line, run the widget, then take the result back. This wraps the whole
    //   interactive self-insert dispatch at c:2756-2761.
    //
    // Without them the typed filter character landed in a buffer the
    // surrounding code never read (`saveline` came back as the pre-keystroke
    // line: measured sll=4 for `cd /` where zsh had 5 for `cd /s`), and the
    // undo/backward-delete-char restore at c:2747-2790 rewrote a line the
    // editor never saw (`tab,tab,s,bs` left `cd /s` on the command row where
    // zsh shows `cd /`).
    let push_line_to_editor = || {
        // Read whichever half of the completion buffer is live. C's
        // domenuselect is metafied throughout (`METACHECK()` at c:2205), but
        // this port dips in and out of meta around `menucomplete`, so accept
        // both and convert with the canonical `stringaszleline` (the same call
        // `unmetafy_line` makes at compcore.rs:5264) rather than assuming the
        // metafied bytes are already valid editor chars.
        let meta = ZLEMETALINE
            .get()
            .and_then(|m| m.lock().ok().map(|g| g.clone()))
            .unwrap_or_default();
        let (chars, cs) = if !meta.is_empty() {
            let mut out_cs: i32 = 0;
            let v = crate::ported::zle::zle_utils::stringaszleline(
                &meta,
                ZLEMETACS.load(Ordering::SeqCst),
                None,
                None,
                Some(&mut out_cs),
            );
            (v, out_cs)
        } else {
            let v: Vec<char> = crate::ported::zle::compcore::ZLELINE
                .get_or_init(|| std::sync::Mutex::new(String::new()))
                .lock()
                .map(|g| g.chars().collect())
                .unwrap_or_default();
            (
                v,
                crate::ported::zle::compcore::ZLECS.load(Ordering::SeqCst),
            )
        };
        let ll = chars.len();
        if let Ok(mut g) = crate::ported::zle::zle_main::ZLELINE.lock() {
            *g = chars;
        }
        crate::ported::zle::zle_main::ZLECS.store((cs.max(0) as usize).min(ll), Ordering::SeqCst);
        crate::ported::zle::zle_main::ZLELL.store(ll, Ordering::SeqCst);
    };

    // Run `widget` with the EDITOR buffer standing in for C's single line
    // buffer: seed it from the unmetafied completion line, dispatch, then copy
    // the widget's result back. MUST be called between `unmetafy_line()` and
    // `metafy_line()` — that is the window in which C's widgets run (c:2756).
    let with_editor_line = |widget: &dyn Fn()| {
        push_line_to_editor();
        widget();
        let ed: String = crate::ported::zle::zle_main::ZLELINE
            .lock()
            .map(|g| g.iter().collect())
            .unwrap_or_default();
        let ed_ll = ed.chars().count() as i32;
        let ed_cs = crate::ported::zle::zle_main::ZLECS.load(Ordering::SeqCst) as i32;
        if let Ok(mut g) = crate::ported::zle::compcore::ZLELINE
            .get_or_init(|| std::sync::Mutex::new(String::new()))
            .lock()
        {
            *g = ed;
        }
        crate::ported::zle::compcore::ZLECS.store(ed_cs.clamp(0, ed_ll), Ordering::SeqCst);
        crate::ported::zle::compcore::ZLELL.store(ed_ll, Ordering::SeqCst);
    };

    // Replace the entire metafied ZLE line (`ZLEMETALINE`) with `content` and
    // move the metafied cursor to byte offset `cs`. This is the net effect of
    // C's recurring menu-select idiom
    //   `zlemetacs = 0; foredel(zlemetall, CUT_RAW); spaceinline(l);
    //    memcpy(zlemetaline, content, l); zlemetacs = cs;`
    // (complist.c:2455-2458, :2229-2232, :2665-2668, :2760-2765, :3140-3145),
    // which in C runs metafied (`zleline == zlemetaline`) so all three ops hit
    // one buffer, netting `zlemetaline = content`. zshrs SPLITS the buffers —
    // char `ZLELINE` vs byte `ZLEMETALINE` — and `spaceinline`/`foredel(0)` are
    // not meta-aware, so they mutated the WRONG (char) buffer while
    // `replace_range(..l)` overwrote only the first l bytes of `ZLEMETALINE`,
    // leaking `^@` NUL placeholders + any stale tail beyond l into the display
    // (e.g. `ls  ^@^@^@<stale>`), self-perpetuating across completions.
    // Reconstruct `ZLEMETALINE` directly. Kept a closure (not a fn) because
    // this composite has no single C counterpart for the build.rs port gate;
    // the real root fix is a meta-aware `spaceinline` (blocked by the
    // `RegionHighlight` `start_meta`/`end_meta` gap).
    let set_zlemetaline = |content: &str, cs: i32| {
        if let Some(m) = ZLEMETALINE.get() {
            if let Ok(mut g) = m.lock() {
                *g = content.to_string();
            }
        }
        ZLEMETALL.store(content.len() as i32, Ordering::SeqCst);
        ZLEMETACS.store(cs, Ordering::SeqCst);
        // zshrs bridge — see `push_line_to_editor` above. In C this rewrite
        // hits the buffer the editor redisplays; here it does not, so sync.
        push_line_to_editor();
    };

    // c:2398-2399 — bail-out when no previous list. `hasoldlist` is
    // the file-static at compcore.c:140 (ported as AtomicI32 in
    // compcore.rs:3462); set by `compprintlist` after populating
    // mtab/mgtab.
    if crate::ported::zle::compcore::hasoldlist.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        return 2; // c:2399
    }

    // c:2401-2403 — reset incremental search state.
    // c:2401 — `msearchstack = NULL;`. Dropping the stack is part of the
    // reset: without it the frames pushed by the PREVIOUS menu-select session
    // survive, so the first backward-delete-char of a fresh isearch popped a
    // stale frame and jumped the selection to wherever the last session left
    // off instead of no-oping.
    MSEARCHSTACK.lock().unwrap().clear(); // c:2401
    *MSEARCHSTR.lock().unwrap() = String::new(); // c:2402
    MSEARCHSTATE.store(MS_OK, Ordering::SeqCst); // c:2403

    crate::ported::signals::queue_signals(); // c:2406

    // c:2407-2415 —
    //   if (fdat || (dummy && (!(s = getsparam("MENUSELECT")) ||
    //                          (dat && dat->num < atoi(s))))) {
    //       if (fdat) { fdat->matches = dat->matches;
    //                   fdat->num = dat->num;
    //                   fdat->nmesg = dat->nmesg; }
    //       unqueue_signals();
    //       return 0;
    //   }
    //
    // Two independent bails, both previously MISSING from this port:
    //
    //   * `fdat` non-NULL — domenuselect is already on the stack (a nested
    //     completion re-entered it through the menu_start hook). C just
    //     refreshes the outer frame's match set and returns.
    //   * `dummy` non-NULL (i.e. we were called AS the `menu_start` hook,
    //     not directly by the `menu-select` widget at c:3512, which passes
    //     NULL for both args) AND either `$MENUSELECT` is unset — the user
    //     never asked for interactive selection — or there are fewer
    //     matches than the threshold it names.
    //
    // Without the second bail every ordinary TAB that starts menu
    // completion (GLOB_COMPLETE / `menu` styles / AUTO_MENU) fell into the
    // whole interactive selection loop, which exits with `2` and thereby
    // told `after_complete` (compcore.c:522-531) the menu had been ABORTED:
    // it then ran `foredel` + `inststr(origline)`, throwing away the match
    // that had just been inserted. Measured on
    // `--zstyle drop-menu.zsh --case 'cd /src' --sequences tab1`: the line
    // reverted from `cd /cores/` to `cd /src` while the list below it was
    // byte-identical to zsh's.
    //
    // Bridge notes for the two C pointers this port does not carry:
    //   * `dat` (Chdata) — `runhookdef` has no chdata plumbing, so the hook
    //     passes NULL. The C-visible value is non-NULL with
    //     `dat->num == nmatches` (compcore.c:513), so read that global for
    //     the `dat->num < atoi(s)` half. The c:2409-2412 copy-back into
    //     `fdat` is likewise a no-op here: the fields it refreshes
    //     (matches/num/nmesg) are read from the `amatches`/`nmatches`/
    //     `nmessages` globals by everything downstream, not from a captured
    //     struct.
    //   * `fdat` — modelled as the FDAT recursion flag below (c:2385).
    {
        let s = getsparam("MENUSELECT"); // c:2407
        let dummy_nonnull = !_dummy.is_null(); // c:2407 `dummy`
        let below_threshold = match &s {
            // c:2408 `dat && dat->num < atoi(s)` — C's atoi yields 0 for a
            // non-numeric value, so a junk MENUSELECT never bails here.
            Some(v) => {
                let n: i32 = v.trim().parse().unwrap_or(0);
                crate::ported::zle::compcore::nmatches.load(Ordering::SeqCst) < n
            }
            None => false,
        };
        if FDAT.load(Ordering::SeqCst) != 0 || (dummy_nonnull && (s.is_none() || below_threshold)) {
            unqueue_signals(); // c:2413
            return 0; // c:2414
        }
    }

    // !!! WARNING: RUST-ONLY HOOK — NO C COUNTERPART !!!
    //
    // C's ZLE has no autosuggestion, so `domenuselect` has nothing to tear
    // down here. zshrs does: `extensions/zle_fx.rs` keeps a fish-ported
    // suggestion in `$POSTDISPLAY` plus a grey `fg=8` attr for that span, and
    // it recomputes them from `zlecore()`'s post-dispatch hook
    // (zle_main.rs:1154). This loop never goes back through that dispatch —
    // it reads keys itself and calls `selfinsert`/`selfinsertunmeta` and
    // `menucomplete` directly (c:2756-2779) — so without this call the
    // suggestion computed for the PRE-TAB buffer stays live for the whole
    // menu while the buffer underneath it keeps growing. Measured over a pty
    // with `menu select=0 interactive`: typing `g`, TAB, `i` drew the command
    // row as `giit status` (buffer `gi` + stale grey ghost `it status`) while
    // the status row below it correctly read `interactive: gi[]`.
    //
    // Placed after every early return above so a `domenuselect` that bails
    // (no old list / already on the stack / below $MENUSELECT) leaves the
    // suggestion alone — only a loop that is really about to own the buffer
    // drops it. `zlecore` recomputes on the first widget after the loop ends.
    crate::zle_fx::on_completion_takeover();

    // c:2427-2432 — `if (zlemetaline != NULL) wasmeta = 1;
    //                else { wasmeta = 0; metafy_line(); }`.
    //
    // C's `zlemetaline != NULL` test has no direct Rust analog: this port
    // marks "meta-mode inactive" by zeroing `ZLEMETALL` in `unmetafy_line`
    // (compcore.rs:6601, c:1001-1002 `free(zlemetaline);
    // zlemetaline = NULL`), and `ZLEMETALL == 0` is exactly the stand-in the
    // port already uses for C's `if (zlemetaline == NULL) metafy_line()` in
    // `do_menucmp` (compcore.rs:477-485). The old `.get().is_some()` test
    // asked whether the OnceLock had ever been initialised — true for the
    // process lifetime — so c:2431's `metafy_line()` never ran.
    //
    // Only ONE caller reaches here unmetafied, and it is the one that was
    // unreachable until boot_ started registering the widget: the explicit
    // `menu-select` widget (c:3512 `domenuselect(NULL, NULL)`), which runs
    // AFTER `menucomplete` has finished its completion and unmetafied the
    // line. Skipping the metafy left `do_single` (c:2481 → compresult.c:1281)
    // rewriting an EMPTY completion buffer, so the first arrow-key move
    // replaced the whole command line with the bare match: measured
    // `cd /` + `menu-select` + Down giving `/Library/` where zsh gives
    // `cd /Library/`. The `menu_start` hook path arrives metafied
    // (`do_completion` metafies first), takes the wasmeta=1 arm, and is
    // untouched by this.
    _wasmeta = if crate::ported::zle::compcore::ZLEMETALL.load(Ordering::SeqCst) != 0 {
        1 // c:2428
    } else {
        crate::ported::zle::compcore::metafy_line(); // c:2431
        0 // c:2430
    };

    // c:2434-2440 — MENUSCROLL: step size for half-page jumps.
    if let Some(s) = getsparam("MENUSCROLL") {
        // c:2434
        let parsed: i32 = s.trim().parse().unwrap_or(0);
        if parsed == 0 {
            // c:2435
            let zterm_lines = adjustlines() as i32;
            // c:2436/2438 `nlnct`
            let nlnct =
                (NLNCT.load(Ordering::SeqCst) - PROMPT_LAST_ROW.load(Ordering::SeqCst)).max(1);
            step = (zterm_lines - nlnct) >> 1; // c:2436
        } else if parsed < 0 {
            // c:2437
            let zterm_lines = adjustlines() as i32;
            // c:2436/2438 `nlnct`
            let nlnct =
                (NLNCT.load(Ordering::SeqCst) - PROMPT_LAST_ROW.load(Ordering::SeqCst)).max(1);
            step = parsed + zterm_lines - nlnct;
            if step < 0 {
                step = 1;
            } // c:2439
        } else {
            step = parsed;
        }
    }

    // c:2441-2462 — MENUMODE: interactive / search-fwd / search-back.
    if let Some(s) = getsparam("MENUMODE") {
        // c:2441
        if s == "interactive" {
            // c:2442
            mode = 1; /* MM_INTER */
            // c:2453
            // c:2454-2458 — restore origline so the user sees what they typed.
            let origline = ORIGLINE
                .get()
                .and_then(|m| m.lock().ok().map(|g| g.clone()))
                .unwrap_or_default();
            // c:2455-2458 — reconstruct the line to `origline`, cursor at
            // `origcs`. See `set_zlemetaline` for why the C
            // foredel/spaceinline/memcpy idiom can't be used verbatim here.
            set_zlemetaline(&origline, ORIGCS.load(Ordering::SeqCst));
            let _ = setmstatus(&mut status, "", 0, 0, None, None, None); // c:2459
        } else if s.starts_with("search") {
            // c:2460
            mode = if s.contains("back") { 3 } else { 2 }; // c:2461 MM_BSEARCH / MM_FSEARCH
        }
    }

    // c:2470 — `selectlocalmap(mskeymap)` — switch to the menuselect
    // keymap so getkeycmd uses it for byte→widget resolution.
    let saved_localmap = {
        let g = crate::ported::zle::zle_keymap::LOCALKEYMAP.lock().unwrap();
        g.clone()
    };
    if let Some(mskeymap) = crate::ported::zle::zle_keymap::openkeymap("menuselect") {
        crate::ported::zle::zle_keymap::selectlocalmap(Some(mskeymap)); // c:2470
    }

    let _ = &saved_localmap; // C selectlocalmap(NULL) on exit, not a restore.

    // c:2465-2467 — MENUPROMPT status line + mhasstat flag.
    {
        // `mstatus = dupstring(getsparam("MENUPROMPT"))`: unset → NULL (no
        // status); set-but-empty → the default prompt; else the value.
        let mstatus = match getsparam("MENUPROMPT") {
            None => String::new(),
            Some(s) if s.is_empty() => "%SScrolling active: current selection at %p%s".to_string(),
            Some(s) => s,
        };
        MHASSTAT.store(if mstatus.is_empty() { 0 } else { 1 }, Ordering::SeqCst); // c:2467
        *MSTATUS.lock().unwrap() = mstatus;
    }
    // c:2464 — leave the signal-queued region the entry (c:2406) opened.
    unqueue_signals();
    // c:2468 — `fdat = dat;`. From here on a nested entry through the
    // menu_start hook takes the c:2407 bail instead of starting a second
    // selection loop. Cleared again at c:3489 (the single exit below).
    FDAT.store(1, Ordering::SeqCst);

    // ===== c:2385-2396 loop-local state =====
    let mut acc = 0i32; // c:2392
    let mut broken = 0i32; // c:2393
    let mut wishcol = 0i32; // c:2392
    let mut setwish = 0i32; // c:2392
    let mut wasnext = 0i32; // c:2392
    let mut lbeg = 0i32; // c:2393
    let mut first = 1i32; // c:2393
    let mut nolist = 0i32; // c:2394

    // c:2393 — `pl = nlnct`, captured once on entry; drives the scroll window
    // `space = zterm_lines - pl - mhasstat` (c:2519) which MUST agree with
    // `mlend` (c:2078). C's `nlnct` excludes the prompt's leading rows.
    let pl = (NLNCT.load(Ordering::SeqCst) - PROMPT_LAST_ROW.load(Ordering::SeqCst)).max(1);
    let mut do_last_key = 0i32; // c:2391
    let mut modeline: Option<String> = None; // c:2396
    let mut modecs = 0i32; // c:2394
    let mut modell = 0i32; // c:2394
    let mut modelen = 0i32; // c:2394
    let mut lastsearch: Option<String> = None; // c:2386 static lastsearch
    let mut p: i32 = 0; // C `Cmatch **p` — linear index into mtab
    let mut cmd: Option<crate::ported::zle::zle_thingy::Thingy> = None; // c:2389
    let mut goto_getk = false; // emulates C's `goto getk` (skip redraw+p-setup)
    let mut i_flag = 0i32; // c:2392 `i` — first-non-empty sentinel

    // c:2159 `struct menustack`: the ported `menustack` type (this file)
    // omits the `struct menuinfo info` snapshot and the amatches/pmatches/
    // lastmatches/lastlmatches group lists that C keeps in the same struct.
    // Rather than mutate that struct, the extra state rides alongside in a
    // local frame so push/pop restore stays faithful.
    struct MFrame {
        line: String,                                           // c:2161
        cs: i32,                                                // c:2165
        mline: i32,                                             // c:2165
        mlbeg: i32,                                             // c:2165
        info: crate::ported::zle::comp_h::Menuinfo,             // c:2167 struct menuinfo info
        amatches: Option<Vec<Cmgroup>>,                         // c:2168
        pmatches: Option<Vec<Cmgroup>>,                         // c:2168
        lastmatches: Option<Vec<Cmgroup>>,                      // c:2168
        lastlmatches: Option<Cmgroup>,                          // c:2168
        nolist: i32,                                            // c:2165
        acc: i32,                                               // c:2165
        brbeg: Option<Box<crate::ported::zle::comp_h::Brinfo>>, // c:2162
        brend: Option<Box<crate::ported::zle::comp_h::Brinfo>>, // c:2163
        nbrbeg: i32,                                            // c:2164
        nbrend: i32,                                            // c:2164
        nmatches: i32,                                          // c:2165
        origline: String,                                       // c:2172
        origcs: i32,                                            // c:2173
        origll: i32,                                            // c:2173
        status: String,                                         // c:2180
        mode: i32,                                              // c:2181
    }
    let mut u: Vec<MFrame> = Vec::new(); // c:2389 `Menustack u = NULL;`

    // Movement dispatch tokens — C reaches the equivalent code via gotos
    // (down:/up:/right:/left:/top:/bottom:); Rust models the cross-arm
    // jumps with a small state machine driven by this enum.
    #[derive(Clone, Copy, PartialEq)]
    enum Move {
        Down,
        Up,
        Right,
        Left,
        Top,
        Bottom,
        FwdWord,
        BwdWord,
        BlankFwd,
        BlankBwd,
        BegLine,
        EndLine,
    }

    // ---- mtab/mgtab cell accessors -------------------------------------
    // C works with `Cmatch **p` pointer arithmetic + the MMARK low-bit tag
    // (`mtmark`, c:128). The Rust mtab stores cloned `Cmatch` values with no
    // room for the tag, so `mmarked` is reconstructed from what the tag
    // encoded — see `skipcell` below. A `mtmark(NULL)` separator cell
    // (c:1443) is stored as `None`, which the callers treat exactly like C's
    // `!*p`.
    let cell = |i: i32| -> Option<Cmatch> {
        if i < 0 {
            return None;
        }
        MTAB.lock().unwrap().get(i as usize).cloned().flatten()
    };
    let gcell = |i: i32| -> Option<std::sync::Arc<Cmgroup>> {
        if i < 0 {
            return None;
        }
        MGTAB.lock().unwrap().get(i as usize).cloned().flatten()
    };
    // Combined `!*p || mmarked(*p)` skip predicate used across navigation.
    //
    // C sets the MMARK bit at exactly three sites, and nowhere else: the
    // explanation rows (c:1443 `mtab[mm + i] = mtmark(NULL)`) and the two
    // `if (m->flags & CMF_DUMMY)` arms of the match fill (c:1766-1768 for a
    // CMF_DISPLINE match, c:1822-1824 for a column cell). The unmarked arms
    // (c:1772-1774, c:1828-1830) store the plain `mp` across the match's
    // WHOLE width, so a wide match's continuation columns are NOT marked in
    // C — `forward-char`/`backward-char` step over them with the separate
    // `(mcol != omcol && *p == *op)` test (c:3189, c:3220), not with
    // `mmarked`. So the mark reduces to: the cell is empty, or its match
    // carries `CMF_DUMMY` (comp.h:141).
    //
    // This predicate used to reconstruct the mark from adjacency instead — a
    // cell whose in-row left neighbour shared its `gnum` was called marked —
    // which is a different set on both sides: it marked the continuation
    // columns C leaves clear, and it left the `compadd -E` description
    // dummies clear where C marks them. The second half is what broke
    // `menu select search`: `msearch` deliberately unmarks before testing
    // (c:2323 `mtunmark(*p)`) so a description CAN be the search hit, and
    // c:3392's `adjust_mcol(wishcol, &p, NULL)` is what then walks off that
    // dummy onto the real match in the same row (c:2134-2135). With the
    // dummies unmarked, `adjust_mcol` accepted the description cell and
    // `do_single` inserted the dummy's empty `str`, wiping the typed word.
    let skipcell = |i: i32| -> bool {
        if i < 0 {
            return true; // !*p
        }
        match MTAB.lock().unwrap().get(i as usize).cloned().flatten() {
            None => true, // !*p (real NULL or mtmark(NULL) separator)
            // c:1766/1822 — `if (m->flags & CMF_DUMMY)` is the only condition
            // under which the match fill marks a cell.
            Some(a) => (a.flags & crate::ported::zle::comp_h::CMF_DUMMY) != 0, // mmarked(*p)
        }
    };
    // `*a == *b` pointer-equality, resolved by unique match `gnum`.
    let same = |a: i32, b: i32| -> bool {
        match (cell(a), cell(b)) {
            (Some(x), Some(y)) => x.gnum == y.gnum,
            _ => false,
        }
    };
    // `adjust_mcol(wish, &p, NULL)` (complist.c:2127) adapted to
    // `(new_p, ret)`; ret==1 means "row is empty".
    let adjust_mcol = |wish: i32, pin: i32| -> (i32, i32) {
        let mut tab = pin;
        let ret = crate::ported::zle::complist::adjust_mcol(wish, &mut tab, None);
        (tab, ret)
    };
    // minfo.cur->gnum helper.
    let cur_gnum = || -> i32 {
        MINFO
            .get()
            .and_then(|g| g.lock().ok())
            .and_then(|g| g.cur.as_ref().map(|c| c.gnum))
            .unwrap_or(-1)
    };
    // Direct port of `do_menucmp(0)` (compresult.c:1253): step the menu
    // cursor `zmult` times through the amatches arrays via `valid_match`,
    // then re-insert with `do_single`.
    let do_menucmp0 = || {
        let mut zm = crate::ported::zle::compcore::ZMULT.load(Ordering::SeqCst);
        while zm != 0 {
            let ci = MINFO
                .get()
                .and_then(|g| g.lock().ok())
                .map(|g| g.cur_idx)
                .unwrap_or(0);
            let m = crate::ported::zle::compresult::valid_match(ci, 1);
            if let (Some(mm), Some(lk)) = (m, MINFO.get()) {
                if let Ok(mut mi) = lk.lock() {
                    mi.cur = Some(Box::new(mm)); // minfo.cur = valid_match(...)
                }
            }
            zm -= (if 0 < zm { 1 } else { 0 }) - (if zm < 0 { 1 } else { 0 });
        }
        let cur = MINFO
            .get()
            .and_then(|g| g.lock().ok())
            .and_then(|g| g.cur.as_ref().map(|c| (**c).clone()));
        if let Some(c) = cur {
            crate::ported::zle::compresult::do_single(&c); // do_single(*minfo.cur)

            // zshrs bridge — see `push_line_to_editor` above, and the identical
            // pairing at the c:3450 movement epilogue. `do_single` rewrites the
            // word in the COMPLETION buffer (`ZLEMETALINE`/`ZLEMETACS`,
            // compresult.rs:1412). In C that IS the buffer `zrefresh`
            // redisplays, so `do_menucmp`'s internal `do_single`
            // (compresult.c:1281) needs no sync. Here the two buffers are
            // separate, so without this push the new pick never reaches the
            // command line: measured `zsh --`, Tab ×3, Down, Down, Tab left the
            // editor showing `zsh --emulate` while the menu highlight had
            // already advanced to `--help`.
            push_line_to_editor();
        }
    };
    // `msearch(ptr, ins, back, rep, &wrap)` (complist.c:2302) adapted to
    // `(Option<index>, wrap)`.
    let msearch_fn = |pin: i32, ins: Option<&str>, back: bool, rep0: bool| -> (Option<i32>, i32) {
        let mut wrap = 0i32;
        let r = msearch(pin, ins, back as i32, rep0 as i32, &mut wrap);
        ((r >= 0).then_some(r), wrap)
    };

    NOSELECT.store(1, Ordering::SeqCst); // c:2471 `noselect = 1;`

    // c:2472-2481 — skip dummy / already-accepted matches before entering.
    loop {
        let cur = MINFO
            .get()
            .and_then(|g| g.lock().ok())
            .and_then(|g| g.cur.as_ref().map(|c| (**c).clone()));
        let (prebr, postbr) = MINFO
            .get()
            .and_then(|g| g.lock().ok())
            .map(|g| (g.prebr.clone(), g.postbr.clone()))
            .unwrap_or((None, None));
        let need = match cur {
            Some(c) => {
                let ma = crate::ported::zle::compcore::menuacc.load(Ordering::SeqCst);
                (ma != 0
                    && !crate::ported::zle::compresult::hasbrpsfx(
                        &c,
                        prebr.as_deref(),
                        postbr.as_deref(),
                    ))
                    || (c.flags & crate::ported::zle::comp_h::CMF_DUMMY) != 0
                    || ((c.flags & (CMF_NOLIST | crate::ported::zle::comp_h::CMF_MULT)) != 0
                        && c.str.as_deref().map_or(true, |s| s.is_empty()))
            }
            None => false,
        };
        if !need {
            break;
        }
        do_menucmp0(); // c:2481
    }

    // zshrs bridge — see `push_line_to_editor` above. The menu_start-hook
    // entry (compcore.c:517, after_complete) arrives with the first match
    // ALREADY inserted, by the `do_ambig_menu` → `do_menucmp` → `do_single`
    // chain that ran before the hook. In C that insertion landed in
    // `zlemetaline`, which IS the buffer the loop below redisplays, so no
    // sync exists or is expressible there. Here `do_single` wrote the
    // COMPLETION buffer and the EDITOR buffer still holds the pre-TAB line,
    // and this loop never returns to `docomplete`'s exit sync — it owns the
    // terminal from here — so the inserted match was never displayed.
    // Measured with `zstyle ':completion:*' menu yes select=0` on
    // `zsh -<TAB>`: zsh drew `zsh --aliases`, zshrs drew `zsh -` with a
    // byte-identical match list underneath. Placed after the c:2472-2481
    // skip loop so the pushed line includes whatever `do_menucmp0` stepped
    // to, and after the c:2454-2458 interactive restore (which syncs itself
    // through `set_zlemetaline`), so both modes display the buffer C would.
    push_line_to_editor();

    // c:2483-2488 — initial selection + geometry.
    MSELECT.store(cur_gnum(), Ordering::SeqCst); // c:2483
    MLINE.store(0, Ordering::SeqCst); // c:2484
    MLINES.store(999999, Ordering::SeqCst); // c:2485
    MLBEG.store(0, Ordering::SeqCst); // c:2486
    MOLBEG.store(-42, Ordering::SeqCst); // c:2487
    MTAB_BEEN_REALLOCATED.store(0, Ordering::SeqCst); // c:2488

    // c:2489 — `for (;;) { ... }`.
    loop {
        if !goto_getk {
            // c:2492-2503 — mline<0 or reallocated: re-scan mtab for the
            // selected match's row/col.
            if MLINE.load(Ordering::SeqCst) < 0 || MTAB_BEEN_REALLOCATED.load(Ordering::SeqCst) != 0
            {
                let mcols = MCOLS.load(Ordering::SeqCst);
                let mlines = MLINES.load(Ordering::SeqCst);
                let msel = MSELECT.load(Ordering::SeqCst);
                let mut idx = 0i32;
                let mut found_y = mlines;
                'yl: for y in 0..mlines {
                    let mut xx = mcols;
                    while xx > 0 {
                        if !skipcell(idx) {
                            if let Some(c) = cell(idx) {
                                if c.gnum == msel {
                                    MCOL.store(mcols - xx, Ordering::SeqCst); // c:2500
                                    found_y = y;
                                    break 'yl;
                                }
                            }
                        }
                        xx -= 1;
                        idx += 1;
                    }
                }
                if found_y < mlines {
                    MLINE.store(found_y, Ordering::SeqCst); // c:2505
                }
            }
            MTAB_BEEN_REALLOCATED.store(0, Ordering::SeqCst); // c:2507

            // c:2510-2516 — scroll the window up until mline is visible.
            while MLINE.load(Ordering::SeqCst) < MLBEG.load(Ordering::SeqCst) {
                let nb = MLBEG.load(Ordering::SeqCst) - step;
                MLBEG.store(nb, Ordering::SeqCst); // mlbeg -= step
                if nb < 0 {
                    MLBEG.store(0, Ordering::SeqCst);
                    if MLINE.load(Ordering::SeqCst) < 0 {
                        break;
                    }
                }
            }

            // c:2518-2528 — back mlbeg up onto a non-empty row.
            if MLBEG.load(Ordering::SeqCst) != 0 && lbeg != MLBEG.load(Ordering::SeqCst) {
                let cols = MCOLS.load(Ordering::SeqCst);
                let mut base = (MLBEG.load(Ordering::SeqCst) - 1) * cols;
                while MLBEG.load(Ordering::SeqCst) != 0 {
                    let mut c = cols;
                    let mut q = base;
                    while c > 0 {
                        if !skipcell(q) {
                            break;
                        }
                        q += 1;
                        c -= 1;
                    }
                    if c != 0 {
                        break;
                    }
                    base -= cols;
                    MLBEG.store(MLBEG.load(Ordering::SeqCst) - 1, Ordering::SeqCst);
                }
            }

            // c:2530-2532 — scroll down until mline fits in the window.
            let zterm_lines = adjustlines() as i32;
            let space = zterm_lines - pl - MHASSTAT.load(Ordering::SeqCst);
            if space > 0 {
                while MLINE.load(Ordering::SeqCst) >= MLBEG.load(Ordering::SeqCst) + space {
                    let nb = MLBEG.load(Ordering::SeqCst) + step;
                    MLBEG.store(nb, Ordering::SeqCst);
                    if nb + space > MLINES.load(Ordering::SeqCst) {
                        MLBEG.store(MLINES.load(Ordering::SeqCst) - space, Ordering::SeqCst);
                    }
                }
            }

            // c:2534-2547 — advance mlbeg forward onto a non-empty row.
            if lbeg != MLBEG.load(Ordering::SeqCst) {
                let cols = MCOLS.load(Ordering::SeqCst);
                let mut base = MLBEG.load(Ordering::SeqCst) * cols;
                while MLBEG.load(Ordering::SeqCst) < MLINES.load(Ordering::SeqCst) {
                    let mut c = cols;
                    let mut q = base;
                    while c > 0 {
                        if cell(q).is_some() {
                            break;
                        }
                        q += 1;
                        c -= 1;
                    }
                    if c != 0 {
                        break;
                    }
                    base += cols;
                    MLBEG.store(MLBEG.load(Ordering::SeqCst) + 1, Ordering::SeqCst);
                }
            }
            lbeg = MLBEG.load(Ordering::SeqCst); // c:2548

            crate::ported::zle::compcore::onlyexpl.store(0, Ordering::SeqCst); // c:2549
            SHOWINGLIST.store(-2, Ordering::SeqCst); // c:2550

            // c:2551 — first-time bell.
            if first != 0
                && LISTSHOWN.load(Ordering::SeqCst) == 0
                && isset(crate::ported::zsh_h::LISTBEEP)
            {
                crate::ported::utils::zbeep();
            }
            // c:2560-2566 — capture the pre-menu line for interactive mode.
            if first != 0 {
                modeline = Some(
                    ZLEMETALINE
                        .get()
                        .and_then(|m| m.lock().ok().map(|g| g.clone()))
                        .unwrap_or_default(),
                );
                modecs = ZLEMETACS.load(Ordering::SeqCst);
                modell = ZLEMETALL.load(Ordering::SeqCst);
                modelen = MINFO
                    .get()
                    .and_then(|g| g.lock().ok())
                    .map(|g| g.len)
                    .unwrap_or(0);
            }
            first = 0; // c:2567

            // c:2568-2584 — status line for interactive / isearch modes.
            if mode == 1 {
                *STATUSLINE.lock().unwrap() = Some(status.clone());
            } else if mode != 0 {
                let st = MSEARCHSTATE.load(Ordering::SeqCst);
                let failed = if st & MS_FAILED != 0 { "failed " } else { "" };
                let wrapped = if st & MS_WRAPPED != 0 { "wrapped " } else { "" };
                let dir = if mode == 2 { "" } else { " backward" };
                status = format!(
                    "{}{}isearch{}: {}",
                    failed,
                    wrapped,
                    dir,
                    MSEARCHSTR.lock().unwrap()
                );
                *STATUSLINE.lock().unwrap() = Some(status.clone());
            } else {
                *STATUSLINE.lock().unwrap() = None;
            }

            // c:2585-2589 — refresh (this fills mtab/mgtab + mmtabp).
            if NOSELECT.load(Ordering::SeqCst) < 0 {
                SHOWINGLIST.store(0, Ordering::SeqCst);
                CLEARLIST.store(0, Ordering::SeqCst);
                CLEARFLAG.store(1, Ordering::SeqCst);
            }
            zrefresh(); // c:2589
            *STATUSLINE.lock().unwrap() = None; // c:2590

            INSELECT.store(1, Ordering::SeqCst); // c:2591
            SELECTED.store(1, Ordering::SeqCst); // c:2592

            // c:2593-2600 — nothing selectable.
            let nosel = NOSELECT.load(Ordering::SeqCst);
            if nosel != 0 {
                if nosel < 0 {
                    NOSELECT.store(0, Ordering::SeqCst); // c:2596
                    goto_getk = true; // goto getk
                    continue;
                }
                broken = 1; // c:2598
                break; // c:2599
            }

            // c:2601-2608 — first-run: bail if the whole matrix is empty.
            if i_flag == 0 {
                let total = MCOLS.load(Ordering::SeqCst) * MLINES.load(Ordering::SeqCst);
                let mut k = total;
                let mut any = false;
                while k > 0 {
                    k -= 1;
                    if cell(k).is_some() {
                        any = true;
                        break;
                    }
                }
                if !any {
                    break; // c:2606
                }
                i_flag = 1;
            }

            // c:2610-2618 — current cell + wishcol tracking.
            p = MMTABP.load(Ordering::SeqCst) as i32; // c:2610 p = mmtabp
            if let Some(c) = cell(p) {
                let g = gcell(p);
                // c:2612-2613 — `minfo.cur = *p; minfo.group = *pg;`. In C both
                // fields are POINTERS into the group's match array / the
                // amatches list, so this single assignment IS the menu-cursor
                // move: whatever the arrow keys just selected becomes the
                // position `do_menucmp(0)` (c:3295, the Tab branch) advances
                // from on the next keystroke.
                //
                // This port splits that position in two (comp_h.rs:684-695):
                // the VALUE (`cur`/`group`) and the OFFSETS (`cur_idx`/
                // `group_idx`) that carry C's pointer arithmetic. Every other
                // writer sets all four together (compresult.rs:1443-1445,
                // 1471-1473, 2050-2051) — this site set only the values, so the
                // offsets kept whatever cell was current BEFORE the arrows.
                // `do_menucmp0` (complist.rs:4311) and `valid_match`
                // (compresult.c:1206) step from the offsets, so Tab after any
                // arrow-key movement resumed from the pre-arrow cell and the
                // repaint highlighted a match the command line did not hold.
                //
                // Resolve the offsets from the cell's `gnum`: it is unique per
                // match and is already what the mtab scan at c:2494 keys on.
                let (mut gidx, mut midx) = (-1i32, -1i32);
                if let Ok(groups) = crate::ported::zle::compcore::amatches
                    .get_or_init(|| std::sync::Mutex::new(Vec::new()))
                    .lock()
                {
                    'find_cell: for (gx, grp) in groups.iter().enumerate() {
                        for (mx, m) in grp.matches.iter().enumerate() {
                            if m.gnum == c.gnum {
                                gidx = gx as i32;
                                midx = mx as i32;
                                break 'find_cell;
                            }
                        }
                    }
                }
                if let Ok(mut mi) = MINFO
                    .get_or_init(|| {
                        std::sync::Mutex::new(crate::ported::zle::comp_h::Menuinfo::default())
                    })
                    .lock()
                {
                    mi.cur = Some(Box::new(c)); // c:2612 minfo.cur = *p
                                                // c:2613 minfo.group = *pg. `Menuinfo::group` owns its
                                                // group, so the mgtab handle is materialised here — once
                                                // per selection move, not once per painted cell.
                    mi.group = g.map(|grp| Box::new((*grp).clone()));
                    // The offsets half of the same assignment. Guarded: a cell
                    // whose match is not in `amatches` (stale mtab between
                    // rebuilds) must not reset the cursor to group 0 / match 0.
                    if gidx >= 0 {
                        mi.group_idx = gidx;
                        mi.cur_idx = midx;
                    }
                }
            }
            let cg = cur_gnum();
            if setwish != 0 {
                wishcol = MCOL.load(Ordering::SeqCst); // c:2619
            } else if MCOL.load(Ordering::SeqCst) > wishcol {
                // c:2620 — `while (mcol > 0 && p[-1] == minfo.cur)`
                while MCOL.load(Ordering::SeqCst) > 0 && cell(p - 1).map_or(false, |c| c.gnum == cg)
                {
                    MCOL.store(MCOL.load(Ordering::SeqCst) - 1, Ordering::SeqCst);
                    p -= 1;
                }
            } else if MCOL.load(Ordering::SeqCst) < wishcol {
                // c:2621 — `while (mcol < mcols-1 && p[1] == minfo.cur)`
                while MCOL.load(Ordering::SeqCst) < MCOLS.load(Ordering::SeqCst) - 1
                    && cell(p + 1).map_or(false, |c| c.gnum == cg)
                {
                    MCOL.store(MCOL.load(Ordering::SeqCst) + 1, Ordering::SeqCst);
                    p += 1;
                }
            }
            setwish = 0;
            wasnext = 0; // c:2622
        }
        goto_getk = false;

        // c:2626-2637 — getk: read one command.
        if do_last_key == 0 {
            crate::ported::zle::compcore::ZMULT.store(1, Ordering::SeqCst); // c:2627
            cmd = crate::ported::zle::zle_keymap::getkeycmd(); // c:2628
            // c:2629-2633 — `errflag &= ~ERRFLAG_INT;` an interrupt makes
            // getkeycmd return NULL and exits the loop below; the flag must
            // not propagate or the redraw after the menu is skipped.
            errflag.fetch_and(!crate::ported::zsh_h::ERRFLAG_INT, Ordering::SeqCst);
            if MTAB_BEEN_REALLOCATED.load(Ordering::SeqCst) != 0 {
                do_last_key = 1; // c:2635
                continue;
            }
        }
        do_last_key = 0; // c:2637
        let was_inter = mode == 1; // c:2639
        let name = cmd.as_ref().map(|t| t.nam.clone()).unwrap_or_default();

        let mut movement: Option<Move> = None;
        let mut wrap = 0i32;

        // ===== dispatch ladder (c:2641-3452) =====
        if name.is_empty() || name == "send-break" {
            // c:2644-2648 — `zbeep(); molbeg = -1; break;`. C leaves `broken`
            // ALONE here (only the top-of-loop `noselect` bail at c:2586 and
            // the unknown-widget arm at c:3414 ever set it). Setting it made
            // the tail return `!noselect ^ acc` == 1 instead of the
            // `(dat && !broken)` arm's `acc ? 1 : 2` == 2, and only a 2 makes
            // `after_complete` (compcore.c:522-531) restore `origline` and run
            // `clearlist = 1; invalidatelist()` — so aborting an interactive
            // menu with ^G left the match list painted on screen.
            crate::ported::utils::zbeep();
            MOLBEG.store(-1, Ordering::SeqCst);
            break;
        } else if nolist != 0
            && name != "undo"
            && (mode == 0
                || (name != "backward-delete-char"
                    && name != "self-insert"
                    && name != "self-insert-unmeta"))
        {
            // c:2648-2652
            crate::ported::zle::zle_keymap::ungetkeycmd();
            break;
        } else if name == "accept-line" || name == "accept-search" {
            // c:2653-2660
            if mode == 2 || mode == 3 {
                mode = 0;
                continue;
            }
            acc = 1;
            break;
        } else if name == "vi-insert" {
            // c:2661-2687
            if mode == 1 {
                mode = 0; // exit interactive — fall through to do_single.
            } else {
                mode = 1;
                let origline = ORIGLINE
                    .get()
                    .and_then(|m| m.lock().ok().map(|g| g.clone()))
                    .unwrap_or_default();
                // c:2661-2687 — reconstruct to `origline`; see `set_zlemetaline`.
                set_zlemetaline(&origline, ORIGCS.load(Ordering::SeqCst));
                let _ = setmstatus(&mut status, "", 0, 0, None, None, None);
                continue;
            }
        } else if name == "accept-and-infer-next-history"
            || (mode == 1 && (name == "self-insert" || name == "self-insert-unmeta"))
        {
            // c:2732-2820 — recursive interactive / accept-and-infer
            // completion. Push the current menu state, insert the typed
            // char, then re-run completion (`menucomplete`) with
            // `comprecursive = 1` so `docomplete`'s recursion guard
            // (zle_tricky.rs:712, which DOES honour comprecursive) admits
            // the nested call. The rebuilt match set is the list narrowed
            // by whatever the user has typed so far.
            use crate::ported::zle::compcore::{
                amatches as amatches_g, hasoldlist, iforcemenu, lastmatches as lastmatches_g,
                menuacc, nmatches as nmatches_g, pmatches as pmatches_g,
            };
            let is_infer = name == "accept-and-infer-next-history";

            // c:2688-2718 — push current state onto the menu stack `u`.
            let info = MINFO
                .get()
                .and_then(|g| g.lock().ok())
                .map(|g| g.clone())
                .unwrap_or_default();
            u.push(MFrame {
                line: ZLEMETALINE
                    .get()
                    .and_then(|m| m.lock().ok().map(|g| g.clone()))
                    .unwrap_or_default(),
                cs: ZLEMETACS.load(Ordering::SeqCst),
                mline: MLINE.load(Ordering::SeqCst),
                mlbeg: MLBEG.load(Ordering::SeqCst),
                info,
                amatches: amatches_g
                    .get()
                    .and_then(|m| m.lock().ok().map(|v| v.clone())), // c:2696
                pmatches: None,
                lastmatches: None,
                lastlmatches: None,
                nolist,
                acc: menuacc.load(Ordering::SeqCst),
                brbeg: crate::ported::zle::compcore::BRBEG
                    .get()
                    .and_then(|m| m.lock().ok())
                    .and_then(|g| g.clone()),
                brend: crate::ported::zle::compcore::BREND
                    .get()
                    .and_then(|m| m.lock().ok())
                    .and_then(|g| g.clone()),
                nbrbeg: NBRBEG.load(Ordering::SeqCst),
                nbrend: NBREND.load(Ordering::SeqCst),
                nmatches: nmatches_g.load(Ordering::SeqCst),
                origline: ORIGLINE
                    .get()
                    .and_then(|m| m.lock().ok().map(|g| g.clone()))
                    .unwrap_or_default(),
                origcs: ORIGCS.load(Ordering::SeqCst),
                origll: ORIGLL.load(Ordering::SeqCst),
                status: status.clone(),
                mode,
            });

            // c:2719-2731 — reset completion state for the nested run.
            crate::ported::zle::zle_tricky::MENUCMP.store(0, Ordering::SeqCst);
            menuacc.store(0, Ordering::SeqCst);
            hasoldlist.store(0, Ordering::SeqCst);
            if let Some(lk) = MINFO.get() {
                if let Ok(mut mi) = lk.lock() {
                    mi.cur = None; // c:2723 minfo.cur = NULL
                }
            }
            crate::ported::zle::zle_misc::fixsuffix(); // c:2724
            handleundo(); // c:2725
            crate::ported::zle::zle_tricky::VALIDLIST.store(0, Ordering::SeqCst); // c:2726
                                                                                  // c:2727 — amatches = pmatches = lastmatches = NULL.
            for g in [&amatches_g, &pmatches_g, &lastmatches_g] {
                if let Some(m) = g.get() {
                    if let Ok(mut v) = m.lock() {
                        v.clear();
                    }
                }
            }
            crate::ported::zle::compresult::invalidate_list(); // c:2728
            iforcemenu.store(1, Ordering::SeqCst); // c:2729
            COMPRECURSIVE.store(1, Ordering::SeqCst); // c:2730

            let mut saveline = String::new();
            let mut savell = 0i32;
            let mut savecs = 0i32;
            if !is_infer {
                // c:2740-2755 — restore origline, then insert the typed char.
                let origline = ORIGLINE
                    .get()
                    .and_then(|m| m.lock().ok().map(|g| g.clone()))
                    .unwrap_or_default();
                set_zlemetaline(&origline, ORIGCS.load(Ordering::SeqCst));
                // c:2756-2761 — selfinsert operates on the UNMETAFIED line
                // (zleline/zlecs); sync meta→non-meta, insert, then back.
                // `with_editor_line` is the bridge that makes the dispatched
                // widget see (and hand back) the same line C's single buffer
                // would have given it — see its definition above.
                crate::ported::zle::compcore::unmetafy_line();
                with_editor_line(&|| {
                    if name == "self-insert" {
                        crate::ported::zle::zle_misc::selfinsert(&[]); // c:2758
                    } else {
                        crate::ported::zle::zle_misc::selfinsertunmeta(&[]); // c:2760
                    }
                });
                crate::ported::zle::compcore::metafy_line();
                if let Some(lk) = MINFO.get() {
                    if let Ok(mut mi) = lk.lock() {
                        mi.len += 1; // c:2762
                        mi.end += 1; // c:2763
                    }
                }
                saveline = ZLEMETALINE
                    .get()
                    .and_then(|m| m.lock().ok().map(|g| g.clone()))
                    .unwrap_or_default();
                savell = crate::ported::zle::compcore::ZLEMETALL.load(Ordering::SeqCst);
                savecs = ZLEMETACS.load(Ordering::SeqCst);
                iforcemenu.store(-1, Ordering::SeqCst); // c:2768
            } else {
                mode = 0; // c:2770
            }

            // c:2776-2779 — nested completion assumes an unmetafied line;
            // the guard admits it via comprecursive.
            crate::ported::zle::compcore::unmetafy_line();
            crate::ported::zle::zle_tricky::menucomplete(&[]);
            crate::ported::zle::compcore::metafy_line();
            iforcemenu.store(0, Ordering::SeqCst); // c:2780

            if !is_infer {
                // c:2782-2784 — status = typed prefix + longest-match-so-far.
                //
                // The three out-params are what select setmstatus's `if (csp)`
                // branch (c:2211): it reads the prefix from the LIVE line
                // (`zlemetaline[wb..zlemetacs]`), which `menucomplete()` just
                // above has filled in with the inserted match, then restores
                // the saved line. Passing None took the `else` arm (c:2233)
                // and reported `complastprefix`/`complastsuffix` — only the
                // characters the user typed. Under `menu select interactive`,
                // `cd /<TAB><TAB>s` therefore showed `interactive: /s[]`
                // where zsh shows `interactive: /sbin[]`.
                modeline = setmstatus(
                    &mut status,
                    &saveline,
                    savell,
                    savecs,
                    Some(&mut modecs),
                    Some(&mut modell),
                    Some(&mut modelen),
                );
                // c:2785-2786 — "if we are completing a quoted word, by this
                // point we've lost track of this, so put we back where it
                // should be": `we = savecs;`. Without it the word end stayed
                // where the nested completion left it (before the typed
                // character), so the next selection move replaced only
                // wb..old-we and kept the filter text: `echo "<TAB><TAB>s`
                // then <Down> gave `echo "src/s` where zsh gives `echo "src/`.
                crate::ported::zle::compcore::WE.store(savecs, Ordering::SeqCst); // c:2786

                // zshrs bridge — `setmstatus` performs the same whole-line
                // rewrite `set_zlemetaline` does (c:2228-2232), restoring
                // `saveline` (the line as the user typed it) over the line
                // `menucomplete` just left the inserted match in. It is a free
                // function, so it cannot carry the sync `set_zlemetaline`
                // folds in — do it here. `docomplete` copies the COMPLETED
                // line into the editor buffer on its way out
                // (zle_tricky.rs:1137-1151), which runs BEFORE this restore,
                // so without this the command row kept showing the inserted
                // match (`cd /sbin`) while zsh shows the line as typed
                // (`cd /s`).
                //
                // Deliberately does NOT call `unmetafy_line()`: that clears
                // `ZLEMETALINE` and zeroes `ZLEMETALL`, leaving the loop
                // unmetafied where C stays metafied (`METACHECK()`, c:2205).
                // The next keystroke's undo-frame push (c:2691 `s->line =
                // dupstring(zlemetaline)`) then captured an EMPTY line, so
                // backward-delete-char restored nothing.
                push_line_to_editor();
            }

            // c:2785-2810 — nothing left after filtering.
            let has_cur = MINFO
                .get()
                .and_then(|g| g.lock().ok())
                .map(|g| g.cur.is_some())
                .unwrap_or(false);
            if nmatches_g.load(Ordering::SeqCst) < 1 || !has_cur {
                nolist = 1; // c:2786
                *STATUSLINE.lock().unwrap() = if mode == 1 {
                    Some(status.clone()) // c:2788 statusline = status
                } else {
                    None // c:2791
                };
                // c:2793-2809 — TWO arms, and this port only ever ran the first.
                // With messages pending the list is simply repainted; with NONE,
                // C tells the user the filter matched nothing:
                //     trashzle(); zsetterm(); tcout(TCCLEAREOD);
                //     fputs("no matches\r", shout); fflush(shout);
                //     tcmultout(TCUP, TCMULTUP, nlnct);
                //     showinglist = clearlist = 0; clearflag = 1; zrefresh();
                // Running the nmessages arm unconditionally meant interactive
                // menu-select silently swallowed the notice: typing a filter that
                // matches nothing left the status line alone where zsh prints
                // `no matches` (`pr` + Tab Tab s).
                if crate::ported::zle::compcore::nmessages.load(Ordering::SeqCst) != 0 {
                    SHOWINGLIST.store(-2, Ordering::SeqCst); // c:2794
                    zrefresh(); // c:2795
                    NOSELECT.store(-1, Ordering::SeqCst); // c:2796
                } else {
                    trashzle(); // c:2798
                    let _ = crate::ported::zle::zle_main::zsetterm(); // c:2799
                                                                      // c:2800-2801 — `if (tccan(TCCLEAREOD)) tcout(TCCLEAREOD);`
                    let can_cleareod = crate::ported::init::tclen
                        .lock()
                        .map(|t| t[TCCLEAREOD as usize] != 0)
                        .unwrap_or(false);
                    if can_cleareod {
                        tcout(TCCLEAREOD);
                    }
                    // c:2802-2803 — `fputs("no matches\r", shout); fflush(shout);`
                    let fd = SHTTY.load(Ordering::Relaxed);
                    let out = if fd >= 0 { fd } else { 1 };
                    let _ = crate::ported::utils::write_loop(out, b"no matches\r");
                    // c:2804 — `tcmultout(TCUP, TCMULTUP, nlnct);`
                    crate::ported::zle::zle_refresh::tcmultout(
                        crate::ported::zsh_h::TCUP,
                        crate::ported::zsh_h::TCMULTUP,
                        NLNCT.load(Ordering::SeqCst),
                    );
                    SHOWINGLIST.store(0, Ordering::SeqCst); // c:2805
                    CLEARLIST.store(0, Ordering::SeqCst);
                    CLEARFLAG.store(1, Ordering::SeqCst); // c:2806
                    zrefresh(); // c:2807
                    SHOWINGLIST.store(0, Ordering::SeqCst); // c:2808
                    CLEARLIST.store(0, Ordering::SeqCst);
                }
                *STATUSLINE.lock().unwrap() = None; // c:2810
                goto_getk = true;
                continue; // c:2812 goto getk
            }

            // c:2814-2819 — adopt the filtered match set.
            CLEARLIST.store(1, Ordering::SeqCst); // c:2814
            LISTSHOWN.store(1, Ordering::SeqCst);
            MSELECT.store(cur_gnum(), Ordering::SeqCst); // c:2815
            setwish = 1; // c:2816 setwish = 1
            wasnext = 1; // c:2816 wasnext = 1
            MLINE.store(0, Ordering::SeqCst); // c:2817
            MOLBEG.store(-42, Ordering::SeqCst); // c:2818
            continue; // c:2819
        } else if name == "accept-and-hold" || name == "accept-and-menu-complete" {
            // c:2688-2731
            if mode == 1 {
                let cur = MINFO
                    .get()
                    .and_then(|g| g.lock().ok())
                    .and_then(|g| g.cur.as_ref().map(|c| (**c).clone()));
                if let Some(lk) = MINFO.get() {
                    if let Ok(mut mi) = lk.lock() {
                        mi.cur = None;
                    }
                }
                if let Some(c) = &cur {
                    crate::ported::zle::compresult::do_single(c);
                }
                if let (Some(lk), Some(c)) = (MINFO.get(), cur) {
                    if let Ok(mut mi) = lk.lock() {
                        mi.cur = Some(Box::new(c));
                    }
                }
            }
            mode = 0;
            let info = MINFO
                .get()
                .and_then(|g| g.lock().ok())
                .map(|g| g.clone())
                .unwrap_or_default();
            u.push(MFrame {
                line: ZLEMETALINE
                    .get()
                    .and_then(|m| m.lock().ok().map(|g| g.clone()))
                    .unwrap_or_default(),
                cs: ZLEMETACS.load(Ordering::SeqCst),
                mline: MLINE.load(Ordering::SeqCst),
                mlbeg: MLBEG.load(Ordering::SeqCst),
                info,
                amatches: None, // c:2701 s->amatches = ... = NULL
                pmatches: None,
                lastmatches: None,
                lastlmatches: None,
                nolist,
                acc: crate::ported::zle::compcore::menuacc.load(Ordering::SeqCst),
                brbeg: crate::ported::zle::compcore::BRBEG
                    .get()
                    .and_then(|m| m.lock().ok())
                    .and_then(|g| g.clone()),
                brend: crate::ported::zle::compcore::BREND
                    .get()
                    .and_then(|m| m.lock().ok())
                    .and_then(|g| g.clone()),
                nbrbeg: NBRBEG.load(Ordering::SeqCst),
                nbrend: NBREND.load(Ordering::SeqCst),
                nmatches: crate::ported::zle::compcore::nmatches.load(Ordering::SeqCst),
                origline: ORIGLINE
                    .get()
                    .and_then(|m| m.lock().ok().map(|g| g.clone()))
                    .unwrap_or_default(),
                origcs: ORIGCS.load(Ordering::SeqCst),
                origll: ORIGLL.load(Ordering::SeqCst),
                status: status.clone(),
                mode,
            });
            crate::ported::zle::compresult::accept_last(); // c:2720
            handleundo();
            COMPRECURSIVE.store(1, Ordering::SeqCst); // c:2861
            do_menucmp0(); // c:2862 `do_menucmp(0)`
            MSELECT.store(cur_gnum(), Ordering::SeqCst);

            // c:2726-2739 — relocate the cursor onto the new selection.
            p -= MCOL.load(Ordering::SeqCst);
            MCOL.store(0, Ordering::SeqCst);
            let ol = MLINE.load(Ordering::SeqCst);
            let cg = cur_gnum();
            loop {
                MCOL.store(0, Ordering::SeqCst);
                let mcols = MCOLS.load(Ordering::SeqCst);
                let mut found = false;
                while MCOL.load(Ordering::SeqCst) < mcols {
                    if cell(p).map_or(false, |c| c.gnum == cg) {
                        found = true;
                        break;
                    }
                    MCOL.store(MCOL.load(Ordering::SeqCst) + 1, Ordering::SeqCst);
                    p += 1;
                }
                if found {
                    break;
                }
                MLINE.store(MLINE.load(Ordering::SeqCst) + 1, Ordering::SeqCst);
                if MLINE.load(Ordering::SeqCst) == MLINES.load(Ordering::SeqCst) {
                    MLINE.store(0, Ordering::SeqCst);
                    p -= MLINES.load(Ordering::SeqCst) * mcols;
                }
                if MLINE.load(Ordering::SeqCst) == ol {
                    break;
                }
            }
            if !cell(p).map_or(false, |c| c.gnum == cg) {
                // c:2740-2745
                NOSELECT.store(1, Ordering::SeqCst);
                CLEARLIST.store(1, Ordering::SeqCst);
                LISTSHOWN.store(1, Ordering::SeqCst);
                crate::ported::zle::compcore::onlyexpl.store(0, Ordering::SeqCst);
                complistmatches(std::ptr::null_mut(), std::ptr::null_mut());
                break;
            }
            setwish = 1; // c:2746
            continue;
        } else if name == "undo" || (mode == 1 && name == "backward-delete-char") {
            // c:2747-2790
            let frame = match u.pop() {
                Some(f) => f,
                None => break, // c:2751
            };
            handleundo();
            // c:2747-2790 — restore the undo frame's line; see `set_zlemetaline`.
            set_zlemetaline(&frame.line, frame.cs);
            crate::ported::zle::compcore::menuacc.store(frame.acc, Ordering::SeqCst);
            if let Ok(mut mi) = MINFO
                .get_or_init(|| {
                    std::sync::Mutex::new(crate::ported::zle::comp_h::Menuinfo::default())
                })
                .lock()
            {
                *mi = frame.info.clone(); // c:2762 memcpy(&minfo, &u->info, ...)
            }
            MLINE.store(frame.mline, Ordering::SeqCst);
            MLBEG.store(frame.mlbeg, Ordering::SeqCst);
            // c:2775-2782 — restore the saved match arrays when present.
            if let Some(am) = frame.amatches {
                if let Some(m) = crate::ported::zle::compcore::amatches.get() {
                    *m.lock().unwrap() = am;
                }
                if let (Some(pm), Some(m)) =
                    (frame.pmatches, crate::ported::zle::compcore::pmatches.get())
                {
                    *m.lock().unwrap() = pm;
                }
                if let (Some(lm), Some(m)) = (
                    frame.lastmatches,
                    crate::ported::zle::compcore::lastmatches.get(),
                ) {
                    *m.lock().unwrap() = lm;
                }
                if let Some(m) = crate::ported::zle::compcore::lastlmatches.get() {
                    *m.lock().unwrap() = frame.lastlmatches;
                }
                crate::ported::zle::compcore::nmatches.store(frame.nmatches, Ordering::SeqCst);
                crate::ported::zle::compcore::hasoldlist.store(1, Ordering::SeqCst);
                VALIDLIST.store(1, Ordering::SeqCst);
            }
            // c:2783-2788 — brace-info restore.
            if let Some(m) = crate::ported::zle::compcore::BRBEG.get() {
                *m.lock().unwrap() = frame.brbeg;
            }
            if let Some(m) = crate::ported::zle::compcore::BREND.get() {
                *m.lock().unwrap() = frame.brend;
            }
            NBRBEG.store(frame.nbrbeg, Ordering::SeqCst);
            NBREND.store(frame.nbrend, Ordering::SeqCst);
            if let Some(m) = ORIGLINE.get() {
                *m.lock().unwrap() = frame.origline.clone();
            }
            ORIGCS.store(frame.origcs, Ordering::SeqCst);
            ORIGLL.store(frame.origll, Ordering::SeqCst);
            status = frame.status.clone();
            mode = frame.mode;
            nolist = frame.nolist;

            CLEARLIST.store(1, Ordering::SeqCst); // c:2792
            setwish = 1;
            if let Some(m) = listdat.get() {
                if let Ok(mut g) = m.lock() {
                    g.valid = 0;
                }
            }
            MOLBEG.store(-42, Ordering::SeqCst);

            if nolist != 0 {
                // c:2797-2805 — nolist: just repaint + re-read a key.
                if mode == 1 {
                    *STATUSLINE.lock().unwrap() = Some(status.clone());
                } else {
                    *STATUSLINE.lock().unwrap() = None;
                }
                zrefresh();
                *STATUSLINE.lock().unwrap() = None;
                goto_getk = true;
                continue;
            }
            if mode != 0 {
                continue; // c:2807
            }
            // c:2747..fall-through — re-insert minfo.cur (C aims p at it).
            let cur = MINFO
                .get()
                .and_then(|g| g.lock().ok())
                .and_then(|g| g.cur.as_ref().map(|c| (**c).clone()));
            if let Some(c) = cur {
                crate::ported::zle::compresult::do_single(&c);
                MSELECT.store(c.gnum, Ordering::SeqCst);
            }
            continue;
        } else if name == "redisplay" {
            // c:2808-2812
            redisplay();
            MOLBEG.store(-42, Ordering::SeqCst);
            continue;
        } else if name == "clear-screen" {
            // c:2813-2817
            clearscreen();
            MOLBEG.store(-42, Ordering::SeqCst);
            continue;
        } else if name == "down-history"
            || name == "down-line-or-history"
            || name == "down-line-or-search"
            || name == "vi-down-line-or-history"
        {
            // c:2818-2848
            mode = 0;
            wrap = 0;
            movement = Some(Move::Down);
        } else if name == "up-history"
            || name == "up-line-or-history"
            || name == "up-line-or-search"
            || name == "vi-up-line-or-history"
        {
            // !!! RUST-ONLY — not in complist.c. `zshrs --fish`: up from the
            // first match of fish's pager (its first row and column) ends the
            // selection, the word back as typed and the list still shown
            // unselected (fish reader.rs UpLine: `selection_is_at_top` →
            // SelectionMotion::Deselect). `broken = 2` is the exit that keeps
            // the list (`after_complete`'s ret 3 restores the line only);
            // `__fish_deselected` tells the preamble's up/down widgets that
            // the next up or down selects again.
            if crate::extensions::emulation_startup::fish_mode()
                && gcell(p).and_then(|g| g.name.clone()).as_deref() == Some("fish")
                && cell(p).is_some_and(|m| m.rnum == 1)
            {
                MSELECT.store(-1, Ordering::SeqCst);
                crate::ported::params::setsparam("__fish_deselected", "1");
                acc = 0;
                broken = 2;
                break;
            }
            // c:2849-2884
            mode = 0;
            wrap = 0;
            movement = Some(Move::Up);
        } else if name == "emacs-forward-word"
            || name == "vi-forward-word"
            || name == "vi-forward-word-end"
            || name == "forward-word"
        {
            // c:2885-2913
            mode = 0;
            movement = Some(Move::FwdWord);
        } else if name == "emacs-backward-word"
            || name == "vi-backward-word"
            || name == "backward-word"
        {
            // c:2914-2942
            mode = 0;
            movement = Some(Move::BwdWord);
        } else if name == "beginning-of-history" {
            // c:2943-2963
            mode = 0;
            movement = Some(Move::Top);
        } else if name == "end-of-history" {
            // c:2964-2984
            mode = 0;
            movement = Some(Move::Bottom);
        } else if name == "forward-char" || name == "vi-forward-char" {
            // c:2985-3011
            mode = 0;
            wrap = 0;
            movement = Some(Move::Right);
        } else if name == "backward-char" || name == "vi-backward-char" {
            // c:3012-3046
            mode = 0;
            wrap = 0;
            movement = Some(Move::Left);
        } else if name == "beginning-of-buffer-or-history"
            || name == "beginning-of-line"
            || name == "beginning-of-line-hist"
            || name == "vi-beginning-of-line"
        {
            // c:3047-3058
            mode = 0;
            movement = Some(Move::BegLine);
        } else if name == "end-of-buffer-or-history"
            || name == "end-of-line"
            || name == "end-of-line-hist"
            || name == "vi-end-of-line"
        {
            // c:3059-3070
            mode = 0;
            movement = Some(Move::EndLine);
        } else if name == "vi-forward-blank-word" || name == "vi-forward-blank-word-end" {
            // c:3071-3089
            mode = 0;
            movement = Some(Move::BlankFwd);
        } else if name == "vi-backward-blank-word" {
            // c:3090-3108
            mode = 0;
            movement = Some(Move::BlankBwd);
        } else if name == "complete-word"
            || name == "expand-or-complete"
            || name == "expand-or-complete-prefix"
            || name == "menu-complete"
            || name == "menu-expand-or-complete"
            || name == "menu-select"
        {
            // c:3109-3153
            if mode == 1 {
                // Interactive: undo the inserted completion, keep the typed text.
                let ml = modeline.clone().unwrap_or_default();
                if let Some(m) = ORIGLINE.get() {
                    *m.lock().unwrap() = ml.clone();
                }
                ORIGCS.store(modecs, Ordering::SeqCst);
                ORIGLL.store(modell, Ordering::SeqCst);
                // c:3109-3153 — restore the pre-menu line `ml` (length modell,
                // captured together at c:2560-2566); see `set_zlemetaline`.
                set_zlemetaline(&ml, modecs);
                if let Some(lk) = MINFO.get() {
                    if let Ok(mut mi) = lk.lock() {
                        mi.len = modelen;
                    }
                }
                crate::ported::zle::compcore::WE.store(
                    crate::ported::zle::compcore::WB.load(Ordering::SeqCst) + modelen,
                    Ordering::SeqCst,
                );
            } else {
                mode = 0;
                COMPRECURSIVE.store(1, Ordering::SeqCst); // c:3294
                do_menucmp0(); // c:3295 `do_menucmp(0)`
                MSELECT.store(cur_gnum(), Ordering::SeqCst);
                setwish = 1;
                MLINE.store(-1, Ordering::SeqCst);
            }
            continue;
        } else if name == "reverse-menu-complete" {
            // c:3154-3163
            mode = 0;
            COMPRECURSIVE.store(1, Ordering::SeqCst); // c:3304
            crate::ported::zle::compcore::ZMULT.store(
                -crate::ported::zle::compcore::ZMULT.load(Ordering::SeqCst),
                Ordering::SeqCst,
            );
            do_menucmp0(); // c:3306 `do_menucmp(0)`
            MSELECT.store(cur_gnum(), Ordering::SeqCst);
            setwish = 1;
            MLINE.store(-1, Ordering::SeqCst);
            continue;
        } else if name == "history-incremental-search-forward"
            || name == "history-incremental-search-backward"
            || ((mode == 2 || mode == 3)
                && (name == "self-insert"
                    || name == "self-insert-unmeta"
                    || name == "bracketed-paste"))
        {
            // c:3164-3260 — incremental search in the menu.
            let op = p;
            let was = mode == 2 || mode == 3;
            let ins =
                name == "self-insert" || name == "self-insert-unmeta" || name == "bracketed-paste";
            let back = name == "history-incremental-search-backward";
            loop {
                let mut toins: Option<String> = None;
                if was {
                    p += wishcol - MCOL.load(Ordering::SeqCst);
                    MCOL.store(wishcol, Ordering::SeqCst);
                }
                if !ins {
                    if was {
                        let empty = MSEARCHSTR.lock().unwrap().is_empty();
                        if empty {
                            if let Some(ls) = lastsearch.clone() {
                                if back == (mode == 3) {
                                    *MSEARCHSTR.lock().unwrap() = ls;
                                    mode = 0;
                                }
                            }
                        }
                    } else {
                        *MSEARCHSTR.lock().unwrap() = String::new();
                        MSEARCHSTACK.lock().unwrap().clear();
                        MSEARCHSTATE.store(MS_OK, Ordering::SeqCst);
                    }
                } else {
                    if name == "self-insert-unmeta" {
                        fixunmeta();
                    }
                    if name == "bracketed-paste" {
                        toins = Some(bracketedstring());
                    } else {
                        let lc = crate::ported::zle::compcore::LASTCHAR.load(Ordering::SeqCst);
                        toins = Some(((lc as u8) as char).to_string());
                    }
                }
                let (np, wrapf) = msearch_fn(
                    p,
                    toins.as_deref(),
                    if ins { mode == 3 } else { back },
                    was && !ins,
                );
                if !ins {
                    mode = if back { 3 } else { 2 };
                }
                if !MSEARCHSTR.lock().unwrap().is_empty() {
                    lastsearch = Some(MSEARCHSTR.lock().unwrap().clone());
                }
                if let Some(npi) = np {
                    wishcol = MCOL.load(Ordering::SeqCst);
                    p = npi;
                }
                let (np2, _) = adjust_mcol(wishcol, p);
                p = np2;
                let cont = (back || name == "history-incremental-search-forward")
                    && np.is_some()
                    && wrapf == 0
                    && was
                    && same(p, op);
                if !cont {
                    break;
                }
            }
            // falls through to do_single at the bottom.
        } else if (mode == 2 || mode == 3) && name == "backward-delete-char" {
            // c:3261-3271 — pop one search step.
            let mut back = 1i32;
            let mut ptr: Option<i32> = None;
            {
                let mut st = MSEARCHSTACK.lock().unwrap();
                let info = st
                    .last()
                    .map(|s| (s.str.clone(), s.line, s.col, s.state, s.back, s.ptr));
                match info {
                    Some((str_, line, col, state, bk, pr)) => {
                        *MSEARCHSTR.lock().unwrap() = str_;
                        MLINE.store(line, Ordering::SeqCst);
                        MCOL.store(col, Ordering::SeqCst);
                        MSEARCHSTATE.store(state, Ordering::SeqCst);
                        if st.len() > 1 {
                            st.pop();
                        }
                        back = bk;
                        ptr = Some(pr as i32);
                    }
                    None => {
                        back = 1;
                        ptr = None;
                    }
                }
            }
            mode = if back != 0 { 3 } else { 2 };
            wishcol = MCOL.load(Ordering::SeqCst);
            if let Some(pi) = ptr {
                p = pi;
                let (np, _) = adjust_mcol(wishcol, p);
                p = np;
            }
            // falls through to do_single at the bottom.
        } else if name == "undefined-key" {
            // c:3272-3275
            mode = 0;
            continue;
        } else {
            // c:3276-3285 — unrecognised widget: push it back and exit.
            crate::ported::zle::zle_keymap::ungetkeycmd();
            // c:3278 `cmd->widget->flags & WIDGET_NCOMP`. C's `cmd` is the
            // live thingytab node, so a `zle -C` rebinding made after the
            // keymap was built (compinit's `zle -C delete-char-or-list
            // .delete-char-or-list _main_complete`) is what it reads. A keymap
            // slot here holds a CLONE taken at bind time — the default ^D slot
            // still carries the builtin's bare WIDGET_INT — so resolve the
            // widget through thingytab by name, as execzlefunc does.
            let ncomp = cmd
                .as_ref()
                .and_then(|t| {
                    crate::ported::zle::zle_thingy::thingytab()
                        .lock()
                        .ok()
                        .and_then(|tab| tab.get(&t.nam).and_then(|n| n.widget.clone()))
                        .or_else(|| t.widget.clone())
                })
                .map(|w| (w.flags & crate::ported::zle::zle_h::WIDGET_NCOMP) != 0)
                .unwrap_or(false);
            if ncomp {
                acc = 0;
                broken = 2;
            } else {
                acc = 1;
            }
            break;
        }

        // ===== movement resolution (the goto down/up/right/left/top/bottom
        //       state machine) + bottom-of-loop do_single (c:3286-3452) =====
        if let Some(mv0) = movement {
            let mut mv = mv0;
            'nav: loop {
                match mv {
                    Move::Down => {
                        // c:2822-2846
                        let omline = MLINE.load(Ordering::SeqCst);
                        let op = p;
                        loop {
                            if MLINE.load(Ordering::SeqCst) == MLINES.load(Ordering::SeqCst) - 1 {
                                if wrap & 2 != 0 {
                                    MLINE.store(omline, Ordering::SeqCst);
                                    p = op;
                                    break;
                                }
                                p -= MLINE.load(Ordering::SeqCst) * MCOLS.load(Ordering::SeqCst);
                                MLINE.store(0, Ordering::SeqCst);
                                wrap |= 1;
                            } else {
                                MLINE.store(MLINE.load(Ordering::SeqCst) + 1, Ordering::SeqCst);
                                p += MCOLS.load(Ordering::SeqCst);
                            }
                            let (np, r) = adjust_mcol(wishcol, p);
                            p = np;
                            if r != 0 {
                                continue;
                            }
                            if skipcell(p) {
                                continue;
                            }
                            break;
                        }
                        if wrap == 1 {
                            mv = Move::Right;
                            continue 'nav;
                        }
                        break 'nav;
                    }
                    Move::Up => {
                        // c:2853-2882
                        let omline = MLINE.load(Ordering::SeqCst);
                        let op = p;
                        loop {
                            if MLINE.load(Ordering::SeqCst) == 0 {
                                if wrap & 2 != 0 {
                                    MLINE.store(omline, Ordering::SeqCst);
                                    p = op;
                                    break;
                                }
                                MLINE.store(MLINES.load(Ordering::SeqCst) - 1, Ordering::SeqCst);
                                p += MLINE.load(Ordering::SeqCst) * MCOLS.load(Ordering::SeqCst);
                                wrap |= 1;
                            } else {
                                MLINE.store(MLINE.load(Ordering::SeqCst) - 1, Ordering::SeqCst);
                                p -= MCOLS.load(Ordering::SeqCst);
                            }
                            let (np, r) = adjust_mcol(wishcol, p);
                            p = np;
                            if r != 0 {
                                continue;
                            }
                            if skipcell(p) {
                                continue;
                            }
                            break;
                        }
                        if wrap == 1 {
                            if MCOL.load(Ordering::SeqCst) == wishcol {
                                mv = Move::Left;
                                continue 'nav;
                            }
                            wishcol = MCOL.load(Ordering::SeqCst);
                        }
                        break 'nav;
                    }
                    Move::Right => {
                        // c:2989-3010
                        let omcol = MCOL.load(Ordering::SeqCst);
                        let op = p;
                        loop {
                            if MCOL.load(Ordering::SeqCst) == MCOLS.load(Ordering::SeqCst) - 1 {
                                if wrap & 1 != 0 {
                                    p = op;
                                    MCOL.store(omcol, Ordering::SeqCst);
                                    break;
                                }
                                p -= MCOL.load(Ordering::SeqCst);
                                MCOL.store(0, Ordering::SeqCst);
                                wrap |= 2;
                            } else {
                                MCOL.store(MCOL.load(Ordering::SeqCst) + 1, Ordering::SeqCst);
                                p += 1;
                            }
                            if skipcell(p) {
                                continue;
                            }
                            if MCOL.load(Ordering::SeqCst) != omcol && same(p, op) {
                                continue;
                            }
                            break;
                        }
                        wishcol = MCOL.load(Ordering::SeqCst);
                        if wrap == 2 {
                            mv = Move::Down;
                            continue 'nav;
                        }
                        break 'nav;
                    }
                    Move::Left => {
                        // c:3016-3045
                        let omcol = MCOL.load(Ordering::SeqCst);
                        let op = p;
                        loop {
                            if MCOL.load(Ordering::SeqCst) == 0 {
                                if wrap & 1 != 0 {
                                    p = op;
                                    MCOL.store(omcol, Ordering::SeqCst);
                                    break;
                                }
                                MCOL.store(MCOLS.load(Ordering::SeqCst) - 1, Ordering::SeqCst);
                                p += MCOL.load(Ordering::SeqCst);
                                wrap |= 2;
                            } else {
                                MCOL.store(MCOL.load(Ordering::SeqCst) - 1, Ordering::SeqCst);
                                p -= 1;
                            }
                            if skipcell(p) {
                                continue;
                            }
                            if MCOL.load(Ordering::SeqCst) != omcol && same(p, op) {
                                continue;
                            }
                            break;
                        }
                        wishcol = MCOL.load(Ordering::SeqCst);
                        if wrap == 2 {
                            p += MCOLS.load(Ordering::SeqCst) - 1 - MCOL.load(Ordering::SeqCst);
                            MCOL.store(MCOLS.load(Ordering::SeqCst) - 1, Ordering::SeqCst);
                            wishcol = MCOLS.load(Ordering::SeqCst) - 1;
                            let (np, _) = adjust_mcol(wishcol, p);
                            p = np;
                            mv = Move::Up;
                            continue 'nav;
                        }
                        break 'nav;
                    }
                    Move::Top => {
                        // c:2947-2962
                        let mut ll = MLINE.load(Ordering::SeqCst);
                        let mut lp = p;
                        while MLINE.load(Ordering::SeqCst) != 0 {
                            MLINE.store(MLINE.load(Ordering::SeqCst) - 1, Ordering::SeqCst);
                            p -= MCOLS.load(Ordering::SeqCst);
                            let (np, r) = adjust_mcol(wishcol, p);
                            p = np;
                            if r != 0 {
                                continue;
                            }
                            if !skipcell(p) {
                                lp = p;
                                ll = MLINE.load(Ordering::SeqCst);
                            }
                        }
                        MLINE.store(ll, Ordering::SeqCst);
                        p = lp;
                        break 'nav;
                    }
                    Move::Bottom => {
                        // c:2968-2983
                        let mut ll = MLINE.load(Ordering::SeqCst);
                        let mut lp = p;
                        while MLINE.load(Ordering::SeqCst) < MLINES.load(Ordering::SeqCst) - 1 {
                            MLINE.store(MLINE.load(Ordering::SeqCst) + 1, Ordering::SeqCst);
                            p += MCOLS.load(Ordering::SeqCst);
                            let (np, r) = adjust_mcol(wishcol, p);
                            p = np;
                            if r != 0 {
                                continue;
                            }
                            if !skipcell(p) {
                                lp = p;
                                ll = MLINE.load(Ordering::SeqCst);
                            }
                        }
                        MLINE.store(ll, Ordering::SeqCst);
                        p = lp;
                        break 'nav;
                    }
                    Move::FwdWord => {
                        // c:2889-2912
                        let zl = adjustlines() as i32;
                        let oi = zl - pl - 1;
                        let mut ic = oi;
                        let mut ll = 0i32;
                        let mut lp: Option<i32> = None;
                        if MLINE.load(Ordering::SeqCst) == MLINES.load(Ordering::SeqCst) - 1 {
                            mv = Move::Top;
                            continue 'nav;
                        }
                        let mut goto_top = false;
                        while ic > 0 {
                            if MLINE.load(Ordering::SeqCst) == MLINES.load(Ordering::SeqCst) - 1 {
                                if ic != oi && lp.is_some() {
                                    break;
                                }
                                goto_top = true;
                                break;
                            } else {
                                MLINE.store(MLINE.load(Ordering::SeqCst) + 1, Ordering::SeqCst);
                                p += MCOLS.load(Ordering::SeqCst);
                            }
                            let (np, r) = adjust_mcol(wishcol, p);
                            p = np;
                            if r != 0 {
                                continue;
                            }
                            if !skipcell(p) {
                                ic -= 1;
                                lp = Some(p);
                                ll = MLINE.load(Ordering::SeqCst);
                            }
                        }
                        if goto_top {
                            mv = Move::Top;
                            continue 'nav;
                        }
                        if let Some(x) = lp {
                            p = x;
                        }
                        MLINE.store(ll, Ordering::SeqCst);
                        break 'nav;
                    }
                    Move::BwdWord => {
                        // c:2918-2941
                        let zl = adjustlines() as i32;
                        let oi = zl - pl - 1;
                        let mut ic = oi;
                        let mut ll = 0i32;
                        let mut lp: Option<i32> = None;
                        if MLINE.load(Ordering::SeqCst) == 0 {
                            mv = Move::Bottom;
                            continue 'nav;
                        }
                        let mut goto_bottom = false;
                        while ic > 0 {
                            if MLINE.load(Ordering::SeqCst) == 0 {
                                if ic != oi && lp.is_some() {
                                    break;
                                }
                                goto_bottom = true;
                                break;
                            } else {
                                MLINE.store(MLINE.load(Ordering::SeqCst) - 1, Ordering::SeqCst);
                                p -= MCOLS.load(Ordering::SeqCst);
                            }
                            let (np, r) = adjust_mcol(wishcol, p);
                            p = np;
                            if r != 0 {
                                continue;
                            }
                            // c:2936 — C's `*p || !mmarked(*p)` is always
                            // true; the step is taken unconditionally.
                            ic -= 1;
                            lp = Some(p);
                            ll = MLINE.load(Ordering::SeqCst);
                        }
                        if goto_bottom {
                            mv = Move::Bottom;
                            continue 'nav;
                        }
                        if let Some(x) = lp {
                            p = x;
                        }
                        MLINE.store(ll, Ordering::SeqCst);
                        break 'nav;
                    }
                    Move::BlankFwd => {
                        // c:3075-3088
                        let g0 = gcell(p).map(|x| x.num);
                        let ol = MLINE.load(Ordering::SeqCst);
                        loop {
                            if MLINE.load(Ordering::SeqCst) == MLINES.load(Ordering::SeqCst) - 1 {
                                p -= MLINE.load(Ordering::SeqCst) * MCOLS.load(Ordering::SeqCst);
                                MLINE.store(0, Ordering::SeqCst);
                            } else {
                                MLINE.store(MLINE.load(Ordering::SeqCst) + 1, Ordering::SeqCst);
                                p += MCOLS.load(Ordering::SeqCst);
                            }
                            let (np, _) = adjust_mcol(wishcol, p);
                            p = np;
                            let grp_eq = gcell(p).map(|x| x.num) == g0;
                            if ol != MLINE.load(Ordering::SeqCst) && (grp_eq || skipcell(p)) {
                                continue;
                            }
                            break;
                        }
                        break 'nav;
                    }
                    Move::BlankBwd => {
                        // c:3094-3107
                        let g0 = gcell(p).map(|x| x.num);
                        let ol = MLINE.load(Ordering::SeqCst);
                        loop {
                            if MLINE.load(Ordering::SeqCst) == 0 {
                                MLINE.store(MLINES.load(Ordering::SeqCst) - 1, Ordering::SeqCst);
                                p += MLINE.load(Ordering::SeqCst) * MCOLS.load(Ordering::SeqCst);
                            } else {
                                MLINE.store(MLINE.load(Ordering::SeqCst) - 1, Ordering::SeqCst);
                                p -= MCOLS.load(Ordering::SeqCst);
                            }
                            let (np, _) = adjust_mcol(wishcol, p);
                            p = np;
                            let grp_eq = gcell(p).map(|x| x.num) == g0;
                            if ol != MLINE.load(Ordering::SeqCst) && (grp_eq || skipcell(p)) {
                                continue;
                            }
                            break;
                        }
                        break 'nav;
                    }
                    Move::BegLine => {
                        // c:3051-3057
                        p -= MCOL.load(Ordering::SeqCst);
                        MCOL.store(0, Ordering::SeqCst);
                        while skipcell(p) {
                            MCOL.store(MCOL.load(Ordering::SeqCst) + 1, Ordering::SeqCst);
                            p += 1;
                        }
                        wishcol = 0;
                        break 'nav;
                    }
                    Move::EndLine => {
                        // c:3063-3069
                        p += MCOLS.load(Ordering::SeqCst) - MCOL.load(Ordering::SeqCst) - 1;
                        MCOL.store(MCOLS.load(Ordering::SeqCst) - 1, Ordering::SeqCst);
                        while skipcell(p) {
                            MCOL.store(MCOL.load(Ordering::SeqCst) - 1, Ordering::SeqCst);
                            p -= 1;
                        }
                        wishcol = MCOLS.load(Ordering::SeqCst) - 1;
                        break 'nav;
                    }
                }
            }
        }

        // c:3448-3451 — bottom of the for-loop: re-insert the new pick.
        if was_inter {
            if let Some(lk) = MINFO.get() {
                if let Ok(mut mi) = lk.lock() {
                    mi.cur = None;
                }
            }
        }
        if let Some(c) = cell(p) {
            crate::ported::zle::compresult::do_single(&c); // c:3450
            MSELECT.store(c.gnum, Ordering::SeqCst); // c:3451

            // zshrs bridge — see `push_line_to_editor` above. `do_single`
            // rewrites the word in the COMPLETION buffer (`ZLEMETALINE` /
            // `ZLEMETACS`, compresult.rs:1412); in C that IS the buffer
            // `zrefresh` redisplays, so c:3450 needs no sync. Here the pick
            // has to be handed to the EDITOR buffer or menu navigation never
            // reaches the screen: measured `tab,tab,s,down` leaving the editor
            // on `cd /s` while the completion buffer already held `cd /sbin/`.
            push_line_to_editor();
        }
    }

    // ===== c:3453-3517 exit =====
    // c:3453-3456 — free the menu stack. Rust drops the frames here.
    u.clear();
    crate::ported::zle::zle_keymap::selectlocalmap(None); // c:3458
    MSELECT.store(-1, Ordering::SeqCst); // c:3459
    MLASTCOLS.store(-1, Ordering::SeqCst);
    MLASTLINES.store(-1, Ordering::SeqCst);
    *MSTATUS.lock().unwrap() = String::new(); // c:3460
    INSELECT.store(0, Ordering::SeqCst); // c:3461
    MHASSTAT.store(0, Ordering::SeqCst);
    if nolist != 0 {
        // c:3462-3463
        CLEARLIST.store(1, Ordering::SeqCst);
        LISTSHOWN.store(1, Ordering::SeqCst);
    }
    let validlist = VALIDLIST.load(Ordering::SeqCst);
    let cur = MINFO
        .get()
        .and_then(|g| g.lock().ok())
        .and_then(|g| g.cur.as_ref().map(|c| (**c).clone()));
    if acc != 0 && validlist != 0 && cur.is_some() {
        // c:3464-3472
        MENUCMP.store(0, Ordering::SeqCst);
        LASTAMBIG.store(0, Ordering::SeqCst);
        crate::ported::zle::compcore::hasoldlist.store(0, Ordering::SeqCst);
        if mode == 1 {
            if let Some(lk) = MINFO.get() {
                if let Ok(mut mi) = lk.lock() {
                    mi.cur = None;
                }
            }
        }
        if let Some(c) = &cur {
            crate::ported::zle::compresult::do_single(c);
            // zshrs bridge — same as the c:3450 pick: `do_single` wrote the
            // COMPLETION buffer (the accepted match plus its suffix space),
            // which in C IS the line. The `menu-select` widget path returns
            // straight to the editor with no `docomplete` exit sync, so
            // without this `^Xw ^Xw a` left `-ba` on the line instead of
            // `-b a`.
            push_line_to_editor();
        }
    }
    if wasnext != 0 || broken != 0 {
        // c:3473-3484
        MENUCMP.store(1, Ordering::SeqCst);
        SHOWINGLIST.store(
            if validlist != 0 && nolist == 0 { -2 } else { 0 },
            Ordering::SeqCst,
        );
        if let Some(lk) = MINFO.get() {
            if let Ok(mut mi) = lk.lock() {
                mi.asked = 0;
            }
        }
        if NOSELECT.load(Ordering::SeqCst) == 0 {
            let nos = NOSELECT.load(Ordering::SeqCst);
            zrefresh();
            NOSELECT.store(nos, Ordering::SeqCst);
        }
    }
    // `dat` is C's `Chdata` argument, and C has exactly two call sites:
    // `after_complete` (compcore.c:517) runs the `menu_start` hook with
    // `&cdat` — non-NULL, with the Hookdef as `dummy` — and the
    // `menu-select` widget (c:3512) calls `domenuselect(NULL, NULL)`. The
    // Rust hook passes a null `_dat` only because `runhookdef` has no chdata
    // plumbing yet, so the C-visible `dat` is read off `_dummy`, which the
    // two call sites pair with it.
    let dat_present = !_dummy.is_null();
    if NOSELECT.load(Ordering::SeqCst) == 0 && (!dat_present || acc != 0) {
        // c:3485 — `if (!noselect && (!dat || acc))`.
        //
        // On the hook path `!dat` is false and the guard is `acc`. Treating
        // it as NULL there ran this final zrefresh on the abort path and
        // repainted the list that `after_complete`'s `ret == 2` arm
        // (compcore.c:528-530) is supposed to clear — measured as
        // `tab,tab,s,ctrl-g` leaving `-<<directory>>-` + `sbin/` on screen.
        MLBEG.store(-1, Ordering::SeqCst);
        SHOWINGLIST.store(
            if validlist != 0 && nolist == 0 { -2 } else { 0 },
            Ordering::SeqCst,
        );
        crate::ported::zle::compcore::onlyexpl.store(oe, Ordering::SeqCst);
        if acc != 0 && LISTSHOWN.load(Ordering::SeqCst) != 0 {
            CLEARLIST.store(1, Ordering::SeqCst);
            LISTSHOWN.store(1, Ordering::SeqCst);
            SHOWINGLIST.store(1, Ordering::SeqCst);
        } else if crate::ported::zle::compcore::smatches.load(Ordering::SeqCst) == 0 {
            CLEARLIST.store(1, Ordering::SeqCst);
            LISTSHOWN.store(1, Ordering::SeqCst);
        }
        zrefresh();
    }
    MLBEG.store(-1, Ordering::SeqCst); // c:3513
    FDAT.store(0, Ordering::SeqCst); // c:3489 `fdat = NULL;`

    // c:3474-3475 — `if (!wasmeta) unmetafy_line();`. Undo the c:2431
    // metafy so the caller gets the buffer back in the state it handed over
    // (the `menu-select` widget at c:3512 goes on to call `menucomplete`,
    // which metafies for itself).
    if _wasmeta == 0 {
        crate::ported::zle::compcore::unmetafy_line(); // c:3475
    }

    let _ = step;
    // c:3517 — `return (broken == 2 ? 3 :
    //                   ((dat && !broken) ? (acc ? 1 : 2) : (!noselect ^ acc)))`.
    // The `acc ? 1 : 2` arm is what tells `after_complete`
    // (compcore.c:522-531) that the menu was ABORTED rather than accepted:
    // only a 2 makes it restore `origline` and set `clearlist` +
    // `invalidatelist()`. Collapsing the tail to `!noselect ^ acc` returned
    // 1 on abort, so the restore never ran. The `menu-select` widget
    // (`dat == NULL`) takes the `!noselect ^ acc` arm: an accepting key
    // returns 0, so c:3512-3513 does NOT run a second `menucomplete`.
    // Returning 1 there re-completed the word `do_single` had just accepted
    // — `^Xw ^Xw a` on a `compdef -k _generic menu-select` binding left
    // `-ba` and a fresh list where zsh leaves `-b a`.
    if broken == 2 {
        3
    } else if dat_present && broken == 0 {
        if acc != 0 {
            1
        } else {
            2
        }
    } else {
        ((NOSELECT.load(Ordering::SeqCst) == 0) as i32) ^ acc
    }
}

/// Port of `static int menuselect(char **args)` from
/// `Src/Zle/complist.c:3501` — the `menu-select` widget function.
///
/// The previous body was `menucomplete(&[])`, which is NOT this function:
/// it dropped `args`, dropped the `selected` handshake, and — the part that
/// matters — never called `domenuselect(NULL, NULL)`. That NULL `dummy` is
/// load-bearing: `domenuselect`'s early bail (c:2407-2408) reads
///
/// ```c
/// if (fdat || (dummy && (!(s = getsparam("MENUSELECT")) || …)))
/// ```
///
/// so a NULL `dummy` SKIPS the `$MENUSELECT` threshold test entirely. Going
/// through `menucomplete` instead means the loop is only ever entered via the
/// `menu_start` hook, where `dummy` is the Hookdef — i.e. the explicit
/// `menu-select` widget was subject to a threshold C exempts it from, and
/// with `$MENUSELECT` unset it could not start interactive selection at all.
/// Port of `menuselect()` from `Src/Zle/complist.c:3484`.
pub fn menuselect(args: &[String]) -> i32 {
    // c:3501
    // C reads the `minfo` struct fields directly (`minfo.cur`,
    // `minfo.asked`); this port holds `minfo` behind a mutex, so each read
    // is the same lock-and-copy expression inlined at the C line it stands
    // for. `minfo.cur` is a `Cmatch **` tested for NULL in C and an
    // `Option` here.
    let mut d = 0; // c:3503

    // c:3505-3511 — no menu in progress yet: run a menu completion first,
    // and take the result if it already settled the matter.
    let cur_none = MINFO
        .get()
        .and_then(|lk| lk.lock().ok())
        .map(|mi| mi.cur.is_none())
        .unwrap_or(true); // c:3505 `!minfo.cur`
    if cur_none {
        // c:3505
        SELECTED.store(0, Ordering::SeqCst); // c:3506
        menucomplete(args); // c:3507
                            // c:3508-3509 — `if ((minfo.cur && minfo.asked == 2) || selected) return 0;`
        let (cur_some, asked) = MINFO
            .get()
            .and_then(|lk| lk.lock().ok())
            .map(|mi| (mi.cur.is_some(), mi.asked))
            .unwrap_or((false, 0));
        if (cur_some && asked == 2) || SELECTED.load(Ordering::SeqCst) != 0 {
            return 0; // c:3509
        }
        d = 1; // c:3510
    }
    // c:3512-3513 — `if (minfo.cur && (minfo.asked == 2 ||
    //                                  domenuselect(NULL, NULL)) && !d)
    //                    menucomplete(args);`
    // Both `domenuselect` arguments are NULL here, which is the ONLY call
    // site in C that passes NULL (c:3512); the hook path passes the Hookdef.
    // C's `&&` short-circuits, so `domenuselect` runs only when
    // `minfo.asked != 2`.
    let (cur_some, asked) = MINFO
        .get()
        .and_then(|lk| lk.lock().ok())
        .map(|mi| (mi.cur.is_some(), mi.asked))
        .unwrap_or((false, 0)); // c:3512
    if cur_some
        && (asked == 2 || domenuselect(std::ptr::null_mut(), std::ptr::null_mut()) != 0)
        && d == 0
    {
        menucomplete(args); // c:3513
    }

    0 // c:3515
}

/// Port of `setup_(UNUSED(Module m))` from Src/Zle/complist.c:3511.
/// WARNING: param names don't match C — Rust=() vs C=(m)
pub fn setup_() -> i32 {
    // c:3511
    // C body c:3513-3514 — `return 0`. Faithful empty body.
    0
}

/// Port of `features_(UNUSED(Module m), UNUSED(char ***features))` from Src/Zle/complist.c:3518.
/// WARNING: param names don't match C — Rust=() vs C=(m, features)
pub fn features_() -> i32 {
    // c:3518
    // C body c:3520-3521 — `*features = featuresarray(m, &module_features);
    //                       return 0`. The features array is exposed
    //                       elsewhere; this entry returns success.
    0
}

/// Port of `enables_(UNUSED(Module m), UNUSED(int **enables))` from Src/Zle/complist.c:3526.
/// WARNING: param names don't match C — Rust=() vs C=(m, enables)
pub fn enables_() -> i32 {
    // c:3526
    // C body c:3528 — `return handlefeatures(m, &module_features, enables)`.
    //                  No feature-toggle dispatch in the static-link
    //                  Rust port; success.
    0
}

/// Direct port of `void menuselect_bindings(void)` from
/// `Src/Zle/complist.c:3533`. Lazy-create the `menuselect` and
/// `listscroll` keymaps with the default tab/CR/arrow-key bindings
/// if the user hasn't already provided them. Idempotent: re-running
/// is safe because `openkeymap` returns the existing entry when
/// already linked.
/// Port of `menuselect_bindings()` from `Src/Zle/complist.c:3533`.
pub fn menuselect_bindings() -> i32 {
    use crate::ported::zle::zle_keymap::{linkkeymap, newkeymap, openkeymap, Keymap};
    use crate::ported::zle::zle_thingy::Thingy;
    use std::sync::Arc;

    let bind = |km: &mut Keymap, seq: &[u8], name: &str| {
        km.bind_seq(seq, Thingy::builtin(name));
    };

    // c:3535-3551 — menuselect keymap.
    if openkeymap("menuselect").is_none() {
        let mut mskeymap = newkeymap(None, "menuselect");
        let km = Arc::get_mut(&mut mskeymap).unwrap();
        bind(km, b"\t", "complete-word"); // c:3540
        bind(km, b"\n", "accept-line"); // c:3541
        bind(km, b"\r", "accept-line"); // c:3542
        bind(km, b"\x1b[A", "up-line-or-history"); // c:3543
        bind(km, b"\x1b[B", "down-line-or-history"); // c:3544
        bind(km, b"\x1b[C", "forward-char"); // c:3545
        bind(km, b"\x1b[D", "backward-char"); // c:3546
        bind(km, b"\x1bOA", "up-line-or-history"); // c:3547
        bind(km, b"\x1bOB", "down-line-or-history"); // c:3548
        bind(km, b"\x1bOC", "forward-char"); // c:3549
        bind(km, b"\x1bOD", "backward-char"); // c:3550
        linkkeymap(mskeymap, "menuselect", 1); // c:3537
    }
    // c:3552-3561 — listscroll keymap.
    if openkeymap("listscroll").is_none() {
        let mut lskeymap = newkeymap(None, "listscroll");
        let km = Arc::get_mut(&mut lskeymap).unwrap();
        bind(km, b"\t", "complete-word"); // c:3556
        bind(km, b" ", "complete-word"); // c:3557
        bind(km, b"\n", "accept-line"); // c:3558
        bind(km, b"\r", "accept-line"); // c:3559
        bind(km, b"\x1b[B", "down-line-or-history"); // c:3560
        bind(km, b"\x1bOB", "down-line-or-history"); // c:3561
        linkkeymap(lskeymap, "listscroll", 1); // c:3554
    }
    0
}

/// Port of `boot_(UNUSED(Module m))` from Src/Zle/complist.c:3564.
/// WARNING: param names don't match C — Rust=() vs C=(m)
pub fn boot_() -> i32 {
    // c:3566-3569 — `mtab = NULL; mgtab = NULL; mselect = -1; inselect = 0;`
    MTAB.lock().unwrap().clear(); // c:3566
    MGTAB.lock().unwrap().clear(); // c:3567
    MSELECT.store(-1, Ordering::Relaxed); // c:3568
    INSELECT.store(0, Ordering::Relaxed); // c:3569

    // c:3571-3577 — `w_menuselect = addzlefunction("menu-select",
    //                                  menuselect,
    //                                  ZLE_MENUCMP|ZLE_KEEPSUFFIX|ZLE_ISCOMP);
    //                if (!w_menuselect) { zwarnnam(...); return -1; }`.
    //  `menu-select` is NOT in `Src/Zle/iwidgets.list` — it is a
    //  module-provided widget that only exists once complist is loaded, so
    //  the static `IWIDGET_NAMES`/`IWIDGET_FLAGS` tables in zle_bindings.rs
    //  never carried it. The previous body claimed the registration was
    //  redundant and skipped it, which left `menu-select` absent from
    //  thingytab entirely: `zle -la | grep -cx menu-select` returned 0 where
    //  zsh returns 1, `bindkey <seq> menu-select` bound a name with no
    //  widget behind it, and `compinit`'s
    //  `zle -C menu-select .menu-select _main_complete` (compinit sh:560)
    //  could never resolve its `.menu-select` base.
    let w = crate::ported::zle::zle_thingy::addzlefunction(
        // c:3571
        "menu-select",
        menuselect,
        crate::ported::zle::zle_h::ZLE_MENUCMP
            | crate::ported::zle::zle_h::ZLE_KEEPSUFFIX
            | crate::ported::zle::zle_h::ZLE_ISCOMP, // c:3572
    );
    if w.is_none() {
        // c:3573
        // c:3574-3575 — `zwarnnam(m->node.nam, "name clash when adding ZLE
        //                function `menu-select'")`.
        crate::ported::utils::zwarnnam(
            "complist",
            "name clash when adding ZLE function `menu-select'",
        );
        return -1; // c:3576
    }
    // c:159 `static Widget w_menuselect;` — kept for cleanup_ (c:3591
    // `deletezlefunction(w_menuselect)`).
    if let Ok(mut g) = W_MENUSELECT.lock() {
        *g = w; // c:3571
    }
    // c:3578-3579 — `addhookfunc("comp_list_matches", complistmatches);
    //                addhookfunc("menu_start", domenuselect);`.
    //  These add complist's funcs to the hookdefs registered at ZLE boot
    //  (zle_main.rs boot_). `comp_list_matches` is the one that turns on
    //  colored/columned listing: without it `runhookdef` falls back to the
    //  plain `ilistmatches` default and every `list-colors`/`group-colors`
    //  style is dropped. `complistmatches` carries the C `(Hookdef, Chdata)`
    //  signature so it registers directly as a `Hookfn`.
    crate::ported::module::addhookfunc("comp_list_matches", complistmatches);
    // c:3596 — `addhookfunc("menu_start", domenuselect)`. Without this the
    // `menu_start` hookdef (registered at ZLE boot) has no func, so
    // `runhookdef(MENUSTARTHOOK)` in do_single/menucmp (compcore.c:517)
    // returns 0 and the interactive `menu select` menu never starts (no
    // navigation, no selection highlight). domenuselect carries the C
    // `(Hookdef, Chdata)` signature so it registers directly as a Hookfn.
    crate::ported::module::addhookfunc("menu_start", domenuselect);

    // zshrs lazily creates the standard keymaps (main/emacs/viins/…) on
    // the first bindkey / `${keymaps}` access. In C, complist loads AFTER
    // zle init, so those already exist; here `zmodload zsh/complist` may be
    // the first keymap touch. Ensure the defaults exist BEFORE adding
    // menuselect/listscroll, so `zmodload zsh/complist` yields the full
    // keymap set (otherwise the emptiness-gated lazy init would be blocked
    // by the menuselect/listscroll entries we're about to add).
    if crate::ported::zle::zle_keymap::keymapnamtab()
        .lock()
        .map(|t| !t.contains_key("main"))
        .unwrap_or(false)
    {
        crate::ported::zle::zle_keymap::default_bindings();
    }
    // c:3580 — install default menuselect/listscroll keymaps.
    menuselect_bindings();
    0 // c:3581
}

/// Port of `cleanup_(UNUSED(Module m))` from Src/Zle/complist.c:3586.
/// WARNING: param names don't match C — Rust=() vs C=(m)
pub fn cleanup_() -> i32 {
    // c:3586
    // C body c:3589-3596 — frees mtab/mgtab, deletes w_menuselect zle
    //                      function, drops the comp_list_matches and
    //                      menu_start hooks, unlinks both keymaps,
    //                      and resets feature enables. We have no
    //                      live mtab arrays; the keymap unlink stays.
    // c:3591 — `deletezlefunction(w_menuselect)`. Unbinds both the
    // `.menu-select` immortal anchor and the rebindable `menu-select`
    // thingy that boot_ created at c:3571, so `zmodload -u zsh/complist`
    // takes the widget back out of `zle -la` exactly as C does.
    let w = W_MENUSELECT.lock().ok().and_then(|mut g| g.take());
    if let Some(w) = w {
        crate::ported::zle::zle_thingy::deletezlefunction(&w); // c:3591
    }
    0
}

/// Port of `finish_(UNUSED(Module m))` from Src/Zle/complist.c:3601.
/// WARNING: param names don't match C — Rust=() vs C=(m)
pub fn finish_() -> i32 {
    // c:3601
    // C body c:3603-3604 — `return 0`. Faithful port of the empty body.
    0
}

/// Port of file-static `char *last_cap` from
/// `Src/Zle/complist.c:148` — last LS_COLOR escape emitted so we
/// can zcoff() before newlines to prevent color bleed. Co-located
/// with the MLBEG/NREFS/CURIS* statics declared further down.
pub static LAST_CAP: std::sync::LazyLock<std::sync::Mutex<String>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(String::new()));

/// Port of file-static `char **patcols` from
/// `Src/Zle/complist.c:143` — array of LS_COLORS caps for the
/// current match's regex sub-groups (one per in-string region).
pub static PATCOLS: std::sync::LazyLock<std::sync::Mutex<Vec<String>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(Vec::new()));

/// File-static index into PATCOLS. C source increments the
/// `patcols` pointer directly; Rust uses a separate cursor since
/// `Vec<String>` doesn't support pointer arithmetic.
pub static PATCOLS_IDX: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Port of `static int begpos[MAX_POS]` from `complist.c:140` —
/// begin positions of regex backref regions in the current match.
pub static BEGPOS: std::sync::LazyLock<std::sync::Mutex<Vec<i32>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(vec![0xfffffff_i32; 11]));

/// Port of `static int endpos[MAX_POS]` from `complist.c:141`.
pub static ENDPOS: std::sync::LazyLock<std::sync::Mutex<Vec<i32>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(vec![0xfffffff_i32; 11]));

/// Port of `static int sendpos[MAX_POS]` from `c:142`.
pub static SENDPOS: std::sync::LazyLock<std::sync::Mutex<Vec<i32>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(vec![0xfffffff_i32; 11]));

/// Port of `static char *curiscols[MAX_POS]` from `c:143` — the
/// active-color stack as in-string regions nest.
pub static CURISCOLS: std::sync::LazyLock<std::sync::Mutex<Vec<String>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(vec![String::new(); 11]));

/// Port of `colnames[]` from `Src/Zle/complist.c:197-201`.
/// Two-letter LS_COLORS keys, parallel-indexed with `col::*`.
pub static COLNAMES: &[&str] = &[
    // c:197
    "no", "fi", "di", "ln", "pi", "so", "bd", "cd", "or", "mi", "su", "sg", "tw", "ow", "st", "ex",
    "lc", "rc", "ec", "tc", "sp", "ma", "hi", "du", "sa",
];

/// Port of `defcols[]` from `Src/Zle/complist.c:205-209`.
/// Default ANSI escape codes when LS_COLORS doesn't override.
pub static DEFCOLS: &[Option<&str>] = &[
    // c:205
    Some("0"),
    Some("0"),
    Some("1;31"),
    Some("1;36"),
    Some("33"),
    Some("1;35"),
    Some("1;33"),
    Some("1;33"),
    None,
    None,
    Some("37;41"),
    Some("30;43"),
    Some("30;42"),
    Some("34;42"),
    Some("37;44"),
    Some("1;32"),
    Some("\x1b["),
    Some("m"),
    None,
    Some("0"),
    Some("0"),
    Some("7"),
    None,
    None,
    Some("0"),
];

/// Port of `LC_FOLLOW_SYMLINKS` from `Src/Zle/complist.c:251`.
/// `ln=target:` flag — follow symlinks to determine highlighting.
pub const LC_FOLLOW_SYMLINKS: i32 = 0x0001; // c:251

// =====================================================================
// Menu-select / list-render file-statics — `Src/Zle/complist.c:52-148`.
// All AtomicI32 so the multi-threaded shell can flip them between
// widget invocations without locking. (C source uses plain int file-
// statics in single-threaded compilation units.)
// =====================================================================

/// Port of `mod_export int comprecursive` from `zle_tricky.c:169`
/// ("!= 0 if recursive calls to completion are (temporarily) allowed").
/// Set at the accept-and-menu-complete / menu-complete / reverse-menu-
/// complete / accept-and-infer arms below so a nested completion call is
/// not rejected by `docomplete`'s recursion guard (`active && !comprecursive`,
/// zle_tricky.c:606). Reset to 0 at the top of `docomplete` (zle_tricky.c:611)
/// and in `zle_main` (zle_main.c:2259).
pub static COMPRECURSIVE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // zle_tricky.c:169
/// Port of `static int noselect` from `complist.c:52`. Suppress the
/// menu-select cursor highlight when set.
pub static NOSELECT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:52
/// Port of `static int mselect` from `complist.c:52`. Currently
/// selected match index (-1 = none).
pub static MSELECT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1); // c:52

/// Port of file-static `static Widget w_menuselect;` from
/// `Src/Zle/complist.c:159` — the widget `boot_` creates for the
/// `menu-select` ZLE function (c:3571) and `cleanup_` destroys
/// (c:3591 `deletezlefunction(w_menuselect)`).
pub static W_MENUSELECT: std::sync::LazyLock<
    std::sync::Mutex<Option<std::sync::Arc<crate::ported::zle::zle_h::widget>>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(None)); // c:159
/// Port of `static int inselect` from `complist.c:52`. Inside menu-
/// select dispatch loop.
pub static INSELECT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:52
/// Port of `static int mcol` from `complist.c:52`. Current column.
pub static MCOL: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:52
/// Port of `static int mline` from `complist.c:52`. Current line.
pub static MLINE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:52
/// Port of `static int mcols` from `complist.c:52`. Total columns.
pub static MCOLS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:52
/// Port of `static int mlines` from `complist.c:52`. Total lines.
pub static MLINES: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:52

/// Port of `static int selected` from `complist.c:62`. Match was
/// selected (Enter/Tab pressed in menu).
pub static SELECTED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:62
/// Port of `static int mlbeg = -1` from `complist.c:62`. First visible
/// menu line.
pub static MLBEG: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1); // c:62
/// Port of `static int mlend = 9999999` from `complist.c:62`. Last
/// visible menu line.
pub static MLEND: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(9_999_999); // c:62
/// Port of `static int mscroll` from `complist.c:62`. Scroll-mode
/// active.
pub static MSCROLL: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:62
/// Port of `static int mrestlines` from `complist.c:62`. Lines remaining
/// before next asklistscroll prompt.
pub static MRESTLINES: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:62

/// Port of `static int mnew` from `complist.c:76`. Match list is new
/// (vs. continuation of prior cycle).
pub static MNEW: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:76
/// Port of `static int mlastcols` from `complist.c:76`. Previous columns.
pub static MLASTCOLS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:76
/// Port of `static int mlastlines` from `complist.c:76`. Previous lines.
pub static MLASTLINES: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:76
/// Port of `static int mhasstat` from `complist.c:76`. Status line is shown.
pub static MHASSTAT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:76
/// Port of `static int mfirstl` from `complist.c:76`. First line of menu.
pub static MFIRSTL: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:76
/// Port of `static int mlastm` from `complist.c:76`. Last match index.
pub static MLASTM: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:76

/// Port of `static int mlprinted` from `complist.c:88`. Lines actually printed.
pub static MLPRINTED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:88
/// Port of `static int molbeg = -2` from `complist.c:88`. Old menu beg.
pub static MOLBEG: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-2); // c:88
/// Port of `static int mocol` from `complist.c:88`. Old column.
pub static MOCOL: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:88
/// Port of `static int moline` from `complist.c:88`. Old line.
pub static MOLINE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:88
/// Port of `static int mstatprinted` from `complist.c:88`. Status was printed.
pub static MSTATPRINTED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:88

/// Port of `static int mtab_been_reallocated` from `complist.c:106`.
pub static MTAB_BEEN_REALLOCATED: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(0); // c:106

/// Port of `static int mgtabsize` from `complist.c:117`. Size of mgtab.
pub static MGTABSIZE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:117

/// Port of `static int nrefs` from `complist.c:139`. Number of group
/// pattern references in the current LS_COLORS spec.
pub static NREFS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:139

/// Port of `static int curisbeg` from `complist.c:140`. Current
/// "is-begin-pos" iterator state.
pub static CURISBEG: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:140
/// Port of `static int curissend` from `complist.c:142`. Current
/// "is-sorted-end-pos" iterator state.
pub static CURISSEND: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:142
/// Port of `static int curiscol` from `complist.c:144`. Current
/// "is-color" iterator state.
pub static CURISCOL: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:144

/// Port of `static int lr_caplen` from `complist.c:269`. Left-right
/// cap length (current).
pub static LR_CAPLEN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:269
/// Port of `static int max_caplen` from `complist.c:269`. Maximum
/// observed cap length.
pub static MAX_CAPLEN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0); // c:269

/// Port of `static struct listcols mcolors` from `Src/Zle/complist.c:265`.
/// Holds every terminal-color string a completion-listing run might
/// emit. Populated by `getcols()` from `$ZLS_COLORS`.
pub static MCOLORS: std::sync::LazyLock<std::sync::Mutex<listcols>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(listcols::default())); // c:265

/// Port of `static Cmatch **mtab` from `Src/Zle/complist.c:102`. The
/// logical 2-D array of all matches; contains `mcols*mlines` cells.
/// Each cell holds the Cmatch displayed at (row, col) in the listing,
/// or None for empty padding cells.
pub static MTAB: std::sync::LazyLock<std::sync::Mutex<Vec<Option<Cmatch>>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(Vec::new())); // c:102

/// Port of `static Cmatch **mmtabp` from `Src/Zle/complist.c:102`.
/// Pointer (linear-index) into `mtab` for the currently-selected match.
pub static MMTABP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0); // c:102

/// Port of `static Cmgroup *mgtab` from `Src/Zle/complist.c:111`. The
/// parallel 2-D array of groups: same layout as `mtab`, with each
/// cell holding the Cmgroup the match-at-that-cell belongs to.
///
/// C stores a POINTER per cell (`mgtab[mx + mm + i] = g;`, c:1768/1774/
/// 1824/1830), so filling the table costs one word per cell. The cell
/// type here is `Arc<Cmgroup>` for the same reason: an owned `Cmgroup`
/// would DEEP-COPY the group — its whole `matches: Vec<Cmatch>` plus the
/// boxed `prev`/`next` chain — once per cell, which is quadratic in the
/// match count. That is exactly what made `ls **/<TAB>` (392 matches)
/// spend ~2s inside `Cmgroup::clone` under `clprintm` while zsh painted
/// the same list in 73ms.
pub static MGTAB: std::sync::LazyLock<std::sync::Mutex<Vec<Option<std::sync::Arc<Cmgroup>>>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(Vec::new())); // c:111

/// Port of `static Cmgroup *mgtabp` from `Src/Zle/complist.c:111`.
/// Pointer (linear-index) into `mgtab` parallel to `mmtabp`.
pub static MGTABP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0); // c:111

/// Bridge — delegates to `compresult::calclist` (`compresult.c:1495`).
/// The `tests/data/zsh_c_fn_names.txt` ctags index lists both
/// `complist.c:calclist` and `compresult.c:calclist` because
/// `complist.c` references the symbol via an extern declaration at
/// c:2028 (`mnew = (calclist(mselect>=0) || mlastcols != ...)`)
/// — the ctags tool can't distinguish a forward decl from a
/// definition, so both files appear in the registry. The complist
/// module's entry exists for C-ABI parity; live behavior dispatches
/// through the compresult.rs implementation.
///
/// The real 371-line body lives in `compresult.c:1495-1858`:
/// invcount-changed guard, per-group column-width compute via
/// `MB_METASTRWIDTH(*pp) >= zterm_columns` row split, packed/
/// rows-first geometry, `g->cols`/`g->lins`/`g->width`/`g->widths`
/// per-group accumulator fill, `listdat` snapshot capture. Ported
/// at `src/ported/zle/compresult.rs::calclist` with the same
/// semantics; this entry exists for C-name parity in the complist
/// module's symbol table.
/// Port of `calclist()` from `Src/Zle/compresult.c:1495`.
pub fn calclist(showall: i32) -> i32 {
    // c:compresult.c:1495
    // Delegate to the canonical port; the function-table dispatch
    // C uses at complist.c:2028 lands on the same body.
    let r = crate::ported::zle::compresult::calclist(showall);
    let _ = showall;
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compprintfmt() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        // c:1072 — compprintfmt returns the visible width (cc) consumed
        // when rendering the format. Calling with dopr=0 (don't print)
        // and a literal fmt returns its char count.
        let mut stop = 0i32;
        let cc = compprintfmt("hello", 0, 0, 0, 0, &mut stop);
        assert_eq!(cc, 5);
    }

    /// c:1092-1100 + c:1270 — `cc` is a COLUMN count. The literal branch adds
    /// `WCWIDTH_WINT(cchar)`, not 1, so a wide glyph costs two columns.
    ///
    /// `cc` decides the stat truncation (c:1261), the bottom-row abort
    /// (c:1282), the wrap test (c:1300) and `mlprinted` (c:1330); counting a
    /// CJK `$LISTPROMPT` or `format` string one-per-character under-booked
    /// every one of them by the number of wide glyphs it carried.
    #[test]
    fn compprintfmt_counts_wide_glyphs_as_two_columns() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        crate::ported::options::opt_state_set("multibyte", true);
        crate::opts_cache::invalidate_all();
        let mut stop = 0i32;
        // Three CJK glyphs, six columns. The character count is 3.
        assert_eq!(compprintfmt("日本語", 0, 0, 0, 0, &mut stop), 6);
        // Mixed: 5 ASCII + 2 wide = 9 columns from 7 characters.
        assert_eq!(compprintfmt("hello日本", 0, 0, 0, 0, &mut stop), 9);
    }

    /// c:1092-1100 — a combining mark has `WCWIDTH` 0 and occupies no column
    /// of its own, so `e` + U+0301 is one column from two characters.
    #[test]
    fn compprintfmt_counts_a_combining_mark_as_zero_columns() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        crate::ported::options::opt_state_set("multibyte", true);
        crate::opts_cache::invalidate_all();
        let mut stop = 0i32;
        assert_eq!(compprintfmt("e\u{301}", 0, 0, 0, 0, &mut stop), 1);
    }

    /// c:1270 via `WCWIDTH_WINT` = `zwcwidth` (Src/utils.c:730), whose
    /// `if (wcw < 0) return 1;` clamp is the reason an ANSI escape still
    /// costs exactly one column each byte. `wcwidth(3)` answers -1 for
    /// ESC; using it raw would SUBTRACT columns for every escape a
    /// `list-prompt` / `format` carries, which is how these strings are
    /// coloured in practice.
    #[test]
    fn compprintfmt_counts_control_characters_as_one_column_each() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        crate::ported::options::opt_state_set("multibyte", true);
        crate::opts_cache::invalidate_all();
        let mut stop = 0i32;
        // ESC [ 1 m — four units, four columns. doesc=0 so `%` never applies.
        assert_eq!(compprintfmt("\x1b[1m", 0, 0, 0, 0, &mut stop), 4);
    }

    /// c:1330 — `mlprinted = l + (cc / zterm_columns)`. compprintlist reads
    /// this straight after every compprintfmt (c:1458 / c:1579 / c:1637) to
    /// step `ml` past a multi-row explanation. A wide explanation that fills
    /// more than one screen row has to report the row it really used, or the
    /// grid under it is drawn one row too high — which is what a CJK
    /// `format` did: the first explanation scrolled off the top.
    #[test]
    fn compprintfmt_wide_explanation_reports_the_row_it_wrapped_onto() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        crate::ported::options::opt_state_set("multibyte", true);
        crate::opts_cache::invalidate_all();
        // Pin the terminal width so the assertion does not depend on the
        // window the test happens to run in.
        let saved = crate::ported::utils::ZTERM_COLUMNS.swap(40, Ordering::SeqCst);
        // 30 CJK glyphs = 60 columns = one full 40-column row plus 20.
        let fmt: String = "日".repeat(30);
        let mut stop = 0i32;
        let cc = compprintfmt(&fmt, 0, 0, 0, 0, &mut stop);
        let printed = MLPRINTED.load(Ordering::SeqCst);
        crate::ported::utils::ZTERM_COLUMNS.store(saved, Ordering::SeqCst);
        assert_eq!(cc, 60, "30 wide glyphs are 60 columns");
        assert_eq!(printed, 1, "60 columns at width 40 spills onto a second row");
    }

    // ---------- Real-port tests ------------------------------------------

    #[test]
    fn col_indices_match_c() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        // c:167-191 — exact integer indices used by mcolors.files[i].
        assert_eq!(COL_NO, 0);
        assert_eq!(COL_DI, 2);
        assert_eq!(COL_EX, 15);
        assert_eq!(COL_LC, 16);
        assert_eq!(COL_EC, 18);
        assert_eq!(COL_SA, 24);
    }

    #[test]
    fn num_cols_matches_c() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        // c:193 — must match the colnames[] / defcols[] array length.
        assert_eq!(NUM_COLS, 25);
        assert_eq!(COLNAMES.len(), 25);
        assert_eq!(DEFCOLS.len(), 25);
    }

    #[test]
    fn colnames_match_c() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        // c:197-201 — two-letter LS_COLORS keys.
        assert_eq!(COLNAMES[COL_NO], "no");
        assert_eq!(COLNAMES[COL_DI], "di");
        assert_eq!(COLNAMES[COL_LN], "ln");
        assert_eq!(COLNAMES[COL_EX], "ex");
        assert_eq!(COLNAMES[COL_MA], "ma");
    }

    #[test]
    fn defcols_match_c() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        // c:205-209 — default ANSI codes.
        assert_eq!(DEFCOLS[COL_NO], Some("0"));
        assert_eq!(DEFCOLS[COL_DI], Some("1;31"));
        assert_eq!(DEFCOLS[COL_EX], Some("1;32"));
        assert_eq!(DEFCOLS[COL_OR], None); // default for orphan: fallback to ln
        assert_eq!(DEFCOLS[COL_MI], None); // default for missing: fallback to fi
        assert_eq!(DEFCOLS[COL_LC], Some("\x1b["));
        assert_eq!(DEFCOLS[COL_RC], Some("m"));
    }

    #[test]
    fn filecol_allocates_with_defaults() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        // c:487-498 — fresh filecol: prog=NULL, col=arg, next=NULL.
        let fc = filecol(Some("0;32"));
        assert_eq!(fc.col.as_deref(), Some("0;32"));
        assert!(fc.prog.is_none());
        assert!(fc.next.is_none());
    }

    #[test]
    fn filecol_empty_string() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        // The "no LS_COLORS set" path at c:515-516 calls filecol("")
        // for every slot — a REAL empty string, distinct from the NULL
        // that `filecol(defcols[i])` installs for an unset slot at c:545.
        let fc = filecol(Some(""));
        assert_eq!(fc.col.as_deref(), Some(""));
        assert!(fc.prog.is_none());
        assert!(fc.next.is_none());
    }

    /// c:167-191 — pin every COL_* index that the dispatcher relies
    /// on. Catches a regen that reorders the column constants
    /// (silently shifts every `mcolors.files[COL_X]` access by one).
    /// Names match upstream zsh `complist.c:167-191` verbatim.
    #[test]
    fn col_indices_full_set_matches_c_layout() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(COL_FI, 1);
        assert_eq!(COL_LN, 3);
        assert_eq!(COL_PI, 4);
        assert_eq!(COL_SO, 5);
        assert_eq!(COL_BD, 6);
        assert_eq!(COL_CD, 7);
        assert_eq!(COL_OR, 8);
        assert_eq!(COL_MI, 9);
        assert_eq!(COL_SU, 10);
        assert_eq!(COL_SG, 11);
        assert_eq!(COL_TW, 12);
        assert_eq!(COL_OW, 13);
        assert_eq!(COL_ST, 14);
        assert_eq!(COL_RC, 17);
        assert_eq!(COL_TC, 19);
        assert_eq!(COL_SP, 20);
        assert_eq!(COL_MA, 21); // c:188 marker
        assert_eq!(COL_HI, 22); // c:189 highlight
        assert_eq!(COL_DU, 23); // c:190 duplicate
    }

    /// c:197-201 — `COLNAMES` is the canonical LS_COLORS two-letter
    /// key list. Every entry is exactly 2 lowercase ASCII letters.
    /// Pin the shape because LS_COLORS parsing uses `strncmp(p, name, 2)`
    /// after locating an `=`; a regen that adds a 1-char or 3-char
    /// entry would mismatch the C-side `len=2` walk.
    #[test]
    fn colnames_entries_are_two_lowercase_letters() {
        let _g = crate::test_util::global_state_lock();
        for (i, &name) in COLNAMES.iter().enumerate() {
            assert_eq!(
                name.len(),
                2,
                "COLNAMES[{}] = {:?} must be exactly 2 chars",
                i,
                name
            );
            for c in name.chars() {
                assert!(
                    c.is_ascii_lowercase(),
                    "COLNAMES[{}] = {:?} contains non-lowercase char {:?}",
                    i,
                    name,
                    c
                );
            }
        }
    }

    /// c:197-201 — COLNAMES has no duplicates. The C source uses
    /// `strncmp` with `len=2` to find the matching index; duplicates
    /// would silently make later entries unreachable.
    #[test]
    fn colnames_has_no_duplicates() {
        let _g = crate::test_util::global_state_lock();
        let unique: std::collections::HashSet<_> = COLNAMES.iter().copied().collect();
        assert_eq!(unique.len(), COLNAMES.len(), "duplicate entry in COLNAMES");
    }

    /// c:205-209 — `DEFCOLS` parallels COLNAMES; both must have the
    /// same length. A length mismatch breaks the index-zipping
    /// the `getcoldef` path relies on at c:330.
    #[test]
    fn defcols_and_colnames_have_equal_lengths() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(
            DEFCOLS.len(),
            COLNAMES.len(),
            "DEFCOLS and COLNAMES must have parallel indices"
        );
        assert_eq!(
            NUM_COLS,
            COLNAMES.len(),
            "NUM_COLS must equal COLNAMES.len()"
        );
    }

    /// c:488 — `filecol(col)` produces a node whose `col` field is
    /// owned (independent of caller). Pin the Cow / clone contract.
    #[test]
    fn filecol_owns_its_col_string() {
        let _g = crate::test_util::global_state_lock();
        let original = "0;31".to_string();
        let fc = filecol(Some(&original));
        // Even if the caller mutates the original, fc.col stays
        // intact (it's a copy/owned slice).
        drop(original);
        assert_eq!(fc.col.as_deref(), Some("0;31"));
    }

    /// c:488 — Multiple `filecol()` calls produce INDEPENDENT nodes.
    /// Pin the no-shared-mutation contract.
    #[test]
    fn filecol_distinct_calls_produce_independent_nodes() {
        let _g = crate::test_util::global_state_lock();
        let a = filecol(Some("red"));
        let b = filecol(Some("blue"));
        assert_eq!(a.col.as_deref(), Some("red"));
        assert_eq!(b.col.as_deref(), Some("blue"));
        assert!(a.prog.is_none());
        assert!(b.next.is_none());
    }

    /// c:275 — `getcolval` with empty input returns empty. Pin the
    /// edge case so a regen panicking on empty input gets caught.
    #[test]
    fn getcolval_empty_input_returns_empty() {
        let _g = crate::test_util::global_state_lock();
        let (decoded, rest) = getcolval("", 0);
        assert_eq!(decoded, "");
        assert_eq!(rest, "");
    }

    /// c:1054 — `compprintnl` should be safe to call without ZLE
    /// state set up. Pin no-panic contract.
    #[test]
    fn compprintnl_does_not_panic_outside_zle() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        let _ = compprintnl(0);
    }

    // ─── zsh-corpus pins for getcolval escape handling ──────────────

    /// `getcolval("red:rest", 0)` parses up to `:`.
    #[test]
    fn complist_corpus_getcolval_stops_at_colon() {
        let _g = crate::test_util::global_state_lock();
        let (decoded, rest) = getcolval("red:rest", 0);
        assert_eq!(decoded, "red");
        assert_eq!(rest, ":rest");
    }

    /// `getcolval` with `multi=1` stops at `=` too.
    #[test]
    fn complist_corpus_getcolval_multi_stops_at_equals() {
        let _g = crate::test_util::global_state_lock();
        let (decoded, rest) = getcolval("foo=bar", 1);
        assert_eq!(decoded, "foo");
        assert_eq!(rest, "=bar");
    }

    /// `getcolval` with `multi=0` does NOT stop at `=`.
    #[test]
    fn complist_corpus_getcolval_no_multi_keeps_equals() {
        let _g = crate::test_util::global_state_lock();
        let (decoded, _) = getcolval("foo=bar", 0);
        assert_eq!(decoded, "foo=bar");
    }

    /// Backslash escapes: \n → newline.
    #[test]
    fn complist_corpus_getcolval_backslash_n_is_newline() {
        let _g = crate::test_util::global_state_lock();
        let (decoded, _) = getcolval(r"a\nb", 0);
        assert_eq!(decoded, "a\nb");
    }

    /// Backslash escapes: \e → ESC.
    #[test]
    fn complist_corpus_getcolval_backslash_e_is_esc() {
        let _g = crate::test_util::global_state_lock();
        let (decoded, _) = getcolval(r"\e[1m", 0);
        assert_eq!(decoded, "\x1b[1m");
    }

    /// Backslash escapes: octal `\033` → ESC.
    #[test]
    fn complist_corpus_getcolval_octal_033_is_esc() {
        let _g = crate::test_util::global_state_lock();
        let (decoded, _) = getcolval(r"\033", 0);
        assert_eq!(decoded, "\x1b");
    }

    /// Control-char shorthand `^A` → 0x01.
    #[test]
    fn complist_corpus_getcolval_caret_shorthand() {
        let _g = crate::test_util::global_state_lock();
        let (decoded, _) = getcolval("^A", 0);
        assert_eq!(decoded.as_bytes(), b"\x01");
    }

    /// Underscore alias `\_` → space.
    #[test]
    fn complist_corpus_getcolval_underscore_is_space() {
        let _g = crate::test_util::global_state_lock();
        let (decoded, _) = getcolval(r"a\_b", 0);
        assert_eq!(decoded, "a b");
    }

    // ═══════════════════════════════════════════════════════════════════
    // C-parity tests pinning Src/Zle/complist.c.
    // ═══════════════════════════════════════════════════════════════════

    /// `getcolval("")` returns empty + unchanged input cursor.
    #[test]
    fn getcolval_empty_returns_empty_pair() {
        let _g = crate::test_util::global_state_lock();
        let (decoded, rest) = getcolval("", 0);
        assert!(decoded.is_empty(), "empty in → empty decoded");
        assert!(rest.is_empty(), "empty in → empty rest");
    }

    /// `getcolval("abc", 0)` with multi=0 returns full "abc"
    /// (plain chars pass through).
    #[test]
    fn getcolval_plain_chars_pass_through() {
        let _g = crate::test_util::global_state_lock();
        let (decoded, _rest) = getcolval("abc", 0);
        assert_eq!(decoded, "abc", "plain chars pass through unchanged");
    }

    /// `getcoldef("")` on empty input returns None.
    /// C: starts with `*s == '('` check; empty falls through.
    #[test]
    fn getcoldef_empty_input_returns_none() {
        let _g = crate::test_util::global_state_lock();
        let r = getcoldef("");
        assert!(r.is_none(), "empty input → no coldef");
    }

    /// `zcoff()` runs without panic — clears color state.
    /// C `Src/Zle/complist.c:597` emits `\x1b[m` (reset SGR).
    #[test]
    fn zcoff_runs_without_panic() {
        let _g = crate::test_util::global_state_lock();
        zcoff();
        zcoff();
    }

    /// c:642 / c:659 — the in-string colour reset `doiscol` emits is
    /// `zcputs(NULL, COL_NO)`, i.e. the `no=` cap put through `zlrputs`,
    /// which wraps it in `lc=` / `rc=` (c:569-571). The port wrote a
    /// literal `ESC [ 0 m` instead, so all three meta keys were dropped
    /// on every `(#b)` backreference region: with
    ///
    ///     zstyle ':completion:*' list-colors \
    ///         'lc=<' 'rc=>' 'no=35' '=(#b)(l)(*)=0=31=32'
    ///
    /// zsh emits `<35><31>l…` and the port emitted `ESC[0m<31>l…`
    /// (measured via scripts/comptab_parity.py on `ls /usr/l`).
    #[test]
    fn doiscol_reset_uses_no_cap_wrapped_in_lc_rc() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        {
            let mut mc = MCOLORS.lock().unwrap();
            mc.files = (0..NUM_COLS).map(|_| filecol(None)).collect();
            mc.files[COL_NO] = filecol(Some("35"));
            mc.files[COL_LC] = filecol(Some("<"));
            mc.files[COL_RC] = filecol(Some(">"));
        }
        LAST_CAP.lock().unwrap().clear();
        // One pending region: begins at 0, ends at 5, cap "31".
        *PATCOLS.lock().unwrap() = vec!["31".to_string()];
        PATCOLS_IDX.store(0, Ordering::Relaxed);
        CURISBEG.store(0, Ordering::Relaxed);
        CURISSEND.store(0, Ordering::Relaxed);
        CURISCOL.store(0, Ordering::Relaxed);
        {
            let mut bp = BEGPOS.lock().unwrap();
            bp.iter_mut().for_each(|x| *x = 0xfffffff);
            bp[0] = 0;
        }
        {
            let mut ep = ENDPOS.lock().unwrap();
            ep.iter_mut().for_each(|x| *x = 0xfffffff);
            ep[0] = 5;
        }
        SENDPOS
            .lock()
            .unwrap()
            .iter_mut()
            .for_each(|x| *x = 0xfffffff);
        CURISCOLS.lock().unwrap().iter_mut().for_each(|c| c.clear());

        let mut fds = [0 as libc::c_int; 2];
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0, "pipe(2)");
        let saved = crate::ported::init::SHTTY.load(Ordering::Relaxed);
        crate::ported::init::SHTTY.store(fds[1], Ordering::Relaxed);
        doiscol(0);
        crate::ported::init::SHTTY.store(saved, Ordering::Relaxed);
        unsafe { libc::close(fds[1]) };
        let mut buf = [0u8; 64];
        let n = unsafe { libc::read(fds[0], buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        unsafe { libc::close(fds[0]) };
        assert!(n > 0, "read from capture pipe");
        let out = String::from_utf8_lossy(&buf[..n.max(0) as usize]).to_string();
        assert_eq!(
            out, "<35><31>",
            "c:659-660 — `no=` cap wrapped in lc/rc, then the region cap"
        );
    }

    /// c:622 — `zlrputs(patcols[0])` is unconditional, so an EMPTY base
    /// cap still emits `lc=` + `rc=`. The port skipped the call when the
    /// cap was empty, which `list-colors 'lc=<' 'rc=>' '=(#b)(l)(*)==31=32'`
    /// exposes: zsh opens each match with `<>`, the port with nothing.
    #[test]
    fn initiscol_empty_cap_still_emits_lc_rc() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        {
            let mut mc = MCOLORS.lock().unwrap();
            mc.files = (0..NUM_COLS).map(|_| filecol(None)).collect();
            mc.files[COL_LC] = filecol(Some("<"));
            mc.files[COL_RC] = filecol(Some(">"));
        }
        LAST_CAP.lock().unwrap().clear();
        *PATCOLS.lock().unwrap() = vec![String::new(), "31".to_string()];

        let mut fds = [0 as libc::c_int; 2];
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0, "pipe(2)");
        let saved = crate::ported::init::SHTTY.load(Ordering::Relaxed);
        crate::ported::init::SHTTY.store(fds[1], Ordering::Relaxed);
        initiscol();
        crate::ported::init::SHTTY.store(saved, Ordering::Relaxed);
        unsafe { libc::close(fds[1]) };
        let mut buf = [0u8; 64];
        let n = unsafe { libc::read(fds[0], buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        unsafe { libc::close(fds[0]) };
        assert!(n > 0, "read from capture pipe");
        let out = String::from_utf8_lossy(&buf[..n.max(0) as usize]).to_string();
        assert_eq!(out, "<>", "c:622 — empty cap is still lc + cap + rc");
    }

    /// `cleareol()` runs without panic. C emits termcap `ce`.
    #[test]
    fn cleareol_runs_without_panic() {
        let _g = crate::test_util::global_state_lock();
        cleareol();
    }

    /// c:580-592 — `zcputs(group, colour)` is `void` and walks
    /// `mcolors.files[colour]`. This test pinned a Rust-only
    /// `(&str, Option<&str>) -> String` shape with no C counterpart
    /// (no chain walk, no `fc->prog` test, no `zlrputs("0")`
    /// fallback); it now pins the real signature and the c:591
    /// fallback, which must not panic on an empty slot chain.
    #[test]
    fn zcputs_unset_slot_falls_back_to_reset() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        {
            let mut mc = MCOLORS.lock().unwrap();
            mc.files.clear();
        }
        LAST_CAP.lock().unwrap().clear();
        zcputs(Some("group"), COL_NO); // c:591 zlrputs("0")
        assert_eq!(
            LAST_CAP.lock().unwrap().as_str(),
            "0",
            "c:591 - an unset slot emits the \"0\" reset cap"
        );
    }

    // ═══════════════════════════════════════════════════════════════════
    // Additional C-parity tests for Src/Zle/complist.c getcolval escape
    // decoder. Each backslash-escape branch tested independently per
    // c:283-303 / ^X shorthand per c:305-316.
    // ═══════════════════════════════════════════════════════════════════

    /// c:280 — `getcolval` stops at `:` (terminator), leaves tail intact.
    #[test]
    fn getcolval_stops_at_colon() {
        let _g = crate::test_util::global_state_lock();
        let (val, rest) = getcolval("abc:def", 0);
        assert_eq!(val, "abc");
        assert_eq!(rest, ":def", "tail preserves colon for caller");
    }

    /// c:280 — multi=0, `=` is NOT a terminator (only `:` is).
    #[test]
    fn getcolval_multi_zero_ignores_equals() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("a=b:c", 0);
        assert_eq!(val, "a=b", "= is verbatim when multi=0");
    }

    /// c:280 — multi=1, `=` IS a terminator alongside `:`.
    #[test]
    fn getcolval_multi_nonzero_stops_at_equals() {
        let _g = crate::test_util::global_state_lock();
        let (val, rest) = getcolval("key=val", 1);
        assert_eq!(val, "key");
        assert_eq!(rest, "=val");
    }

    /// c:258 — `\a` → 0x07 (bell).
    #[test]
    fn getcolval_backslash_a_is_bell() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("\\a", 0);
        assert_eq!(val.as_bytes(), b"\x07");
    }

    /// c:259 — `\n` → newline (0x0a).
    #[test]
    fn getcolval_backslash_n_is_newline() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("\\n", 0);
        assert_eq!(val.as_bytes(), b"\n");
    }

    /// c:260 — `\b` → backspace (0x08).
    #[test]
    fn getcolval_backslash_b_is_backspace() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("\\b", 0);
        assert_eq!(val.as_bytes(), b"\x08");
    }

    /// c:261 — `\t` → tab.
    #[test]
    fn getcolval_backslash_t_is_tab() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("\\t", 0);
        assert_eq!(val.as_bytes(), b"\t");
    }

    /// c:265 — `\e` → escape (0x1b — the SGR escape lead-in!).
    #[test]
    fn getcolval_backslash_e_is_escape() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("\\e", 0);
        assert_eq!(val.as_bytes(), b"\x1b");
    }

    /// c:266 — `\_` → space (LS_COLORS-specific shorthand so values
    /// with spaces don't need quoting).
    #[test]
    fn getcolval_backslash_underscore_is_space() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("\\_", 0);
        assert_eq!(val.as_bytes(), b" ");
    }

    /// c:267 — `\?` → DEL (0x7f).
    #[test]
    fn getcolval_backslash_question_is_del() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("\\?", 0);
        assert_eq!(val.as_bytes(), b"\x7f");
    }

    /// c:296-303 — `\033` → 0x1b (3-digit octal escape, common SGR lead).
    #[test]
    fn getcolval_octal_033_is_escape() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("\\033", 0);
        assert_eq!(val.as_bytes(), b"\x1b", "octal \\033 → 0x1b");
    }

    /// c:296-303 — `\7` → 0x07 (single-digit octal).
    #[test]
    fn getcolval_single_digit_octal() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("\\7", 0);
        assert_eq!(val.as_bytes(), b"\x07");
    }

    /// c:296-303 — `\77` → 0o77 = 0x3f (two-digit octal).
    #[test]
    fn getcolval_two_digit_octal() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("\\77", 0);
        assert_eq!(val.as_bytes(), &[0o77]);
    }

    /// c:305-316 — `^A` → 0x01 (Ctrl-A, `n & !0x60` strips high bits).
    #[test]
    fn getcolval_caret_uppercase_ctrl_a() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("^A", 0);
        assert_eq!(val.as_bytes(), b"\x01");
    }

    /// c:305-316 — `^[` → 0x1b (Ctrl-[, the SGR escape).
    #[test]
    fn getcolval_caret_bracket_is_escape() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("^[", 0);
        assert_eq!(val.as_bytes(), b"\x1b", "^[ is Ctrl-[ = ESC");
    }

    /// c:305-316 — `^a` → 0x01 (lowercase also maps to Ctrl-A).
    #[test]
    fn getcolval_caret_lowercase_ctrl_a() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("^a", 0);
        assert_eq!(val.as_bytes(), b"\x01", "^a is Ctrl-A (case-insensitive)");
    }

    /// c:305-316 — `^?` → 0x7f (DEL, special-cased).
    #[test]
    fn getcolval_caret_question_is_del() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("^?", 0);
        assert_eq!(val.as_bytes(), b"\x7f");
    }

    /// c:317 — verbatim copy of plain ASCII chars.
    #[test]
    fn getcolval_plain_ascii_verbatim() {
        let _g = crate::test_util::global_state_lock();
        let (val, _) = getcolval("hello", 0);
        assert_eq!(val, "hello");
    }

    /// c:488-497 — `filecol(col)` returns a struct with col field set
    /// and prog=None, next=None (fresh chain head).
    #[test]
    fn filecol_constructs_with_col_set_others_none() {
        let _g = crate::test_util::global_state_lock();
        let f = filecol(Some("01;31"));
        assert_eq!(f.col.as_deref(), Some("01;31"));
        assert!(f.prog.is_none());
        assert!(f.next.is_none());
    }

    /// `getcolval("")` returns empty value, empty rest (corpus-pin).
    #[test]
    fn getcolval_empty_returns_empty_pair_corpus_pin() {
        let _g = crate::test_util::global_state_lock();
        let (val, rest) = getcolval("", 0);
        assert!(val.is_empty());
        assert!(rest.is_empty());
    }

    // ═══════════════════════════════════════════════════════════════════
    // Additional C-parity tests for Src/Zle/complist.c
    // c:143 filecol / c:238 getcolval / c:314 getcoldef / c:366 getcols
    // c:506 zlrputs / c:523 zcputs / c:533 zcoff / c:551 cleareol /
    // c:802 putmatchcol / c:838 putfilecol / c:987 compprintnl /
    // c:1157 compzputs
    // ═══════════════════════════════════════════════════════════════════

    /// c:238 — `getcolval` is deterministic.
    #[test]
    fn getcolval_is_deterministic() {
        let _g = crate::test_util::global_state_lock();
        for s in ["", "01", "01;31", "01;32:something"] {
            let first = getcolval(s, 0);
            for _ in 0..3 {
                assert_eq!(
                    getcolval(s, 0),
                    first,
                    "getcolval({:?}, 0) must be deterministic",
                    s
                );
            }
        }
    }

    /// c:238 — `getcolval` returns (String, &str) (compile-time type pin).
    #[test]
    fn getcolval_returns_tuple_string_str_type() {
        let _g = crate::test_util::global_state_lock();
        let _: (String, &str) = getcolval("abc", 0);
    }

    /// c:314 — `getcoldef("")` empty input returns None.
    #[test]
    fn getcoldef_empty_returns_none() {
        let _g = crate::test_util::global_state_lock();
        assert!(getcoldef("").is_none(), "empty input → None");
    }

    /// c:314 — `getcoldef` returns Option<String> (compile-time type pin).
    #[test]
    fn getcoldef_returns_option_string_type() {
        let _g = crate::test_util::global_state_lock();
        let _: Option<String> = getcoldef("foo");
    }

    /// c:533 — `zcoff` is idempotent / safe.
    #[test]
    fn zcoff_idempotent() {
        let _g = crate::test_util::global_state_lock();
        for _ in 0..5 {
            zcoff();
        }
    }

    /// c:551 — `cleareol` is idempotent / safe.
    #[test]
    fn cleareol_idempotent() {
        let _g = crate::test_util::global_state_lock();
        for _ in 0..5 {
            cleareol();
        }
    }

    /// c:802 — `putmatchcol("", "")` returns i32 (type pin).
    #[test]
    fn putmatchcol_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = putmatchcol("", "");
    }

    /// c:838 — `putfilecol("", "", 0, 0)` returns i32 (type pin).
    #[test]
    fn putfilecol_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = putfilecol("", "", 0, 0);
    }

    /// c:987 — `compprintnl(0)` returns i32 (type pin).
    #[test]
    fn compprintnl_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = compprintnl(0);
    }

    /// c:1157 — `compzputs("", 0)` returns i32 (type pin).
    #[test]
    fn compzputs_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = compzputs("", 0);
    }

    /// c:506 — `zlrputs("")` empty cap is safe.
    #[test]
    fn zlrputs_empty_no_panic() {
        let _g = crate::test_util::global_state_lock();
        let _ = zlrputs("");
    }

    // ═══════════════════════════════════════════════════════════════════
    // Additional C-parity tests for Src/Zle/complist.c
    // c:366 getcols / c:523 zcputs / c:573 initiscol / c:632 doiscol /
    // c:901 asklistscroll / c:1191 compprintlist / c:2207 complistmatches /
    // c:2647 msearchpush / c:2662 msearchpop / c:3039 menuselect /
    // c:3051-3165 lifecycle
    // ═══════════════════════════════════════════════════════════════════

    /// c:366 — `getcols` returns i32 (compile-time type pin).
    #[test]
    fn getcols_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = getcols("");
    }

    /// c:580 — `zcputs(char *group, int colour)` is `void`
    /// (compile-time type pin; C has no return value).
    #[test]
    fn zcputs_returns_unit_type() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        let _: () = zcputs(None, COL_NO);
    }

    /// c:573 — `initiscol` returns i32 (compile-time type pin).
    #[test]
    fn initiscol_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = initiscol();
    }

    /// c:632 — `doiscol(N)` returns i32 (compile-time type pin).
    #[test]
    fn doiscol_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = doiscol(0);
    }

    /// c:901 — `asklistscroll(0)` returns i32 (compile-time type pin).
    #[test]
    fn asklistscroll_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = asklistscroll(0);
    }

    /// c:1191 — `compprintlist` returns i32 (compile-time type pin).
    #[test]
    fn compprintlist_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = compprintlist(0);
    }

    /// c:1647-1649 / c:1670 — the two grid cursors must advance in time
    /// proportional to the MATCH COUNT, not to `lcount * lins`.
    ///
    /// This is a wall-clock test because the defect it pins is wall-clock
    /// only: the byte stream was already identical to zsh's. C advances `p`
    /// and `q` one match at a time, so a column step costs `g->lins`
    /// increments; that is cheap in C and was not in this port, where each
    /// increment re-sliced `g->matches` and called `skipnolist`. On the
    /// group below (40000 matches, 2 columns, 20000 lines) the old advance
    /// performed 20000 * 20000 = 400M of those and took ~20 s; the real
    /// `man <TAB>` case on this host (33862 matches, 10 columns) took 22 s
    /// where zsh takes 0.9 s, which the pty parity harness scores as "zshrs
    /// drew no list" because its settle window closes 300 ms after the last
    /// byte.
    ///
    /// `mnew = 1` is what the FIRST menu-select paint sets (c:2028), and it
    /// is what disables the `!mnew && ml > mlend` early exit (c:1672) — so
    /// the whole grid is walked while only row 0 is inside the window. That
    /// is exactly the shape that was slow.
    ///
    /// The bound is 5 s against a post-fix cost of well under a second, so
    /// load on a busy CI box cannot flip it; only a return to quadratic
    /// advancing can.
    #[test]
    fn compprintlist_grid_advance_cost_is_linear_in_matches() {
        let _g = crate::test_util::global_state_lock();
        let _g2 = crate::ported::zle::zle_main::zle_test_setup();

        const N: i32 = 40000;
        const COLS: i32 = 2;
        let lins = N / COLS;

        let mut group = crate::ported::zle::comp_h::Cmgroup {
            mcount: N,
            lcount: N,
            dcount: N,
            cols: COLS,
            lins,
            width: 10,
            ..Default::default()
        };
        group.matches = (0..N)
            .map(|i| crate::ported::zle::comp_h::Cmatch {
                str: Some(format!("m{:07}", i)),
                gnum: i,
                ..Default::default()
            })
            .collect();

        // Save what this test perturbs; sibling tests share these globals.
        let saved = (
            MLBEG.load(Ordering::SeqCst),
            MLEND.load(Ordering::SeqCst),
            MNEW.load(Ordering::SeqCst),
            MSELECT.load(Ordering::SeqCst),
            MHASSTAT.load(Ordering::SeqCst),
            LAST_TYPE.load(Ordering::SeqCst),
        );

        MLBEG.store(0, Ordering::SeqCst);
        MLEND.store(1, Ordering::SeqCst); // only row 0 is on screen
        MNEW.store(1, Ordering::SeqCst); // first paint: walk every row
        MSELECT.store(-1, Ordering::SeqCst); // no mtab/mgtab writes
        MHASSTAT.store(0, Ordering::SeqCst);
        LAST_TYPE.store(0, Ordering::SeqCst);
        errflag.store(0, Ordering::SeqCst);
        if let Some(m) = crate::ported::zle::compcore::listdat.get() {
            let mut ld = m.lock().unwrap();
            ld.nlines = lins;
            ld.onlyexpl = 0;
        }
        *crate::ported::zle::compcore::amatches
            .get_or_init(|| std::sync::Mutex::new(Vec::new()))
            .lock()
            .unwrap() = vec![group];

        let t0 = std::time::Instant::now();
        let _ = compprintlist(0);
        let elapsed = t0.elapsed();

        crate::ported::zle::compcore::amatches
            .get()
            .unwrap()
            .lock()
            .unwrap()
            .clear();
        MLBEG.store(saved.0, Ordering::SeqCst);
        MLEND.store(saved.1, Ordering::SeqCst);
        MNEW.store(saved.2, Ordering::SeqCst);
        MSELECT.store(saved.3, Ordering::SeqCst);
        MHASSTAT.store(saved.4, Ordering::SeqCst);
        LAST_TYPE.store(saved.5, Ordering::SeqCst);

        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "compprintlist over {} matches in {} columns took {:?}; the grid \
             cursors are advancing one match at a time again (c:1649/c:1670)",
            N,
            COLS,
            elapsed
        );
    }

    /// c:2207 — `complistmatches` returns i32 (compile-time type pin).
    #[test]
    fn complistmatches_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = complistmatches(std::ptr::null_mut(), std::ptr::null_mut());
    }

    /// c:2266 — `msearchpush` records the current search state and
    /// `msearchpop` restores it, returning the saved direction.
    #[test]
    fn msearchpush_then_pop_restores_state() {
        let _g = crate::test_util::global_state_lock();
        MSEARCHSTACK.lock().unwrap().clear();
        *MSEARCHSTR.lock().unwrap() = "ab".to_string();
        MLINE.store(3, Ordering::SeqCst);
        MCOL.store(4, Ordering::SeqCst);
        msearchpush(7, 1);
        *MSEARCHSTR.lock().unwrap() = "abc".to_string();
        MLINE.store(0, Ordering::SeqCst);
        MCOL.store(0, Ordering::SeqCst);
        assert_eq!(msearchpop(), 1);
        assert_eq!(*MSEARCHSTR.lock().unwrap(), "ab");
        assert_eq!(MLINE.load(Ordering::SeqCst), 3);
        assert_eq!(MCOL.load(Ordering::SeqCst), 4);
        MSEARCHSTACK.lock().unwrap().clear();
    }

    /// c:2662 — `msearchpop` returns i32.
    #[test]
    fn msearchpop_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = msearchpop();
    }

    /// c:3515 — `menuselect` returns i32. C's signature is
    /// `static int menuselect(char **args)` (c:3501), so it takes the
    /// widget's argument vector.
    #[test]
    fn menuselect_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = menuselect(&[]);
    }

    /// c:3505-3510 — with no menu in progress (`!minfo.cur`) `menuselect`
    /// clears the `selected` handshake flag (c:3506) BEFORE running the menu
    /// completion (c:3507), so the c:3508 early-return test observes only
    /// what THIS invocation set.
    ///
    /// The post-condition is NOT `selected == 0`, and asserting that was
    /// wrong: c:3512 reads
    /// `minfo.cur && (minfo.asked == 2 || domenuselect(NULL, NULL)) && !d`,
    /// and C's `&&` evaluates left to right — so `domenuselect` is CALLED
    /// before `!d` is ever tested, and `domenuselect` stores `selected = 1`
    /// at c:2589. Any run in which c:3507's `menucomplete` managed to build
    /// a menu therefore ends with `selected == 1`, which is precisely what C
    /// produces. Whether a menu gets built depends on the completion state
    /// the process happens to be in, which is why `assert_eq!(selected, 0)`
    /// passed for this test alone and failed in a full `cargo test --lib`
    /// run (observed: `selected=1 minfo.cur=Some menucmp=1`).
    ///
    /// What c:3506 *does* guarantee, and what is pinned here: a STALE
    /// `selected = 1` left by an earlier invocation must not short-circuit
    /// the widget at c:3508-3509. Delete c:3506 and `|| selected` is already
    /// true on entry, so `menuselect` returns 0 at c:3509 without ever
    /// calling `menucomplete` — leaving the entry state untouched, i.e.
    /// `selected == 1` AND `minfo.cur == None`. With c:3506 in place at
    /// least one of those two must have moved, whichever completion state
    /// this process is in.
    ///
    /// Regression pin (kept from the original test): the body must call
    /// `menuselect`, not `menucomplete` — a different function entirely,
    /// which never touches `selected`, never consults `minfo.asked`, and
    /// never reaches `domenuselect(NULL, NULL)` (c:3512). That NULL `dummy`
    /// is the whole point of the widget: `domenuselect` bails early on
    /// `dummy && !getsparam("MENUSELECT")` (c:2407-2408), so only a NULL
    /// `dummy` lets the explicit `menu-select` widget start interactive
    /// selection when `$MENUSELECT` is unset.
    #[test]
    fn menuselect_clears_selected_before_completing() {
        let _g = crate::test_util::global_state_lock();
        // No menu in progress → c:3505 is taken.
        if let Some(lk) = MINFO.get() {
            if let Ok(mut mi) = lk.lock() {
                mi.cur = None;
            }
        }
        let cur_before = MINFO
            .get()
            .and_then(|lk| lk.lock().ok())
            .map(|mi| mi.cur.is_some())
            .unwrap_or(false);
        assert!(!cur_before, "test precondition: minfo.cur must start NULL");

        // The stale flag c:3506 exists to clear.
        SELECTED.store(1, Ordering::SeqCst);
        let _ = menuselect(&[]);

        let selected_after = SELECTED.load(Ordering::SeqCst);
        let cur_after = MINFO
            .get()
            .and_then(|lk| lk.lock().ok())
            .map(|mi| mi.cur.is_some())
            .unwrap_or(false);
        assert!(
            selected_after == 0 || cur_after,
            "c:3506 — the stale `selected = 1` must be cleared before c:3507, \
             so c:3508-3509 cannot return early on it. Entry state came back \
             unchanged (selected={selected_after}, minfo.cur set={cur_after}), \
             which is exactly what dropping `selected = 0` produces: c:3508's \
             `|| selected` fires and `menucomplete` never runs"
        );
    }

    /// c:3051-3165 — every lifecycle hook returns 0 (success sentinel).
    #[test]
    fn complist_lifecycle_all_zero() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(setup_(), 0);
        assert_eq!(features_(), 0);
        assert_eq!(enables_(), 0);
        assert_eq!(boot_(), 0);
        assert_eq!(cleanup_(), 0);
        assert_eq!(finish_(), 0);
    }

    /// c:3571-3577 — `boot_` MUST create the `menu-select` ZLE function.
    ///
    /// `menu-select` is not in `Src/Zle/iwidgets.list`; it exists only once
    /// `zsh/complist` is loaded, via
    /// `addzlefunction("menu-select", menuselect,
    ///                 ZLE_MENUCMP|ZLE_KEEPSUFFIX|ZLE_ISCOMP)` (c:3571-3572).
    /// The port used to skip that call, so `zle -la | grep -cx menu-select`
    /// gave 0 against zsh's 1 and `zle -C menu-select .menu-select
    /// _main_complete` (compinit sh:560) had no base widget to bind.
    #[test]
    fn boot_registers_menu_select_widget() {
        use crate::ported::zle::zle_h::TH_IMMORTAL;
        use crate::ported::zle::zle_h::{WIDGET_INT, ZLE_ISCOMP, ZLE_KEEPSUFFIX, ZLE_MENUCMP};
        use crate::ported::zle::zle_thingy::thingytab;
        let _g = crate::test_util::global_state_lock();
        // Start from a clean slate: a previous test's boot_ may have left the
        // widget registered, and `addzlefunction` refuses to re-register over
        // an existing TH_IMMORTAL `.menu-select` (c:291-293).
        cleanup_();
        assert_eq!(boot_(), 0, "c:3581 — boot_ returns 0 on success");

        let tab = thingytab().lock().unwrap();
        for nam in ["menu-select", ".menu-select"] {
            let t = tab
                .get(nam)
                .unwrap_or_else(|| panic!("c:3571 — `{}` missing from thingytab", nam));
            let w = t
                .widget
                .as_ref()
                .unwrap_or_else(|| panic!("c:299/301 — `{}` bound to no widget", nam));
            // c:295 `w->flags = WIDGET_INT | flags;` + c:3572 flag word.
            assert_eq!(
                w.flags,
                WIDGET_INT | ZLE_MENUCMP | ZLE_KEEPSUFFIX | ZLE_ISCOMP,
                "c:3572 — wrong flag word on `{}`",
                nam
            );
        }
        // c:300 — only the dotted anchor is immortal; the bare name stays
        // rebindable so `zle -C menu-select …` (compinit sh:560) can take it.
        assert_ne!(
            tab[".menu-select"].flags & TH_IMMORTAL,
            0,
            "c:300 — `.menu-select` must be TH_IMMORTAL"
        );
        assert_eq!(
            tab["menu-select"].flags & TH_IMMORTAL,
            0,
            "c:301 — bare `menu-select` must stay rebindable"
        );
        drop(tab);
        // Leave the widget unregistered: C guarantees one boot_ per load
        // (module.c:2255-2257 short-circuits an already-linked module), and
        // c:3573-3576 makes a second registration an error, so every test
        // touching boot_ has to hand the global table back as it found it.
        cleanup_();
    }

    /// c:3591 — `cleanup_` runs `deletezlefunction(w_menuselect)`, so an
    /// unloaded complist takes `menu-select` back out of `zle -la`.
    #[test]
    fn cleanup_removes_menu_select_widget() {
        use crate::ported::zle::zle_thingy::thingytab;
        let _g = crate::test_util::global_state_lock();
        cleanup_();
        assert_eq!(boot_(), 0);
        assert_eq!(cleanup_(), 0);
        let tab = thingytab().lock().unwrap();
        assert!(
            !tab.contains_key("menu-select") && !tab.contains_key(".menu-select"),
            "c:3591 — deletezlefunction must unbind both thingies"
        );
    }

    /// c:3083 — `menuselect_bindings` returns i32.
    #[test]
    fn menuselect_bindings_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = menuselect_bindings();
    }

    // ═══════════════════════════════════════════════════════════════════
    // Additional C-parity tests for Src/Zle/complist.c
    // c:238 getcolval / c:314 getcoldef / c:506 zlrputs / c:523 zcputs /
    // c:533 zcoff / c:551 cleareol / c:739 clprintfmt / c:802 putmatchcol /
    // c:838 putfilecol / c:987 compprintnl / c:1157 compzputs
    // ═══════════════════════════════════════════════════════════════════

    /// c:238 — `getcolval("", 0)` returns (String, &str) tuple.
    #[test]
    fn getcolval_returns_string_str_tuple_type() {
        let _: (String, &str) = getcolval("", 0);
    }

    /// c:238 — `getcolval` empty input deterministic.
    #[test]
    fn getcolval_empty_deterministic() {
        let (a, _) = getcolval("", 0);
        let (b, _) = getcolval("", 0);
        assert_eq!(a, b, "getcolval('') must be pure");
    }

    /// c:314 — `getcoldef("")` returns Option<String> (alt name pin).
    #[test]
    fn getcoldef_returns_option_string_pin_alt() {
        let _: Option<String> = getcoldef("");
    }

    /// c:314 — `getcoldef("")` empty input returns None (alt).
    #[test]
    fn getcoldef_empty_returns_none_alt() {
        assert!(getcoldef("").is_none(), "empty colour-def → None");
    }

    /// c:506 — `zlrputs("")` empty cap returns i32 (compile-time pin).
    #[test]
    fn zlrputs_empty_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = zlrputs("");
    }

    /// c:580 — `zcputs(NULL, COL_NO)` is `void` (compile-time pin, alt).
    #[test]
    fn zcputs_returns_unit_pin_alt() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        let _: () = zcputs(None, COL_NO);
    }

    /// c:566 — a repeated `zcputs` of the SAME slot writes once: the
    /// second call hits zlrputs's `strcmp(last_cap, cap)` guard, so
    /// last_cap is unchanged.
    #[test]
    fn zcputs_repeat_same_slot_is_idempotent() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();
        zcputs(None, COL_NO);
        let first = LAST_CAP.lock().unwrap().clone();
        zcputs(None, COL_NO);
        let second = LAST_CAP.lock().unwrap().clone();
        assert_eq!(first, second, "c:566 - last_cap is unchanged by a repeat");
    }

    /// c:533 — `zcoff` is idempotent (alt 10-call).
    #[test]
    fn zcoff_idempotent_10_call_alt() {
        let _g = crate::test_util::global_state_lock();
        for _ in 0..10 {
            zcoff();
        }
    }

    /// c:551 — `cleareol` is idempotent (alt 10-call).
    #[test]
    fn cleareol_idempotent_10_call_alt() {
        let _g = crate::test_util::global_state_lock();
        for _ in 0..10 {
            cleareol();
        }
    }

    /// c:739 — `clprintfmt("", 0)` empty format returns i32.
    #[test]
    fn clprintfmt_empty_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = clprintfmt("", 0);
    }

    /// c:1157 — `compzputs("", 0)` empty input returns i32.
    #[test]
    fn compzputs_empty_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = compzputs("", 0);
    }

    /// c:987 — `compprintnl(0)` returns i32 (compile-time pin, alt).
    #[test]
    fn compprintnl_returns_i32_pin_alt() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = compprintnl(0);
    }

    /// c:802 — `putmatchcol("", "")` returns i32.
    #[test]
    fn putmatchcol_empty_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = putmatchcol("", "");
    }

    /// c:838 — `putfilecol("", "", 0, 0)` returns i32.
    #[test]
    fn putfilecol_empty_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = putfilecol("", "", 0, 0);
    }

    /// `complistmatches` must leave `showinglist` exactly where `asklist`
    /// (c:1923 `showinglist = listshown = 0;`) and `compprintlist`
    /// (c:1686-1722) put it — c:2110-2124 assigns it nothing after the draw.
    /// With ALWAYS_LAST_PROMPT off `clearflag` is 0 (c:1930), so the epilogue
    /// takes the exceeds/else arm and `showinglist` is NEVER raised to -1
    /// (c:1702 and c:1708 are both inside the `if (clearflag)` at c:1686),
    /// while `listshown = (clearflag ? 1 : -1)` (c:1721) is -1.
    ///
    /// Pins the removal of a Rust-only `showinglist == -2 -> -1` override that
    /// sat at the end of this fn. A `showinglist > 0` left behind here is what
    /// the NEXT completion's `resetvideo` turns back into -2
    /// (zle_refresh.c:787-788), so the whole grid gets painted a second time
    /// under the one already on screen — the plain-list instance of the same
    /// defect was 9e381b76dc.
    #[test]
    fn complistmatches_leaves_showinglist_per_c_when_clearflag_off() {
        let _g = crate::test_util::global_state_lock();
        let _g = zle_test_setup();

        let mut m1 = Cmatch::default();
        m1.str = Some("alpha".to_string());
        m1.orig = Some("alpha".to_string());
        let mut m2 = Cmatch::default();
        m2.str = Some("beta".to_string());
        m2.orig = Some("beta".to_string());
        let mut g = Cmgroup::default();
        g.matches = vec![m1, m2];
        g.mcount = 2;
        g.lcount = 2;
        if let Ok(mut a) = crate::ported::zle::compcore::amatches
            .get_or_init(|| std::sync::Mutex::new(Vec::new()))
            .lock()
        {
            *a = vec![g];
        }
        if let Ok(mut mi) = MINFO
            .get_or_init(|| std::sync::Mutex::new(Default::default()))
            .lock()
        {
            *mi = Default::default();
        }
        crate::ported::zle::compcore::onlyexpl.store(0, Ordering::SeqCst);
        crate::ported::zle::compcore::menuacc.store(0, Ordering::SeqCst);
        crate::ported::zle::complete::COMPLISTMAX.store(0, Ordering::SeqCst);
        listdat
            .get_or_init(|| std::sync::Mutex::new(Default::default()))
            .lock()
            .map(|mut d| d.valid = 0)
            .ok();
        // c:2007 — stay clear of the `nlnct >= zterm_lines` early return, and
        // c:2048 — mselect/mlbeg both negative so the `asklist` arm is taken.
        NLNCT.store(1, Ordering::SeqCst);
        PROMPT_LAST_ROW.store(0, Ordering::SeqCst);
        MSELECT.store(-1, Ordering::SeqCst);
        MLBEG.store(-1, Ordering::SeqCst);
        INSELECT.store(0, Ordering::SeqCst);
        errflag.store(0, Ordering::SeqCst);
        // ALWAYS_LAST_PROMPT off: `dolastprompt` is the only input that makes
        // `clearflag` 0 in asklist (c:1930).
        crate::ported::zle::compcore::dolastprompt.store(0, Ordering::SeqCst);
        CLEARFLAG.store(1, Ordering::SeqCst);
        SHOWINGLIST.store(-2, Ordering::SeqCst);
        LISTSHOWN.store(0, Ordering::SeqCst);

        let _rc = complistmatches(std::ptr::null_mut(), std::ptr::null_mut());
        assert_eq!(
            CLEARFLAG.load(Ordering::SeqCst),
            0,
            "c:1930 — dolastprompt off means clearflag off"
        );
        assert_eq!(
            SHOWINGLIST.load(Ordering::SeqCst),
            0,
            "c:1923 asklist zeroed it, c:1702/c:1708 are inside `if (clearflag)`, \
             and c:2110-2124 assigns nothing after the draw"
        );
        assert_eq!(
            LISTSHOWN.load(Ordering::SeqCst),
            -1,
            "c:1721 — `listshown = (clearflag ? 1 : -1)`"
        );
    }

    /// c:1438-1446 — the explanation-row cells of `mtab`/`mgtab` must be
    /// reset by EVERY `compprintlist`, not only by the `mnew` realloc.
    ///
    /// C clears `mcols` cells at the explanation's first row on every paint:
    ///
    /// ```c
    ///     if (mselect >= 0) {
    ///         int mm = (mcols * ml), i;
    ///         for (i = mcols; i-- > 0; ) {
    ///             mtab[mm + i]  = mtmark(NULL);
    ///             mgtab[mm + i] = mgmark(NULL);
    ///         }
    ///     }
    /// ```
    ///
    /// `mtab`/`mgtab` are only zeroed inside `if (mnew)` (c:2084-2102), and
    /// `mnew` is 0 for every repaint that keeps the geometry — the scroll
    /// repaints reached through c:2110 with `mlbeg != molbeg`. Without the
    /// clear, whatever a previous paint left at those indices survives under
    /// the explanation, and `domenuselect`'s skip test (C `!*p ||
    /// mmarked(*p)`, port `skipcell`) then treats the row as navigable — the
    /// cursor lands on a description row and inserts that stale match.
    ///
    /// The test drives that state directly: poison row 0 and row 1 with a
    /// match, paint one explanation with `MNEW = 0`, and require row 0 (the
    /// explanation) to come back empty while row 1 is untouched — C clears
    /// exactly `mcols` cells at `mcols * ml`, not the rows an explanation
    /// wraps onto.
    #[test]
    fn compprintlist_clears_mtab_cells_under_an_explanation_row() {
        let _g = crate::test_util::global_state_lock();
        let _g2 = crate::ported::zle::zle_main::zle_test_setup();

        const COLS: i32 = 4;

        let saved = (
            MLBEG.load(Ordering::SeqCst),
            MLEND.load(Ordering::SeqCst),
            MNEW.load(Ordering::SeqCst),
            MSELECT.load(Ordering::SeqCst),
            MHASSTAT.load(Ordering::SeqCst),
            MCOLS.load(Ordering::SeqCst),
            LAST_TYPE.load(Ordering::SeqCst),
        );

        // One group, no matches, one always-shown explanation: the only rows
        // this paint touches come from the c:1412-1470 explanation loop.
        let group = Cmgroup {
            expls: vec![crate::ported::zle::comp_h::Cexpl {
                always: 0,
                str: Some("an explanation".to_string()),
                count: 1,
                fcount: 0,
            }],
            ..Default::default()
        };

        // c:1435's compprintfmt gets dopr = dolist(ml) = 0 with this window, so
        // the paint writes nothing to the terminal; the c:1438 mtab reset is
        // NOT gated on dolist, so it must still happen.
        MLBEG.store(0, Ordering::SeqCst);
        MLEND.store(0, Ordering::SeqCst);
        MNEW.store(0, Ordering::SeqCst); // the repaint that skips the realloc
        MSELECT.store(0, Ordering::SeqCst); // c:1438 `if (mselect >= 0)`
        MHASSTAT.store(0, Ordering::SeqCst);
        MCOLS.store(COLS, Ordering::SeqCst);
        LAST_TYPE.store(0, Ordering::SeqCst);
        errflag.store(0, Ordering::SeqCst);
        if let Some(m) = crate::ported::zle::compcore::listdat.get() {
            let mut ld = m.lock().unwrap();
            ld.nlines = 2;
            ld.onlyexpl = 0;
        }
        *crate::ported::zle::compcore::amatches
            .get_or_init(|| std::sync::Mutex::new(Vec::new()))
            .lock()
            .unwrap() = vec![group.clone()];

        // Stale contents from the previous paint, rows 0 and 1.
        let stale = Cmatch {
            str: Some("stale".to_string()),
            gnum: 7,
            ..Default::default()
        };
        let stale_g = std::sync::Arc::new(group);
        *MTAB.lock().unwrap() = vec![Some(stale.clone()); (COLS * 2) as usize];
        *MGTAB.lock().unwrap() = vec![Some(stale_g); (COLS * 2) as usize];

        let _ = compprintlist(1);

        let mtab_after: Vec<Option<Cmatch>> = MTAB.lock().unwrap().clone();
        let mgtab_after_row0_empty = MGTAB.lock().unwrap()[..COLS as usize]
            .iter()
            .all(|c| c.is_none());
        let mgtab_after_row1_full = MGTAB.lock().unwrap()[COLS as usize..]
            .iter()
            .all(|c| c.is_some());

        crate::ported::zle::compcore::amatches
            .get()
            .unwrap()
            .lock()
            .unwrap()
            .clear();
        MTAB.lock().unwrap().clear();
        MGTAB.lock().unwrap().clear();
        MLBEG.store(saved.0, Ordering::SeqCst);
        MLEND.store(saved.1, Ordering::SeqCst);
        MNEW.store(saved.2, Ordering::SeqCst);
        MSELECT.store(saved.3, Ordering::SeqCst);
        MHASSTAT.store(saved.4, Ordering::SeqCst);
        MCOLS.store(saved.5, Ordering::SeqCst);
        LAST_TYPE.store(saved.6, Ordering::SeqCst);

        assert!(
            mtab_after[..COLS as usize].iter().all(|c| c.is_none()),
            "c:1443 — `mtab[mm + i] = mtmark(NULL)` over the explanation row; \
             got {:?}",
            &mtab_after[..COLS as usize]
        );
        assert!(
            mgtab_after_row0_empty,
            "c:1444 — `mgtab[mm + i] = mgmark(NULL)` must clear the parallel \
             group table too"
        );
        assert!(
            mtab_after[COLS as usize..].iter().all(|c| c.is_some()),
            "c:1439 — the reset spans `mcols` cells at `mcols * ml` only; the \
             next row must be left alone"
        );
        assert!(
            mgtab_after_row1_full,
            "c:1439 — same bound for mgtab"
        );
    }

    /// c:1835 and c:1878 are the SAME measurement taken on the two sides of
    /// `clprintm`'s window test:
    ///
    /// ```c
    ///     if (!dolist(ml)) {
    ///         int nc = ZMB_nicewidth(m->disp ? m->disp : m->str);
    ///         mlprinted = nc ? (nc-1) / zterm_columns : 0;   /* c:1835-1836 */
    ///         return 0;
    ///     }
    ///     ...
    ///     len = ZMB_nicewidth(m->disp ? m->disp : m->str);   /* c:1878      */
    ///     mlprinted = len ? (len-1) / zterm_columns : 0;     /* c:1879      */
    /// ```
    ///
    /// `ZMB_nicewidth` is `niceztrlen` (Src/Zle/zle.h:128 / :57), i.e. the
    /// DISPLAY COLUMN count of the nice representation — a CJK character is 2,
    /// a control byte 2-5. The port measured the off-window arm with
    /// `niceztrlen` (complist.rs, c:1835) but the on-window arm with
    /// `display.chars().count()`, a CHARACTER count. `len` also drives the
    /// column padding at c:1890 (`width - len - 2`), so a listing containing
    /// any wide or metafied match both padded its cells too far and reported a
    /// row height the scroller then disagreed with.
    ///
    /// Comparing the two arms pins the invariant without depending on the
    /// locale: `niceztrlen` counts whole characters under a UTF-8 locale and
    /// individual bytes under `C`, and either way both arms must agree.
    #[test]
    fn clprintm_measures_the_cell_in_display_columns_like_the_offscreen_arm() {
        let _g = crate::test_util::global_state_lock();
        let _g = crate::ported::zle::zle_main::zle_test_setup();

        let saved = (
            MLBEG.load(Ordering::SeqCst),
            MLEND.load(Ordering::SeqCst),
            MSELECT.load(Ordering::SeqCst),
            MCOLS.load(Ordering::SeqCst),
            MLINES.load(Ordering::SeqCst),
            crate::ported::utils::ZTERM_COLUMNS.load(Ordering::SeqCst),
        );

        // A four-column terminal makes the two candidate widths land on
        // different row counts for a three-character CJK match: 6 display
        // columns wraps once, 3 characters does not.
        crate::ported::utils::ZTERM_COLUMNS.store(4, Ordering::SeqCst);
        MSELECT.store(-1, Ordering::SeqCst); // c:1761/1817 `if (mselect >= 0)`
        MCOLS.store(4, Ordering::SeqCst);
        MLINES.store(4, Ordering::SeqCst);

        let group = std::sync::Arc::new(Cmgroup::default());
        let m = Cmatch {
            str: Some("\u{3042}\u{3042}\u{3042}".to_string()), // ああא — 3 chars, 6 columns
            gnum: 0,
            ..Default::default()
        };

        // Off-window arm (c:1834-1840): row 0 outside [mlbeg, mlend).
        MLBEG.store(1, Ordering::SeqCst);
        MLEND.store(2, Ordering::SeqCst);
        let ret_off = clprintm(Some(&group), Some(&m), 0, 0, 1, 0);
        let off = MLPRINTED.load(Ordering::SeqCst);

        // On-window arm (c:1878-1879): the same row, now inside the window.
        MLBEG.store(0, Ordering::SeqCst);
        MLEND.store(2, Ordering::SeqCst);
        let ret_on = clprintm(Some(&group), Some(&m), 0, 0, 1, 0);
        let on = MLPRINTED.load(Ordering::SeqCst);

        MLBEG.store(saved.0, Ordering::SeqCst);
        MLEND.store(saved.1, Ordering::SeqCst);
        MSELECT.store(saved.2, Ordering::SeqCst);
        MCOLS.store(saved.3, Ordering::SeqCst);
        MLINES.store(saved.4, Ordering::SeqCst);
        crate::ported::utils::ZTERM_COLUMNS.store(saved.5, Ordering::SeqCst);

        assert_eq!(ret_off, 0, "c:1840 — the off-window arm returns 0");
        assert_eq!(ret_on, 0, "c:1905 — an undismissed cell returns 0");
        assert_eq!(
            on, off,
            "c:1835 and c:1878 are one measurement — the on-window arm counted \
             characters where C counts display columns"
        );
    }

    /// c:1756-1757 — `clprintm` builds the `<all>` placeholder's display text,
    /// and C does it by MUTATING the match (c:2229-2230), so the `mtab` cell —
    /// a POINTER in C (c:1767/1773) — carries it too and `msearch` can find the
    /// row by its text (c:2327, `(m->disp ? m->disp : m->str)`). Rust `MTAB`
    /// holds CLONES, so the stored cell has to carry the built string as well:
    /// threading it through the call alone would leave the cell empty and split
    /// menu-search from zsh. With the placeholder left unbuilt entirely,
    /// `compadd -C --` under `zmodload zsh/complist` drew ONE row where zsh
    /// draws two.
    ///
    /// A regression inside `bld_all_str` HANGS rather than fails (it walked an
    /// unbounded range before 7a3c10d6a3), so the call is bounded by a timeout.
    #[test]
    fn clprintm_builds_the_all_placeholder_into_the_stored_cell() {
        let _g = crate::test_util::global_state_lock();
        let _z = crate::ported::zle::zle_main::zle_test_setup();

        let saved = (
            MLBEG.load(Ordering::SeqCst),
            MLEND.load(Ordering::SeqCst),
            MSELECT.load(Ordering::SeqCst),
            MCOLS.load(Ordering::SeqCst),
            MLINES.load(Ordering::SeqCst),
        );

        // Two visible matches for bld_all_str to summarise (c:2202-2218).
        let mut m1 = Cmatch::default();
        m1.str = Some("alpha".to_string());
        let mut m2 = Cmatch::default();
        m2.str = Some("beta".to_string());
        let mut g = Cmgroup::default();
        g.matches = vec![m1, m2];
        g.mcount = 2;
        g.lcount = 2;
        if let Ok(mut a) = crate::ported::zle::compcore::amatches
            .get_or_init(|| std::sync::Mutex::new(Vec::new()))
            .lock()
        {
            *a = vec![g];
        }
        if let Ok(mut t) = MTAB.lock() {
            *t = vec![None; 4];
        }

        MSELECT.store(0, Ordering::SeqCst); // c:1761 — take the mtab-store arm
        MCOLS.store(1, Ordering::SeqCst);
        MLINES.store(4, Ordering::SeqCst);
        MLBEG.store(1, Ordering::SeqCst); // row 0 is off-window, so c:1778-1780
        MLEND.store(2, Ordering::SeqCst); // returns after the store, drawing none

        // The placeholder exactly as compcore.c:2611-2614 adds it: CMF_ALL,
        // whole-line display, no disp of its own.
        let all = Cmatch {
            gnum: 1,
            flags: crate::ported::zle::comp_h::CMF_ALL | CMF_DISPLINE,
            ..Default::default()
        };
        let group = std::sync::Arc::new(Cmgroup::default());

        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(clprintm(Some(&group), Some(&all), 0, 0, 1, 0));
        });
        let ret = rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("c:1757 — bld_all_str must return, not spin");

        let stored = MTAB.lock().ok().and_then(|t| t.first().cloned().flatten());

        MLBEG.store(saved.0, Ordering::SeqCst);
        MLEND.store(saved.1, Ordering::SeqCst);
        MSELECT.store(saved.2, Ordering::SeqCst);
        MCOLS.store(saved.3, Ordering::SeqCst);
        MLINES.store(saved.4, Ordering::SeqCst);

        assert_eq!(ret, 0, "c:1780 — the off-window arm returns 0");
        assert_eq!(
            stored.and_then(|m| m.disp),
            Some("alpha beta".to_string()),
            "c:1756-1757 + c:1767 — the mtab cell must carry the built \
             placeholder text, as C's stored pointer does for msearch (c:2327)"
        );
    }

    /// c:750-775 — `clnicezputs` decodes with `mbrtowc` over the REMAINING
    /// bytes and one carried `mbs`, so an EUC-JP character (`a4 a2`, two
    /// bytes, one wide character) is printed whole, in the locale's own
    /// encoding (`wcrtomb`, Src/utils.c:681-698). Decoding a byte at a time
    /// printed the trailing byte as a `\M-` escape. The locale is set for
    /// this thread only (`uselocale`); a host without it skips.
    #[test]
    fn clnicezputs_euc_jp_prints_whole_characters() {
        let _g = crate::test_util::global_state_lock();
        let name = std::ffi::CString::new("ja_JP.eucJP").unwrap();
        let loc = unsafe {
            libc::newlocale(libc::LC_CTYPE_MASK, name.as_ptr(), std::ptr::null_mut())
        };
        if loc.is_null() {
            return;
        }
        let old = unsafe { libc::uselocale(loc) };
        // zshrs carries a byte that is not UTF-8 as U+0083 + (byte ^ 32).
        let s = "\u{83}\u{84}\u{83}\u{82}x\u{83}\u{84}";
        let mut fds = [0 as libc::c_int; 2];
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0, "pipe(2)");
        let saved = crate::ported::init::SHTTY.load(Ordering::Relaxed);
        crate::ported::init::SHTTY.store(fds[1], Ordering::Relaxed);
        clnicezputs(0, s, 0);
        crate::ported::init::SHTTY.store(saved, Ordering::Relaxed);
        unsafe {
            libc::uselocale(old);
            libc::freelocale(loc);
            libc::close(fds[1]);
        }
        let mut buf = [0u8; 64];
        let n = unsafe { libc::read(fds[0], buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        unsafe { libc::close(fds[0]) };
        // The trailing lone lead byte is MB_INCOMPLETE: eol, nicechar.
        assert_eq!(&buf[..n.max(0) as usize], b"\xa4\xa2x\\M-$");
    }
}
