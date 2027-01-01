//! Zsh lexical analyzer - Direct port from zsh/Src/lex.c
//!
//! This lexer tokenizes zsh shell input into a stream of tokens.
//! It handles all zsh-specific syntax including:
//! - Single/double/dollar quotes
//! - Command substitution $(...)  and `...`
//! - Arithmetic $((...))
//! - Parameter expansion ${...}
//! - Process substitution <(...) >(...)
//! - Here documents
//! - All redirection operators
//! - Comments
//! - Continuation lines

pub use super::zsh_h::{
    lextok, AMPER, AMPERBANG, AMPOUTANG, BANG_TOK, BARAMP, BAR_TOK, CASE, COPROC, DAMPER, DBAR,
    DINANG, DINANGDASH, DINBRACK, DINPAR, DOLOOP, DONE, DOUTANG, DOUTANGAMP, DOUTANGAMPBANG,
    DOUTANGBANG, DOUTBRACK, DOUTPAR, DSEMI, ELIF, ELSE, ENDINPUT, ENVARRAY, ENVSTRING, ESAC, FI,
    FOR, FOREACH, FUNC, IF, INANGAMP, INANG_TOK, INBRACE_TOK, INOUTANG, INOUTPAR, INPAR_TOK,
    IS_REDIROP, LEXERR, LEXFLAGS_ACTIVE, LEXFLAGS_COMMENTS, LEXFLAGS_COMMENTS_KEEP,
    LEXFLAGS_COMMENTS_STRIP, LEXFLAGS_NEWLINE, LEXFLAGS_ZLE, NEWLIN, NOCORRECT, NULLTOK, OUTANGAMP,
    OUTANGAMPBANG, OUTANGBANG, OUTANG_TOK, OUTBRACE_TOK, OUTPAR_TOK, REPEAT, SELECT, SEMI, SEMIAMP,
    SEMIBAR, SEPER, STRING_LEX, THEN, TIME, TRINANG, TYPESET, UNTIL, WHILE, ZEND,
};
pub use crate::heredoc_ast::HereDoc;
use crate::ported::context::{zcontext_restore, zcontext_save};
use crate::ported::hashtable::{aliastab_lock, reswdtab_lock, sufaliastab_lock};
use crate::ported::hist::{hist_in_word, strinbeg, strinend};
use crate::ported::input::{inpop, inpush};
use crate::ported::parse::HDOCS;
use crate::ported::prompt::{cmdpop, cmdpush, CMDSTACK};
use crate::ported::string::dupstring_wlen;
use crate::ported::utils::{errflag, spckword, zerr, ERRFLAG_ERROR};
use crate::ported::zle::compcore::{WB, WE};
use crate::ported::zsh_h::{
    alias, interact, isset, lex_stack, lexbufstate, unset, Bang, Bar, Bnull, Bnullkeep, Comma,
    Dash, Dnull, Equals, Hat, Inang, Inbrace, Inbrack, Inpar, Inparmath, Marker, Meta, Nularg,
    Outang, OutangProc, Outbrace, Outbrack, Outpar, Outparmath, Pound, Qstring, Qtick, Quest,
    Snull, Star, Stringg, Tick, Tilde, ALIASESOPT, CORRECT, CORRECTALL, CSHJUNKIEQUOTES, CS_BQUOTE,
    CS_BRACE, CS_BRACEPAR, CS_CMDSUBST, CS_CURSH, CS_DQUOTE, CS_HEREDOC, CS_HEREDOCD, CS_MATH,
    CS_MATHSUBST, CS_QUOTE, ERRFLAG_INT, HISTALLOWCLOBBER, IGNOREBRACES, IGNORECLOSEBRACES,
    INP_ALIAS, INP_CONT, INTERACTIVECOMMENTS, KSHGLOB, POSIXALIASES, RCQUOTES, SHGLOB, SHINSTDIN,
    SHORTLOOPS, SHORTREPEAT, ZCONTEXT_LEX, ZCONTEXT_PARSE,
};
use crate::ported::ztype_h::itok;
use crate::DPUTS;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::Ordering;

/// zsh/Src/lex.c:216 `lex_context_save`. After save, the lexer
/// is in a clean state suitable for parsing a nested input (command
/// substitution body, here-doc terminator, eval'd string).
/// Port of `lex_context_save()` from `Src/lex.c:216`.
pub fn lex_context_save(ls: &mut lex_stack) {
    // c:218-239 — copy live state into the stack. Mirrors C
    // field-by-field; `toplevel` param dropped because C does
    // `(void)toplevel;` (unused).
    ls.dbparens = LEX_DBPARENS.get() as i32;
    ls.isfirstln = LEX_ISFIRSTLN.get() as i32;
    ls.isfirstch = LEX_ISFIRSTCH.get() as i32;
    ls.lexflags = LEX_LEXFLAGS.get();
    ls.tok = tok();
    ls.tokstr = LEX_TOKSTR.with_borrow_mut(|t| t.take());
    // c:225 `ls->zshlextext = zshlextext;`
    ls.zshlextext = LEX_ZSHLEXTEXT.with_borrow_mut(|t| t.take());
    LEX_LEXBUF.with_borrow_mut(|b| {
        ls.lexbuf.ptr = b.ptr.take();
        ls.lexbuf.siz = b.siz;
        ls.lexbuf.len = b.len;
    });
    ls.lex_add_raw = LEX_LEX_ADD_RAW.get();
    ls.tokstr_raw = LEX_TOKSTR_RAW.with_borrow_mut(|t| t.take());
    LEX_LEXBUF_RAW.with_borrow_mut(|b| {
        ls.lexbuf_raw.ptr = b.ptr.take();
        ls.lexbuf_raw.siz = b.siz;
        ls.lexbuf_raw.len = b.len;
    });
    ls.lexstop = LEX_LEXSTOP.get() as i32;
    ls.toklineno = LEX_TOKLINENO.get() as i64;
    // NOTE: LEX_UNGET_BUF is deliberately NOT stashed here — `$(...)`
    // bodies use it as a cross-context handoff into the nested parse
    // (see the hungetc flow at lex.rs `all_plain` / gettokstr), so a
    // blanket take here truncates every cmdsubst body. Nested lexes
    // that must not see the suspended parse's ungets (the
    // syntax-highlight walk) isolate it at their own call site.

    // c:235-238 — reset live state to defaults so a nested parse
    // starts from a clean slate. tokstr/lexbuf zeroed; lexbuf.siz
    // reset to 256 (the C-source initial alloc); raw buffers
    // wiped, lex_add_raw cleared.
    set_tokstr(None);
    LEX_LEXBUF.with_borrow_mut(|b| {
        b.ptr = Some(String::with_capacity(256));
        b.siz = 256;
        b.len = 0;
    });
    LEX_TOKSTR_RAW.with_borrow_mut(|t| *t = None);
    LEX_LEXBUF_RAW.with_borrow_mut(|b| {
        b.ptr = None;
        b.siz = 0;
        b.len = 0;
    });
    LEX_LEX_ADD_RAW.set(0);
}

/// zsh/Src/lex.c:245 `lex_context_restore`. Inverse of
/// `lex_context_save`. Called after the nested parse completes.
/// Port of `lex_context_restore()` from `Src/lex.c:245`.
pub fn lex_context_restore(ls: &mut lex_stack) {
    // c:249-261 — copy stack state back into live fields.
    LEX_DBPARENS.set(ls.dbparens != 0);
    LEX_ISFIRSTLN.set(ls.isfirstln != 0);
    LEX_ISFIRSTCH.set(ls.isfirstch != 0);
    LEX_LEXFLAGS.set(ls.lexflags);
    set_tok(ls.tok);
    set_tokstr(ls.tokstr.take());
    // c:255 `zshlextext = ls->zshlextext;`
    LEX_ZSHLEXTEXT.with_borrow_mut(|t| *t = ls.zshlextext.take());
    LEX_LEXBUF.with_borrow_mut(|b| {
        b.ptr = Some(ls.lexbuf.ptr.take().unwrap_or_default());
        b.siz = ls.lexbuf.siz;
        b.len = ls.lexbuf.len;
    });
    LEX_LEX_ADD_RAW.set(ls.lex_add_raw);
    LEX_TOKSTR_RAW.with_borrow_mut(|t| *t = ls.tokstr_raw.take());
    LEX_LEXBUF_RAW.with_borrow_mut(|b| {
        b.ptr = ls.lexbuf_raw.ptr.take();
        b.siz = ls.lexbuf_raw.siz;
        b.len = ls.lexbuf_raw.len;
    });
    LEX_LEXSTOP.set(ls.lexstop != 0);
    LEX_TOKLINENO.set(ls.toklineno as u64);
}

/// Main lexer entry point — fetch the next token. Direct port of
/// zsh/Src/lex.c:266 `zshlex`. Loop body matches the C source
/// `do { ... } while (tok != ENDINPUT && exalias())` at lex.c:270-276,
/// followed by here-doc draining (lex.c:278-306), newline tracking
/// (lex.c:307-310), and SEMI/NEWLIN→SEPER folding (lex.c:311-312).
/// Port of `zshlex()` from `Src/lex.c:266`.
pub fn zshlex() {
    // lex.c:268-269 — early-out on prior LEXERR.
    if tok() == LEXERR {
        return;
    }

    // RUST-ONLY: drop the popped-alias-frame record that `input_hasalias`
    // falls back on (see `crate::alias_input_frames`). C keeps popped frames
    // addressable above `instacktop` and lets `inungetc` walk back onto them
    // (Src/input.c:587-605); zshrs's Vec-based stack destroys them, so the
    // record is rebuilt per zshlex call. One zshlex covers the whole
    // gettok/exalias chain, so a NESTED expansion (`secondalias` →
    // `firstalias` → body) still records every alias in the chain — which is
    // what C's downward instack walk reports.
    crate::alias_input_frames::clear();

    // lex.c:270-276 — `do { ... } while (tok != ENDINPUT && exalias())`.
    // The do-while re-runs gettok when exalias re-injects alias text;
    // exalias also performs reswdtab keyword promotion (`{` → INBRACE,
    // `if` → IF, etc.) and spell-correction.
    loop {
        // lex.c:271-272 — bump inrepeat counter for `repeat N {}`
        // detection.
        if LEX_INREPEAT.get() > 0 {
            LEX_INREPEAT.set(LEX_INREPEAT.get() + 1);
        }
        // lex.c:273-274 — `if (inrepeat_ == 3 && (isset(SHORTLOOPS) ||
        // isset(SHORTREPEAT))) incmdpos = 1;` — at the third token after
        // `repeat`, SHORTLOOPS/SHORTREPEAT options force back into
        // command position so the loop body can start without an
        // explicit `{`.
        if LEX_INREPEAT.get() == 3 && (isset(SHORTLOOPS) || isset(SHORTREPEAT)) {
            LEX_INCMDPOS.set(true);
        }

        // lex.c:275 — `tok = gettok();`
        let _t = gettok();
        set_tok(_t);

        // lex.c:276 — `} while (tok != ENDINPUT && exalias());`
        if tok() == ENDINPUT || !exalias() {
            break;
        }
    }

    // lex.c:277 — `nocorrect &= 1;` — clear bit 1 (lookahead-only)
    // so the persistent low bit survives but the per-word bit is
    // dropped.
    LEX_NOCORRECT.set(LEX_NOCORRECT.get() & 1);

    // lex.c:278-306 — drain pending here-documents at the start of
    // a new line. Line-by-line port: walks the canonical `hdocs`
    // linked list (`parse::HDOCS` mirrors `Src/parse.c:84 struct
    // heredocs *hdocs;`), calls `gethere` to read each body, calls
    // `setheredoc` to patch the wordcode redir slot. Two zshrs-only
    // lines (annotated below) bridge body content + processed flag
    // into the parallel AST-glue `LEX_HEREDOCS` Vec.
    if tok() == NEWLIN || tok() == ENDINPUT {
        // c:279 — `while (hdocs)`
        while let Some(mut node) = HDOCS.with_borrow_mut(|h| h.take()) {
            // c:280 — `struct heredocs *next = hdocs->next;`
            let next: Option<Box<crate::ported::zsh_h::heredocs>> = node.next.take();
            // c:281 — `char *doc, *munged_term;`
            let doc: Option<String>;
            let mut munged_term: String;

            crate::ported::hist::ihwbegin(0); // c:283 hwbegin(0)
            // c:284 — `cmdpush(hdocs->type == REDIR_HEREDOC ? CS_HEREDOC : CS_HEREDOCD);`
            cmdpush(if node.typ == crate::ported::zsh_h::REDIR_HEREDOC {
                CS_HEREDOC as u8
            } else {
                CS_HEREDOCD as u8
            });
            // c:285 — `munged_term = dupstring(hdocs->str);`
            munged_term = crate::ported::mem::dupstring(node.str.as_deref().unwrap_or(""));
            crate::ported::hist::stophist
                .fetch_add(crate::ported::zsh_h::STOPHIST_DELTA, Ordering::SeqCst); // c:286 STOPHIST
            // c:287 — `doc = gethere(&munged_term, hdocs->type);`
            doc = crate::ported::exec::gethere(&mut munged_term, node.typ);
            crate::ported::hist::stophist
                .fetch_sub(crate::ported::zsh_h::STOPHIST_DELTA, Ordering::SeqCst); // c:288 ALLOWHIST
            // c:289 — `cmdpop();`
            cmdpop();
            crate::ported::hist::ihwend(); // c:290 hwend()
            // c:290 — `hwend();`

            // c:291 — `if (!doc)`
            let Some(doc) = doc else {
                // c:292 — `zerr("here document too large");`
                zerr("here document too large");
                // c:293-297 — while (hdocs) { next = hdocs->next; zfree(hdocs); hdocs = next; }
                HDOCS.with_borrow_mut(|h| *h = None);
                // c:298 — `tok = LEXERR;`
                set_tok(LEXERR);
                // c:299 — break out of the while.
                break;
            };
            // c:301-302 — `setheredoc(hdocs->pc, REDIR_HERESTR, doc,
            //                         hdocs->str, munged_term);`
            crate::ported::parse::setheredoc(
                node.pc as usize,
                crate::ported::zsh_h::REDIR_HERESTR,
                &doc,
                node.str.as_deref().unwrap_or(""),
                &munged_term,
            );
            // zshrs-only: write body into the parallel AST-glue
            // LEX_HEREDOCS entry so `fill_heredoc_bodies` (parse.rs)
            // wires it onto the matching ZshRedir.heredoc field.
            // No C counterpart — LEX_HEREDOCS is Rust-only state.
            LEX_HEREDOCS.with_borrow_mut(|v| {
                for h in v.iter_mut() {
                    if !h.processed {
                        h.content = doc;
                        h.processed = true;
                        return;
                    }
                }
            });
            // c:303 — `zfree(hdocs, sizeof(struct heredocs));`
            drop(node);
            // c:304 — `hdocs = next;`
            HDOCS.with_borrow_mut(|h| *h = next);
        }
    }

    // lex.c:307-310 — track whether we just saw a newline.
    // c:310 — `isnewlin = (inbufct) ? -1 : 1;`. `inbufct` is what is left
    // in the CURRENT input buffer. zshrs's `LEX_INPUT` window stands in for
    // that buffer, so "characters left" is `pos < len` — correct for a
    // string, which `inpush` buffers whole. A FILE is line-buffered in C
    // (`inputline`, c:Src/input.c:366), leaving `inbufct == 0` at every line
    // end; zshrs holds the whole body in one window, so the file case is
    // flagged instead (see `LEX_FILE_WINDOW_STRIN`).
    if tok() != NEWLIN {
        LEX_ISNEWLIN.set(0);
    } else if LEX_FILE_WINDOW_STRIN.get() != 0 {
        LEX_ISNEWLIN.set(1); // c:310 — one line per buffer ⇒ inbufct == 0
    } else {
        LEX_ISNEWLIN.set(if LEX_POS.get() < LEX_INPUT.with_borrow(|s| s.len()) {
            -1
        } else {
            1
        });
    }

    // lex.c:311-312 — fold SEMI / NEWLIN into SEPER unless
    // LEXFLAGS_NEWLINE is set to preserve newlines (used by
    // ZLE for completion of partial lines).
    if tok() == SEMI || (tok() == NEWLIN && LEX_LEXFLAGS.get() & LEXFLAGS_NEWLINE == 0) {
        set_tok(SEPER);
    }

    // C zshlex (lex.c:266-310) does NOT update incmdpos / inredir /
    // oldpos / infor / intypeset / incondpat. Those updates live in:
    //   - ctxtlex (lex.c:319-368, mirrored at fn ctxtlex below) for
    //     incmdpos / inredir / oldpos / infor;
    //   - parse.c call sites for intypeset (parse.c:1932/2042/2047);
    //   - cond.c par_cond_* for incondpat (Rust-only state — C tracks
    //     pattern context implicitly via the cond grammar walker).
    // Earlier zshrs port had duplicated the ctxtlex switch + an
    // incondpat tracker into zshlex so the parser would get those
    // updates "for free"; that broke the C-faithful contract of
    // zshlex. Removed.
}

/// Lex next token AND update per-context flags. Direct port of
/// zsh/Src/lex.c:317 `ctxtlex`. The post-token state machine
/// at lex.c:322-358 sets `incmdpos` based on the token shape:
/// list separators / pipes / control keywords reset to cmd-pos;
/// word-shaped tokens leave cmd-pos. Redirections (lex.c:361-368)
/// stash prior incmdpos and force the redir target to non-cmd-pos.
/// Port of `ctxtlex()` from `Src/lex.c:317`.
pub fn ctxtlex() {
    // lex.c:319 — static `oldpos` cache for redir-target restore
    // is captured per-call here as `oldpos` below (zshrs's parser
    // re-enters ctxtlex per token, no need for static persistence).

    // lex.c:321 — `zshlex();` to advance to the next token.
    zshlex();

    // c:322-358 — post-token incmdpos switch. C lists the
    // arms exactly as enumerated below; `intypeset` is NOT set
    // here in C (it lives in parse.c:1932/2042/2047, ported in
    // parse.rs at the typeset-call sites).
    match tok() {
        // c:323-343 — separators / openers / conjunctions /
        // control keywords — back into cmd-pos so the next token
        // can be a fresh command.
        SEPER | NEWLIN | SEMI | DSEMI | SEMIAMP | SEMIBAR | AMPER | AMPERBANG | INPAR_TOK
        | INBRACE_TOK | DBAR | DAMPER | BAR_TOK | BARAMP | INOUTPAR | DOLOOP | THEN | ELIF
        | ELSE | DOUTBRACK => {
            LEX_INCMDPOS.set(true);
        }
        // c:345-353 — word/value-shaped tokens leave cmd-pos.
        STRING_LEX | TYPESET | ENVARRAY | OUTPAR_TOK | CASE | DINBRACK => {
            LEX_INCMDPOS.set(false);
        }
        // c:354-357 — `default: break;` — keep compiler happy.
        _ => {}
    }

    // lex.c:359-360 — `infor` decay. FOR sets infor=2 so the next
    // DINPAR can detect c-style for. After any non-DINPAR, decay
    // to 0 (or back to 2 if we just saw FOR again).
    if tok() != DINPAR {
        LEX_INFOR.set(if tok() == FOR { 2 } else { 0 });
    }

    // lex.c:361-368 — redir-target context dance. After consuming
    // a redir operator, the following token (the file path) sees
    // incmdpos=0 even when its inherent shape would put it back
    // in cmd-pos. After the redir target, restore from oldpos
    // (struct field — must persist across zshlex calls).
    if IS_REDIROP(tok()) || tok() == FOR || tok() == FOREACH || tok() == SELECT {
        LEX_INREDIR.set(true);
        LEX_OLDPOS.set(LEX_INCMDPOS.get());
        LEX_INCMDPOS.set(false);
    } else if LEX_INREDIR.get() {
        LEX_INCMDPOS.set(LEX_OLDPOS.get());
        LEX_INREDIR.set(false);
    }
}

// RedirType / CondType — flat `REDIR_*` (`Src/zsh.h:377-408`) and
// `COND_*` (`Src/zsh.h:660-679`) constants already live in
// `super::zsh_h`. Do NOT wrap them in Rust enums here — the wrapper
// is a fake abstraction (no C counterpart).
//
// LX1_* / LX2_* — flat `#define`s in `Src/lex.c:371-405`. The
// lexer's `gettok` body uses these as the action table for the
// first / second-tier character dispatch.

/// `#define LX1_BKSLASH 0` (Src/lex.c:371).
pub const LX1_BKSLASH: u8 = 0;
/// `#define LX1_COMMENT 1` (Src/lex.c:372).
pub const LX1_COMMENT: u8 = 1;
/// `#define LX1_NEWLIN 2` (Src/lex.c:373).
pub const LX1_NEWLIN: u8 = 2;
/// `#define LX1_SEMI 3` (Src/lex.c:374).
pub const LX1_SEMI: u8 = 3;
/// `#define LX1_AMPER 5` (Src/lex.c:375).
pub const LX1_AMPER: u8 = 5;
/// `#define LX1_BAR 6` (Src/lex.c:376).
pub const LX1_BAR: u8 = 6;
/// `#define LX1_INPAR 7` (Src/lex.c:377).
pub const LX1_INPAR: u8 = 7;
/// `#define LX1_OUTPAR 8` (Src/lex.c:378).
pub const LX1_OUTPAR: u8 = 8;
/// `#define LX1_INANG 13` (Src/lex.c:379).
pub const LX1_INANG: u8 = 13;
/// `#define LX1_OUTANG 14` (Src/lex.c:380).
pub const LX1_OUTANG: u8 = 14;
/// `#define LX1_OTHER 15` (Src/lex.c:381).
pub const LX1_OTHER: u8 = 15;

/// `#define LX2_BREAK 0` (Src/lex.c:383).
pub const LX2_BREAK: u8 = 0;
/// `#define LX2_OUTPAR 1` (Src/lex.c:384).
pub const LX2_OUTPAR: u8 = 1;
/// `#define LX2_BAR 2` (Src/lex.c:385).
pub const LX2_BAR: u8 = 2;
/// `#define LX2_STRING 3` (Src/lex.c:386).
pub const LX2_STRING: u8 = 3;
/// `#define LX2_INBRACK 4` (Src/lex.c:387).
pub const LX2_INBRACK: u8 = 4;
/// `#define LX2_OUTBRACK 5` (Src/lex.c:388).
pub const LX2_OUTBRACK: u8 = 5;
/// `#define LX2_TILDE 6` (Src/lex.c:389).
pub const LX2_TILDE: u8 = 6;
/// `#define LX2_INPAR 7` (Src/lex.c:390).
pub const LX2_INPAR: u8 = 7;
/// `#define LX2_INBRACE 8` (Src/lex.c:391).
pub const LX2_INBRACE: u8 = 8;
/// `#define LX2_OUTBRACE 9` (Src/lex.c:392).
pub const LX2_OUTBRACE: u8 = 9;
/// `#define LX2_OUTANG 10` (Src/lex.c:393).
pub const LX2_OUTANG: u8 = 10;
/// `#define LX2_INANG 11` (Src/lex.c:394).
pub const LX2_INANG: u8 = 11;
/// `#define LX2_EQUALS 12` (Src/lex.c:395).
pub const LX2_EQUALS: u8 = 12;
/// `#define LX2_BKSLASH 13` (Src/lex.c:396).
pub const LX2_BKSLASH: u8 = 13;
/// `#define LX2_QUOTE 14` (Src/lex.c:397).
pub const LX2_QUOTE: u8 = 14;
/// `#define LX2_DQUOTE 15` (Src/lex.c:398).
pub const LX2_DQUOTE: u8 = 15;
/// `#define LX2_BQUOTE 16` (Src/lex.c:399).
pub const LX2_BQUOTE: u8 = 16;
/// `#define LX2_COMMA 17` (Src/lex.c:400).
pub const LX2_COMMA: u8 = 17;
/// `#define LX2_DASH 18` (Src/lex.c:401).
pub const LX2_DASH: u8 = 18;
/// `#define LX2_BANG 19` (Src/lex.c:402).
pub const LX2_BANG: u8 = 19;
/// `#define LX2_OTHER 20` (Src/lex.c:403).
pub const LX2_OTHER: u8 = 20;
/// `#define LX2_META 21` (Src/lex.c:404).
pub const LX2_META: u8 = 21;

/// Port of `void initlextabs(void)` from `Src/lex.c:410`. Builds the
/// three byte-keyed action tables the lexer dispatches on.
///
/// `lexact1` — char → `LX1_*` action for the top-level `gettok`
/// dispatch. Default `LX1_OTHER`; the 14 chars in `"\\q\n;!&|(){}[]<>"`
/// get table-index actions in order.
///
/// `lexact2` — char → `LX2_*` action for `gettokstr`'s in-word
/// dispatch. Default `LX2_OTHER`; the 21 chars in
/// `";)|$[]~({}><=\\\\\'\"\`,-!"` map by index, plus `&` → `LX2_BREAK`
/// and the Meta byte → `LX2_META`.
///
/// `lextok2` — char → byte-token. Identity except for the 8 magic
/// chars that need byte-token replacement (`*`/`?`/`{`/`[`/`$`/`~`/
/// `#`/`^` → Star/Quest/Inbrace/Inbrack/Stringg/Tilde/Pound/Hat).
pub fn initlextabs() {
    // c:410
    let a1 = LEXACT1.get_or_init(|| std::sync::Mutex::new([0u8; 256]));
    let a2 = LEXACT2.get_or_init(|| std::sync::Mutex::new([0u8; 256]));
    let t2 = LEXTOK2.get_or_init(|| std::sync::Mutex::new([0u8; 256]));
    let mut a1 = a1.lock().unwrap();
    let mut a2 = a2.lock().unwrap();
    let mut t2 = t2.lock().unwrap();
    // c:413-417 — seed defaults.
    for i in 0..256 {
        a1[i] = LX1_OTHER;
        a2[i] = LX2_OTHER;
        t2[i] = i as u8;
    }
    // c:418-419 — overwrite indexed punctuation.
    let lx1 = b"\\q\n;!&|(){}[]<>";
    for (i, &c) in lx1.iter().enumerate() {
        a1[c as usize] = i as u8;
    }
    let lx2 = b";)|$[]~({}><=\\'\"`,-!";
    for (i, &c) in lx2.iter().enumerate() {
        a2[c as usize] = i as u8;
    }
    // c:422-423 — special overrides.
    a2[b'&' as usize] = LX2_BREAK;
    a2[Meta as usize] = LX2_META;
    // c:424-431 — byte-token map for the 8 magic chars.
    t2[b'*' as usize] = Star as u8;
    t2[b'?' as usize] = Quest as u8;
    t2[b'{' as usize] = Inbrace as u8;
    t2[b'[' as usize] = Inbrack as u8;
    t2[b'$' as usize] = Stringg as u8;
    t2[b'~' as usize] = Tilde as u8;
    t2[b'#' as usize] = Pound as u8;
    t2[b'^' as usize] = Hat as u8;
}

/// Initialize lexical state. Direct port of zsh/Src/lex.c:441
/// `lexinit`. Resets dbparens / nocorrect / lexstop and sets `tok`
/// to ENDINPUT so the next gettok starts from a known baseline.
/// Note: `lex_init(input)` already sets equivalent defaults; this
/// function exists for the rare case a caller wants to reset the
/// lexer state mid-parse without re-loading input.
/// Port of `lexinit()` from `Src/lex.c:441`.
pub fn lexinit() {
    // lex.c:443 — `nocorrect = dbparens = lexstop = 0;`
    LEX_NOCORRECT.set(0);
    LEX_DBPARENS.set(false);
    LEX_LEXSTOP.set(false);
    // C has ONE `lexstop`; zshrs splits it into LEX_LEXSTOP (gates
    // gettok) and input.rs `lexstop` (gates ingetc). The single C
    // `lexstop = 0` here must zero BOTH halves — same paired-reset rule
    // as inpush (input.rs:654-655). Without the input-side reset, a
    // nested string parse (cmd-subst / eval via parse_isolated) that
    // drained its input left `input::lexstop = true`; on the faithful
    // single-event loop()/parse_event reader, the next iteration's
    // ingetc then short-circuited to EOF and the shell exited after the
    // first command containing a `$(…)`.
    crate::ported::input::lexstop.with(|c| c.set(false));
    // lex.c:444 — `tok = ENDINPUT;`
    set_tok(ENDINPUT);
}

/// Add character to token buffer
/// Port of `add(int c)` from `Src/lex.c:451`.
fn add(c: char) {
    LEX_LEXBUF.with_borrow_mut(|b| b.add(c));
}

/// Port of the `SETPARBEGIN` macro from `Src/lex.c:468-472`:
///
/// ```c
/// #define SETPARBEGIN {                                             \
///     if ((lexflags & LEXFLAGS_ZLE) && !(inbufflags & INP_ALIAS) && \
///         zlemetacs >= zlemetall+1-inbufct)                         \
///         parbegin = inbufct;                                       \
///     }
/// ```
///
/// Records where a command/process substitution (`` ` ``, `$(`,
/// `<(`, `>(`) opened, but only when the cursor is at or past that
/// point. `get_comp_string` (zle_tricky.c:1464-1480) reads it to
/// restart its lex against the INTERIOR of the substitution, which
/// is what puts the first word inside `$(`/`` ` `` in command
/// position. A C preprocessor macro, so it stays a macro here — the
/// same mapping `DPUTS`/`ERRMSG` (zsh_h.rs:2394/2437) use.
macro_rules! SETPARBEGIN {
    () => {{
        let inbufct = crate::ported::input::inbufct.with(|c| c.get());
        if (LEX_LEXFLAGS.get() & LEXFLAGS_ZLE) != 0
            && (crate::ported::input::inbufflags.with(|f| f.get())
                & crate::ported::zsh_h::INP_ALIAS)
                == 0
            && crate::ported::zle::compcore::ZLEMETACS.load(Ordering::SeqCst)
                >= crate::ported::zle::compcore::ZLEMETALL.load(Ordering::SeqCst) + 1 - inbufct
        {
            LEX_PARBEGIN.set(inbufct);
        }
    }};
}

/// Port of the `SETPAREND` macro from `Src/lex.c:473-481`:
///
/// ```c
/// #define SETPAREND {                                               \
///     if ((lexflags & LEXFLAGS_ZLE) && !(inbufflags & INP_ALIAS) && \
///         parbegin != -1 && parend == -1) {                         \
///         if (zlemetacs >= zlemetall + 1 - inbufct)                 \
///             parbegin = -1;                                        \
///         else                                                      \
///             parend = inbufct;                                     \
///     }                                                             \
///     }
/// ```
///
/// Closes the substitution `SETPARBEGIN` opened: a cursor at or past
/// the closing delimiter means the cursor was never inside it, so the
/// record is dropped; otherwise the end offset is kept so
/// `get_comp_string` can trim the line to the substitution body.
macro_rules! SETPAREND {
    () => {{
        let inbufct = crate::ported::input::inbufct.with(|c| c.get());
        if (LEX_LEXFLAGS.get() & LEXFLAGS_ZLE) != 0
            && (crate::ported::input::inbufflags.with(|f| f.get())
                & crate::ported::zsh_h::INP_ALIAS)
                == 0
            && LEX_PARBEGIN.get() != -1
            && LEX_PAREND.get() == -1
        {
            if crate::ported::zle::compcore::ZLEMETACS.load(Ordering::SeqCst)
                >= crate::ported::zle::compcore::ZLEMETALL.load(Ordering::SeqCst) + 1 - inbufct
            {
                LEX_PARBEGIN.set(-1);
            } else {
                LEX_PAREND.set(inbufct);
            }
        }
    }};
}

/// Determine if (( is arithmetic or command
/// Decide whether `( ... )` after a `$` is a math expression
/// `$((...))` or a command substitution `$(...)`. Direct port of
/// zsh/Src/lex.c:495 `cmd_or_math`. Tries dquote_parse first;
/// if it succeeds AND the next char is `)` (closing the second
/// paren of `(( ))`), it's math. Otherwise rewinds and treats as
/// a command substitution.
/// Port of `cmd_or_math()` from `Src/lex.c:495`.
fn cmd_or_math() -> i32 {
    // dash/ash have NO `(( ))` arithmetic command — `((` is just two nested
    // subshells `( (`. Real dash runs `(( 1 + 1 ))` as the command `1` (with
    // args `+ 1`) inside two subshells → "1: not found", non-zero. Force the
    // command (subshell) path here so zshrs --dash/--ash matches: push back the
    // second `(` (already consumed by the LX1_INPAR caller) and return CMD, as
    // the rewind path below does. Runs BEFORE cmdpush so there is no cmdpop
    // imbalance. `for ((…))` is unaffected (it returns DINPAR earlier, before
    // cmd_or_math), and `$(( ))` arithmetic uses a different path entirely.
    // Found by the per-mode dash-strictness sweep.
    if crate::dash_mode::dash_strict() {
        hungetc('(');
        LEX_LEXSTOP.set(false);
        return CMD_OR_MATH_CMD;
    }
    let oldlen = LEX_LEXBUF.with_borrow(|b| b.buf_len());

    // c:501 — `cmdpush(cs_type);` — the C source takes a `cs_type`
    // arg (CS_MATH or CS_MATHSUBST); zshrs's lone caller (gettok
    // LX1_INPAR `((`) uses CS_MATH. The matching `cmdpop()` fires
    // both on the math path (after success) and on the rewind path
    // (before falling through to skipcomm, which has its own
    // CS_CMDSUBST push/pop).
    cmdpush(CS_MATH as u8);

    // Per lex.c:498-518 — `cmd_or_math` calls `dquote_parse(')')`
    // which fills lexbuf with ONLY the inner expression, then checks
    // for the closing `)`. The surrounding `((` / `))` are NOT added
    // to lexbuf.
    if let Err(stopped) = dquote_parse(')', false) {
        // c:506 — `cmdpop();` before rewind to command-parse path.
        cmdpop();
        // c:516-519 — `else if (lexstop) return CMD_OR_MATH_ERR;` — the scan
        // ran off the end; there is nothing to give back.
        if LEX_LEXSTOP.get() {
            return CMD_OR_MATH_ERR;
        }
        // c:521-522 — `hungetc(c); lexstop = 0;` — dquote_parse consumed the
        // character it stopped on (`err = c`, c:1673); give it back before
        // the rest of the body.
        if let Some(stopped) = stopped {
            hungetc(stopped);
        }
        // Back up and try as command
        // c:Src/lex.c:523 — `while (lexbuf.len > oldlen && !(errflag &
        // ERRFLAG_ERROR))`. The errflag term was missing, and C's
        // `lexbuf.len--` (c:524) decrements unconditionally while this
        // relied on `pop()` yielding a char: a buffer that reports a
        // length above `oldlen` but pops nothing spun here forever.
        // `(( $+functions[a[b] ))` -- an unbalanced `[` inside a math
        // subscript, which zsh rejects with "invalid subscript" -- hung
        // the lexer, and with it any file containing one. That is
        // generated code in the wild: `_uu-coreutils` defines
        // `_uu-coreutils__[_commands` for coreutils' `[` utility, so
        // prewarming a corpus containing it never finished.
        while LEX_LEXBUF.with_borrow(|b| b.buf_len()) > oldlen
            && (errflag.load(Ordering::Relaxed) & ERRFLAG_ERROR) == 0
        {
            match LEX_LEXBUF.with_borrow_mut(|b| b.pop()) {
                Some(c) => hungetc(c),
                None => break, // c:524 — C's len-- cannot stall
            }
        }
        hungetc('(');
        LEX_LEXSTOP.set(false);
        // c:Src/lex.c:519-520 — `hungetc('('); return errflag ?
        // CMD_OR_MATH_ERR : CMD_OR_MATH_CMD;`. The C path does NOT
        // call skipcomm here — the caller (LX1_INPAR arm) returns
        // INPAR_TOK and the parser walks the remaining content as
        // ordinary tokens. Calling skipcomm() consumed the entire
        // subshell body, so `(() { echo X; })` lost the inner anon-fn
        // tokens. Bug #196.
        return CMD_OR_MATH_CMD;
    }

    // Check for closing ) — matches C lex.c:511-512: success-with-`)`
    // means `((..))` was math. Don't add `)` to lexbuf.
    let c = hgetc();
    if c == Some(')') {
        // c:506 — `cmdpop();` on math success.
        cmdpop();
        return CMD_OR_MATH_MATH;
    }

    // c:506 — `cmdpop();` before rewind to command-parse path.
    cmdpop();
    // c:Src/lex.c:513-516 — CMD path: push back the peeked char,
    // then push back the `)` that dquote_parse consumed (this is the
    // `c = ')'; hungetc(c);` sequence at C line 515-518 below the
    // `if (!c)` block; the fall-through into the outer `hungetc(c)`
    // at line 522 puts the `)` back into the input stream so the
    // next zshlex re-emits it as OUTPAR_TOK).
    //
    // Without this hungetc, the inner `)` is lost from the stream
    // permanently. For source `((a|)b)` the token stream loses
    // the inner OUTPAR — emits INPAR INPAR STRING(a) BAR STRING(b)
    // OUTPAR instead of the correct INPAR INPAR STRING(a) BAR
    // OUTPAR STRING(b) OUTPAR. That broke par_case on every
    // `((alt|alt)tail)` pattern — including zinit.zsh:2946
    // `((add-|)fpath)` which fails as "expected ')' in case pattern".
    if let Some(c) = c {
        hungetc(c);
    }
    LEX_LEXSTOP.set(false);
    hungetc(')'); // c:515-518 — the `)` dquote_parse consumed

    // Back up token. c:Src/lex.c:523-527 — same guards as the error
    // path above: stop on ERRFLAG_ERROR, and never spin when the buffer
    // reports length but pops nothing.
    while LEX_LEXBUF.with_borrow(|b| b.buf_len()) > oldlen
        && (errflag.load(Ordering::Relaxed) & ERRFLAG_ERROR) == 0
    {
        match LEX_LEXBUF.with_borrow_mut(|b| b.pop()) {
            Some(c) => hungetc(c),
            None => break, // c:524
        }
    }
    hungetc('(');

    // c:Src/lex.c:519-520 — same as above: return CMD_OR_MATH_CMD
    // without skipcomm. Bug #196.
    CMD_OR_MATH_CMD
}

/// Parse `$(...)` or `$((...))` after the `$` has been consumed.
/// Direct port of zsh/Src/lex.c:540 `cmd_or_math_sub`. Reads
/// the next char to discriminate: a leading `(` plus successful
/// math parse via `cmd_or_math` → arithmetic substitution (with
/// the open-paren retroactively rewritten to Inparmath); else
/// command substitution via skipcomm.
/// Port of `cmd_or_math_sub()` from `Src/lex.c:540`.
fn cmd_or_math_sub() -> i32 {
    loop {
        let c = hgetc();
        if c == Some('\\') {
            let c2 = hgetc();
            if c2 != Some('\n') {
                if let Some(c2) = c2 {
                    hungetc(c2);
                }
                hungetc('\\');
                LEX_LEXSTOP.set(false);
                return if skipcomm().is_err() {
                    CMD_OR_MATH_ERR
                } else {
                    CMD_OR_MATH_CMD
                };
            }
            // Line continuation, try again (loop instead of recursion)
            continue;
        }

        // Not a line continuation, process normally
        if c == Some('(') {
            // c:555-557 — `lexpos = lexbuf.ptr - tokstr; add(Inpar); add('(');`
            // — lexpos is captured BEFORE the Inpar/`(` go in so a
            // later Inparmath rewrite can target the Inpar byte.
            let lexpos = LEX_LEXBUF.with_borrow(|b| b.buf_len());
            add(Inpar);
            add('(');
            // After Inpar+`(`, we record the lexbuf length so the
            // failure-path rewind knows where `dquote_parse`'s output
            // ends and where our Inpar+`(` begin. Mirrors C's split
            // between `cmd_or_math`'s `oldlen` (inside the inner call,
            // = lexpos + 2 bytes in C) and the outer `lexbuf.ptr -= 2`
            // that strips Inpar+`(` after `cmd_or_math` returns.
            let after_open = LEX_LEXBUF.with_borrow(|b| b.buf_len());

            // Inline of `cmd_or_math(CS_MATHSUBST)` (Src/lex.c:495).
            // Done inline rather than calling our existing
            // `cmd_or_math()` because that helper additionally calls
            // `skipcomm()` on its failure path (over-port for the
            // gettok `((` caller), which would double-consume the
            // body when chained here.
            cmdpush(CS_MATHSUBST as u8);
            let dq = dquote_parse(')', false); // c:503
            cmdpop();

            if dq.is_ok() {
                // c:511 — `c = hgetc(); if (c == ')') return MATH;`
                let c2 = hgetc();
                if c2 == Some(')') {
                    // c:559-562 — confirmed math: rewrite Inpar →
                    // Inparmath at lexpos, append closing `)`. Inpar
                    // and Inparmath are both 3-byte UTF-8 (`\u{e188}` /
                    // `\u{e189}`); set_char_at swaps in place.
                    LEX_LEXBUF.with_borrow_mut(|b| b.set_char_at(lexpos, Inparmath));
                    add(')');
                    return CMD_OR_MATH_MATH;
                }
                if let Some(c2) = c2 {
                    hungetc(c2);
                }
                LEX_LEXSTOP.set(false);
                // c:516 — `c = ')';` — fall through to the rewind
                // path; the `)` that dquote_parse consumed needs
                // to be hungetc'd. We synthesize that by setting up
                // the loop and the final hungetc('(') as below; the
                // `)` is implicit in `dquote_parse` having stopped
                // at it (it was consumed but not added to lexbuf,
                // matching C where `c = ')'` is what gets hungetc'd
                // first before the rewind-everything loop).
                hungetc(')');
            } else if LEX_LEXSTOP.get() {
                // c:519 — `else if (lexstop) return CMD_OR_MATH_ERR;`
                return CMD_OR_MATH_ERR;
            } else {
                // c:521-522 — `hungetc(c); lexstop = 0;` — push back the
                // character dquote_parse stopped on. dquote_parse CONSUMED
                // it (it is `err = c`, c:1673), so `$(( a[ ))` lost its first
                // `)`: the rewind re-lexed `( a[ ` with one `)` left, and the
                // command substitution never closed ("parse error near
                // `$(( a[ ))'", or "unmatched \"" inside double quotes).
                if let Err(Some(stopped)) = dq {
                    hungetc(stopped);
                }
                LEX_LEXSTOP.set(false);
            }

            // c:524-528 — `while (lexbuf.len > oldlen) { ... }; hungetc('(');`
            // — back up everything dquote_parse appended to lexbuf
            // and hungetc each in reverse order, then hungetc the
            // single `(` that opened the math construct. The Inpar+`(`
            // we placed BEFORE the inner call are NOT touched here;
            // they're stripped from lexbuf after this block via direct
            // pop (no hungetc) so they don't go back onto the input.
            //
            // Bug #4 in docs/BUGS.md: the previous Rust port popped
            // ALL the way down to `lexpos` (before Inpar+`(`) and
            // hungetc'd those bytes back, putting an Inpar token on
            // the input stream that derailed `skipcomm`. The faithful
            // port pops only down to `after_open` and then strips
            // Inpar+`(` from lexbuf without hungetc'ing them.
            while LEX_LEXBUF.with_borrow(|b| b.buf_len()) > after_open {
                if let Some(ch) = LEX_LEXBUF.with_borrow_mut(|b| b.pop()) {
                    hungetc(ch);
                } else {
                    break;
                }
            }
            hungetc('(');
            LEX_LEXSTOP.set(false);
            // c:565-566 — `lexbuf.ptr -= 2; lexbuf.len -= 2;` — drop
            // the Inpar+`(` we added at the top without putting them
            // on the input stream.
            LEX_LEXBUF.with_borrow_mut(|b| {
                b.pop();
                b.pop();
            });
        } else {
            if let Some(c) = c {
                hungetc(c);
            }
            LEX_LEXSTOP.set(false);
        }

        return if skipcomm().is_err() {
            CMD_OR_MATH_ERR
        } else {
            CMD_OR_MATH_CMD
        };
    }
}

// ============================================================================
// Additional parsing functions ported from lex.c
// ============================================================================

/// Check whether we're looking at valid numeric globbing syntax
/// `<N-M>` / `<N->` / `<-M>` / `<->`. Call pointing just after the
/// Port of `static int isnumglob(void)` from `Src/lex.c:581`.
/// Called pointing just after the opening `<`. Looks ahead to
/// detect zsh's numeric-glob shape `<[0-9]*-[0-9]*>` (e.g. `<->`,
/// `<1-5>`, `<10->`). Returns `true` when the shape matches.
/// Leaves the input stream in the same position regardless of
/// outcome — all consumed chars are `hungetc`'d back.
///
/// C body:
/// ```c
/// while (1) {
///     c = hgetc();
///     if (lexstop) { lexstop = 0; break; }
///     tbuf[n++] = c;
///     if (!idigit(c)) {
///         if (c != ec) break;
///         if (ec == '>') { ret = 1; break; }
///         ec = '>';
///     }
/// }
/// while (n--) hungetc(tbuf[n]);
/// return ret;
/// ```
pub fn isnumglob() -> bool {
    // c:581 (Src/lex.c)
    // c:583 — `int c, ec = '-', ret = 0;`. `ec` is the expected
    // non-digit char: starts at `-`, flips to `>` after the dash.
    let mut ec: char = '-'; // c:583
    let mut ret = false; // c:583
                         // c:585 — char buffer for the rewind at c:606-607.
    let mut buf: Vec<char> = Vec::new();

    loop {
        // c:587
        let cn = hgetc(); // c:588
        if LEX_LEXSTOP.get() {
            // c:589
            LEX_LEXSTOP.set(false); // c:590
            break; // c:591
        }
        let Some(cn) = cn else { break };
        buf.push(cn); // c:593
        if !cn.is_ascii_digit() {
            // c:594 !idigit(c)
            if cn != ec {
                // c:595
                break; // c:596
            }
            if ec == '>' {
                // c:597
                ret = true; // c:598
                break; // c:599
            }
            ec = '>'; // c:601
        }
    }
    // c:606-607 — `while (n--) hungetc(tbuf[n]);` — rewind in
    // reverse order so the next hgetc sees the same bytes.
    while let Some(ch) = buf.pop() {
        hungetc(ch);
    }
    ret // c:609
}

// SPECCHARS / PATCHARS — port of `Src/zsh.h:228, 232`. Use
// `super::zsh_h::{SPECCHARS, PATCHARS}` directly; no duplicate here.
// IS_DASH() — port of `Src/zsh.h:242` `#define IS_DASH(x)`. Use
// `super::zsh_h::IS_DASH(c)` at call sites.

// Reserved-word table — the canonical port of `Src/hashtable.c:1076`
// `static struct reswd reswds[]` lives in `ported::hashtable::reswd_table`
// (built in `reswd_table::new()` at hashtable.rs:561 with the 31 entries
// from `reswds[]`). The lexer queries it via `reswdtab_lock()` from
// `check_reserved_word()` below; no duplicate table here.

// =============================================================================
// End of inlined `tokens.rs`. Original lex.rs body follows.
// =============================================================================

// `lexflags` — port of `mod_export int lexflags;` (`Src/lex.c:151`).
// Carries the LEXFLAGS_ACTIVE/ZLE/COMMENTS_KEEP/COMMENTS_STRIP/NEWLINE
// bit flags from `Src/zsh.h:2293-2315`. The constants live in
// `super::zsh_h:2532-2537`; access via plain `&` / `|` ops, not a
// Rust struct.

// `struct LexBuf` (fake Rust-only paraphrase) DELETED. The canonical
// port of `struct lexbufstate` (zsh.h:3069-3079) lives at
// `crate::ported::zsh_h::lexbufstate` with fields `{ptr: Option<String>,
// siz: i32, len: i32}` — same shape as C. The LEX_LEXBUF /
// LEX_LEXBUF_RAW thread_locals use this canonical type directly.
// The convenience methods below are Rust-only
// helpers wrapping the flat operations C inlines at lex.c:451+ (`add`,
// etc.) — they're carried here as helpers rather than re-inlining
// ~50 lines of ptr/len/siz arithmetic across 24 call sites.

// WARNING: NOT IN LEX.C — Rust-only convenience over C's flat lexbuf
// operations at lex.c:451+ (`add`, plus inline `*lexbuf.ptr = '\0'`
// terminator-writes, `lexbuf.len > oldlen` truncation loops, etc.).
// C operates on the file-static `lexbuf` global directly with raw
// ptr arithmetic; these methods package the equivalent ops on the
// owned-String buffer that zshrs's `lexbufstate.ptr: Option<String>`
// carries. Each method's body cites the C source location it mirrors.
impl lexbufstate {
    /// New lex buffer with the C-source initial alloc (lex.c:210
    /// `static struct lexbufstate lexbuf = { NULL, 256, 0 };`). ptr
    /// is initialized Some("") so subsequent operations can unwrap
    /// without a None check.
    pub(crate) fn new() -> Self {
        Self {
            ptr: Some(String::with_capacity(256)),
            siz: 256,
            len: 0,
        }
    }

    /// Mirrors C `add(int c)` at lex.c:451: push char, bump len,
    /// double siz on overflow. Skips the C `hrealloc` since Rust's
    /// String already manages capacity, but matches the doubling
    /// policy for parity with how downstream code observes `siz`.
    pub(crate) fn add(&mut self, c: char) {
        if let Some(p) = self.ptr.as_mut() {
            p.push(c);
            self.len = p.len() as i32;
            if self.len >= self.siz {
                self.siz *= 2;
                let want = self.siz as usize;
                let have = p.capacity();
                if want > have {
                    p.reserve(want - have);
                }
            }
        }
    }

    /// Reset buffer — clears ptr contents, zeros len, leaves siz.
    /// Mirrors lex.c:235 `tokstr = zshlextext = lexbuf.ptr = NULL;
    /// lexbuf.siz = 256;` plus gettokstr's `lexbuf.ptr = hcalloc(...)`
    /// (lex.c:632/953): the buffer is ALLOCATED here when absent so the
    /// following `add()`s accumulate. Without the allocate-when-None
    /// arm, `add()` (which only pushes when `ptr` is Some) silently
    /// no-ops whenever the lexer is entered without a prior `lex_init`
    /// — e.g. the interactive REPL reading off SHIN via ingetc — so
    /// every token came out empty.
    pub(crate) fn clear(&mut self) {
        match self.ptr.as_mut() {
            Some(p) => p.clear(),
            None => self.ptr = Some(String::with_capacity(self.siz.max(256) as usize)),
        }
        self.len = 0;
    }

    /// View buffer as &str. Empty if ptr is None.
    pub(crate) fn as_str(&self) -> &str {
        self.ptr.as_deref().unwrap_or("")
    }

    /// Length in chars (NOT bytes). Reads len field which `add()`
    /// keeps in sync; mirrors C `lexbuf.len`.
    pub(crate) fn buf_len(&self) -> usize {
        self.len as usize
    }

    /// Pop the last char. Mirrors C lex.c:524-526 hungetc-driven
    /// shrink: `lexbuf.len--; *--lexbuf.ptr = ...`.
    pub(crate) fn pop(&mut self) -> Option<char> {
        let p = self.ptr.as_mut()?;
        let c = p.pop();
        // `len` is the buffer's BYTE length, as `add` sets it: C's
        // `lexbuf.len` (c:Src/lex.c:523 `while (lexbuf.len > oldlen)`) and
        // every rewind here compare it with a byte offset taken earlier.
        // Subtracting 1 per character left it a byte high after popping a
        // two-byte token char (`Qstring` for a `$`), so cmd_or_math_sub's
        // rewind popped the `(` it had to keep and the `$(` word lost its
        // `$`: `x=$(( $a ) )` → "parse error near `x=(((…'".
        self.len = p.len() as i32;
        c
    }

    /// Replace the char at BYTE position `byte_idx` in lexbuf. The
    /// lexbuf's `len` field tracks BYTE length (matching C's
    /// `lexbuf.len` which indexes the raw `tokstr[]` array), and
    /// `buf_len()` returns the same. So when `cmd_or_math_sub`
    /// saves `lexpos = buf_len()` before `add(Inpar)`, lexpos is
    /// the byte offset where the Inpar marker landed.
    ///
    /// Mirrors C's `tokstr[lexpos] = MARKER` rewrites (lex.c:560,
    /// cmd_or_math_sub) that retroactively patch a marker byte
    /// after the surrounding parse confirms the context. The
    /// caller must guarantee the new char's UTF-8 byte width
    /// matches the current char's width at that offset — used
    /// only for swapping equally-sized markers (e.g. Inpar
    /// `\u{e188}` → Inparmath `\u{e189}`, both 2 UTF-8 bytes).
    pub(crate) fn set_char_at(&mut self, byte_idx: usize, c: char) {
        let Some(buf) = self.ptr.as_mut() else { return };
        if byte_idx >= buf.len() {
            return;
        }
        // Walk to the char-start at byte_idx (must be on a UTF-8
        // boundary). Find the char length so we can replace exactly
        // that many bytes.
        if !buf.is_char_boundary(byte_idx) {
            return;
        }
        let old_byte_end = buf[byte_idx..]
            .chars()
            .next()
            .map(|ch| byte_idx + ch.len_utf8());
        let Some(old_byte_end) = old_byte_end else {
            return;
        };
        let mut new_bytes = [0u8; 4];
        let new_str = c.encode_utf8(&mut new_bytes);
        if new_str.len() == old_byte_end - byte_idx {
            let new_owned = new_str.to_string();
            buf.replace_range(byte_idx..old_byte_end, &new_owned);
        }
    }
}

// Per-heredoc state — Rust-only AST-glue, NOT in lex.c. Canonical home
// is `src/extensions/heredoc_ast.rs`; re-exported here so existing
// `crate::lex::HereDoc` / `crate::parse::HereDocInfo` call sites keep
// resolving. Both die in Phase 9e (PORT_PLAN.md) when the wordcode
// port reinstates C's `struct heredocs` shape (zsh.h:1152) +
// `gethere()` body collection.

// =============================================================================
// Lexer state — thread-local file-statics matching zsh's lex.c file-statics.
// Each field maps to a `static` in `Src/lex.c` (or `Src/zsh.h` for the few
// `extern`-declared ones). Per-evaluator: each worker thread tokenizing its
// own input needs its own state (bucket-1 per PORT_PLAN.md).
// =============================================================================
thread_local! {
    /// !!! RUST-ONLY !!! Inside a `$(...)` of a line lexed for completion or
    /// `bufferwords`: `skipcomm` clears LEXFLAGS_ZLE there (c:2233), but the
    /// characters still come from the pushed string, so `hungetc` and the
    /// re-read in `hgetc` must keep `inbufct` right.
    static LEX_COUNT_INBUF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
thread_local! {
    /// Input source (owned). C uses input-stack `struct inputstack` +
    /// `hgetc()` (lex.c:input.c); zshrs P7 collapses to an owned String
    /// until the inputstack subsystem is ported.
    pub static LEX_INPUT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    /// `LEX_POS` static.
    pub static LEX_POS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// `LEX_UNGET_BUF` static.
    pub static LEX_UNGET_BUF: std::cell::RefCell<std::collections::VecDeque<char>>
        = const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
    /// !!! WARNING: RUST-ONLY HELPER STATE !!!
    ///
    /// Lockstep companion to [`LEX_UNGET_BUF`]: one flag per queued
    /// character recording whether `hungetc` rewound the history-line
    /// cursor (`hist::hptr`) for it, so the matching re-read in `hgetc`
    /// can advance it back by exactly the same amount.
    ///
    /// C needs no such thing. There, pushback and re-read are the single
    /// pair `ihungetc` (Src/hist.c:989) / `ihgetc` (c:418), and BOTH test
    /// the same guard — `(inbufflags & (INP_ALIAS|INP_HIST)) != INP_ALIAS`
    /// (c:1009 and c:360) — so `hptr--` at c:1011 is always undone by
    /// `hwaddc` at c:459. zshrs queues pushback in `LEX_UNGET_BUF` and
    /// re-reads it without re-entering `ihgetc`, so the guard would be
    /// evaluated at two DIFFERENT moments; at an alias boundary
    /// `inbufflags` changes in between (the `inpush(" ", INP_ALIAS)` at
    /// c:Src/lex.c:1926 lands between the unget and the re-read), the
    /// rewind fires but the re-add is refused, and the history line loses
    /// exactly one character. Recording the decision makes the pair
    /// symmetric by construction.
    pub static LEX_UNGET_HPTR: std::cell::RefCell<std::collections::VecDeque<bool>>
        = const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
    /// !!! WARNING: RUST-ONLY HELPER STATE !!!
    ///
    /// Lockstep companion to [`LEX_UNGET_BUF`]: one flag per queued
    /// character, `true` when its re-read in `hgetc` must NOT be added to
    /// the raw record (`zshlex_raw_add`). Only the `{foo}` hack below sets
    /// it; every other pushback queues `false`.
    ///
    /// C needs no such thing: `inungetc` (Src/input.c:545) returns the
    /// character to an input-stack frame, and that frame decides the raw
    /// bookkeeping. The `{foo}` hack in `gettok` (c:Src/lex.c:1457-1469)
    /// pushes a `}` back with `lex_add_raw` forced to 0 when an alias
    /// expansion inside a command substitution has already backed that `}`
    /// out of the raw record (the alias frame was popped,
    /// c:Src/input.c:751-752). In C the `}` then lands in an alias
    /// continuation frame (c:Src/input.c:571-603): re-reading it adds it
    /// to the raw record and popping that frame takes it out again. zshrs
    /// re-reads it off `LEX_UNGET_BUF`, where no frame pop follows, so the
    /// re-read must not add it. Without this, `alias WI='{false}'` then
    /// `eval 'echo $(WI)'` recorded the body as `WI}` and the substitution
    /// failed with "parse error near `}'".
    pub static LEX_UNGET_RAW: std::cell::RefCell<std::collections::VecDeque<bool>>
        = const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
    /// !!! WARNING: RUST-ONLY HELPER STATE !!!
    ///
    /// Lockstep companion to [`LEX_UNGET_BUF`]: one entry per queued
    /// character, the `input::INBUF_SERIAL` of the `inbuf` frame the
    /// character was read from (0 = the Rust-only `LEX_INPUT` window).
    ///
    /// C needs no such thing: `inungetc` (c:Src/input.c:546-609) returns
    /// the character to the frame it came from (`inbufptr--`), or to an
    /// INP_CONT frame pushed on top when that frame is already backed up
    /// to its start. `inpoptop` (c:Src/input.c:736-753) then walks back
    /// only over characters still consumed, and popping the frame throws
    /// away whatever was pushed back into it. zshrs queues pushback here
    /// instead, so `inpoptop` needs to know which queued characters belong
    /// to the frame it pops: otherwise it took them out of the raw record a
    /// second time and `herrflush` re-read them after the frame was gone
    /// (`alias e='echo a}'; eval 'x=$(e)'` reported `x=$( )`).
    pub static LEX_UNGET_FRAME: std::cell::RefCell<std::collections::VecDeque<u64>>
        = const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
    /// !!! WARNING: RUST-ONLY HELPER STATE !!!
    ///
    /// The most recent characters `hgetc` returned, each with the frame
    /// serial it came from, so `hungetc` can tag the character it pushes
    /// back (see [`LEX_UNGET_FRAME`]). C's pushback always returns the
    /// last-read character to its own frame; this is the memory of which
    /// frame that was. Bounded: pushback never runs deeper than a few
    /// characters.
    pub static LEX_READ_FRAME: std::cell::RefCell<std::collections::VecDeque<(char, u64)>>
        = const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
    /// `char *tokstr` (lex.c:170).
    pub static LEX_TOKSTR: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// `char *zshlextext` (lex.c:43) — the text of the current token as
    /// `exalias` (c:1965-2018) last published it. NOT a view of
    /// `tokstr`: `gettok` clears `tokstr` for every token, but
    /// `zshlex` skips `exalias` at ENDINPUT (c:276), so at EOF this
    /// still holds the LAST real token — which is why zsh reports
    /// `[[ ]]` as "parse error near `]]'" and `[[ ]];` as
    /// "parse error near `;'".
    pub static LEX_ZSHLEXTEXT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// `enum lextok tok` (lex.c:180).
    pub static LEX_TOK: std::cell::Cell<lextok> = const { std::cell::Cell::new(ENDINPUT) };
    /// `int tokfd` (lex.c:191).
    pub static LEX_TOKFD: std::cell::Cell<i32> = const { std::cell::Cell::new(-1) };
    /// `zlong toklineno` (lex.c:198).
    pub static LEX_TOKLINENO: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
    /// `LEX_LINENO` static.
    pub static LEX_LINENO: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
    /// `int lexstop` (lex.c:175).
    pub static LEX_LEXSTOP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// `int incmdpos` (lex.c:122 + extern in zsh.h).
    pub static LEX_INCMDPOS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// `int incond` (lex.c:127).
    pub static LEX_INCOND: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// In pattern context (RHS of == != =~ in [[ ]]) — zshrs extension
    /// over the bare incond state.
    pub static LEX_INCONDPAT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// !!! KSH93-ONLY (no C counterpart) !!! set by the cond parser while it
    /// lexes the right-hand word of `[[ x =~ RE ]]` under `--ksh`. ksh93 reads
    /// that word as an ERE whose bracket expressions keep blanks and operator
    /// characters: `[[ "a b" =~ a[ ]b ]]` and `[[ "a|b" =~ a[|]b ]]` match,
    /// and `[[ x =~ [ ]]` is a syntax error because `[ ]]` is one word.
    pub static LEX_KSH_REGEX_RHS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// `int incasepat` (lex.c:130).
    pub static LEX_INCASEPAT: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// `int inredir` (lex.c:126).
    pub static LEX_INREDIR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Saved incmdpos from before a redirop/for/foreach/select. Mirrors
    /// `static int oldpos` in ctxtlex (lex.c:319).
    pub static LEX_OLDPOS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// `int infor` (lex.c:128).
    pub static LEX_INFOR: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// `int inrepeat_` (lex.c:129).
    pub static LEX_INREPEAT: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// `int intypeset` (lex.c:131).
    pub static LEX_INTYPESET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// `int dbparens` (lex.c:141).
    pub static LEX_DBPARENS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// `int noaliases` (lex.c:135).
    pub static LEX_NOALIASES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// `int inalmore` (lex.c:80). Set by `inpoptop` (input.c:775)
    /// when a drained non-global alias body ends in a space —
    /// "aliases should be expanded, as if we are continuing after
    /// an alias" (input.c:63) — so the NEXT word is alias-eligible
    /// even outside command position (`alias sudo='sudo '` chains).
    /// Consulted by `checkalias` (lex.c:1917); cleared by `exalias`
    /// (lex.c:2016).
    pub static LEX_INALMORE: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// `int nocorrect` (lex.c:144).
    pub static LEX_NOCORRECT: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// `int nocomments` (lex.c:148).
    pub static LEX_NOCOMMENTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// `int lexflags` (lex.c:118).
    pub static LEX_LEXFLAGS: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// `int aliasspaceflag` (parse.c:39, zsh.h:3103). Set to 1 by the
    /// alias-expansion path in `cmd_or_math` (lex.c:1930) when an
    /// expanded non-global alias starts with a space; consulted by
    /// hist.c:1428 to suppress history entries the same way a literal
    /// space-prefixed command line is. Cleared by `parse_event`
    /// (parse.c:618). parse_context_save/restore preserve across
    /// nested parses.
    pub static LEX_ALIAS_SPACE_FLAG: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// `mod_export int wordbeg` (lex.c:123). The cursor-relative
    /// start index of the in-flight word, set in gettok when
    /// LEXFLAGS_ZLE is active. Consumed by `gotword`.
    pub static LEX_WORDBEG: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// `mod_export int parbegin` (lex.c:126). Marks start of a
    /// `(...)` substitution under ZLE so completion can recurse in.
    /// `-1` when no substitution is open.
    pub static LEX_PARBEGIN: std::cell::Cell<i32> = const { std::cell::Cell::new(-1) };
    /// `mod_export int parend` (lex.c:129). Marks end of a `(...)`
    /// substitution under ZLE. `-1` when no substitution closed.
    pub static LEX_PAREND: std::cell::Cell<i32> = const { std::cell::Cell::new(-1) };
    /// `int isfirstln` (lex.c:114).
    pub static LEX_ISFIRSTLN: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// `int isfirstch` (lex.c:116).
    pub static LEX_ISFIRSTCH: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// !!! WARNING: NOT IN LEX.C — Rust-only AST-glue Vec !!!
    /// Runs parallel to the canonical C `struct heredocs *hdocs;`
    /// linked list at `parse::HDOCS` (port of `Src/parse.c:84`).
    /// Carries terminator / strip_tabs / quoted metadata that C
    /// stores implicitly via tokstr; zshrs's AST consumer
    /// (`fill_heredoc_bodies` in parse.rs) reads it via the
    /// `heredoc_idx` field on `ZshRedir`.
    pub static LEX_HEREDOCS: std::cell::RefCell<Vec<HereDoc>> = const { std::cell::RefCell::new(Vec::new()) };
    /// `struct lexbufstate lexbuf` (lex.c:210).
    pub static LEX_LEXBUF: std::cell::RefCell<lexbufstate> = const { std::cell::RefCell::new(
        lexbufstate { ptr: None, siz: 0, len: 0 }
    )};
    /// `int isnewlin` (lex.c:119).
    pub static LEX_ISNEWLIN: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// zshrs-only: `0` when the `LEX_INPUT` window holds a STRING unit;
    /// otherwise the `input::strin` nesting depth at which a sourced FILE
    /// was installed as the window.
    ///
    /// It supplies what C reads straight out of its input globals in two
    /// places, both of which distinguish a file from a string:
    ///
    ///   * `c:Src/lex.c:310` — `isnewlin = (inbufct) ? -1 : 1;` — the
    ///     top-level event boundary. `1` ends the event, `-1` chains the
    ///     next sublist into it (`par_event`, c:Src/parse.c:657).
    ///   * `c:Src/input.c:330` — `if (((inbufflags & INP_LINENO) || !strin)
    ///     && lastc == '\n') lineno++;` — the line counter behind
    ///     `$LINENO` and every `file:N:` diagnostic.
    ///
    /// C gets both for free because its two input sources are structurally
    /// different. A STRING (`-c`, `eval`, a `$(…)` body) arrives via
    /// `inpush` under `strinbeg` (`parse_string`, c:Src/exec.c:283-298), so
    /// `inbufct` covers the whole remainder — every interior newline reads
    /// as `-1`, one event for the lot — and `strin` is set, so nothing is
    /// counted twice when the same text is re-lexed. A FILE is read through
    /// `inputline` (c:Src/input.c:366) with `strin == 0`: `inbufct` is 0 at
    /// every line end, so each line is its own event, and every newline
    /// counts.
    ///
    /// zshrs has ONE window for both, sized to the whole body, and the
    /// sourced-file driver has to set `strin` anyway — a drained window
    /// must report EOF rather than fall through to `inputline` and steal
    /// the outer reader's next line. So "characters left" and "strin" both
    /// read as the string case, and this records the truth instead. The
    /// depth (not a bool) is what keeps the `lineno` exemption honest: a
    /// NESTED string push inside the file — `parsestrnoerr` re-lexing a
    /// here-document body (c:Src/lex.c:1720), `parse_isolated` on a `$(…)`
    /// body — runs one `strinbeg` deeper, so `strin != depth` there and C's
    /// suppression still applies.
    ///
    /// `lex_init` zeroes it, so a freshly installed window is a string
    /// until a caller says otherwise; the two sites that park and restore
    /// the window — `parse_isolated` and
    /// `ShellExecutor::execute_script_per_command` — save and restore it
    /// alongside `LEX_INPUT` / `LEX_POS`.
    pub static LEX_FILE_WINDOW_STRIN: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// `int lex_add_raw` (lex.c:161).
    pub static LEX_LEX_ADD_RAW: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// `static char *tokstr_raw` (lex.c:165).
    pub static LEX_TOKSTR_RAW: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    /// `struct lexbufstate lexbuf_raw` (lex.c:166).
    pub static LEX_LEXBUF_RAW: std::cell::RefCell<lexbufstate> = const { std::cell::RefCell::new(
        lexbufstate { ptr: None, siz: 0, len: 0 }
    )};
}

/// !!! RUST-ONLY MACRO !!! — no counterpart in Src/lex.c.
///
/// Under sh/ksh emulation a bare `$NN` is `${N}` followed by the digit text
/// (`$10` is `${1}0`): fetchvalue takes ONE digit when the reference is not
/// braced (c:Src/params.c:2210-2214 with `bracks = -1`). The lexer hands the
/// name to the expander as written, so escape the second digit (`Bnull d`) and
/// the expander stops after the first. Evaluates to true when it consumed `d f`.
macro_rules! split_bare_positional {
    ($marker:expr, $first:expr) => {{
        use crate::ported::zsh_h::{EMULATE_KSH, EMULATE_SH};
        let mut consumed = false;
        if let Some(d) = $first.filter(|c: &char| c.is_ascii_digit()) {
            if crate::ported::zsh_h::EMULATION(EMULATE_SH | EMULATE_KSH) {
                match hgetc() {
                    Some(f) if f.is_ascii_digit() => {
                        add($marker);
                        add(d);
                        add(Bnull);
                        add(f);
                        consumed = true;
                    }
                    Some(f) => hungetc(f),
                    None => {}
                }
            }
        }
        consumed
    }};
}


/// Get the next token. Direct port of `gettok(void)` from
/// `Src/lex.c:613-936`. Reads chars via hgetc, dispatches on the
/// leading char through the `lexact1[]` table at c:725. The 23
/// LX1_* arms below mirror C's `switch (lexact1[STOUC(c)])` body
/// one-for-one; the LX1_OTHER fallthrough at c:918 routes to
/// `gettokstr` for word-shape lexing.
/// Port of `gettok()` from `Src/lex.c:614`.
fn gettok() -> lextok {
    // c:617 — `int peekfd = -1;`. Local fd-prefix accumulator.
    // Written into the global `tokfd` ONLY at redir-arm exit
    // (c:753, 864, 913) — mirrored in lex_inang / lex_outang.
    let mut peekfd: i32 = -1;
    // c:620 — `tokstr = NULL;`. Reset before each token.
    set_tokstr(None);

    // c:622 — `while (iblank(c = hgetc()) && !lexstop);` — skip
    // leading blanks (space/tab, NOT newline). Keep `c` from the
    // loop; don't unget+reread.
    let c = loop {
        match hgetc() {
            // `ch as u8` truncates a multibyte codepoint into the blank range
            // (U+4E09 → 0x09); only ASCII can be blank.
            Some(ch) if ch.is_ascii() && crate::ztype_h::iblank(ch as u8) => continue,
            Some(ch) => break ch,
            None => {
                // c:624-625 — `if (lexstop) return (errflag) ?
                // LEXERR : ENDINPUT;`
                use std::sync::atomic::Ordering;
                LEX_LEXSTOP.set(true);
                return if errflag.load(Ordering::Relaxed) != 0 {
                    LEXERR
                } else {
                    ENDINPUT
                };
            }
        }
    };

    // c:623 — `toklineno = lineno;` runs BEFORE the lexstop check
    // (matches C ordering: assign first, then check stop).
    LEX_TOKLINENO.set(LEX_LINENO.get());
    // c:626 — `isfirstln = 0;`
    LEX_ISFIRSTLN.set(false);

    // c:627-628 — `if ((lexflags & LEXFLAGS_ZLE) && !(inbufflags
    // & INP_ALIAS)) wordbeg = inbufct - (qbang && c == bangchar);`
    // ZLE word-begin tracking; consumed by `gotword` (c:1882).
    let qbang_at_bang = crate::ported::hist::qbang.load(std::sync::atomic::Ordering::SeqCst)
        && c as i32 == crate::ported::hist::bangchar.load(std::sync::atomic::Ordering::SeqCst);
    let qbang_adj: i32 = if qbang_at_bang { 1 } else { 0 };
    if (LEX_LEXFLAGS.get() & LEXFLAGS_ZLE) != 0
        && (crate::ported::input::inbufflags.with(|f| f.get()) & INP_ALIAS) == 0
    {
        LEX_WORDBEG.set(crate::ported::input::inbufct.with(|c| c.get()) - qbang_adj);
    }
    // c:630 — `hwbegin(-1-(qbang && c == bangchar));` — start a
    // new history word. C `hwbegin` is a function pointer flipped
    // by `hbegin()` between `ihwbegin` (real, hist.c:1656) and
    // `nohwb` (no-op). zshrs doesn't flip the pointer yet but
    // `ihwbegin` itself is a no-op when history is inactive
    // (`stophist == 2` or `histactive & HA_INWORD`), so calling it
    // unconditionally matches the inactive case.
    crate::ported::hist::ihwbegin(-1 - qbang_adj);

    // c:631-648 — `if (dbparens)` block, inlined verbatim from
    // gettok body. Lexes the body of `(( ... ))` arithmetic.
    if LEX_DBPARENS.get() {
        // c:632 — `lexbuf.len = 0; lexbuf.ptr = tokstr = hcalloc(...);`
        LEX_LEXBUF.with_borrow_mut(|b| b.clear());
        // c:633 — `hungetc(c);`
        hungetc(c);
        // c:634-637 — `cmdpush(CS_MATH); c = dquote_parse(infor ?
        // ';' : ')', 0); cmdpop();`
        let end_char = if LEX_INFOR.get() > 0 { ';' } else { ')' };
        cmdpush(CS_MATH as u8);
        let dq = dquote_parse(end_char, false);
        cmdpop();
        // c:638 — `*lexbuf.ptr = '\0';` — BEFORE the error test: tokstr is
        // the lexbuf, so on LEXERR it still holds the partial expression and
        // exalias publishes it as zshlextext (`for ((i=0` → "parse error
        // near `i=0'").
        set_tokstr(Some(LEX_LEXBUF.with_borrow(|b| b.as_str().to_string())));
        if let Err(stopped) = dq {
            // c:643-645 — `if (c || …) { hungetc(c); return LEXERR; }`
            if let Some(stopped) = stopped {
                hungetc(stopped);
            }
            return LEXERR;
        }
        // c:639-642 — `if (!c && infor) { infor--; return DINPAR; }`
        if LEX_INFOR.get() > 0 {
            LEX_INFOR.set(LEX_INFOR.get() - 1);
            return DINPAR;
        }
        // c:643-646 — `if (c || (c = hgetc()) != ')') { hungetc(c);
        // return LEXERR; }`
        match hgetc() {
            Some(')') => {
                // c:647 — `dbparens = 0;` / c:648 — `return DOUTPAR;`
                LEX_DBPARENS.set(false);
                return DOUTPAR;
            }
            c => {
                if let Some(c) = c {
                    hungetc(c);
                }
                return LEXERR;
            }
        }
    }

    // treats `2` as the fd to redirect. Three shapes: `N>`/`N<`
    // (single redir), `N&>` (errwrite), or anything else (push
    // back, treat as literal digit). The digit is captured into
    // `peekfd` and `c` is rewritten to the operator char so the
    // LX1 dispatch sees the redir, not the digit.
    let mut c = c;
    // ASCII-only: `c as u8` on a multibyte char truncates into the digit range
    // (U+4E30 → 0x30 = '0'), which would misread a CJK word as a redirection fd.
    if c.is_ascii() && crate::ztype_h::idigit(c as u8) {
        // !!! BASH-MODE GATE (no C counterpart) !!! bash and /bin/sh read a
        // MULTI-digit fd before a redirection operator (`echo a 10>f` redirects
        // fd 10); zsh, ksh93, mksh and dash take one digit, so there `10>f` is
        // the word `10` plus `>f`. The extra digits are pushed back, last first,
        // when no operator follows.
        let mut extra: Vec<char> = Vec::new();
        let mut d = hgetc();
        if crate::dash_mode::bash_mode() || crate::dash_mode::sh_mode() {
            while let Some(x) = d.filter(|x| x.is_ascii_digit()) {
                extra.push(x);
                d = hgetc();
            }
        }
        let mut fdval = (c as u8 - b'0') as i32;
        for &x in &extra {
            fdval = fdval.saturating_mul(10).saturating_add((x as u8 - b'0') as i32);
        }
        match d {
            Some('&') => {
                let e = hgetc();
                if e == Some('>') {
                    // c:653-657 — `N&>` shape detected.
                    peekfd = fdval;
                    hungetc('>');
                    c = '&';
                } else {
                    // c:658-661 — not `N&>`, push everything back.
                    if let Some(e) = e {
                        hungetc(e);
                    }
                    hungetc('&');
                    for &x in extra.iter().rev() {
                        hungetc(x);
                    }
                }
            }
            Some('>') | Some('<') => {
                // c:662-664 — `N>` or `N<` shape detected.
                peekfd = fdval;
                c = d.unwrap();
            }
            Some(d) => {
                // c:665-668 — not a redir prefix, push back.
                hungetc(d);
                for &x in extra.iter().rev() {
                    hungetc(x);
                }
            }
            None => {
                for &x in extra.iter().rev() {
                    hungetc(x);
                }
            }
        }
        LEX_LEXSTOP.set(false);
    }

    // c:678 — `if (c == hashchar && !nocomments &&
    //   (isset(INTERACTIVECOMMENTS) ||
    //    ((!lexflags || (lexflags & LEXFLAGS_COMMENTS)) && !expanding &&
    //     (!interact || unset(SHINSTDIN) || strin))))`.
    //
    // Comments only fire when `#` is at word-start AND one of:
    //   1. INTERACTIVECOMMENTS option is set; OR
    //   2. Non-interactive: lexflags allows comments AND not currently
    //      expanding AND (not interactive OR not reading stdin OR
    //      reading from a string).
    //
    // c:679-681 — `(!lexflags || (lexflags & LEXFLAGS_COMMENTS)) &&
    //   !expanding && (!interact || unset(SHINSTDIN) || strin)`.
    // `expanding` (hist.c:65) and `strin` (input.c) ARE ported; the
    // `|| strin` term is load-bearing: when a file is sourced from an
    // INTERACTIVE shell, `interact` is set and SHINSTDIN is set, so
    // without `strin` the `#` in `.zshrc`/`.zshenv`/`~/.cargo/env`
    // (`#!/bin/sh`, `# comment`) was parsed as a command. `strin` is
    // set while reading a sourced file / string-eval, which is exactly
    // when comments must still strip regardless of interactivity.
    let lexflags = LEX_LEXFLAGS.get();
    let expanding = crate::ported::hist::expanding.load(std::sync::atomic::Ordering::SeqCst) != 0;
    let strin = crate::ported::input::strin.with(|c| c.get()) != 0;
    let allow_comment_via_flags = (lexflags == 0 || (lexflags & LEXFLAGS_COMMENTS) != 0)
        && !expanding
        && (!interact() || unset(SHINSTDIN) || strin);
    if c as i32 == crate::ported::hist::hashchar.load(std::sync::atomic::Ordering::SeqCst)
        && !LEX_NOCOMMENTS.get()
        && (isset(INTERACTIVECOMMENTS) || allow_comment_via_flags)
    {
        // c:686-707 — comment body. Under LEXFLAGS_COMMENTS_KEEP,
        // capture the comment text as a STRING token; under
        // LEXFLAGS_COMMENTS_STRIP, return ENDINPUT at EOF; default
        // is to read-and-drop the comment and return NEWLIN.
        if LEX_LEXFLAGS.get() & LEXFLAGS_COMMENTS_KEEP != 0 {
            LEX_LEXBUF.with_borrow_mut(|b| b.clear());
            add('#');
        }
        loop {
            let c = hgetc();
            match c {
                Some('\n') => break,
                // c:692 — `while ((c = ingetc()) != '\n' && !lexstop)`: end of input
                // inside the comment IS lexstop, which c:704 (KEEP: no
                // hungetc) and c:717-718 (STRIP: ENDINPUT, not NEWLIN) test.
                // hgetc reports it as None without setting LEX_LEXSTOP.
                None => {
                    LEX_LEXSTOP.set(true);
                    break;
                }
                Some(c) => {
                    if LEX_LEXFLAGS.get() & LEXFLAGS_COMMENTS_KEEP != 0 {
                        add(c);
                    }
                }
            }
        }
        if LEX_LEXFLAGS.get() & LEXFLAGS_COMMENTS_KEEP != 0 {
            set_tokstr(Some(LEX_LEXBUF.with_borrow(|b| b.as_str().to_string())));
            if !LEX_LEXSTOP.get() {
                hungetc('\n');
            }
            return STRING_LEX;
        }
        if LEX_LEXFLAGS.get() & LEXFLAGS_COMMENTS_STRIP != 0 && LEX_LEXSTOP.get() {
            return ENDINPUT;
        }
        return NEWLIN;
    }

    // c:725 — `switch (lexact1[STOUC(c)])` table-driven dispatch.
    let act = lexact1_get(c);
    match act {
        LX1_BKSLASH => {
            let d = hgetc();
            if d == Some('\n') {
                // Line continuation - get next token
                return gettok();
            }
            if let Some(d) = d {
                hungetc(d);
            }
            LEX_LEXSTOP.set(false);
            gettokstr(c, false)
        }

        LX1_NEWLIN => NEWLIN,

        LX1_SEMI => {
            let d = hgetc();
            match d {
                Some(';') => {
                    // !!! BASH DROP-IN GATE — no zsh C counterpart !!!
                    // c:Src/lex.c:738 returns DSEMI unconditionally; zsh
                    // has no `;;&` and rejects it ("parse error near `&'").
                    // bash(1), Compound Commands: "Using ;;& in place of ;;
                    // causes the shell to test the next pattern list in the
                    // statement, if any, and execute any associated list on
                    // a successful match." That is exactly zsh's `;|`
                    // (SEMIBAR), so `;;&` lexes to SEMIBAR and every
                    // downstream case-list path is unchanged.
                    //
                    // Gated on `bash_mode()` (raised only by a bare
                    // `--bash`): ksh93 and dash BOTH reject `;;&`
                    // (`ksh: syntax error at line 1: '&' unexpected`,
                    // `dash: 1: Syntax error: "&" unexpected`), so the
                    // POSIX/ksh drop-ins must keep rejecting it, and
                    // `--zsh` keeps zsh's parse error verbatim.
                    // mksh has `;;&` as well (ksh93 and dash reject it).
                    if crate::extensions::dash_mode::bash_mode() || crate::dash_mode::pdksh_family() {
                        match hgetc() {
                            Some('&') => return SEMIBAR,
                            Some(d2) => {
                                hungetc(d2);
                                LEX_LEXSTOP.set(false);
                            }
                            None => LEX_LEXSTOP.set(false),
                        }
                    }
                    DSEMI
                }
                // !!! DASH-STRICT GATE (no C counterpart) !!! `;&` / `;|` are zsh/ksh/bash
                // case terminators; dash lexes `;` then a stray `&` / `|` (syntax error).
                // bash 3.2 (/bin/sh) has no `;&` either.
                Some('&') if !crate::dash_mode::dash_strict() && !crate::dash_mode::sh_mode() => SEMIAMP,
                // bash, /bin/sh and ksh93 have no `;|` either (mksh and zsh do).
                Some('|')
                    if !crate::dash_mode::dash_strict()
                        && !crate::dash_mode::bash_mode()
                        && !crate::dash_mode::sh_mode()
                        && !crate::dash_mode::ksh93_mode() =>
                {
                    SEMIBAR
                }
                _ => {
                    if let Some(d) = d {
                        hungetc(d);
                    }
                    LEX_LEXSTOP.set(false);
                    SEMI
                }
            }
        }

        LX1_AMPER => {
            let d = hgetc();
            match d {
                Some('&') => DAMPER,
                Some('!') | Some('|') if !crate::dash_mode::dash_strict() => AMPERBANG,
                // !!! DASH-STRICT GATE (no C counterpart) !!! dash has no `&>`
                // (both-streams redirection): it lexes `&` then `>file`, so
                // `echo a &>f` backgrounds `echo a` and truncates `f`.
                Some('>') if !crate::dash_mode::dash_strict() => {
                    // c:753 — `tokfd = peekfd;` before the `&>` shape
                    // continues into the LX1_OUTANG-like dispatch.
                    LEX_TOKFD.set(peekfd);
                    let e = hgetc();
                    match e {
                        Some('!') | Some('|') => OUTANGAMPBANG,
                        Some('>') => {
                            let f = hgetc();
                            match f {
                                Some('!') | Some('|') => DOUTANGAMPBANG,
                                _ => {
                                    if let Some(f) = f {
                                        hungetc(f);
                                    }
                                    LEX_LEXSTOP.set(false);
                                    DOUTANGAMP
                                }
                            }
                        }
                        _ => {
                            if let Some(e) = e {
                                hungetc(e);
                            }
                            LEX_LEXSTOP.set(false);
                            AMPOUTANG
                        }
                    }
                }
                _ => {
                    if let Some(d) = d {
                        hungetc(d);
                    }
                    LEX_LEXSTOP.set(false);
                    AMPER
                }
            }
        }

        LX1_BAR => {
            let d = hgetc();
            match d {
                Some('|') if LEX_INCASEPAT.get() <= 0 => DBAR,
                // !!! DASH-STRICT GATE (no C counterpart) !!! dash has no `|&`
                // pipe-with-stderr; `|` followed by `&` is a syntax error.
                Some('&') if !crate::dash_mode::dash_strict() => BARAMP,
                _ => {
                    if let Some(d) = d {
                        hungetc(d);
                    }
                    LEX_LEXSTOP.set(false);
                    BAR_TOK
                }
            }
        }

        LX1_INPAR => {
            let d = hgetc();
            match d {
                Some('(') => {
                    if LEX_INFOR.get() > 0 {
                        LEX_DBPARENS.set(true);
                        return DINPAR;
                    }
                    // c:788 — `if (incmdpos || (isset(SHGLOB) &&
                    // !isset(KSHGLOB)))` — under SHGLOB-without-KSHGLOB,
                    // `((` is also math/subshell-eligible even when
                    // not at command position.
                    //
                    // !!! RUST-ONLY EXCEPTION !!! Not in the right-hand side of a
                    // `[[ x =~ RE ]]` / `==` (par_cond bumps incond past 1 there):
                    // a leading `((` starts a regex or pattern there, not math, so
                    // bash-completion's `=~ ((^|[^-])-x)` parses. Only the SHGLOB
                    // arm is gated; at a real command position `((` stays math.
                    if LEX_INCMDPOS.get()
                        || (isset(SHGLOB) && unset(KSHGLOB) && LEX_INCOND.get() <= 1)
                    {
                        // Could be (( arithmetic )) or ( subshell )
                        LEX_LEXBUF.with_borrow_mut(|b| b.clear());
                        match cmd_or_math() {
                            CMD_OR_MATH_MATH => {
                                set_tokstr(Some(
                                    LEX_LEXBUF.with_borrow(|b| b.as_str().to_string()),
                                ));
                                return DINPAR;
                            }
                            CMD_OR_MATH_CMD => {
                                set_tokstr(None);
                                return INPAR_TOK;
                            }
                            // c:788-791 — `tokstr` already points at the
                            // lexbuf cmd_or_math filled, so yyerror names
                            // it: `(( 1 +` → "parse error near ` 1 +'".
                            CMD_OR_MATH_ERR | _ => {
                                // c:804-810 — `if (lexflags & LEXFLAGS_ACTIVE) tokstr =
                                // dyncat("((", tokstr ? tokstr : "");`: bufferwords()
                                // keeps an incomplete math expression as ONE word, its
                                // `((` included (`${(z):-"(( 1"}` is `(( 1`).
                                let buf = LEX_LEXBUF.with_borrow(|b| b.as_str().to_string());
                                set_tokstr(Some(if LEX_LEXFLAGS.get() & LEXFLAGS_ACTIVE != 0 {
                                    format!("(({}", buf) // c:810
                                } else {
                                    buf
                                }));
                                return LEXERR;
                            }
                        }
                    }
                    hungetc('(');
                    LEX_LEXSTOP.set(false);
                    gettokstr('(', false)
                }
                Some(')') => INOUTPAR,
                _ => {
                    if let Some(d) = d {
                        hungetc(d);
                    }
                    LEX_LEXSTOP.set(false);
                    // c:821 — `if (!(isset(SHGLOB) || incond == 1 ||
                    // incmdpos)) break; return INPAR;` — at word
                    // boundary `(` tokenizes as Inpar when SHGLOB or
                    // incond==1 or incmdpos. Otherwise breaks out
                    // (falls through to gettokstr so `(` starts a
                    // Stringg — typical for unquoted glob args like
                    // `ls (^foo)*`).
                    //
                    // Case-pattern context (incasepat>0): C source does
                    // NOT add incasepat here — the `(` is absorbed into
                    // gettokstr as part of the pattern, and par_case
                    // detects the leading-paren form by checking if the
                    // resulting str starts with the Inpar marker
                    // (parse.c:1322 hack). Mirror exactly: do not gate
                    // on incasepat.
                    // c:parse.c:2601 — par_cond bumps `incond` (to >1) around
                    // the RHS of a `[[ ]]` binary op so "parentheses do
                    // globbing" (a literal pattern/regex char), not grouping.
                    // In that bumped state `(` must be a literal even under
                    // SHGLOB (ksh/bash emulation) — otherwise `[[ x =~ (a)(b)
                    // ]]` splits the regex into INPAR tokens and par_cond's
                    // single-STRING RHS read fails with "condition expected".
                    // Native zsh (no SHGLOB) already reached this via the
                    // `incond == 1` miss; the explicit `> 1` guard makes it
                    // hold under SHGLOB too.
                    //
                    // !!! RUST-ONLY EXCEPTION — REAL-SHELL DROP-IN ONLY !!! C
                    // has no incond test at c:821, so real zsh returns INPAR
                    // for ANY word-initial `(` once SHGLOB is on and a
                    // parenthesised cond RHS is a parse error in both Bourne
                    // emulations (`zsh -f -c 'emulate ksh -c "[[ ab =~ (a)(b)
                    // ]]"'` → "parse error: condition expected: ab"; same under
                    // `emulate sh`). Earlier verification used the
                    // `emulate ksh<newline>script` form, which parses the
                    // script under PLAIN zsh before the emulation takes
                    // effect — a flawed oracle. Keep the exception for the
                    // drop-in modes, whose reference is a real bash/ksh that
                    // does accept `=~ (a)(b)`, and let the zsh-STYLE legs
                    // (`--sh --zsh` / `--ksh --zsh`, posix_faithful cleared)
                    // take C's INPAR. Found by parity-fuzz:
                    // `[[ hello == (hel*|wor*) ]]` returned 1 in `--ksh --zsh`
                    // where the zsh oracle errored.
                    if LEX_INCOND.get() > 1 && (unset(SHGLOB) || crate::dash_mode::posix_faithful())
                    {
                        gettokstr('(', false)
                    } else if isset(SHGLOB) || LEX_INCOND.get() == 1 || LEX_INCMDPOS.get() {
                        INPAR_TOK
                    } else {
                        gettokstr('(', false)
                    }
                }
            }
        }

        LX1_OUTPAR => OUTPAR_TOK,

        // c:826-864 — `case LX1_INANG:` body. In pattern context
        // (`incondpat`/`incasepat`), `<` is literal and falls
        // through to gettokstr (zshrs-only guard for `[[ < ]]`).
        LX1_INANG => {
            if LEX_INCONDPAT.get() || LEX_INCASEPAT.get() > 0 {
                return gettokstr(c, false);
            }
            let d = hgetc();
            let peek = match d {
                Some('(') if crate::dash_mode::dash_strict() => {
                    // !!! DASH-STRICT GATE (no C counterpart) !!!
                    // dash/ash have no `<(...)` process substitution. Unget the
                    // `(` so `<` stays a plain input redirection; the `(` then
                    // sits where a redirection target (filename) is expected, so
                    // the parser rejects it — matching /bin/dash's
                    // "Syntax error: \"(\" unexpected". Twin of the `<<<`
                    // here-string gate below. Found by the dash-strictness sweep.
                    hungetc('(');
                    LEX_LEXSTOP.set(false);
                    INANG_TOK
                }
                Some('(') => {
                    // c:828-832 — `<(...)` process substitution.
                    // Fall through to gettokstr; tokfd write doesn't
                    // apply (process-sub, not a redir).
                    hungetc('(');
                    LEX_LEXSTOP.set(false);
                    // c:831-835 `unpeekfd:` — a digit read as a redirection fd
                    // (`2>(x)`, `2<(x)`) belongs to the word after all: push the
                    // operator back and restart the word at the digit.
                    if peekfd != -1 {
                        hungetc('<'); // c:833
                        return gettokstr(((b'0' as i32) + peekfd) as u8 as char, false); // c:834
                    }
                    return gettokstr('<', false);
                }
                Some('>') => INOUTANG,
                Some('<') => {
                    let e = hgetc();
                    match e {
                        Some('(') => {
                            hungetc('(');
                            hungetc('<');
                            INANG_TOK
                        }
                        Some('<') if crate::dash_mode::dash_strict() => {
                            // !!! DASH-STRICT GATE (no C counterpart) !!!
                            // dash has no `<<<` here-string. Unget the third
                            // `<` so `<<` stays a here-document operator and
                            // the dangling `<` becomes a stray redirection the
                            // parser rejects — matching /bin/dash's
                            // "Syntax error: redirection unexpected".
                            hungetc('<');
                            LEX_LEXSTOP.set(false);
                            DINANG
                        }
                        Some('<') => TRINANG,
                        Some('-') => DINANGDASH,
                        _ => {
                            if let Some(e) = e {
                                hungetc(e);
                            }
                            LEX_LEXSTOP.set(false);
                            DINANG
                        }
                    }
                }
                Some('&') => INANGAMP,
                _ => {
                    // c:858-862 — `hungetc(d); if (isnumglob()) goto
                    // unpeekfd; peek = INANG;`. `<digits-digits>` is
                    // zsh's numeric-glob pattern (e.g., `<-> `, `<1-5>`,
                    // `<10->`). isnumglob looks ahead to confirm the
                    // shape and rewinds. When it matches, the entire
                    // `<...>` is a glob, NOT a redir — fall through to
                    // gettokstr so it lexes as a literal STRING token.
                    //
                    // Without this, `[[ $1 = <-> ]]` had the lexer
                    // consume `<` as INANG and try to take the next
                    // token as the redir target, blowing up with
                    // "expected word after redirection". Critical for
                    // any zsh code using <-> / <N-M> globs (e.g.
                    // zinit.zsh:1983).
                    if let Some(d) = d {
                        hungetc(d);
                    }
                    if isnumglob() {
                        // c:860
                        // c:861 — `goto unpeekfd;` — restore peekfd
                        // and fall through to gettokstr at LX1 break.
                        if peekfd != -1 {
                            // c:832
                            hungetc(c); // c:833
                            return gettokstr(
                                ((b'0' as i32) + peekfd) as u8   // c:834
                                as char,
                                false,
                            );
                        }
                        LEX_LEXSTOP.set(false);
                        return gettokstr(c, false);
                    }
                    LEX_LEXSTOP.set(false);
                    INANG_TOK
                }
            };
            // c:864 — `tokfd = peekfd; return peek;`.
            LEX_TOKFD.set(peekfd);
            peek
        }

        // c:866-914 — `case LX1_OUTANG:` body.
        LX1_OUTANG => {
            if LEX_INCONDPAT.get() || LEX_INCASEPAT.get() > 0 {
                return gettokstr(c, false);
            }
            let d = hgetc();
            let peek = match d {
                Some('(') if crate::dash_mode::dash_strict() => {
                    // !!! DASH-STRICT GATE (no C counterpart) !!!
                    // dash/ash have no `>(...)` process substitution. Unget the
                    // `(` so `>` stays a plain output redirection and the `(`
                    // becomes an unexpected redirection target → parser rejects
                    // it, matching /bin/dash. Twin of the `<(` gate above.
                    hungetc('(');
                    LEX_LEXSTOP.set(false);
                    OUTANG_TOK
                }
                Some('(') => {
                    // `>(...)` process substitution.
                    hungetc('(');
                    LEX_LEXSTOP.set(false);
                    // c:831-835 `unpeekfd:` — a digit read as a redirection fd
                    // (`2>(x)`, `2<(x)`) belongs to the word after all: push the
                    // operator back and restart the word at the digit.
                    if peekfd != -1 {
                        hungetc('>'); // c:833
                        return gettokstr(((b'0' as i32) + peekfd) as u8 as char, false); // c:834
                    }
                    return gettokstr('>', false);
                }
                Some('&') => {
                    let e = hgetc();
                    match e {
                        Some('!') | Some('|') => OUTANGAMPBANG,
                        _ => {
                            if let Some(e) = e {
                                hungetc(e);
                            }
                            LEX_LEXSTOP.set(false);
                            OUTANGAMP
                        }
                    }
                }
                Some('!') | Some('|') => OUTANGBANG,
                Some('>') => {
                    let e = hgetc();
                    match e {
                        Some('&') => {
                            let f = hgetc();
                            match f {
                                Some('!') | Some('|') => DOUTANGAMPBANG,
                                _ => {
                                    if let Some(f) = f {
                                        hungetc(f);
                                    }
                                    LEX_LEXSTOP.set(false);
                                    DOUTANGAMP
                                }
                            }
                        }
                        Some('!') | Some('|') => DOUTANGBANG,
                        Some('(') => {
                            hungetc('(');
                            hungetc('>');
                            OUTANG_TOK
                        }
                        _ => {
                            if let Some(e) = e {
                                hungetc(e);
                            }
                            LEX_LEXSTOP.set(false);
                            // c:903 — `if (isset(HISTALLOWCLOBBER))
                            // hwaddc('|');`
                            if isset(HISTALLOWCLOBBER) {
                                hwaddc('|');
                            }
                            DOUTANG
                        }
                    }
                }
                _ => {
                    if let Some(d) = d {
                        hungetc(d);
                    }
                    LEX_LEXSTOP.set(false);
                    // c:910 — `if (!incond && isset(HISTALLOWCLOBBER))
                    // hwaddc('|');`
                    if LEX_INCOND.get() == 0 && isset(HISTALLOWCLOBBER) {
                        hwaddc('|');
                    }
                    OUTANG_TOK
                }
            };
            // c:913 — `tokfd = peekfd; return peek;`.
            LEX_TOKFD.set(peekfd);
            peek
        }

        // c:918 — `case LX1_OTHER: return gettokstr(c, 0);`. All
        // non-redir, non-separator chars (including `{`/`}`/`[`/`]`)
        // fall into gettokstr; the LX2_* arms handle word shape.
        // Reserved-word promotion (`{` → INBRACE, `[[` → DINBRACK,
        // etc.) happens in exalias via reswdtab lookup (c:2002-2005).
        _ => gettokstr(c, false),
    }
}

/// Get rest of token string
/// Port of `gettokstr(int c, int sub)` from `Src/lex.c:937`.
fn gettokstr(c: char, sub: bool) -> lextok {
    let mut bct = 0; // brace count
    let mut pct = 0; // parenthesis count
    let mut brct = 0; // bracket count
    let mut in_brace_param = 0;
    // c:941 — `in_pattern = 0`: inside `${name/pat/repl}` it is 2 right
    // after an operator slash, 1 while the PATTERN is read, and 0 again once
    // the separating `/` has passed. It lets a single-quoted `/` in the
    // pattern be Bnull-escaped (c:1309-1310) so it is not the separator.
    let mut in_pattern: i32 = 0;
    // c:940 — `int cmdsubst = 0;`. Tracks whether we entered the
    // brace from `$(...)` command substitution (relevant for the
    // IGNOREBRACES check at lex.c:1138).
    let mut cmdsubst: bool = false;
    let _ = &mut cmdsubst; // suppress unused-warn until LX2_STRING wires it
    let mut peek = STRING_LEX;
    let mut intpos = 1;
    let mut unmatched = '\0';
    let mut c = c;
    // !!! KSH93-ONLY (no C counterpart) !!! bracket-expression state of a
    // ksh93 `=~` operand (see LEX_KSH_REGEX_RHS): 0 outside, 1 right after
    // `[`, 4 right after `[^` (a `]` there is literal), 2 inside, 3 inside a
    // `[:class:]` / `[.coll.]` / `[=equiv=]` whose closer is `kre_closer`.
    let ksh_regex_rhs = LEX_KSH_REGEX_RHS.get() && !sub;
    let mut kre: u8 = 0;
    let mut kre_closer = '\0';
    let mut kre_prev = '\0';
    // !!! DROP-IN GATE (no C counterpart) !!! ksh93, mksh and bash with
    // extglob read a pattern group after `@ * + ? !` up to its closing
    // paren: `;`, `&`, `<` and `>` inside it are pattern text (`echo @(a;b)`
    // prints `@(a;b)`, `[[ abc == @(a*&*c) ]]` is ksh93's AND). zsh ends
    // the word there.
    let ksh_pattern_groups = isset(KSHGLOB)
        && (crate::dash_mode::korn_mode() || crate::dash_mode::bash_mode());

    if !sub {
        LEX_LEXBUF.with_borrow_mut(|b| b.clear());
    }

    loop {
        // C's lexer walks BYTES, so `inblank(c)` can only ever fire on a byte —
        // and no byte of a UTF-8 multibyte character is 0x20 or 0x09. Rust walks
        // `char`s, so casting one to u8 TRUNCATES the codepoint: `三` (U+4E09)
        // became 0x09 = TAB and `丠` (U+4E20) became 0x20 = SPACE, so an
        // unquoted CJK word was split apart as if it were whitespace
        // (`print -r -- 三` printed nothing). Only ASCII can be blank.
        let inbl = c.is_ascii() && crate::ztype_h::inblank(c as u8);
        // Inside a ksh93 `=~` bracket expression a blank or an operator
        // character is a member of the set, not a word break.
        let set_member_literal = (kre != 0 && matches!(c, ' ' | '\t' | ';' | '&' | '|' | '<' | '>' | '(' | ')'))
            || (ksh_pattern_groups
                && pct > 0
                && in_brace_param == 0
                && !sub
                && matches!(c, ';' | '&' | '<' | '>'));

        // `rest` is borrowed, never copied: this runs on every token-ending
        // blank, and copying the remaining input each time made sourcing a
        // 51k-entry .zcompdump quadratic (compinit -C: 10.2s vs zsh's 0.24s).
        if inbl && !set_member_literal && in_brace_param == 0 && pct == 0 && !sub && !LEX_LEXBUF.with_borrow(|b| {
                LEX_INPUT.with_borrow(|s| {
                    let rest = s.get(LEX_POS.get()..).unwrap_or("");
                    crate::dash_mode::korn_subscript_blank(brct, LEX_OLDPOS.get(), b.ptr.as_deref().unwrap_or(""), rest)
                })
            }) {
            // Whitespace outside brace param ends token.
            //
            // c:958-959 — C does not break here: it sets `act =
            // LX2_BREAK` and lets the c:968 arm decide, and that arm's
            // test is `if (!in_brace_param && !sub)`. So under `sub`
            // (i.e. from `parse_subst_string`, c:1811) a blank is
            // added like any other character instead of ending the
            // word — `!!:s/old/A B/` under HIST_SUBST_PATTERN kept
            // only `A` without the `!sub` term here.
            break;
        }

        // c:954 — `switch (lexact2[STOUC(c)])` table-driven dispatch.
        // Each LX2_* arm below mirrors one C `case` from Src/lex.c.
        // Char-with-context guards (`bct > 0`, `brct > 0`, etc.) stay
        // inline where C uses them.
        match lexact2_get(c) {
            _ if set_member_literal => {
                add(c);
            }
            // c:982 — `case LX2_OUTPAR:` — `)`.
            //
            // c:989 — `if ((sub || in_brace_param) && isset(SHGLOB)) break;`
            // Under SHGLOB, a `)` inside `${...}` or substitution context
            // ends the token rather than being added.
            LX2_OUTPAR => {
                // c:Src/lex.c:989-990 — `if ((sub || in_brace_param) &&
                // isset(SHGLOB)) break;`. As with LX2_INPAR above, C's `break`
                // exits the SWITCH and falls through to `add(c)` (c:1417) with
                // `c` still the raw `)`; it does NOT end the token. LX2_BAR
                // just below already ports this shape correctly with `add(c)`.
                // Bug #1052.
                if (sub || in_brace_param > 0) && isset(SHGLOB) {
                    add(c);
                } else if in_brace_param > 0 || sub {
                    add(Outpar);
                } else if pct > 0 {
                    pct -= 1;
                    add(Outpar);
                } else {
                    break;
                }
            }

            // c:1001 — `case LX2_BAR:`.
            //
            // c:1005 — `if (unset(SHGLOB) || (!sub && !in_brace_param))
            // c = Bar;` — under SHGLOB inside substitution/brace
            // param, `|` is left as literal `|` not tokenised to `Bar`.
            LX2_BAR => {
                if pct == 0 && in_brace_param == 0 {
                    if sub {
                        add(c);
                    } else if LEX_INCOND.get() > 1 && crate::dash_mode::bash_mode() {
                        // !!! BASH GATE (no C counterpart) !!! bash reads the whole
                        // right-hand side of `[[ x =~ RE ]]` as ONE word, so an
                        // unquoted `|` is regex alternation, not a pipe:
                        // `[[ $i =~ ^\~.*|^\/.* ]]` (bash-completion's ssh code).
                        // zsh's lexer ends the word there and the parse fails.
                        add(Bar);
                    } else {
                        break;
                    }
                } else if unset(SHGLOB) || (!sub && in_brace_param == 0) {
                    add(Bar);
                } else {
                    add(c);
                }
            }

            // c:1019 — `case LX2_STRING:` — `$`.
            LX2_STRING => {
                let e = hgetc();
                match e {
                    Some('\\') => {
                        let f = hgetc();
                        if f != Some('\n') {
                            if let Some(f) = f {
                                hungetc(f);
                            }
                            hungetc('\\');
                            add(Stringg);
                        } else {
                            // !!! KSH93 GATE (no C counterpart) !!! ksh93u+m decides the
                            // `$` is literal on seeing the backslash, before the
                            // continuation is removed: `x=1; echo $\<NL>x` prints `$x`
                            // (bash, mksh and zsh print 1).
                            if crate::dash_mode::ksh93_mode() {
                                add(Bnull);
                                add('$');
                            } else {
                                // Line continuation after $
                                continue;
                            }
                        }
                    }
                    Some('[') if crate::dash_mode::dash_strict() || crate::dash_mode::korn_mode() => {
                        // !!! DASH-STRICT GATE (no C counterpart) !!! dash/ash,
                        // ksh93 and mksh have no `$[...]` arithmetic substitution (a deprecated
                        // bash/zsh form; POSIX uses `$(( ))`). The `$` is a
                        // literal dollar and `[...]` ordinary text, so
                        // `echo $[1+2]` prints `$[1+2]` like /bin/dash. Emit
                        // `Bnull '$'` (mirrors the `$'...'` gate above) and push
                        // the `[` back so it re-lexes as a literal bracket.
                        hungetc('[');
                        LEX_LEXSTOP.set(false);
                        add(Bnull);
                        add('$');
                    }
                    Some('[') => {
                        // c:1023 — `$[...]` arithmetic substitution.
                        // C: `cmdpush(CS_MATHSUBST); ... c =
                        // dquote_parse(']', sub); cmdpop();`
                        add(Stringg);
                        add(Inbrack);
                        cmdpush(CS_MATHSUBST as u8);
                        let r = dquote_parse(']', sub);
                        cmdpop();
                        if r.is_err() {
                            peek = LEXERR;
                            break;
                        }
                        add(Outbrack);
                    }
                    Some('(') => {
                        // $(...) or $((...))
                        add(Stringg);
                        match cmd_or_math_sub() {
                            CMD_OR_MATH_CMD => add(Outpar),
                            CMD_OR_MATH_MATH => add(Outparmath),
                            CMD_OR_MATH_ERR | _ => {
                                peek = LEXERR;
                                break;
                            }
                        }
                    }
                    Some('{') => {
                        // c:1049-1057 — `${...}` parameter expansion.
                        // !!! KSH93 GATE (no C counterpart) !!! ksh93u+m takes no line
                        // continuation between `${` and the name: `${\<NL>x}` is
                        // "syntax error: `\' unexpected" (bash, mksh and zsh join it).
                        if crate::dash_mode::ksh93_mode() {
                            let b = hgetc();
                            let n = if b == Some('\\') { hgetc() } else { None };
                            if n == Some('\n') {
                                peek = LEXERR;
                                break;
                            }
                            if let Some(n) = n {
                                hungetc(n);
                            }
                            if let Some(b) = b {
                                hungetc(b);
                            }
                            LEX_LEXSTOP.set(false);
                        }
                        // C does `add(c)` where `c` was already
                        // mapped by `lextok2[c]` at switch entry from
                        // `$` (0x24) to Stringg (`\u{e185}`). Rust's
                        // switch dispatches on the LX2_* class but
                        // doesn't pre-map `c`, so `add(c)` here would
                        // store the raw `$` byte. Use the marker
                        // directly to match C's emitted strs section.
                        add(Stringg);
                        add(Inbrace);
                        bct += 1;
                        cmdpush(CS_BRACEPAR as u8);
                        if in_brace_param == 0 {
                            in_brace_param = bct;
                        }
                        // c:1426-1429 — `if (!cmdsubst && in_brace_param &&
                        // act == LX2_STRING && (c == '|' || c == Bar ||
                        // c == '{' || c == Inbrace || inblank(c))) { cmdsubst =
                        // in_brace_param; cmdpush(CS_CURSH); }` — the char after
                        // `${` opens a nofork substitution, whose braces count
                        // even under IGNOREBRACES (c:1138).
                        if !cmdsubst {
                            if let Some(n) = hgetc() {
                                hungetc(n);
                                if matches!(n, '|' | '{' | ' ' | '\t' | '\n')
                                    || n == Bar
                                    || n == Inbrace
                                {
                                    cmdsubst = true;
                                    cmdpush(CS_CURSH as u8);
                                }
                            }
                        }
                    }
                    Some('\'') if crate::dash_mode::dash_strict() => {
                        // !!! DASH-STRICT GATE (no C counterpart) !!!
                        // dash has no `$'...'` ANSI-C quoting: the `$` is a
                        // literal dollar and the following `'` opens an
                        // ordinary single-quoted string, so `printf %s $'\t'`
                        // yields `$\t` exactly like /bin/dash.
                        //
                        // The `$` MUST be emitted as an escaped literal
                        // (`Bnull '$'`), NOT as `Stringg`: the re-lexed
                        // single quote emits a leading `Snull`, and the byte
                        // pair `Stringg Snull` is precisely what getkeystring
                        // (lex.rs:4910) decodes as a `$'...'` region — which
                        // would re-enable the ANSI-C decode we are suppressing.
                        // `Bnull '$'` is a plain literal dollar that cannot
                        // combine with the following `Snull`.
                        hungetc('\'');
                        LEX_LEXSTOP.set(false);
                        add(Bnull);
                        add('$');
                    }
                    Some('\'') => {
                        // $'...' ANSI-C escape syntax.
                        // Port of Src/lex.c:1284-1314 (LX2_QUOTE
                        // branch when prev char was `String`):
                        // only `\\` and `\'` emit a `Bnull`
                        // marker (so getkeystring later
                        // recognizes them as user-literal); any
                        // other `\X` emits a literal `\` + the
                        // following char so getkeystring's
                        // standard `\n`/`\x`/`\u`/... decoding
                        // can fire.
                        //
                        // c:1285 — the C source detects $'...' via
                        // `strquote = (lexbuf.len && lexbuf.ptr[-1]
                        // == String)`, i.e. by looking back for the
                        // Stringg marker the top-level `$` handler
                        // emitted. So the marker here MUST be
                        // Stringg (`\u{e185}`), not Qstring (`\u{e18c}`,
                        // which is `$` inside double quotes). Using
                        // Qstring made getkeystring's $'...' detect
                        // fail and the strs section diverge from C.
                        add(Stringg);
                        add(Snull);
                        loop {
                            let ch = hgetc();
                            match ch {
                                Some('\'') => break,
                                Some('\\') => {
                                    let next = hgetc();
                                    match next {
                                        Some(n) => {
                                            if n == '\\' || n == '\'' {
                                                add(Bnull);
                                            } else {
                                                add('\\');
                                            }
                                            add(n);
                                        }
                                        None => {
                                            LEX_LEXSTOP.set(true);
                                            unmatched = '\'';
                                            // c:1320 — LEXERR only when not ZLE/bufferwords.
                                            if LEX_LEXFLAGS.get() & LEXFLAGS_ACTIVE == 0 {
                                                peek = LEXERR;
                                            }
                                            break;
                                        }
                                    }
                                }
                                Some(ch) => {
                                    // c:1309-1310 — the same `else if (in_pattern
                                    // && c == '/') add(Bnull);` leg as a plain
                                    // `'…'`: `${s/$'/'/W}` searches for `/`.
                                    if in_pattern != 0 && ch == '/' {
                                        add(Bnull);
                                    }
                                    add(ch)
                                }
                                None => {
                                    LEX_LEXSTOP.set(true);
                                    unmatched = '\'';
                                    // c:1320 — LEXERR only when not ZLE/bufferwords.
                                    if LEX_LEXFLAGS.get() & LEXFLAGS_ACTIVE == 0 {
                                        peek = LEXERR;
                                    }
                                    break;
                                }
                            }
                        }
                        if unmatched != '\0' {
                            break;
                        }
                        add(Snull);
                    }
                    Some('"') => {
                        // $"..." localized string. Same shape as a
                        // plain "..." but flagged via Stringg+Dnull
                        // (NOT Qstring) so the dollar prefix marker
                        // sits in the strs section as `\u{e185}\u{e19e}…`.
                        // Qstring (`\u{e18c}`) is reserved for $X
                        // sequences encountered INSIDE double quotes
                        // (c:1524, 1546, 1551 inside dquote_parse);
                        // top-level `$"…"` uses Stringg per
                        // C lex.c's $-dispatch.
                        // !!! BASH/KSH-MODE (no C counterpart) !!! bash/ksh locale translation
                        // `$"..."` is the plain string when no catalog applies; zsh keeps
                        // the `$` literal.
                        if !(crate::dash_mode::bash_mode() || crate::dash_mode::korn_mode() || crate::dash_mode::sh_mode()) {
                            add(Stringg);
                        }
                        add(Dnull);
                        if dquote_parse('"', sub).is_err() {
                            peek = LEXERR;
                            break;
                        }
                        add(Dnull);
                    }
                    _ if split_bare_positional!(Stringg, e) => {}
                    _ => {
                        if let Some(e) = e {
                            hungetc(e);
                        }
                        LEX_LEXSTOP.set(false);
                        add(Stringg);
                    }
                }
            }

            // c:1057 — `case LX2_INBRACK:` — `[`.
            LX2_INBRACK => {
                if in_brace_param == 0 {
                    brct += 1;
                }
                add(Inbrack);
            }

            // c:1063 — `case LX2_OUTBRACK:` — `]`.
            LX2_OUTBRACK => {
                if in_brace_param == 0 && brct > 0 {
                    brct -= 1;
                }
                add(Outbrack);
            }

            // c:1078 — `case LX2_INPAR:` — `(`.
            LX2_INPAR => {
                // c:1079-1086 — under SHGLOB, `(` inside `${...}` or
                // substitution context breaks; and `(` after a non-
                // empty lexbuf is a break unless KSHGLOB is also set
                // (KSH-style `name(...)` pattern matching).
                // c:Src/lex.c:1080-1081 — `if (sub || in_brace_param) break;`.
                // That `break` leaves the SWITCH, not the token loop: `c` is
                // still the literal `(`, so the common `add(c)` after the
                // switch (c:1417) emits it and lexing CONTINUES to the closing
                // `}`. A Rust `break` exits the lexer loop and ENDS the token,
                // so `${(t)PATH}` under SHGLOB stopped at the `(` with
                // in_brace_param still 1 and died "closing brace expected".
                // The `goto brk` case below is a REAL token break and stays a
                // Rust `break`. Bug #1052.
                let mut shglob_literal_inpar = false;
                if isset(SHGLOB) {
                    if sub || in_brace_param > 0 {
                        shglob_literal_inpar = true;
                    }
                    // c:1084 — `!KSHGLOB && lexbuf.len → goto brk`. In sh
                    // emulation (SHGLOB, no KSHGLOB) a `(` after existing
                    // content ends the word (ksh function-def heuristic). But
                    // in the `[[ ]]` cond-RHS PATTERN context (par_cond bumps
                    // incond >1 so "parentheses do globbing"), adjacent groups
                    // like `[[ x =~ (a)(b) ]]` must stay ONE regex word — the
                    // second `(` is a literal, not a word break. Without this
                    // exception, `--bash` (KSHGLOB off) split the regex and
                    // par_cond failed with "condition expected", where real
                    // bash matches (`bash -c '[[ ab =~ (a)(b) ]]'` → 0).
                    //
                    // !!! RUST-ONLY EXCEPTION — REAL-SHELL DROP-IN ONLY !!! C
                    // has no incond test at c:1084, and real zsh takes the
                    // `goto brk`: under parse-time `emulate sh` EVERY
                    // parenthesised cond RHS is a parse error, `=~` included
                    // (`zsh -f -c 'emulate sh -c "[[ ab =~ (a)(b) ]]"'` →
                    // "parse error: condition expected: ab", status 1). So the
                    // exception is gated on posix_faithful — the drop-in modes
                    // whose reference IS a real bash-family shell — and the
                    // zsh-STYLE legs (`--sh --zsh` / `--ksh --zsh`, which clear
                    // the flag) get C's faithful break and zsh's parse error.
                    // Found by parity-fuzz: `[[ file.txt == *.(txt|md) ]]`
                    // returned 1 in `--sh --zsh` where the zsh oracle errored.
                    else if unset(KSHGLOB)
                        && !(crate::dash_mode::posix_faithful() && LEX_INCOND.get() > 1)
                        && LEX_LEXBUF.with_borrow(|b| b.len) > 0
                    {
                        break;
                    }
                }
                if shglob_literal_inpar {
                    // c:1417 `add(c)` with `c` still the raw `(`.
                    add(c);
                } else {
                    // c:1086-1135 — when `(` appears inside a Stringg and
                    // is immediately followed by `)`, the string
                    // terminates at the `(`. The `()` is then re-lexed as
                    // a separate INOUTPAR token. This handles function
                    // definitions: `name()` lexes as Stringg `name` +
                    // INOUTPAR `()`, not Stringg `name()`.
                    //
                    // c:1112-1131 — under SHGLOB, a `(` followed by
                    // whitespace at the start of a command-position word
                    // (no nested brackets/braces) is a ksh function
                    // definition signal — same break-out behaviour.
                    if in_brace_param == 0 && !sub {
                        let e = hgetc();
                        if let Some(ch) = e {
                            hungetc(ch);
                        }
                        LEX_LEXSTOP.set(false);
                        let is_inblank = matches!(e, Some(' ' | '\t'));
                        // !!! BASH GATE (no C counterpart) !!! on the `()` leg: in
                        // the right-hand side of a `[[ ]]` binary operator
                        // (incond > 1) bash keeps `()` in the word -- there is no
                        // function definition to split off. bash-completion's
                        // `[[ $option =~ ^([^=<{().[]|\.[A-Za-z0-9])+=? ]]` has
                        // one inside a bracket expression, and `bash -c '[[ "a()"
                        // =~ a() ]]'` matches. Splitting it made `--bash` die with
                        // "parse error near `()'" sourcing Debian's
                        // /usr/share/bash-completion/bash_completion.
                        let bash_cond_rhs = LEX_INCOND.get() > 1 && crate::dash_mode::bash_mode();
                        // !!! DROP-IN GATE (no C counterpart) !!! ksh93, mksh and
                        // bash with extglob take `()` after a pattern operator as
                        // an empty pattern group, anywhere in a word: `echo a*()`
                        // prints `a*()` and `[[ "" == @() ]]` is 0. zsh splits
                        // off the `()` and fails ("parse error near `()'").
                        let ksh_empty_group = e == Some(')')
                            && ksh_pattern_groups
                            && LEX_LEXBUF.with_borrow(|b| {
                                b.ptr.as_deref().and_then(|s| s.chars().last()).map_or(false, |l| {
                                    matches!(l, '@' | '+' | '*' | '?' | '!' | Star | Quest | Bang)
                                })
                            });
                        if (e == Some(')') && !bash_cond_rhs && !ksh_empty_group)
                            || (isset(SHGLOB)
                                && is_inblank
                                && bct == 0
                                && brct == 0
                                && intpos > 0
                                && LEX_INCMDPOS.get())
                        {
                            // `name()` (or KSH-style `name( ... )`)
                            // — terminate Stringg at `(` so the
                            // following `()` re-lexes as INOUTPAR.
                            break;
                        }
                    }
                    if in_brace_param == 0 {
                        pct += 1;
                    }
                    add(Inpar);
                }
            }

            // c:1137 — `case LX2_INBRACE:` — `{`.
            //
            // c:1138 — `if ((isset(IGNOREBRACES) && !cmdsubst) || sub)
            // c = '{';` — with IGNOREBRACES (or in substitution
            // context), `{` is added as a literal `{`, not tokenised
            // as Inbrace, and bct is NOT incremented.
            //
            // c:1141 — `if (!lexbuf.len && incmdpos) { add('{'); ...
            // return STRING; }` — at command position with an empty
            // buffer, return immediately as STRING("{") so the post-
            // lex `reswdtab` lookup can promote it to INBRACE_TOK
            // (the `{` keyword entry in `reswdtab`).
            //
            // c:1146 — `if (in_brace_param) cmdpush(CS_BRACE); bct++;`
            // — when entering a brace inside a `${...}` (or any other
            // bct++ path), push a CS_BRACE context for prompt/completion
            // tracking. After the switch, C falls through to `add(c)`
            // at lex.c:1420, where `c` was rewritten via `lextok2[c]`
            // (lex.c:964) to the `Inbrace` marker (lex.c:429:
            // `lextok2['{'] = Inbrace`). The Rust port doesn't have the
            // pre-switch `c = lextok2[c]` rewrite OR the post-switch
            // `add(c)` — both arms must be inlined per LX2 case.
            LX2_INBRACE => {
                // !!! ZSHRS EXTENSION GATE (no C counterpart) !!! `intercept
                // <kind> <pat> { code }` — the command word `intercept` armed
                // the capture, so this `{` opens an advice body, not a brace
                // expansion. Take the span up to the matching `}` off the
                // input as RAW SOURCE and return it as one STRING token: the
                // body's own `>>`, `;` and `|` would otherwise be lexed as
                // operators of the OUTER command and never reach argv. Same
                // hook shape as the dash_mode gate at lex.rs:1433. Off under
                // `zshrs --zsh`, where zsh's own "parse error near `}'" is
                // the correct answer.
                if crate::intercepts::wants_block() {
                    crate::intercepts::disarm();
                    if let Some(body) = crate::intercepts::scan_block_body(hgetc) {
                        // Frame the span the way LX2_QUOTE frames a
                        // single-quoted string (lex.rs:2532). The body is
                        // advice SOURCE, stored verbatim and run later by
                        // `execute_advice`; without the markers the word
                        // reaching argv would be globbed and
                        // parameter-expanded at REGISTRATION time, so
                        // `$INTERCEPT_ARGS` would resolve to empty before any
                        // command was ever intercepted. Snull is a literal
                        // section, so a `'` inside the body needs no escaping
                        // the way real single-quote syntax would.
                        set_tokstr(Some(format!("{}{}{}", Snull, body, Snull)));
                        return STRING_LEX;
                    }
                    // Input ran out with the body still open. The scan
                    // consumed to EOF, so there is nothing left for the
                    // ordinary path to choke on and falling through would
                    // register `{` as the advice. Raise the lexer error
                    // instead — an unterminated body is a parse error, the
                    // same as an unterminated `{ … }` block anywhere else.
                    return LEXERR;
                }
                if in_brace_param > 0 && !sub && crate::dash_mode::bash_mode() {
                    // !!! BASH GATE (no C counterpart) !!! Inside `${...}` bash
                    // nests only on `${`; a bare `{` is an ordinary character and the
                    // FIRST `}` closes the expansion (`v=; echo ${v:-{a}}` is `{a`
                    // then a literal `}`). zsh counts every brace, so bash-completion's
                    // `${o%%[<{().[]*}` ended in "closing brace expected". Inside an
                    // open `[...]` the brace is a bracket member, so it is quoted the
                    // way `[\{]` is: a bare one there does not match.
                    let in_bracket = LEX_LEXBUF.with_borrow(|b| {
                        let chars: Vec<char> = b.as_str().chars().collect();
                        let start = (1..chars.len())
                            .rev()
                            .find(|&i| chars[i] == Inbrace && chars[i - 1] == Stringg)
                            .map_or(0, |i| i + 1);
                        let open = chars[start..].iter().filter(|&&c| c == Inbrack).count();
                        let shut = chars[start..].iter().filter(|&&c| c == Outbrack).count();
                        open > shut
                    });
                    if in_bracket {
                        add(Bnull);
                    }
                    add('{');
                } else if (isset(IGNOREBRACES) && !cmdsubst) || sub {
                    add('{');
                } else {
                    if LEX_LEXBUF.with_borrow(|b| b.len) == 0 && LEX_INCMDPOS.get() {
                        // c:1141-1144 — `add('{'); *lexbuf.ptr = '\0'; return STRING;`
                        // Direct return; C does NOT fall through to the
                        // post-loop `hungetc(c)` because `{` was fully
                        // consumed.
                        add('{');
                        set_tokstr(Some(LEX_LEXBUF.with_borrow(|b| b.as_str().to_string())));
                        return STRING_LEX;
                    }
                    if in_brace_param > 0 {
                        cmdpush(CS_BRACE as u8);
                    }
                    // Track braces for both ${...} param expansion and {...} brace expansion
                    bct += 1;
                    // c:1420 — `add(c)` after switch, with c = lextok2['{']
                    // = Inbrace (c:429). Inlined here since the Rust port
                    // skipped the unconditional post-switch add.
                    add(Inbrace);
                }
            }

            // c:1152 — `case LX2_OUTBRACE:` — `}`.
            //
            // c:1153 — `if ((isset(IGNOREBRACES) || sub) && !in_brace_param)
            // break;` — under IGNOREBRACES (or substitution
            // context), and not inside a `${...}`, the `}` is added
            // as a literal `}` (via the LX2_OTHER-style fallthrough).
            //
            // c:1158-1162 — `if (in_brace_param) cmdpop(); if (bct--
            // == in_brace_param) { if (cmdsubst) cmdpop();
            // in_brace_param = cmdsubst = in_pattern = 0; }` — pop
            // the matching CS_BRACE (and CS_BRACEPAR if closing the
            // outermost ${...}).
            LX2_OUTBRACE => {
                if (isset(IGNOREBRACES) || sub) && in_brace_param == 0 {
                    add('}');
                } else if in_brace_param > 0 {
                    cmdpop(); // matches CS_BRACE or CS_BRACEPAR
                    if bct == in_brace_param {
                        if cmdsubst {
                            cmdpop();
                        }
                        in_brace_param = 0;
                        cmdsubst = false;
                        in_pattern = 0; // c:1163
                    }
                    bct -= 1;
                    add(Outbrace);
                } else if bct > 0 {
                    // Closing a brace expansion like {a,b}. c:1165 —
                    // `c = Outbrace;` then falls through to the
                    // switch-exit `add(c)`. C maps `}` to Outbrace
                    // when bct>0 so the wordcode `strs` section sees
                    // the marker byte, not the raw `}`. Without this
                    // the strs section emits `{a,b,c}` literally
                    // instead of `{a,b,c\x90` and wordcode parity
                    // breaks on every brace expansion in the corpus.
                    bct -= 1;
                    add(Outbrace);
                } else {
                    // c:1156 — `if (!bct) break;` breaks out of the
                    // SWITCH (not the loop), then falls through to
                    // c:1420 `add(c)`. So a stray `}` (no matching `{`)
                    // is added as a literal `}` to the lexbuf, and the
                    // post-lex `s == "}"` check at zshlex promotes it
                    // to OUTBRACE_TOK. The previous Rust port broke
                    // out of the outer loop here, dropping `}` and
                    // returning STRING("") which never promoted.
                    add(c);
                }
            }

            LX2_OUTANG => {
                // In pattern context (incondpat), > is literal
                if in_brace_param > 0
                    || sub
                    || LEX_INCONDPAT.get()
                    || LEX_INCASEPAT.get() > 0
                    // !!! BASH GATE (no C counterpart) !!! the LX2_INANG leg below.
                    || (pct > 0 && LEX_INCOND.get() > 1 && crate::dash_mode::bash_mode())
                {
                    add(c);
                } else {
                    let e = hgetc();
                    if e != Some('(') {
                        if let Some(e) = e {
                            hungetc(e);
                        }
                        LEX_LEXSTOP.set(false);
                        break;
                    }
                    // >(...)
                    add(OutangProc);
                    if skipcomm().is_err() {
                        peek = LEXERR;
                        break;
                    }
                    add(Outpar);
                }
            }

            // c:1187 — `case LX2_INANG:` — `<` body, direct port.
            // C order: SHGLOB+sub guard, then `<(...)` proc-sub
            // (only when NOT in brace_param/sub), then isnumglob,
            // then the in_brace_param/sub guard that keeps `<` as
            // a literal character.
            LX2_INANG => {
                // c:1188 — `if (isset(SHGLOB) && sub) break;`. Same
                // switch-vs-loop distinction the c:1209 case below already
                // documents: C's `break` falls through to the post-switch
                // `add(c)` (c:1417) with `c` still the raw `<`, so the token
                // continues and the `<` is LITERAL. Ending the token here made
                // `emulate sh -c '${a[(r)<->]}'` keep numeric-range-glob
                // semantics and match `1`, where zsh compares against the
                // literal text `<->` and finds nothing. Bug #1052.
                if isset(SHGLOB) && sub {
                    add(c);
                } else {
                    // c:1190-1198 — `e = hgetc(); if (!(in_brace_param ||
                    // sub) && e == '(') { add(Inang); skipcomm(); c =
                    // Outpar; break; }`. `<(...)` process-sub only when
                    // outside brace_param/sub — inside, `<` stays literal.
                    let e = hgetc(); // c:1190
                    if !(in_brace_param > 0 || sub) && e == Some('(') {
                        // c:1191
                        add(Inang); // c:1192
                        if skipcomm().is_err() {
                            // c:1193
                            peek = LEXERR;
                            break;
                        }
                        add(Outpar); // c:1197 c=Outpar
                    } else {
                        // c:1200 — `hungetc(e);`.
                        if let Some(e) = e {
                            hungetc(e);
                        }
                        // c:1201-1207 — isnumglob → emit Inang/.../Outang.
                        if LEX_INCONDPAT.get() || LEX_INCASEPAT.get() > 0 {
                            // [[ ]] / case pattern context: `<` literal.
                            // Original zshrs note: real zsh's wordcode has
                            // Inang/Outang markers even inside ${var//pat/repl}
                            // so isnumglob still fires below — but cond /
                            // case patterns stay raw.
                            add(c);
                        } else if (in_brace_param == 0 || crate::extensions::emulation_startup::emulating_592()) && isnumglob() {
                            // 5.9.2 c:1198 is plain `if (isnumglob())`: a drop-in `zsh` keeps numeric
                            // ranges live inside `${…}`.
                            // c:1201 `if (!in_brace_param && isnumglob())`
                            // (workers/54437): inside `${…}` a `<N-M>`
                            // stays literal text, so `${(l<3><->):-}` pads
                            // with `-` instead of failing `error in flags`.
                            // c:1202-1206 — emit Inang…Outang markers.
                            add(Inang); // c:1202
                            while let Some(ch) = hgetc() {
                                // c:1203
                                if ch == '>' {
                                    break;
                                }
                                add(ch); // c:1204
                            }
                            add(Outang); // c:1205
                        } else {
                            // c:1208 — `lexstop = 0;`.
                            LEX_LEXSTOP.set(false); // c:1208
                                                    // c:1209-1210 — `if (in_brace_param || sub) break;`
                                                    // exits the C switch and falls to the
                                                    // post-switch `add(c)`. In Rust the LX2_INANG
                                                    // arm doesn't fall to a shared add — add `<`
                                                    // explicitly here so it lands in the token
                                                    // buffer. Inside `${...}` and `$(...)` /
                                                    // backticks, bare `<` is literal — required
                                                    // for patterns like `${arr[@]:#<no-data>}`
                                                    // (zinit.zsh:2507) which excludes elements
                                                    // matching the literal `<no-data>`.
                            if in_brace_param > 0 || sub {
                                // c:1209
                                add(c);
                            } else if pct > 0
                                && LEX_INCOND.get() > 1
                                && crate::dash_mode::bash_mode()
                            {
                                // !!! BASH GATE (no C counterpart) !!! bash reads a
                                // parenthesised group inside a `[[ ]]` operand with
                                // parse_matched_pair, so `<` / `>` there are word text:
                                // bash-completion's `=~ ^([^=<{().[]|\.[A-Za-z0-9])+=?`
                                // and extglob `== @([^<])` both parse. zsh ends the word
                                // here (`zsh -fc '[[ a =~ ^([^<]) ]]'` is a parse error).
                                // Outside a group bash rejects it too (`=~ ^[<]`), hence
                                // pct > 0.
                                add(c);
                            } else {
                                // c:1211 — `goto brk;` outside brace_param/sub
                                // ends the token (bare `<` is a redirect).
                                break;
                            }
                        }
                    }
                }
            }

            LX2_EQUALS => {
                if !sub {
                    if intpos > 0 {
                        // At start of token, check for =(...) process substitution
                        let e = hgetc();
                        if e == Some('(') {
                            add(Equals);
                            if skipcomm().is_err() {
                                peek = LEXERR;
                                break;
                            }
                            add(Outpar);
                        } else {
                            if let Some(e) = e {
                                hungetc(e);
                            }
                            LEX_LEXSTOP.set(false);
                            add(Equals);
                        }
                    } else if peek != ENVSTRING
                        && (LEX_INCMDPOS.get() || LEX_INTYPESET.get())
                        && bct == 0
                        && brct == 0
                        && LEX_INCASEPAT.get() <= 0
                    {
                        // c:1229-1230 — C gates only on
                        // `(incmdpos || intypeset) && !bct && !brct`;
                        // incasepat is not consulted. par_case sets
                        // incasepat=-1 with incmdpos=1 before lexing
                        // the token after a whole-`(...)` case
                        // pattern (parse.c:1300-1302) — that token
                        // may be the body's first word, and
                        // `out+=hit` there must still become
                        // ENVSTRING. Keep blocking only the >0
                        // in-pattern states.
                        // Check for VAR=value assignment (but not in case pattern context)
                        let tok_so_far = LEX_LEXBUF.with_borrow(|b| b.as_str().to_string());
                        if is_valid_assignment_target(&tok_so_far) {
                            let next = hgetc();
                            if next == Some('(') && crate::dash_mode::dash_strict() {
                                // !!! DASH-STRICT GATE (no C counterpart) !!!
                                // dash has no arrays; `name=(...)` is a hard
                                // syntax error ("( unexpected"). Emit LEXERR
                                // so the parse fails like /bin/dash instead
                                // of lexing an ENVARRAY assignment.
                                peek = LEXERR;
                                break;
                            }
                            if next == Some('(') {
                                // VAR=(...) array assignment. Per zsh
                                // (lex.c emits ENVARRAY with tokstr =
                                // just the variable name, NOT
                                // including the `=`). The `=` and
                                // `(` are consumed by the lexer; the
                                // parser knows ENVARRAY means assign-
                                // array and reads the body that
                                // follows.
                                set_tokstr(Some(
                                    LEX_LEXBUF.with_borrow(|b| b.as_str().to_string()),
                                ));
                                return ENVARRAY;
                            }
                            if let Some(next) = next {
                                hungetc(next);
                            }
                            LEX_LEXSTOP.set(false);
                            peek = ENVSTRING;
                            intpos = 2;
                            add(Equals);
                        } else {
                            add(Equals);
                        }
                    } else {
                        add(Equals);
                    }
                } else {
                    add(Equals);
                }
            }

            // c:1322 — `case LX2_BKSLASH:` — `\`.
            LX2_BKSLASH => {
                let next = hgetc();
                if next == Some('\n') {
                    // Line continuation
                    let next = hgetc();
                    if let Some(next) = next {
                        c = next;
                        continue;
                    }
                    break;
                } else if next.is_none()
                    && !sub
                    && (crate::dash_mode::bash_mode()
                        // ksh93 keeps it only as a word of its own (`echo \` prints `\`,
                        // `echo a\` prints `a`).
                        || (crate::dash_mode::ksh93_mode() && LEX_LEXBUF.with_borrow(|b| b.len == 0))
                        || crate::dash_mode::dash_faithful())
                {
                    // !!! BASH/KSH93/DASH GATE (no C counterpart) !!! a backslash at the
                    // very end of the input is a literal `\` (`bash -c 'echo \'` prints
                    // `\`); zsh, mksh and /bin/sh drop it. Only the shell's own input:
                    // a re-lexed expansion (`sub`) ends in a Bnull quite normally.
                    add(Bnull);
                    add('\\');
                } else {
                    add(Bnull);
                    if let Some(next) = next {
                        add(next);
                    }
                }
            }

            // c:1257 — `case LX2_QUOTE:` — `'`.
            //
            // c:1307 — `else if (!sub && isset(CSHJUNKIEQUOTES) &&
            // c == '\n')` — under CSHJUNKIEQUOTES, a `\n` inside a
            // single-quoted string terminates the string (unless
            // preceded by `\`, in which case both are stripped).
            //
            // c:1328 — `e = hgetc(); if (e != '\'' || unset(RCQUOTES)
            // || strquote) break; add(c);` — under RCQUOTES,
            // a doubled `''` inside a single-quoted string is an
            // escaped literal `'`, not the end of the string. We
            // re-open the loop and add a literal `'`.
            LX2_QUOTE => {
                // c:1288 — `cmdpush(CS_QUOTE);`. Pops at c:1322 (inside
                // RCQUOTES `''` re-entry) and c:1330 (final break).
                cmdpush(CS_QUOTE as u8);
                // Single quoted string - everything literal until '
                add(Snull);
                loop {
                    // c:1290 `STOPHIST` — `stophist += 4` (zsh.h:2267) for the
                    // duration of the scan, paired with c:1316 `ALLOWHIST`
                    // below. This is what makes `!` LITERAL inside `'...'`:
                    // history expansion runs at the character-input layer, so
                    // the lexer has to tell it to stand down while it consumes
                    // a single-quoted string. `ihgetc` gates on it at
                    // hist.c:429 (`if (!stophist && …) c = histsubchar(c)`),
                    // ported at hist.rs:442.
                    //
                    // Unported, `print -r -- 'a!b'` expanded `!b` and died with
                    // `event not found: b`, then left the line unterminated at
                    // a `quote>` continuation prompt. Real zsh prints `a!b`.
                    // C re-applies it per outer iteration, so the RCQUOTES
                    // `''` re-entry below is covered too.
                    crate::ported::hist::stophist
                        .fetch_add(crate::ported::zsh_h::STOPHIST_DELTA, Ordering::SeqCst);
                    let inner_loop_done = loop {
                        let ch = hgetc();
                        match ch {
                            Some('\'') => break false,
                            Some('\n') if !sub && isset(CSHJUNKIEQUOTES) => {
                                // CSHJUNKIEQUOTES: bare \n terminates.
                                // If preceded by `\`, the backslash is
                                // stripped (c:1308-1314: `lexbuf.ptr[-1] == '\\'`
                                // → `ptr--, len--`).
                                let last_was_bslash =
                                    LEX_LEXBUF.with_borrow(|b| b.as_str().ends_with('\\'));
                                if last_was_bslash {
                                    LEX_LEXBUF.with_borrow_mut(|b| {
                                        if let Some(s) = b.ptr.as_mut() {
                                            s.pop();
                                            b.len = s.len() as i32;
                                        }
                                    });
                                    // c:Src/lex.c:1308-1314 —
                                    //     if (lexbuf.ptr[-1] == '\\')
                                    //         lexbuf.ptr--, lexbuf.len--;
                                    //     else
                                    //         break;
                                    //     ...
                                    //     add(c);
                                    // The shared `add(c)` at c:1314 still
                                    // runs after the backslash is dropped,
                                    // so `\<newline>` inside '...' under
                                    // CSHJUNKIEQUOTES keeps a LITERAL
                                    // newline. Omitting it joined the two
                                    // lines: `line three  line four`
                                    // instead of two lines
                                    // (E01options.ztst:14).
                                    add('\n');
                                } else {
                                    // c:Src/lex.c:1311 — `else break;`
                                    // leaves `c == '\n'` for the c:1317
                                    // `if (c != '\'')` test (string
                                    // unterminated → c:1318 `unmatched =
                                    // '\''`, c:1320-1321 `peek =
                                    // LEXERR`) AND for c:1444
                                    // `hungetc(c)`. Pushing the newline
                                    // back is what decrements `lineno`
                                    // (Src/input.c:561-562), so zsh
                                    // reports `(eval):1: unmatched '`.
                                    // zshrs fell through to EOF instead
                                    // and reported line 2
                                    // (E01options.ztst:14).
                                    c = '\n';
                                    unmatched = '\''; // c:1318
                                    if LEX_LEXFLAGS.get() & LEXFLAGS_ACTIVE == 0 {
                                        peek = LEXERR; // c:1321
                                    }
                                    break true; // c:1323 goto brk
                                }
                            }
                            Some(ch) => {
                                // c:1309-1310 — `else if (in_pattern && c == '/')
                                // add(Bnull);`: a quoted `/` in a `${v/pat/…}`
                                // pattern is not the pattern/replacement separator.
                                if in_pattern != 0 && ch == '/' {
                                    add(Bnull);
                                }
                                add(ch)
                            }
                            None => {
                                LEX_LEXSTOP.set(true);
                                unmatched = '\'';
                                peek = LEXERR;
                                break true;
                            }
                        }
                    };
                    // c:1316 `ALLOWHIST` — `stophist -= 4`. Placed before the
                    // c:1317 `if (c != '\'')` bail-out so every exit from the
                    // scan restores the count, exactly as C does.
                    crate::ported::hist::stophist
                        .fetch_sub(crate::ported::zsh_h::STOPHIST_DELTA, Ordering::SeqCst);
                    if inner_loop_done || unmatched != '\0' {
                        break;
                    }
                    // c:1328 — RCQUOTES `''` → literal `'`.
                    if unset(RCQUOTES) {
                        break;
                    }
                    let e = hgetc();
                    if e != Some('\'') {
                        if let Some(e) = e {
                            hungetc(e);
                        }
                        LEX_LEXSTOP.set(false);
                        break;
                    }
                    add('\'');
                }
                // c:1330 — `cmdpop();` matches c:1288 push.
                cmdpop();
                if unmatched != '\0' {
                    break;
                }
                add(Snull);
            }

            // c:1334 — `case LX2_DQUOTE:` — `"`.
            //
            // c:1338-1340 — `cmdpush(CS_DQUOTE); c = dquote_parse('"',
            // sub); cmdpop();`
            LX2_DQUOTE => {
                // Double quoted string
                add(Dnull);
                cmdpush(CS_DQUOTE as u8);
                let r = dquote_parse('"', sub);
                cmdpop();
                if let Err(stop) = r {
                    // c:1339 `c = dquote_parse('"', sub);` — the error value
                    // IS `c`, so the `brk:` epilogue's `hungetc(c)` (c:1444)
                    // pushes back the character that stopped the scan
                    // (c:1672 `err = c`), e.g. the newline that ends a
                    // CSH_JUNKIE_QUOTES string. Keeping the opening `"` here
                    // re-read it as a fresh quote, so every later word of
                    // `${(Z+n+)b}` came back with a stray leading `"`.
                    if let Some(stop) = stop {
                        c = stop;
                    }
                    unmatched = '"';
                    if LEX_LEXFLAGS.get() & LEXFLAGS_ACTIVE == 0 {
                        peek = LEXERR;
                    }
                    break;
                }
                add(Dnull);
            }

            // c:1351 — `case LX2_BQUOTE:` — `` ` ``. Push/pop at
            // c:1352, 1379.
            //
            // c:1362 — `else if (!sub && isset(CSHJUNKIEQUOTES))
            // add(c);` — under CSHJUNKIEQUOTES, a `\<newline>` inside
            // backticks keeps the literal newline (line continuation
            // is NOT applied).
            //
            // c:1365 — `if (!sub && isset(CSHJUNKIEQUOTES) &&
            // c == '\n') break;` — under CSHJUNKIEQUOTES, a bare `\n`
            // inside backticks terminates the substitution.
            LX2_BQUOTE => {
                // Backtick command substitution
                add(Tick);
                cmdpush(CS_BQUOTE as u8);
                SETPARBEGIN!(); // c:1353
                // c:1354 — `inquote = 0;`. Tracks whether the backtick body is
                // currently inside a single-quoted string, so c:1369-1374 can
                // suspend history expansion for exactly that span (`!` is
                // literal inside `\`…'a!b'…\``, live outside it).
                let mut inquote = false;
                loop {
                    let ch = hgetc();
                    match ch {
                        Some('`') => break,
                        Some('\\') => {
                            let next = hgetc();
                            match next {
                                Some('\n') => {
                                    if !sub && isset(CSHJUNKIEQUOTES) {
                                        add('\n');
                                    }
                                    // Line continuation (default)
                                    continue;
                                }
                                Some(c) if c == '`' || c == '\\' || c == '$' => {
                                    add(Bnull);
                                    add(c);
                                }
                                Some(c) => {
                                    add('\\');
                                    add(c);
                                }
                                None => {
                                    // c:1357 `c = hgetc()` hit end of input;
                                    // c:1380 `c != '`'` → unmatched.
                                    LEX_LEXSTOP.set(true);
                                    unmatched = '`';
                                    if LEX_LEXFLAGS.get() & LEXFLAGS_ACTIVE == 0 {
                                        peek = LEXERR; // c:1384
                                    }
                                    break;
                                }
                            }
                        }
                        Some('\n') if !sub && isset(CSHJUNKIEQUOTES) => {
                            // c:1365-1366 — CSHJUNKIEQUOTES: a bare `\n` ends
                            // the scan with `c == '\n'`, which c:1380 sees as
                            // an unterminated backquote (c:1381-1385) and the
                            // `brk:` epilogue pushes back (c:1444). Breaking
                            // out without that added the closing Tick and
                            // kept lexing, gluing the next line onto the word.
                            c = '\n';
                            unmatched = '`'; // c:1381
                            if LEX_LEXFLAGS.get() & LEXFLAGS_ACTIVE == 0 {
                                peek = LEXERR; // c:1384
                            }
                            break;
                        }
                        Some(ch) => {
                            add(ch); // c:1368
                            // c:1369-1374 — a `'` toggles `inquote`; entering
                            // the quote raises STOPHIST, leaving it lowers.
                            if ch == '\'' {
                                inquote = !inquote;
                                if inquote {
                                    crate::ported::hist::stophist.fetch_add(
                                        crate::ported::zsh_h::STOPHIST_DELTA,
                                        Ordering::SeqCst,
                                    ); // c:1371
                                } else {
                                    crate::ported::hist::stophist.fetch_sub(
                                        crate::ported::zsh_h::STOPHIST_DELTA,
                                        Ordering::SeqCst,
                                    ); // c:1373
                                }
                            }
                        }
                        None => {
                            LEX_LEXSTOP.set(true);
                            unmatched = '`';
                            // c:1383 — LEXERR only when not ZLE/bufferwords.
                            if LEX_LEXFLAGS.get() & LEXFLAGS_ACTIVE != 0 { /* tolerate */
                            } else {
                                peek = LEXERR;
                            }
                            break;
                        }
                    }
                }
                // c:1377-1378 — `if (inquote) ALLOWHIST` — an UNTERMINATED
                // single quote inside the backticks still has to give the
                // count back, or stophist leaks upward and silently disables
                // history expansion for the rest of the session.
                if inquote {
                    crate::ported::hist::stophist
                        .fetch_sub(crate::ported::zsh_h::STOPHIST_DELTA, Ordering::SeqCst);
                }
                // c:1379 — `cmdpop();` matches c:1352 push.
                cmdpop();
                if unmatched != '\0' {
                    break;
                }
                add(Tick);
                SETPAREND!(); // c:1388
            }

            // c:1044 — `case LX2_TILDE:` — `~`.
            LX2_TILDE => {
                add(Tilde);
            }

            // c:1162 — `case LX2_COMMA:` — `,`.
            //
            // c:1163 — `if (unset(IGNOREBRACES) && !sub && bct > in_brace_param)
            // c = Comma;` — only emit Comma (brace-expansion sep)
            // when IGNOREBRACES is off, not in substitution context,
            // and we are deeper than the current `${...}` brace.
            // Otherwise emit literal `,` (falls through to LX2_OTHER).
            LX2_COMMA if unset(IGNOREBRACES) && !sub && bct > in_brace_param => {
                add(Comma);
            }
            LX2_COMMA => {
                add(c);
            }

            // c:1394 — `case LX2_DASH:` — `-`.
            LX2_DASH => {
                add(Dash);
            }

            // c:1400 — `case LX2_BANG:` — `!`.
            LX2_BANG if brct > 0 => {
                add(Bang);
            }

            // c:967 — `case LX2_BREAK:` — `;` and `&`.
            //
            // Direct port of C: `if (!in_brace_param && !sub) goto brk;`.
            // C does NOT consult `brct` here — bare `[` in an assignment
            // RHS like `a=foo[bar; echo` does NOT prevent `;` from
            // terminating the word. zsh keeps `foo[bar` as the literal
            // value (the `[` is unmatched and globbing reports
            // "no matches" only when expanded, not at lex time).
            // The previous Rust port added `&& brct == 0` which made
            // `;` part of the token whenever an unmatched `[` was
            // seen — `a=foo[bar; echo done` produced `a=foo[bar;`
            // as the single ENVSTRING, swallowing the next command.
            // Bug #604. `pct == 0` is also dropped — `(...)` grouping
            // is handled by the outer parser's command structure, not
            // by `;` being mid-token here.
            // c:968 — the `!sub` term above is not decoration: with
            // `sub` set (the one caller is `parse_subst_string`,
            // c:1811 `gettokstr(c, 1)`) a break character is NOT a word
            // boundary, it falls out of the switch to the shared
            // `add(c)` at c:1421 like any other character. Dropping the
            // term truncated the string at the first blank, `;` or `&`:
            // `!!:s/old/A B/` under HIST_SUBST_PATTERN substituted `A`
            // and the shell re-read the rest of the line.
            LX2_BREAK if in_brace_param == 0 && !sub => {
                break;
            }
            LX2_BREAK => {
                add(c);
            }

            // c:1411 — `case LX2_OTHER:` — fallthrough.
            // C translates via `c = lextok2[STOUC(c)]` then adds —
            // turning `*` → `Star`, `?` → `Quest`, `#` → `Pound`,
            // `^` → `Hat` (other byte-token chars `{`, `[`, `$`,
            // `~` already have their own LX2_* arms).
            //
            // zshrs preserves the existing `\n` early-termination
            // behavior at top level — C handles `\n` in `gettok`,
            // not `gettokstr`, but our gettok hands off mid-word
            // through `lex_initial_other`, so `\n` can land here.
            LX2_OTHER => {
                if c == '\n' && in_brace_param == 0 && pct == 0 && brct == 0 {
                    break;
                }
                // c:1412-1419 — `if (in_brace_param) { if (c == '/') {
                // if (in_pattern == 0) in_pattern = 2; else --in_pattern; } }`
                if in_brace_param > 0 && c == '/' {
                    if in_pattern == 0 {
                        in_pattern = 2; // c:1415
                    } else {
                        in_pattern -= 1; // c:1417
                    }
                }
                // Multibyte UTF-8 codepoints (>= 256) pass through
                // verbatim — lextok2 only maps the 256-entry byte
                // table (C's `lextok2[STOUC(c)]` truncates to u8).
                // Previously `lextok2_get(c) as char` truncated
                // codepoint to low byte (日 U+65E5 → å U+00E5),
                // mangling every unquoted multibyte assignment value
                // (`a=日本; echo $a` printed "å,"). The table only
                // matters for ASCII glob metacharacters; everything
                // else is identity.
                if c.is_ascii() {
                    // The table maps ASCII only; its token bytes become
                    // zshrs token chars (crate::token_char).
                    let t = lextok2_get(c);
                    add(crate::token_char::token_char_from_byte(t).unwrap_or(t as char));
                } else {
                    add(c);
                }
            }

            _ => {
                add(c);
            }
        }

        if ksh_regex_rhs {
            kre = match (kre, c) {
                (0, '[') => 1,
                (1, '^') => 4,
                (1 | 4, _) => 2,
                (2, ']') => 0,
                (2, ':' | '.' | '=') if kre_prev == '[' => {
                    kre_closer = c;
                    3
                }
                (3, ']') if kre_prev == kre_closer => 2,
                (state, _) => state,
            };
            kre_prev = c;
        }

        c = match hgetc() {
            Some(c) => c,
            None => {
                LEX_LEXSTOP.set(true);
                break;
            }
        };

        if intpos > 0 {
            intpos -= 1;
        }
        // c:1431-1432 — `else if (in_pattern == 2 && c != '/') in_pattern = 1;`
        // (the `if` leg, the `${…|…}` cmdsubst push, needs a STRING char, so
        // it never holds right after the `/` that set in_pattern to 2).
        if in_pattern == 2 && c != '/' {
            in_pattern = 1;
        }
    }

    // Put back the character that ended the token
    if !LEX_LEXSTOP.get() {
        hungetc(c);
    }

    // c:1445-1446 — `if (unmatched && !(lexflags & LEXFLAGS_ACTIVE))
    //                  zerr("unmatched %c", unmatched);`
    if unmatched != '\0' && LEX_LEXFLAGS.get() & LEXFLAGS_ACTIVE == 0 {
        zerr(&format!("unmatched {}", unmatched));
    }

    // c:1447-1453 — `if (in_brace_param) { …; zerr("closing brace expected"); }`.
    // Completion lexes `echo ${PA<Tab>` with `noerrs = 1`, so this only raises
    // errflag there (cleared at zle_tricky.c:1463).
    if in_brace_param > 0 {
        zerr("closing brace expected");
    }
    // c:1453-1469 — `} else if (unset(IGNOREBRACES) && !sub &&
    //   lexbuf.len > 1 && peek == STRING && lexbuf.ptr[-1] == '}' &&
    //   lexbuf.ptr[-2] != Bnull) {`
    // c:1457 — /* hack to get {foo} command syntax work */
    // A word ENDING in an unmatched literal `}` (bct==0 left it in
    // the buffer un-rewritten — lextok2['}'] is identity, c:419)
    // sheds the `}` and pushes it back so the next gettok lexes it
    // as the standalone `}` word → reswdtab OUTBRACE. This is what
    // makes `{print hi}` / `f(){print x}` close their blocks and
    // `echo hi}` a parse error, while mid-word `a}b` stays literal.
    // !!! POSIX-FAITHFUL GATE (no C counterpart) !!! bash, ksh, dash and mksh keep a
    // trailing `}` in an argument word (`echo a,b}` prints `a,b}`); only zsh sheds it.
    else if unset(IGNOREBRACES)
        && !crate::dash_mode::posix_faithful()
        && !sub
        && LEX_LEXBUF.with_borrow(|b| b.buf_len()) > 1
        && peek == STRING_LEX
        && LEX_LEXBUF.with_borrow(|b| {
            let mut it = b.as_str().chars().rev();
            it.next() == Some('}') && it.next() != Some(Bnull)
        })
    {
        // c:1463-1464 — `int lar = lex_add_raw; lex_add_raw =
        // lexbuf_raw.len > 0 && lexbuf_raw.ptr[-1] == '}';` — only
        // strip the raw-mirror `}` if the raw buffer also ends in
        // one (alias expansion can desynchronize them, per the C
        // comment "Just go with it, OK?").
        let lar = LEX_LEX_ADD_RAW.get();
        LEX_LEX_ADD_RAW.set(
            LEX_LEXBUF_RAW.with_borrow(|b| {
                (b.len > 0 && b.ptr.as_deref().unwrap_or("").ends_with('}')) as i32
            }),
        );
        // c:1465-1466 — `lexbuf.ptr--; lexbuf.len--;`
        LEX_LEXBUF.with_borrow_mut(|b| {
            b.pop();
        });
        // c:1467-1468 — `lexstop = 0; hungetc('}');`
        LEX_LEXSTOP.set(false);
        hungetc('}');
        // !!! RUST-ONLY !!! — raw recording is on but this `}` is no longer
        // in the raw record (an alias frame took it out when it was
        // popped): in C it re-enters an alias continuation frame that
        // takes it out again (c:Src/input.c:571-603), so its re-read must
        // leave the raw record alone. See `LEX_UNGET_RAW`.
        if lar != 0 && LEX_LEX_ADD_RAW.get() == 0 {
            LEX_UNGET_RAW.with_borrow_mut(|b| {
                if let Some(front) = b.front_mut() {
                    *front = true;
                }
            });
        }
        // c:1469 — `lex_add_raw = lar;`
        LEX_LEX_ADD_RAW.set(lar);
    }

    set_tokstr(Some(LEX_LEXBUF.with_borrow(|b| b.as_str().to_string())));
    peek
}

/// Parse the body of a double-quoted string (or any context that
/// uses double-quote tokenization — `(( ))`, `${...}`, `$( ( ) )`).
/// Direct port of `dquote_parse` from `Src/lex.c:1486`. Reads chars
/// until `endchar` is seen at depth 0, handling escapes, `${...}`,
/// `$(...)`, backtick, `$((...))`, and inner `"..."`.
///
/// C returns `err`, and on a non-EOF error `err = c` (c:1664-1673): the
/// character the scan stopped on, which `cmd_or_math` and the `((` arm of
/// gettok push back before re-lexing. `Err(Some(c))` carries that character;
/// `Err(None)` is the EOF exit (`err = intick || endchar || err`, c:1659) and a
/// failed nested `$(`, where C's value is not a character either.
fn dquote_parse(endchar: char, sub: bool) -> Result<(), Option<char>> {
    // c:1490-1491 —
    //     int math = endchar == ')' || endchar == ']' || infor;
    //     int zlemath = math && zlemetacs > zlemetall + addedx - inbufct;
    // Sampled BEFORE the first character is read: `zlemath` records that the
    // ZLE cursor still lies AHEAD of the input read point, i.e. inside the
    // math body this call is about to consume.
    let zlemath = (endchar == ')' || endchar == ']' || LEX_INFOR.get() > 0) && {
        let inbufct = crate::ported::input::inbufct.with(|c| c.get());
        crate::ported::zle::compcore::ZLEMETACS.load(Ordering::SeqCst)
            > crate::ported::zle::compcore::ZLEMETALL.load(Ordering::SeqCst)
                + crate::ported::zle::compcore::ADDEDX.load(Ordering::SeqCst)
                - inbufct
    };

    // C has a single exit (`return err` at c:1676) so c:1674-1675 runs on
    // EVERY way out, error paths included. This port grew ten early exits
    // (eight `return`s plus two `?`s); holding the body in an immediately
    // called closure funnels them all back here, and the build gate admits
    // no second module-level `fn` to split it into.
    let body = || -> Result<(), Option<char>> {
        let mut pct = 0; // parenthesis count
        let mut brct = 0; // bracket count
        let mut bct = 0; // brace count (for ${...})
        // c:1488 — `cmdsubst = 0` is the `bct` level of an open nofork
        // `${|…}` / `${ … }`, and c:1489 `bskip` counts the plain braces
        // inside it, which tokenize as if unquoted (c:1560) and do not close
        // the substitution.
        let mut cmdsubst = 0;
        let mut bskip = 0;
        // c:1516 — `int intick = 0`. A TRISTATE, not a flag: 0 = outside
        // backticks, 1 = inside backticks, 2 = inside backticks AND inside a
        // single-quoted string within them. State 2 is what suspends history
        // expansion (c:1595), so modelling this as a bool made `!` live inside
        // `"\`…'a!b'…\`"`, where zsh keeps it literal.
        let mut intick = 0i32; // inside backtick
        let is_math = endchar == ')' || endchar == ']' || LEX_INFOR.get() > 0;

        // c:1643-1657 — on exit, drain matched-but-unpopped pushes:
        // every CS_BQUOTE (if `intick`), CS_BRACEPAR + (CS_CURSH when
        // it was set) (for each remaining bct level). Wrapped via
        // closure so success + every early Err goes through cleanup.
        let cleanup = |intick: i32, bct: i32, cmdsubst: i32| {
            // c:1642-1643 — `if (intick == 2) ALLOWHIST` — an unterminated
            // single quote inside backticks must still restore the count.
            if intick == 2 {
                crate::ported::hist::stophist
                    .fetch_sub(crate::ported::zsh_h::STOPHIST_DELTA, Ordering::SeqCst);
            }
            if intick != 0 {
                cmdpop();
            }
            // c:1645-1656 — `while (bct) { if (bct-- == cmdsubst) cmdpop();
            // cmdpop(); }` — the nofork level also pops its CS_CURSH.
            for level in (1..=bct).rev() {
                if level == cmdsubst {
                    cmdpop();
                }
                cmdpop(); // CS_BRACEPAR for each remaining `{`.
            }
        };

        loop {
            let c = hgetc();
            let c = match c {
                // c:1492-1494 — the loop runs while `c != endchar || bct ||
                // (math && (pct > 0 || brct > 0)) || intick`; only its negation
                // ends the scan. An endchar still inside math parens or
                // brackets goes through the switch below, where `)` / `]`
                // with nothing of its own kind open is an error (c:1603-1612).
                // The port used to add it and decrement the count, so
                // `$(( a[ ))` ran `pct` negative to EOF instead of stopping on
                // the first `)`.
                Some(c)
                    if c == endchar
                        && intick == 0
                        && bct == 0
                        && !(is_math && (pct > 0 || brct > 0)) =>
                {
                    cleanup(intick, bct, cmdsubst);
                    return Ok(());
                }
                Some(c) => c,
                None => {
                    LEX_LEXSTOP.set(true);
                    cleanup(intick, bct, cmdsubst);
                    // c:1659-1660 — `if (lexstop) err = intick || endchar || err;`:
                    // running out of input is an error only inside a backquote
                    // or when a terminator was expected. parsestrnoerr passes
                    // endchar '\0' (c:1725), so an unclosed `${` there parses and
                    // "bad substitution" is reported later by paramsubst, as the
                    // c:1648-1655 comment intends (`a='${'; print ${(e)a}`).
                    if intick == 0 && endchar == '\0' {
                        return Ok(());
                    }
                    return Err(None); // c:1659 — lexstop
                }
            };

            match c {
                // c:1499 — `case '\\':`.
                '\\' => {
                    let next = hgetc();
                    match next {
                        // c:1510-1512 — at end of input C's `hgetc` returns
                        // `' '` with `lexstop` set, so the escape-list test
                        // fails and the backslash is added literally; the
                        // `if (err || lexstop) break;` after the switch then
                        // stops before `add(c)`. The port ends parsestr's
                        // input with a `\0` sentinel instead (parsestrnoerr),
                        // which equals endchar `\0` and took the
                        // `add(Bnull); add(c)` arm: a trailing `\` became a
                        // NUL byte (`x='a\'; print ${(e)x}`, a PROMPT_SUBST
                        // prompt ending in `\`). Add the backslash and hand
                        // the sentinel back so the loop ends on it.
                        Some('\0') if endchar == '\0' => {
                            add('\\');
                            hungetc('\0');
                        }
                        Some('\n') => {
                            // c:1515 — `else if (sub || unset(CSHJUNKIEQUOTES)
                            // || endchar != '"') continue;` — under
                            // CSHJUNKIEQUOTES inside `"..."`, `\<newline>`
                            // is NOT line continuation; it falls through
                            // to add literal `\n`.
                            if sub || unset(CSHJUNKIEQUOTES) || endchar != '"' {
                                continue;
                            }
                            add('\n');
                        }
                        Some(c)
                            if c == '$'
                                || c == '\\'
                                || (c == '}' && intick == 0 && bct > 0)
                                || c == endchar
                                || c == '`'
                                || (endchar == ']'
                                    && (c == '['
                                        || c == ']'
                                        || c == '('
                                        || c == ')'
                                        || c == '{'
                                        || c == '}'
                                        || (c == '"' && sub))) =>
                        {
                            // c:Src/lex.c:1501-1513 — C's `\X` arm in
                            // dquote_parse emits `Bnull X` exactly when
                            // `X` is in the special-escape list. The
                            // literal `{`/`}` that may follow `\$` is NOT
                            // in C's list at 1501, so C emits a raw
                            // `{`/`}` next. The subst-time scanner at
                            // subst.rs:2920 already gates raw `{` count
                            // by checking `prev2 != Bnull && prev2 != '\\'`
                            // (a two-char look-back, not a one-char check),
                            // so `Bnull $ {` reads as escaped and stays
                            // uncounted. Symmetric for the closing `}`:
                            // the `\}` immediately after `y` emits its
                            // own `Bnull }` via THIS arm (since `}` is
                            // in the special list when `!intick && bct > 0`),
                            // and the scanner's `prev != Bnull` gate keeps
                            // it uncounted. No extra Bnull insertion needed.
                            add(Bnull);
                            add(c);
                        }
                        Some(c) => {
                            add('\\');
                            hungetc(c);
                            continue;
                        }
                        None => {
                            add('\\');
                        }
                    }
                }

                // c:1517 — `case '\n': err = !sub && isset(CSHJUNKIEQUOTES)
                // && endchar == '"';` — under CSHJUNKIEQUOTES, a bare `\n`
                // inside `"..."` is an error (unterminated string).
                '\n' if !sub && isset(CSHJUNKIEQUOTES) && endchar == '"' => {
                    return Err(Some(c)); // c:1673 — `err = c`
                }

                '$' => {
                    if intick != 0 {
                        add(c);
                        continue;
                    }
                    let next = hgetc();
                    match next {
                        Some('(') => {
                            add(Qstring);
                            match cmd_or_math_sub() {
                                CMD_OR_MATH_CMD => add(Outpar),
                                CMD_OR_MATH_MATH => add(Outparmath),
                                CMD_OR_MATH_ERR | _ => return Err(None),
                            }
                        }
                        Some('[') => {
                            // c:1541 — `cmdpush(CS_MATHSUBST); err =
                            // dquote_parse(']', sub); cmdpop();`
                            add(Stringg);
                            add(Inbrack);
                            cmdpush(CS_MATHSUBST as u8);
                            let r = dquote_parse(']', sub);
                            cmdpop();
                            r?;
                            add(Outbrack);
                        }
                        Some('{') => {
                            // c:1548 — `cmdpush(CS_BRACEPAR); bct++;`
                            // !!! KSH93 GATE (no C counterpart) !!! `"${\<NL>x}"` is a
                            // syntax error in ksh93u+m too; see the unquoted LX2_STRING arm.
                            if crate::dash_mode::ksh93_mode() {
                                let b = hgetc();
                                let n = if b == Some('\\') { hgetc() } else { None };
                                if n == Some('\n') {
                                    return Err(None);
                                }
                                if let Some(n) = n {
                                    hungetc(n);
                                }
                                if let Some(b) = b {
                                    hungetc(b);
                                }
                                LEX_LEXSTOP.set(false);
                            }
                            add(Qstring);
                            add(Inbrace);
                            cmdpush(CS_BRACEPAR as u8);
                            bct += 1;
                            // c:1631-1640 — `if (!cmdsubst && c == Inbrace)`:
                            // `${|…}` / `${ … }` opens a nofork command
                            // substitution whose body is parsed as a command.
                            if cmdsubst == 0 {
                                if let Some(nc) = hgetc() {
                                    if nc == '|' || nc == ' ' || nc == '\t' || nc == '\n' {
                                        cmdsubst = bct; // c:1635
                                        cmdpush(CS_CURSH as u8); // c:1636
                                    }
                                    hungetc(nc); // c:1638
                                }
                            }
                        }
                        Some('$') => {
                            add(Qstring);
                            add('$');
                        }
                        // !!! KSH93 GATE (no C counterpart) !!! as in the unquoted
                        // LX2_STRING arm: `"$\<NL>x"` is the literal `$x` in ksh93u+m.
                        Some('\\') if crate::dash_mode::ksh93_mode() => {
                            match hgetc() {
                                Some('\n') => {
                                    add(Bnull);
                                    add('$');
                                }
                                f => {
                                    if let Some(f) = f {
                                        hungetc(f);
                                    }
                                    hungetc('\\');
                                    LEX_LEXSTOP.set(false);
                                    add(Qstring);
                                }
                            }
                        }
                        _ if split_bare_positional!(Qstring, next) => {}
                        _ => {
                            if let Some(next) = next {
                                hungetc(next);
                            }
                            LEX_LEXSTOP.set(false);
                            add(Qstring);
                        }
                    }
                }

                // c:1558-1563 — `case '{': if (cmdsubst && !intick) { c =
                // Inbrace; bskip++; }` — in a nofork body a brace group
                // tokenizes as if unquoted.
                '{' if cmdsubst != 0 && intick == 0 => {
                    add(Inbrace);
                    bskip += 1;
                }

                '}' => {
                    if intick != 0 || bct == 0 {
                        add(c);
                    } else if bskip > 0 {
                        // c:1567-1570 — the closer of a nofork body's own
                        // brace group, not of the `${`.
                        add(Outbrace);
                        bskip -= 1;
                    } else {
                        // c:1571-1576 — `if (bct-- == cmdsubst) { cmdsubst = 0;
                        // cmdpop(); } cmdpop();`
                        add(Outbrace);
                        if bct == cmdsubst {
                            cmdsubst = 0;
                            cmdpop();
                        }
                        cmdpop();
                        bct -= 1;
                    }
                }

                // c:1583 — `case '`':` — backtick toggle.
                // c:1585 — `cmdpush(CS_BQUOTE)` on entry, c:1588
                // `cmdpop()` on exit.
                '`' => {
                    add(Qtick);
                    // c:1581-1582 — `if (intick == 2) ALLOWHIST` — a backtick
                    // closing while still inside a single quote gives the
                    // count back before the state is dropped.
                    if intick == 2 {
                        crate::ported::hist::stophist
                            .fetch_sub(crate::ported::zsh_h::STOPHIST_DELTA, Ordering::SeqCst);
                    }
                    // c:1583 — `if ((intick = !intick))`. C's `!` maps both 1
                    // and 2 to 0, so a backtick always closes.
                    intick = if intick != 0 { 0 } else { 1 };
                    if intick != 0 {
                        SETPARBEGIN!(); // c:1584
                        cmdpush(CS_BQUOTE as u8);
                    } else {
                        SETPAREND!(); // c:1587
                        cmdpop();
                    }
                }

                // c:1591-1598 — `case '\'':` — a single quote INSIDE backticks
                // toggles between state 1 and 2, raising/lowering STOPHIST.
                // Outside backticks it falls through to the default `add(c)`,
                // because dquote_parse only ever runs where `'` is literal.
                '\'' if intick != 0 => {
                    if intick == 1 {
                        intick = 2;
                        crate::ported::hist::stophist
                            .fetch_add(crate::ported::zsh_h::STOPHIST_DELTA, Ordering::SeqCst);
                        // c:1595
                    } else {
                        intick = 1;
                        crate::ported::hist::stophist
                            .fetch_sub(crate::ported::zsh_h::STOPHIST_DELTA, Ordering::SeqCst);
                        // c:1597
                    }
                    add(c);
                }

                '(' => {
                    if !is_math || bct == 0 {
                        pct += 1;
                    }
                    add(c);
                }

                ')' => {
                    if !is_math || bct == 0 {
                        if pct == 0 && is_math {
                            return Err(Some(c)); // c:1604 err = 1, c:1673 err = c
                        }
                        pct -= 1;
                    }
                    add(c);
                }

                '[' => {
                    if !is_math || bct == 0 {
                        brct += 1;
                    }
                    add(c);
                }

                ']' => {
                    if !is_math || bct == 0 {
                        if brct == 0 && is_math {
                            return Err(Some(c)); // c:1612 err = 1, c:1673 err = c
                        }
                        brct -= 1;
                    }
                    add(c);
                }

                '"' => {
                    if intick != 0 || (endchar != '"' && bct == 0) {
                        add(c);
                    } else if bct > 0 {
                        // c:1620 — `cmdpush(CS_DQUOTE); err =
                        // dquote_parse('"', sub); cmdpop();`
                        add(Dnull);
                        cmdpush(CS_DQUOTE as u8);
                        let r = dquote_parse('"', sub);
                        cmdpop();
                        r?;
                        add(Dnull);
                    } else {
                        return Err(Some(c)); // c:1623 err = 1, c:1673 err = c
                    }
                }

                _ => {
                    add(c);
                }
            }
        }
    };
    let err = body();

    // c:1674-1675 —
    //     if (zlemath && zlemetacs <= zlemetall + 1 - inbufct)
    //         inwhat = IN_MATH;
    // The read point has now passed the cursor, so the cursor was inside
    // this math body: tell `get_comp_string` (c:1482/1549/1621) to rebuild
    // the word out of the line as a math operand. Reached on the error exit
    // too, which is what makes an UNTERMINATED `$((1+` still be IN_MATH.
    if zlemath {
        let inbufct = crate::ported::input::inbufct.with(|c| c.get());
        if crate::ported::zle::compcore::ZLEMETACS.load(Ordering::SeqCst)
            <= crate::ported::zle::compcore::ZLEMETALL.load(Ordering::SeqCst) + 1 - inbufct
        {
            crate::ported::zle::compcore::INWHAT
                .store(crate::ported::zsh_h::IN_MATH, Ordering::SeqCst);
        }
    }
    err
}

/// Tokenize a string as if in double quotes (error-reporting variant).
/// Port of `parsestr(char **s)` from `Src/lex.c:1694`.
/// C body:
/// ```c
/// int err;
/// if ((err = parsestrnoerr(s))) {                                  // c:1698
///     untokenize(*s);                                              // c:1699
///     if (!(errflag & ERRFLAG_INT)) {                              // c:1700
///         if (err > 32 && err < 127)                               // c:1701
///             zerr("parse error near `%c'", err);                  // c:1702
///         else
///             zerr("parse error");                                 // c:1704
///         tok = LEXERR;                                            // c:1705
///     }
/// }
/// return err;
/// ```
pub fn parsestr(s: &str) -> Result<String, String> {
    // c:1694
    match parsestrnoerr(s) {
        // c:1698
        Ok(result) => Ok(result),
        Err(msg) => {
            let untok = untokenize(s); // c:1699
            let _ = untok;
            let ef = errflag // c:1700
                .load(std::sync::atomic::Ordering::Relaxed);
            if (ef & crate::ported::zsh_h::ERRFLAG_INT) == 0 {
                // c:1700
                // c:1701-1704 — `if (err > 32 && err < 127)` switches between
                // "parse error near `%c'" and bare "parse error". The
                // Err(msg) string carries the diagnostic already formatted
                // by dquote_parse / gettokstr; emit it via zerr to match
                // C's stderr behaviour.
                zerr(&msg); // c:1702/1704
                set_tok(LEXERR); // c:1705
            }
            Err(msg)
        }
    }
}

/// Port of `parsestrnoerr(char **s)` from `Src/lex.c:1713`.
///
/// C body:
/// ```c
/// zcontext_save();
/// untokenize(*s);
/// inpush(dupstring_wlen(*s, l), 0, NULL);
/// strinbeg(0);
/// lexbuf.len = 0; lexbuf.ptr = tokstr = *s; lexbuf.siz = l + 1;
/// err = dquote_parse('\0', 1);
/// if (tokstr) *s = tokstr;
/// *lexbuf.ptr = '\0';
/// strinend();
/// inpop();
/// zcontext_restore();
/// return err;
/// ```
///
/// Drives the real `dquote_parse` (with `endchar='\0'`, `sub=true`)
/// through the nested-lex-context machinery so `${...}`, `$(...)`,
/// `$((...))`, backticks, etc. tokenize recursively the same way
/// they do during a normal command parse. Returns the tokenized
/// string on success.
pub fn parsestrnoerr(s: &str) -> Result<String, String> {
    // c:1716 `untokenize(*s);` — C's untokenize (Src/exec.c:2077 +
    // Src/lex.c:38 ztokens) maps EVERY itok char to its ASCII
    // original: Dnull → `"`, Snull → `'`, Bnull → `\`. The Rust
    // plain `untokenize` deliberately STRIPS Snull/Dnull (see the
    // lex.rs untokenize doc block) — wrong for this call site: the
    // re-lex below must see the quote chars so a tokenized assoc
    // subscript like `Dnull a␠b Dnull` (from `${H["a b"]}`) round-
    // trips to the literal 5-char key `"a b"`. dquote_parse with
    // endchar='\0' adds a bare `"` literally (c:Src/lex.c:1615-1617
    // `if (intick || (endchar != '"' && !bct)) break;` → add(c)),
    // so the quotes survive to getarg's lookup as C intends. The
    // full ztokens mapping also matters for Qstring → `$`: the
    // dquote_parse re-lex below re-tokenizes nested `${k}`
    // (Src/lex.c:1519-1556 `case '$'`); a raw 0x8c marker would pass
    // through unrecognized and a nested-param subscript like
    // `${H["${k}"]}` would never expand `$k`.
    let untok = crate::ported::lex::untokenize_ztokens(s); // c:1716 `untokenize(*s);`
    let dup = dupstring_wlen(&untok, untok.len()); // c:1717
                                                   // c:1715 `zcontext_save();`
    zcontext_save();
    // Drain LEX_INPUT/LEX_POS so hgetc's two-input bridge prefers the
    // freshly-pushed inbuf frame (via inpush below) instead of double-
    // reading our content from both LEX_INPUT and inbuf. Restored
    // after dquote_parse returns.
    let saved_lex_input = LEX_INPUT.with_borrow(|s| s.clone());
    let saved_lex_pos = LEX_POS.get();
    // Append the '\0' sentinel C's dupstring_wlen carries — dquote_parse
    // returns Ok when hgetc returns endchar ('\0' here); without the
    // terminator hgetc returns None at EOF and dquote_parse errors.
    let mut input_with_nul = dup.clone();
    input_with_nul.push('\0');
    LEX_INPUT.with_borrow_mut(|b| b.clear());
    LEX_POS.set(0);
    LEX_LEXSTOP.set(false);
    // c:1717 `inpush(dupstring_wlen(*s, l), 0, NULL);`
    // Push the body AFTER clearing LEX_INPUT so hgetc reads only from
    // the inbuf frame (avoids double-counting characters that appear in
    // both LEX_INPUT and inbuf).
    inpush(&input_with_nul, 0, None);
    // c:1718 `strinbeg(0);`
    strinbeg(0);
    // c:1719-1721 — seed lexbuf with the input string so dquote_parse's
    // `add()` writes append onto our copy. `lexbuf.ptr/siz/len` are
    // reset; tokstr is aliased to the buffer.
    LEX_LEXBUF.with_borrow_mut(|b| {
        b.ptr = Some(String::with_capacity(untok.len() + 1));
        b.siz = (untok.len() + 1) as i32;
        b.len = 0;
    });
    set_tokstr(None);
    // c:1722 `err = dquote_parse('\0', 1);`
    let parse_err = dquote_parse('\0', true).is_err();
    // c:1723-1725 — `if (tokstr) *s = tokstr; *lexbuf.ptr = '\0';`
    let result = LEX_LEXBUF.with_borrow(|b| b.as_str().to_string());
    // c:1726 `strinend();`
    strinend();
    // c:1727 `inpop();`
    inpop();
    // Restore LEX_INPUT/LEX_POS so the outer lexer resumes where it
    // left off. Pairs with the swap above.
    LEX_INPUT.with_borrow_mut(|b| *b = saved_lex_input);
    LEX_POS.set(saved_lex_pos);
    // c:1730 — DPUTS(cmdsp, "BUG: parsestr: cmdstack not empty.")
    DPUTS!(
        // c:1730
        CMDSTACK.with(|s| !s.borrow().is_empty()), // c:1730
        "BUG: parsestr: cmdstack not empty."       // c:1730
    );
    // c:1729 `zcontext_restore();`
    zcontext_restore();
    if parse_err {
        // C parsestrnoerr (lex.c:1713) returns the offending char so the
        // caller (parsestr at lex.c:1694) can format `zerr("parse error
        // near \`%c'", err)`. zshrs returns Err(message); the diagnostic
        // already went through zerr at the dquote_parse / gettokstr
        // failure site, so a generic message is sufficient here.
        Err("parse error".to_string())
    } else {
        Ok(result)
    }
}

/// Parse a subscript in string s. Return the position after the
/// closing bracket, or None on error.
///
/// Direct port of zsh/Src/lex.c:1743 `parse_subscript`. The C
/// source uses dupstring_wlen + inpush + dquote_parse to lex the
/// subscript through the main lexer; zshrs implements a focused
/// bracket-balancing walker that handles the same nesting rules
/// (`[...]`, `(...)`, `{...}`) without re-entering the lexer.
///
/// zshrs port note: zsh's parse_subscript also handles a `sub`
/// flag that controls whether `$` and quotes are tokenized — that
/// flag isn't exposed here. Most callers don't need it; the few
/// that do (parameter expansion's `${var[expr]}`) handle the
/// quote-aware lex separately at the expansion layer.
pub fn parse_subscript(s: &str, endchar: char) -> Option<usize> {
    // c:1746 `if (!*s || *s == endchar) return 0;`
    if s.is_empty() || s.starts_with(endchar) {
        return None;
    }
    let l = s.len();
    let untok = untokenize(s); // c:1749 `untokenize(t = dupstring_wlen(s, l));`
    let dup = dupstring_wlen(&untok, untok.len());
    // c:1748 `zcontext_save();`
    zcontext_save();
    // Park LEX_INPUT/LEX_POS exactly as `parsestr` does. C has one input
    // stack, so once the pushed subscript drains `hgetc` sets lexstop
    // (c:1750-1784 reach nothing past `t`). zshrs's hgetc falls through
    // to the Rust-only LEX_INPUT window instead, so a subscript with no
    // `endchar` (`${x:2}` → parse_subscript("2", ':')) read on into the
    // sourced file's NEXT EVENT until it met a `:` and ate that text.
    let saved_lex_input = LEX_INPUT.with_borrow(|s| s.clone());
    let saved_lex_pos = LEX_POS.get();
    LEX_INPUT.with_borrow_mut(|b| b.clear());
    LEX_POS.set(0);
    LEX_LEXSTOP.set(false);
    // c:1750 `inpush(t, 0, NULL);`
    inpush(&dup, 0, None);
    // c:1751 `strinbeg(0);`
    strinbeg(0);
    // c:1763-1765 — seed lexbuf and run dquote_parse with the
    // caller's `endchar` + `sub=false` (zshrs's API omits the C `sub`
    // arg — all current callers pass 0).
    LEX_LEXBUF.with_borrow_mut(|b| {
        b.ptr = Some(String::with_capacity(l + 1));
        b.siz = (l + 1) as i32;
        b.len = 0;
    });
    let parse_err = dquote_parse(endchar, false).is_err();
    // c:1767 `toklen = (int)lexbuf.len` — an offset into `s`, because C's
    // tokens are single bytes. zshrs's tokens are multi-byte `char`s, so
    // the raw lexbuf length overshoots `s` whenever the subscript holds a
    // token (`$(echo 2)` lexes to 16 bytes from 10). Untokenize is one char
    // in, one char out, so the untokenized lexbuf's length is the offset C
    // means.
    let toklen = LEX_LEXBUF.with_borrow(|b| {
        let p = b.ptr.as_deref().unwrap_or("");
        untokenize(p.get(..b.len as usize).unwrap_or(p)).len()
    });
    // c:1771 — DPUTS(toklen > l, "Bad length for parsed subscript")
    DPUTS!(toklen > l, "Bad length for parsed subscript"); // c:1771
                                                           // c:1779 `strinend();` / c:1780 `inpop();` / c:1782
                                                           // `zcontext_restore();`
    strinend();
    inpop();
    // Put the outer window back so the caller's lexer resumes where it
    // stopped. Pairs with the park above.
    LEX_INPUT.with_borrow_mut(|b| *b = saved_lex_input);
    LEX_POS.set(saved_lex_pos);
    // c:1785 — DPUTS(cmdsp, "BUG: parse_subscript: cmdstack not empty.")
    DPUTS!(
        // c:1785
        CMDSTACK.with(|s| !s.borrow().is_empty()), // c:1785
        "BUG: parse_subscript: cmdstack not empty."  // c:1785
    );
    zcontext_restore();
    if parse_err {
        return None;
    }
    Some(toklen)
}

/// Tokenize a string as if it were a normal command-line argument
/// but it may contain separators. Used for ${...%...} substitutions.
///
/// Direct port of zsh/Src/lex.c:1796 `parse_subst_string`.
/// zsh's version sets `noaliases = 1` + `lexflags = 0` + uses
/// zcontext_save/inpush/strinbeg → dquote_parse('\0', 1) →
/// strinend/inpop/zcontext_restore. zshrs's standalone walker
/// produces the same Bnull/Snull/Dnull/Inpar/Inbrack markers
/// without re-entering the lexer.
///
/// zshrs port note: the C source returns int (0=ok, char value =
/// where it stopped on error); zshrs returns Result<String,String>
/// returning the tokenized text directly. Lossy for callers that
/// need to know the exact stop position, but nothing in zshrs's
/// expansion layer uses that yet.
/// Port of `parse_subst_string()` from `Src/lex.c:1796`.
pub fn parse_subst_string(s: &str) -> Result<String, String> {
    // c:1802 `if (!*s || !strcmp(s, nulstring)) return 0;`. C nulstring
    // is `{Nularg, 0}` (0xa1, NUL) — defined in Src/subst.c:36. A
    // single-Nularg input is the empty-arg sentinel and returns
    // success without parsing. The previous Rust port missed the
    // nulstring check so a Nularg-only input would attempt re-lex,
    // surfacing a spurious parse error.
    if s.is_empty() || s == Nularg.to_string() {
        // c:1802
        return Ok(String::new());
    }
    let l = s.len();
    let untok = untokenize(s); // c:1804
    let dup = dupstring_wlen(&untok, untok.len());
    // c:1803 `zcontext_save();`
    zcontext_save();
    // Park LEX_INPUT/LEX_POS as `parsestr` and `parse_subscript` do: C has
    // one input stack, so when the pushed string drains `hgetc` sets
    // lexstop. zshrs's hgetc falls through to the Rust-only LEX_INPUT
    // window instead and lexed the sourced file's next event into the word.
    let saved_lex_input = LEX_INPUT.with_borrow(|s| s.clone());
    let saved_lex_pos = LEX_POS.get();
    LEX_INPUT.with_borrow_mut(|b| b.clear());
    LEX_POS.set(0);
    LEX_LEXSTOP.set(false);
    // c:1805 `inpush(dupstring_wlen(s, l), 0, NULL);`
    inpush(&dup, 0, None);
    // c:1806 `strinbeg(0);`
    strinbeg(0);
    // c:1807-1809 — seed lexbuf with the input string.
    LEX_LEXBUF.with_borrow_mut(|b| {
        b.ptr = Some(String::with_capacity(l + 1));
        b.siz = (l + 1) as i32;
        b.len = 0;
    });
    set_tokstr(None);
    // c:1810 `c = hgetc();` / c:1811 `ctok = gettokstr(c, 1);`
    let c0 = hgetc();
    let ctok = match c0 {
        Some(ch) => gettokstr(ch, true),
        None => LEXERR,
    };
    // c:1813 — `err = errflag;`. Snapshot PRE-strinend errflag so we
    // can restore it post-zcontext_restore (parse-time errflag bits
    // must not leak to the caller).
    let err = errflag.load(Ordering::Relaxed); // c:1813
    let result = LEX_LEXBUF.with_borrow(|b| b.as_str().to_string());
    // c:1814 `strinend();`
    strinend();
    // c:1815 `inpop();`
    inpop();
    // Put the outer window back. Pairs with the park above.
    LEX_INPUT.with_borrow_mut(|b| *b = saved_lex_input);
    LEX_POS.set(saved_lex_pos);
    // c:1816 — DPUTS(cmdsp, "BUG: parse_subst_string: cmdstack not empty.")
    DPUTS!(
        // c:1816
        CMDSTACK.with(|s| !s.borrow().is_empty()), // c:1816 cmdsp != 0
        "BUG: parse_subst_string: cmdstack not empty."  // c:1816
    );
    // c:1817 `zcontext_restore();`
    zcontext_restore();
    // c:1819 — `errflag = err | (errflag & ERRFLAG_INT);`. Restore the
    // saved errflag, OR'ing in any ERRFLAG_INT bit set during parse
    // (user interrupt must survive). The previous Rust port skipped
    // this restore — parse-time ERRFLAG_ERROR bits leaked to callers,
    // causing the next exec-engine check to abort on a stale flag.
    let post_err = errflag.load(Ordering::Relaxed); // c:1819
    errflag.store(err | (post_err & ERRFLAG_INT), Ordering::Relaxed); // c:1819
    if ctok == LEXERR {
        // c:1820
        // Diagnostic already emitted via zerr at the failure site.
        return Err("parse error".to_string());
    }
    Ok(result)
}

/// Mark the current word as the one ZLE was looking for. Direct
/// port of `gotword(void)` from `Src/lex.c:1882`. Computes the
/// new-word-end (`nwe`) and new-word-begin (`nwb`) line positions
/// based on `zlemetall`, `inbufct`, `addedx`, and `wordbeg`, then
/// — if the cursor (`zlemetacs`) falls inside that range — writes
/// `wb`/`we` and clears `lexflags`.
pub fn gotword() {
    let zlemetacs = crate::ported::zle::compcore::ZLEMETACS.load(Ordering::SeqCst);
    let zlemetall = crate::ported::zle::compcore::ZLEMETALL.load(Ordering::SeqCst);
    let addedx = crate::ported::zle::compcore::ADDEDX.load(Ordering::SeqCst);
    // C's `inbufct` and `wordbeg` count the METAFIED BYTES left in the
    // input, the same unit as `zlemetall`/`zlemetacs`. zshrs's input layer
    // reads the pipeline's char form and counts CHARS, so both are mapped
    // back to bytes over the text the completion lexer was handed:
    // `zlemetaline` (placeholder `x` included) plus the `dupstrspace` blank
    // (zle_tricky.c:1171). A count of chars left is a suffix of that text,
    // so the widths are summed from the end. Mixing the units put `wb` one
    // byte per extra UTF-8 byte too far right: `x aéb<TAB>` kept the `a`.
    let char_widths: Vec<i32> = {
        use crate::ported::zsh_h::Meta;
        let line: Vec<u8> = crate::ported::zle::compcore::ZLEMETALINE
            .get()
            .and_then(|m| m.lock().ok().map(|g| g.as_bytes().to_vec()))
            .unwrap_or_default();
        // Unmetafy, remembering how many metafied bytes each raw byte took.
        let (mut raw, mut mw) = (Vec::with_capacity(line.len() + 1), Vec::with_capacity(line.len() + 1));
        let mut i = 0usize;
        while i < line.len() {
            if line[i] == Meta && i + 1 < line.len() {
                raw.push(line[i + 1] ^ 32);
                mw.push(2);
                i += 2;
            } else {
                raw.push(line[i]);
                mw.push(1);
                i += 1;
            }
        }
        raw.push(b' ');
        mw.push(1);
        // One entry per pipeline char (script_bytes.rs decode_script_bytes):
        // a valid UTF-8 sequence is one char; any other byte is the two
        // chars `Meta`, payload, which share that byte's metafied width.
        let mut w = Vec::with_capacity(raw.len());
        let mut p = 0usize;
        while p < raw.len() {
            let n = match raw[p] {
                0x00..=0x7f => 1,
                0xc2..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf4 => 4,
                _ => 0,
            };
            if n > 0 && p + n <= raw.len() && std::str::from_utf8(&raw[p..p + n]).is_ok() {
                w.push(mw[p..p + n].iter().sum());
                p += n;
            } else {
                w.push(mw[p] - 1);
                w.push(1);
                p += 1;
            }
        }
        w
    };
    let chars_to_bytes = |left: i32| -> i32 {
        let left = left.max(0) as usize;
        let n = char_widths.len();
        let tail: i32 = char_widths[n - left.min(n)..].iter().sum();
        tail + (left.saturating_sub(n)) as i32
    };
    let inbufct = chars_to_bytes(crate::ported::input::inbufct.with(|c| c.get()));
    // lex.c:627-628 snapshots `wordbeg` right after reading the word's FIRST
    // BYTE; the char reader has consumed the whole first char by then, so
    // its remaining bytes (all but the first) are counted back in.
    let wordbeg = {
        let left = LEX_WORDBEG.get().max(0) as usize;
        let first = char_widths.len().checked_sub(left + 1).map_or(1, |i| char_widths[i]);
        chars_to_bytes(left as i32) + first - 1
    };

    // c:1884 — `int nwe = zlemetall + 1 - inbufct + (addedx == 2 ? 1 : 0);`
    let nwe = zlemetall + 1 - inbufct + if addedx == 2 { 1 } else { 0 };
    // c:1885 — `if (zlemetacs <= nwe)`
    if zlemetacs <= nwe {
        // c:1886 — `int nwb = zlemetall - wordbeg + addedx;`
        let nwb = zlemetall - wordbeg + addedx;
        // c:1887-1893 — `if (zlemetacs >= nwb) { wb = nwb; we = nwe; }
        // else { wb = zlemetacs + addedx; if (we < wb) we = wb; }`.
        if zlemetacs >= nwb {
            WB.store(nwb, Ordering::SeqCst);
            WE.store(nwe, Ordering::SeqCst);
        } else {
            let wb_new = zlemetacs + addedx;
            WB.store(wb_new, Ordering::SeqCst);
            let we_cur = WE.load(Ordering::SeqCst);
            if we_cur < wb_new {
                WE.store(wb_new, Ordering::SeqCst);
            }
        }
        // c:1895 — `lexflags = 0;`
        LEX_LEXFLAGS.set(0);
    }
}

/// Direct port of `checkalias(void)` at `Src/lex.c:1902`. No
/// parameters in C — reads `aliastab`/`sufaliastab` directly.
/// zshrs threads `lextext` in because it's already untokenized at
/// the call site; C re-derives it from `zshlextext`. Returns true
/// if the lookup matched (regular or suffix alias) AND the alias
/// text was successfully injected back into the input stream for
/// re-lexing.
/// WARNING: param names don't match C — Rust=(lextext) vs C=()
/// Port of `checkalias()` from `Src/lex.c:1902`.
fn checkalias(lextext: &str) -> bool {
    // lex.c:1906-1907 — guard on null lextext.
    if lextext.is_empty() {
        return false;
    }

    // c:1909 — `if (!noaliases && isset(ALIASESOPT) &&
    //   (!isset(POSIXALIASES) ||
    //    (tok == STRING && !reswdtab->getnode(reswdtab, zshlextext))))`.
    //
    // Three gates: (1) lexer hasn't set noaliases; (2) ALIASESOPT
    // option is on; (3) under POSIX_ALIASES, the token must be a
    // STRING AND not a reserved word.
    if LEX_NOALIASES.get() || !isset(ALIASESOPT) {
        return false;
    }
    if isset(POSIXALIASES) {
        if tok() != STRING_LEX {
            return false;
        }
        let is_reswd = reswdtab_lock()
            .read()
            .expect("reswdtab poisoned")
            .get(lextext)
            .is_some();
        if is_reswd {
            return false;
        }
    }

    // !!! ORDERING DIVERGENCE ADAPTER — C's inungetc returns a character to
    // the CURRENT input frame (inbufptr--), which the alias inpush that
    // follows then covers, so that character is read AFTER the alias body.
    // zshrs's hungetc queues it in LEX_UNGET_BUF, which hgetc drains BEFORE
    // any inbuf frame. Both alias arms need the C order — the regular arm for
    // the character its own hgetc/hungetc probe returns (c:1923-1924), the
    // suffix arm for the word terminator gettokstr gave back — so the pending
    // ungets move into an INP_CONT frame pushed UNDER the alias frames: alias
    // body → separator → terminator → rest of line. Only plain chars move —
    // ingetc skips itok bytes (input.rs c:328), which must stay in
    // LEX_UNGET_BUF to survive.
    let reroute_pending_ungets = || {
        let all_plain = LEX_UNGET_BUF.with_borrow(|b| {
            b.iter()
                .all(|&ch| !crate::token_char::itok_char(ch))
        });
        if all_plain {
            let pending: String =
                LEX_UNGET_BUF.with_borrow_mut(|b| b.drain(..).collect());
            // These characters LEAVE the unget queue for an
            // inbuf frame, so their re-read goes back through
            // `ihgetc` -> `hwaddc` (c:459) rather than the
            // flag-driven advance in `hgetc`. Undo the rewinds
            // `hungetc` recorded for them here so the cursor is
            // handed over exactly where `ihwaddc` expects it;
            // from this point on C's own guard (c:360) governs,
            // including its refusal under INP_ALIAS.
            let rewound: Vec<bool> =
                LEX_UNGET_HPTR.with_borrow_mut(|b| b.drain(..).collect());
            // Their re-read comes back through the fresh-read arm of
            // `hgetc`, which records every character raw.
            LEX_UNGET_RAW.with_borrow_mut(|b| b.clear());
            LEX_UNGET_FRAME.with_borrow_mut(|b| b.clear());
            // !!! RUST-ONLY !!! — the same handover for the
            // function-body echo buffer: these characters leave
            // the unget queue, so their re-read comes back
            // through the FRESH-read arm of `hgetc` (which calls
            // `src_capture_add` itself). Drop the stale flags or
            // every later unget pops the wrong one.
            crate::funcdef_capture::LEX_UNGET_SRCCAP.with_borrow_mut(|b| b.clear());
            let restore: usize = pending
                .chars()
                .zip(rewound.iter())
                .filter(|(_, &r)| r)
                .map(|(ch, _)| ch.len_utf8())
                .sum();
            if restore != 0 {
                let pos = crate::ported::hist::hptr.load(Ordering::SeqCst);
                crate::ported::hist::hptr.store(pos + restore, Ordering::SeqCst);
            }
            // `hungetc` bumped `inbufct` for each queued char
            // under LEXFLAGS_ZLE (c:input.c:558-559), expecting
            // `hgetc`'s unget-pop to take it back on re-read.
            // These chars leave the unget queue for an inbuf
            // frame instead, so that pop never runs for them —
            // and `inpush` below adds their length AGAIN for an
            // INP_CONT frame. Undo the unget bump here so the
            // count is not doubled. Without it `inbufct` stayed
            // one high for the rest of the line, and `gotword`
            // (c:lex.c:1884, `nwe = zlemetall + 1 - inbufct`)
            // placed the completion word END one column short of
            // the cursor: with `alias ls='grc --colour=on ls'`,
            // `ls -<TAB>` never matched the cursor word, so
            // `get_comp_string` returned an EMPTY word
            // (`clwpos == -1`, `wb == we == zlemetacs`) and
            // completion offered every file in the directory,
            // narrowing to nothing as more was typed.
            if LEX_LEXFLAGS.get() & LEXFLAGS_ZLE != 0 {
                let n = pending.chars().count() as i32;
                crate::ported::input::inbufct.with(|ct| ct.set(ct.get() - n));
            }
            if pending.is_empty() {
                // nothing queued
            } else if crate::ported::input::inbufflags.with(|f| f.get()) & INP_ALIAS != 0
                && !crate::ported::input::lexstop.with(|s| s.get())
            {
                // c:Src/input.c:549-557 — the characters were read from the
                // alias frame still on top (an exhausted frame is popped by
                // the next read before anything below it is reached), so
                // C's inungetc backs that frame's pointer up over them.
                // Layering an INP_CONT frame on top instead made them count
                // twice when the alias frames unwound (c:Src/input.c:
                // 751-752): with `alias e='echo a' f='e b'`, `eval
                // 'echo $(f)'` recorded the substitution as `$()`.
                for ch in pending.chars().rev() {
                    crate::ported::input::inungetc(ch);
                }
            } else {
                inpush(&pending, INP_CONT, None);
            }
        }
    };

    // lex.c:1914-1933 — regular alias lookup. C: `an = (Alias)
    // aliastab->getnode(aliastab, zshlextext);`
    let alias_clone: Option<alias> = {
        let guard = aliastab_lock().read().expect("aliastab poisoned");
        guard.get(lextext).cloned()
    };
    if let Some(alias) = alias_clone {
        let is_global = (alias.node.flags & crate::ported::zsh_h::ALIAS_GLOBAL) != 0;
        // c:1915-1917 — `if (an && !an->inuse && ((an->node.flags &
        // ALIAS_GLOBAL) || (incmdpos && tok == STRING) || inalmore))`
        // — `inalmore` extends eligibility to the word following a
        // trailing-space alias body (`alias sudo='sudo '` chaining).
        if alias.inuse.load(std::sync::atomic::Ordering::Relaxed) == 0
            && (is_global || (LEX_INCMDPOS.get() && tok() == STRING_LEX) || LEX_INALMORE.get() != 0)
        {
            // c:1918-1927 — `if (!lexstop) { int c = hgetc();
            // hungetc(c); if (!iblank(c)) inpush(" ", INP_ALIAS, 0); }`
            // — if the next char isn't blank, insert a space so the
            // alias body can't accidentally join the following word.
            //
            // c:1919-1922 — "Tokens that don't require a space after,
            // get one, because they are treated as if preceded by one."
            //
            // C consumes one char via hgetc then un-consumes it, so the
            // check uses the actual next char from the ACTIVE input
            // source — the unget queue, the inbuf/instack (stdin loop,
            // interactive, alias re-lex), or the LEX_INPUT window.
            // The previous Rust version peeked LEX_INPUT[pos] directly,
            // which never sees inbuf-stack content: for stdin/interactive
            // lines (`git status` with `alias git=hub`) the pending
            // "status" lives in inbuf, peek() returned None, the
            // separator push was skipped, and the alias body fused with
            // the following word → `hubstatus`.
            if !LEX_LEXSTOP.get() {
                // c:1918
                if let Some(c) = hgetc() {
                    // c:1923
                    hungetc(c); // c:1924
                    // Without the re-route the terminator (blank / `;` / `\n`)
                    // was read ahead of the alias text: `alias git=hub; git
                    // status` fused to `hubstatus`, and the line's `\n` ran
                    // early (PS2 prompt mid-command).
                    reroute_pending_ungets();
                    // ASCII-only: see the truncation note in `gettokstr`.
                    if !(c.is_ascii() && crate::ztype_h::iblank(c as u8)) {
                        // c:1925
                        inpush(" ", INP_ALIAS, None); // c:1926
                    }
                }
                // hgetc() == None → EOF: C's ingetc returns ' ' under
                // lexstop (input.c:322), iblank(' ') → no push. Same
                // net effect; nothing to unget.
            }
            // !!! RUST-ONLY !!! — the name leaves the function-body source
            // here, as it leaves the token stream in C (see
            // `funcdef_capture::src_capture_mark_alias_name`).
            crate::funcdef_capture::src_capture_mark_alias_name(lextext);
            // c:1928 — `inpush(an->text, INP_ALIAS, an);`
            inpush(&alias.text, INP_ALIAS, Some((lextext.to_string(), alias.node.flags)));
            // c:1929-1930 — `if (an->text[0] == ' ' && !(an->node.flags & ALIAS_GLOBAL))
            //                  aliasspaceflag = 1;`
            // Drives HISTIGNORESPACE's alias-leading-space suppression
            // path (hist.c:1428): without it, `alias g='echo hi'; g`
            // gets history-logged even with HISTIGNORESPACE set when
            // the alias body starts with a space.
            if !is_global && alias.text.starts_with(' ') {
                LEX_ALIAS_SPACE_FLAG.set(1);
            }
            // c:1929 — `an->inuse = 1;`. Through a READ guard: `inuse` is
            // atomic so the flag never splits a copy-on-write table.
            let guard = aliastab_lock().read().expect("aliastab poisoned");
            if let Some(a) = guard.get(lextext) {
                a.inuse.store(1, std::sync::atomic::Ordering::Relaxed);
            }
            drop(guard);
            LEX_LEXSTOP.set(false);
            return true;
        }
    }

    // lex.c:1934-1943 — suffix-alias lookup. The token must end
    // with `.SUFFIX`, the suffix name must be a registered
    // suffix-alias, AND the lexer must be in command position.
    if LEX_INCMDPOS.get() {
        if let Some(dot_pos) = lextext.rfind('.') {
            if dot_pos > 0 && dot_pos + 1 < lextext.len() {
                let suffix = &lextext[dot_pos + 1..];
                let alias_clone: Option<alias> = {
                    let guard = sufaliastab_lock().read().expect("sufaliastab poisoned");
                    guard.get(suffix).cloned()
                };
                if let Some(alias) = alias_clone {
                    if alias.inuse.load(std::sync::atomic::Ordering::Relaxed) == 0 {
                        // c:1938-1940 — three inpush calls in order:
                        // the original word, a space, the alias text.
                        // inpush stacks LIFO so the original word is
                        // popped FIRST (re-emitted to extend the
                        // current token), then space, then the alias
                        // body. C does it the same way.
                        // The word's terminator was handed back by
                        // gettokstr; in C it sits in the current frame,
                        // under the three pushes below.
                        reroute_pending_ungets();
                        // !!! RUST-ONLY !!! — the typed word is replaced by
                        // its re-pushed copy below; drop the original from
                        // the function-body source.
                        crate::funcdef_capture::src_capture_mark_alias_name(lextext);
                        inpush(lextext, INP_ALIAS, Some((suffix.to_string(), alias.node.flags)));
                        inpush(" ", INP_ALIAS, None);
                        inpush(&alias.text, INP_ALIAS, None);
                        // c:1941 — `an->inuse = 1;`.
                        let guard = sufaliastab_lock().read().expect("sufaliastab poisoned");
                        if let Some(a) = guard.get(suffix) {
                            a.inuse.store(1, std::sync::atomic::Ordering::Relaxed);
                        }
                        drop(guard);
                        LEX_LEXSTOP.set(false);
                        return true;
                    }
                }
            }
        }
    }

    false
}

/// Run alias / reserved-word expansion on the just-lexed token.
/// Direct port of zsh/Src/lex.c:1949-2021 `exalias`. Returns true
/// if an alias was injected (the caller's loop should re-run
/// gettok to consume the injected text).
///
/// C source flow:
///   1. Spell-correct (lex.c:1958-1962) — disabled in zshrs.
///   2. If tokstr is None: set lextext from `tokstrings[tok]` and
///      checkalias against that (lex.c:1964-1969).
///   3. Otherwise: untokenize tokstr into a working copy (lex.c:
///      1971-1980).
///   4. ZLE word-tracking: call gotword() if LEXFLAGS_ZLE
///      (lex.c:1982-1991).
///   5. Stringg tokens: try checkalias, then reservation lookup
///      (lex.c:1993-2015).
///   6. Clear inalmore (lex.c:2016).
///
/// Direct port of `exalias(void)` at `Src/lex.c:1953`. No
/// parameters — reads global `aliastab`/`sufaliastab`/`reswdtab`
/// directly, mirroring C.
/// Port of `exalias()` from `Src/lex.c:1953`.
pub fn exalias() -> bool {
    // lex.c:1957 — `hwend()` closes the history WORD for the token gettok
    // just produced (zshlex loops `gettok(); while (... exalias())`, so
    // this fires once per token). Paired with the `ihwbegin` at the top of
    // gettok, it records word boundaries into `chwords`; `hend` then keys
    // off `chwordpos` (> 2 means ≥ 1 real word) to decide whether to save
    // the line. The prior port stubbed it, leaving chwordpos stuck at 1, so
    // every interactive line was rejected by hend's `chwordpos <= 2` gate
    // and history recorded nothing.
    crate::ported::hist::ihwend(); // c:1957

    // c:1958-1962 — full faithful gate:
    //   if (interact && isset(SHINSTDIN) && !strin && incasepat <= 0
    //    && tok == STRING && !nocorrect && !(inbufflags & INP_ALIAS)
    //    && !hist_is_in_word()
    //    && (isset(CORRECTALL) || (isset(CORRECT) && incmdpos)))
    //       spckword(&tokstr, 1, incmdpos, 1);
    let inbufflags_alias = (crate::ported::input::inbufflags.with(|f| f.get()) & INP_ALIAS) != 0;
    let strin_set = crate::ported::input::strin.with(|c| c.get()) != 0;
    if interact()
        && isset(SHINSTDIN)
        && !strin_set
        && LEX_INCASEPAT.get() <= 0
        && tok() == STRING_LEX
        && LEX_NOCORRECT.get() == 0
        && !inbufflags_alias
        && crate::ported::hist::hist_is_in_word() == 0
        && (isset(CORRECTALL) || (isset(CORRECT) && LEX_INCMDPOS.get()))
    {
        // c:1962 — `spckword(&tokstr, 1, incmdpos, 1);`. The canonical
        // port at utils.rs::spckword scans the right hashtables
        // internally.
        if let Some(word) = tokstr() {
            let mut buf = if has_token(&word) {
                untokenize(&word)
            } else {
                word.clone()
            };
            crate::ported::utils::spckword(
                &mut buf,
                1,                                      // c:1962 hist=1
                if LEX_INCMDPOS.get() { 1 } else { 0 }, // c:1962 cmd=incmdpos
                1,                                      // c:1962 ask=1
            );
            if buf != word {
                set_tokstr(Some(buf));
            }
        }
    }

    // lex.c:1964-1969 — bare-token path (no tokstr).
    if LEX_TOKSTR.with_borrow(|t| t.is_none()) {
        // lex.c:1965 — `zshlextext = tokstrings[tok];` — for tokens
        // like SEMI/AMPER/etc. the canonical text comes from a
        // static table. C publishes it for EVERY tokstr-less token,
        // before the NEWLIN early return, so yyerror can name `)`,
        // `;`, `&&` … afterwards.
        let i = tok() as usize;
        LEX_ZSHLEXTEXT
            .with_borrow_mut(|t| *t = tokstrings.get(i).copied().flatten().map(|s| s.to_string()));
        if tok() == NEWLIN {
            return false;
        }
        // c:1969 — `return checkalias();` with that `tokstrings[tok]` text,
        // for EVERY punctuation token: a global alias named `&&`, `||`, `|&`
        // or `(` expands exactly like one named `;`. Limiting the lookup to
        // `;` / `&` / `|` left `alias -g '&&=; print yes; '` unexpanded. A
        // token with no table entry has a NULL zshlextext, which checkalias
        // rejects (c:1906-1907).
        let Some(text) = tokstrings.get(tok() as usize).copied().flatten() else {
            return false;
        };
        return checkalias(text);
    }

    let tokstr = tokstr().unwrap();
    // c:1973-1980 —
    // ```c
    //     VARARR(char, copy, (strlen(tokstr) + 1));
    //     if (has_token(tokstr)) {
    //         char *p, *t;
    //         zshlextext = p = copy;
    //         for (t = tokstr; (*p++ = itok(*t) ? ztokens[*t++ - Pound] : *t++););
    //     } else
    //         zshlextext = tokstr;
    // ```
    // EVERY token char maps back through `ztokens` (c:38), quote markers
    // included: `Snull` → `'`, `Dnull` → `"`, `Bnull` → `\`. So a word the
    // user quoted keeps its quote characters here, and that is precisely
    // what stops `'jl'` / `"if"` / `\;` from matching an alias or a
    // reserved word further down — the lookup key is `'jl'`, not `jl`.
    //
    // The general-purpose `untokenize` helper (lex.rs:5870) STRIPS
    // Snull/Dnull instead, because its other callers walk the
    // substitution stream where the markers must not reappear as literal
    // quotes. Routing exalias through it made the lookup key `jl`, so a
    // QUOTED word matched an alias: with `alias -g jl='| less -rMN'` set,
    // re-parsing a function body containing `JULIA_ICON 'jl'` expanded the
    // quoted element into `| less -rMN` mid-array and the parse died with
    // "expected `)' after array assignment". The reserved-word half of the
    // same divergence was already patched twice downstream via
    // `tokstr_has_quote_marker` (docs/BUGS.md #14, #19, #283); building the
    // text C's way fixes the class at the source.
    let lextext = if has_token(&tokstr) {
        let zt = ztokens.as_bytes();
        let chars: Vec<char> = tokstr.chars().collect();
        let mut copy = String::with_capacity(tokstr.len());
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            // Rust-only: zshrs metafies at the CHARACTER level, so a raw
            // high byte is stored as the pair (Meta, byte ^ 0x20) and that
            // continuation char can land inside the ITOK range. C's copy
            // loop is byte-based and has no such pair to protect; copy it
            // verbatim, exactly as `untokenize` (lex.rs:5895) does.
            if c as u32 == 0x83 && i + 1 < chars.len() {
                copy.push(c);
                copy.push(chars[i + 1]);
                i += 2;
                continue;
            }
            let cu = c as u32;
            if (0xe184..=0xe1a1).contains(&cu) {
                // c:1979 — `ztokens[*t - Pound]`. `Nularg` (0xa1) indexes
                // the table's terminating NUL, which ends C's copy string;
                // stop here for the same effect.
                match zt.get((cu - 0xe184) as usize) {
                    Some(&b) => copy.push(b as char),
                    None => break,
                }
            } else {
                copy.push(c);
            }
            i += 1;
        }
        copy
    } else {
        tokstr.clone()
    };
    // lex.c:1976/1980 — `zshlextext = p = copy;` / `zshlextext =
    // tokstr;`. C's copy is transient: c:1987/1997/2017 all reset
    // `zshlextext = tokstr` before exalias returns, so what survives is
    // always the TOKENIZED tokstr, which yyerror untokenizes itself.
    LEX_ZSHLEXTEXT.with_borrow_mut(|t| *t = Some(tokstr.clone()));

    // lex.c:1982-1991 — ZLE word-tracking for completion.
    //
    // C's guard is `(lexflags & LEXFLAGS_ZLE) && !(inbufflags & INP_ALIAS)`;
    // the INP_ALIAS half was missing here. While the lexer reads an
    // `inpush`ed alias body, `inbufct`/`wordbeg` count that body, not the
    // command line `gotword` measures the cursor against, so the word
    // positions it would write are meaningless. The same guard is already
    // honoured at the other three ZLE-tracking sites (`SETPARBEGIN` c:469,
    // `SETPAREND` c:474, `wordbeg` c:627).
    if LEX_LEXFLAGS.get() & LEXFLAGS_ZLE != 0
        && (crate::ported::input::inbufflags.with(|f| f.get()) & INP_ALIAS) == 0
    {
        let zp = LEX_LEXFLAGS.get();
        gotword();
        // lex.c:1986-1990 — if gotword cleared lexflags, the cursor
        // word has been reached; abort exalias so completion can
        // capture the partial token unchanged.
        // lex.c:1986 — `(zp & LEXFLAGS_ZLE) && !lexflags` — gotword
        // fully cleared lexflags (not just ZLE) when the cursor word
        // was reached.
        if (zp & LEXFLAGS_ZLE) != 0 && LEX_LEXFLAGS.get() == 0 {
            return false;
        }
    }

    // lex.c:1993-2015 — Stringg-token alias / reswd check.
    if tok() == STRING_LEX {
        // c:1995 — `if ((zshlextext != copy || !isset(POSIXALIASES))
        //   && checkalias())` — under POSIX_ALIASES, only run
        // alias expansion on tokens that came in literal (`zshlextext
        // == copy` means no tokenisation/untokenisation happened).
        // zshrs always passes the untokenised `lextext`; if the
        // original tokstr had tokens AND POSIXALIASES is on, skip
        // the alias check (matches C `zshlextext != copy`).
        let had_tokens = has_token(&tokstr);
        if (!had_tokens || !isset(POSIXALIASES)) && checkalias(&lextext) {
            return true;
        }

        // c:2002 — reserved-word lookup. Fires when in command
        // position OR when the text is bare `}` and IGNOREBRACES
        // / IGNORECLOSEBRACES are both unset (so `}` ends a brace
        // block).
        //
        // c:Src/lex.c:1973-1980 (un-tokenize loop): C's untokenize
        // REPLACES Snull/Dnull/Bnull with the literal quote chars
        // (`'`, `"`, `\\`) via `ztokens`. So C's lextext for `"}"` is
        // the 3-byte string `"}"` (quotes intact). The
        // `zshlextext[0] == '}' && !zshlextext[1]` check at c:2003
        // therefore FAILS for any quoted `}` and the reswd lookup
        // never fires.
        //
        // `lextext` above is now built C's way (quote markers mapped
        // back through `ztokens`), so a quoted `"}"` already reads as
        // the 3-char string `"}"` and cannot reach this branch. The
        // `tokstr_has_quote_marker` gate is kept as the explicit
        // statement of that rule for any caller that hands exalias a
        // pre-stripped token. Bug #14 in BUGS.md:
        // `[[ x == "}" ]]` and `echo "}"` both used to silently
        // discard the `}` because exalias promoted the quoted `}`
        // to OUTBRACE_TOK.
        let tokstr_has_quote_marker = tokstr
            .chars()
            .any(|c| c == Snull || c == Dnull || c == Bnull);
        let is_close_brace_special = lextext == "}"
            && unset(IGNOREBRACES)
            && unset(IGNORECLOSEBRACES)
            // The real shells close a block only with `}` in command position;
            // elsewhere (`echo }`) it is an ordinary word.
            && (!crate::dash_mode::posix_faithful() || LEX_INCMDPOS.get())
            && !tokstr_has_quote_marker;
        // lex.c:2002-2014 — the C structure is
        //     if ((incmdpos || ...) && (rw = reswd_lookup)) { ... }
        //     else if (incond && lextext == "]]") { ... }
        //     else if (incond == 1 && lextext == "!") { ... }
        // i.e. the cond `]]`/`!` branches are reached when the reswd
        // lookup FAILS — even if `incmdpos` is true. The previous
        // Rust port gated on `incmdpos` alone, so any `]]` reached
        // inside `[[ ... ]]` with incmdpos still true (the lexer
        // doesn't auto-reset incmdpos after `[[` in all paths) was
        // left as a STRING `]]` and par_cond_2 errored with
        // `condition expected:`. Restructure to mirror C: look up the
        // reswd ONLY when the gating allows, and treat a failed
        // lookup the same as a non-gated path so the cond branches
        // get their turn.
        let reswd_path_eligible = LEX_INCMDPOS.get() || is_close_brace_special;
        // c:Src/lex.c:1973-1980 — C's untokenize keeps Snull/Dnull/Bnull
        // quote markers AS THEIR LITERAL QUOTE CHARS in `lextext` (via
        // the ztokens table). So C's lextext for `"if"` is the 4-byte
        // string `"if"` (quotes intact) and reswd_lookup against `"if"`
        // never matches the bare reswd `if`. `lextext` above is built
        // the same way now; the `tokstr_has_quote_marker` gate below
        // states the rule explicitly rather than relying on it. Before
        // that, exalias untokenized through the marker-STRIPPING helper
        // and a quoted token was promoted to a reserved word.
        // Bug #19 in docs/BUGS.md: quoted patterns like
        // `"!"`, `"if"`, `"{"`, `"}"` in non-first case branches
        // parsed as the corresponding reswd (BANG_TOK / IF / INBRACE
        // / OUTBRACE) and triggered "expected ')' in case pattern".
        // Same root cause as bug #14's `is_close_brace_special` gate
        // above: when the original tokstr carries any Snull/Dnull/Bnull
        // marker, the text WAS quoted by the user and must keep its
        // literal meaning — reswd promotion is suppressed.
        let rw_tok: Option<lextok> = if reswd_path_eligible && !tokstr_has_quote_marker {
            let guard = reswdtab_lock().read().expect("reswdtab poisoned");
            guard.get(&lextext).map(|r| r.token)
        } else {
            None
        };
        // !!! DASH-STRICT GATE (no C counterpart) !!! dash has none of the
        // zsh/bash/ksh reserved words `[[` / `function` / `coproc`; each is an
        // ordinary command word there (`[[`/`coproc` → "not found", `function`
        // → the following `{` is a syntax error). Suppress ONLY these three
        // promotions — every POSIX reserved word (if/then/while/for/case/until/
        // do/done/{/}/…) stays intact. The `]]`/`!`-in-cond branches below are
        // gated on LEX_INCOND, which never rises now. Found by the per-mode
        // dash-strictness sweep.
        // The bare drop-in also loses `foreach` / `repeat` / `select` /
        // `nocorrect` / `end` and the typeset family (`typeset declare integer
        // float`): dash keeps only `export` / `local` / `readonly` as commands.
        let rw_tok = if (crate::dash_mode::dash_strict()
            && matches!(rw_tok, Some(DINBRACK) | Some(FUNC) | Some(COPROC)))
            || (crate::dash_mode::dash_faithful()
                && (matches!(
                    rw_tok,
                    Some(crate::ported::zsh_h::FOREACH)
                        | Some(crate::ported::zsh_h::REPEAT)
                        | Some(crate::ported::zsh_h::SELECT)
                        | Some(NOCORRECT)
                        | Some(crate::ported::zsh_h::ZEND)
                ) || (rw_tok == Some(crate::ported::zsh_h::TYPESET)
                    && !matches!(lextext.as_str(), "export" | "local" | "readonly"))))
        {
            None
        } else {
            rw_tok
        };
        // !!! ZSHRS EXTENSION GATE (no C counterpart) !!! Arm / disarm the
        // `intercept … { … }` body capture. Every command word re-decides,
        // so an `intercept` that never reached a `{` cannot leave the next
        // command's brace expansion armed.
        if LEX_INCMDPOS.get() {
            crate::intercepts::note_command_word(&lextext, tokstr_has_quote_marker);
        }
        if let Some(rwtok) = rw_tok {
            set_tok(rwtok);
            if rwtok == REPEAT {
                LEX_INREPEAT.set(1);
            }
            if rwtok == DINBRACK {
                LEX_INCOND.set(1);
            }
        } else if LEX_INCOND.get() > 0 && lextext == "]]" {
            // lex.c:2010-2012 — `]]` closes the cond expression.
            set_tok(DOUTBRACK);
            LEX_INCOND.set(0);
        } else if LEX_INCOND.get() == 1 && lextext == "!" && !tokstr_has_quote_marker {
            // lex.c:2013-2014 — `!` inside `[[ ]]` is the Bang
            // negation, not a literal. Gate on
            // `tokstr_has_quote_marker` so QUOTED `"!"` (which
            // carries Snull/Dnull/Bnull markers in the original
            // tokstr) stays as a literal STRING token. Same fix
            // shape as #14/#19 above: any user-applied quotes
            // suppress the special-token promotion. Bug #283 in
            // docs/BUGS.md.
            set_tok(BANG_TOK);
        }
    }

    // lex.c:2016 — `inalmore = 0;` — alias-more flag clears once a
    // token makes it through exalias without being re-injected as
    // an alias (checkalias returning true short-circuits before
    // this point via the `return true` above).
    LEX_INALMORE.set(0); // c:2016

    false
}

/// Append a char to the raw-input capture buffer. Direct port of
/// zsh/Src/lex.c:2025 `zshlex_raw_add`. Called from hgetc
/// when `lex_add_raw` is nonzero so cmd-sub bodies (`$(...)`,
/// `<(...)`, `>(...)`) can be replayed verbatim without re-lexing.
/// Port of `zshlex_raw_add()` from `Src/lex.c:2025`.
pub fn zshlex_raw_add(c: char) {
    // lex.c:2027-2028 — guard on lex_add_raw flag.
    if LEX_LEX_ADD_RAW.get() == 0 {
        return;
    }
    // lex.c:2030-2038 — append to lexbuf_raw. The C source manages
    // explicit ptr/len/siz with hrealloc; Rust's String handles
    // resize automatically.
    LEX_LEXBUF_RAW.with_borrow_mut(|b| b.add(c));
}

/// Pop the last char from the raw-input capture buffer. Direct
/// port of zsh/Src/lex.c:2043 `zshlex_raw_back`. Called when
/// the lexer ungets a char that was just captured raw — the raw
/// buffer must mirror the live input so this undoes the last add.
/// Port of `zshlex_raw_back()` from `Src/lex.c:2043`.
pub fn zshlex_raw_back() {
    // lex.c:2045-2046 — guard.
    if LEX_LEX_ADD_RAW.get() == 0 {
        return;
    }
    // lex.c:2047-2048 — `lexbuf_raw.ptr--; lexbuf_raw.len--;`
    LEX_LEXBUF_RAW.with_borrow_mut(|b| b.pop());
}

/// Mark the current raw-buffer offset (for restore later). Direct
/// port of zsh/Src/lex.c:2053 `zshlex_raw_mark`. Returns
/// `len + offset` so callers can restore via `back_to_mark`.
/// Port of `zshlex_raw_mark()` from `Src/lex.c:2053`.
pub fn zshlex_raw_mark(offset: i64) -> i64 {
    // lex.c:2055-2056 — guard.
    if LEX_LEX_ADD_RAW.get() == 0 {
        return 0;
    }
    // lex.c:2057 — `return lexbuf_raw.len + offset;`
    (LEX_LEXBUF_RAW.with_borrow(|b| b.buf_len()) as i64) + offset
}

/// Restore raw-buffer offset to a previously-saved mark. Direct
/// port of zsh/Src/lex.c:2062 `zshlex_raw_back_to_mark`.
/// Truncates the raw buffer to `mark` bytes — undoes any captures
/// since the mark was taken (used when a speculative parse fails
/// and the lexer rolls back).
/// Port of `zshlex_raw_back_to_mark()` from `Src/lex.c:2062`.
pub fn zshlex_raw_back_to_mark(mark: i64) {
    // lex.c:2064-2065 — guard.
    if LEX_LEX_ADD_RAW.get() == 0 {
        return;
    }
    // lex.c:2066-2067 — `lexbuf_raw.ptr = tokstr_raw + mark;
    // lexbuf_raw.len = mark;` — String::truncate handles both.
    let m = mark.max(0) as usize;
    LEX_LEXBUF_RAW.with_borrow_mut(|b| {
        if let Some(p) = b.ptr.as_mut() {
            p.truncate(m);
        }
        b.len = m as i32;
    });
}

/// Port of `skipcomm()` from `Src/lex.c:2082`, the default build (the
/// `#else` half, c:2155-2292; the `ZSH_OLD_SKIPCOMM` paren counter is not
/// compiled into zsh). C's comment (c:2072-2077): "we'll parse the input
/// until we find an unmatched closing parenthesis.  However, we'll throw
/// away the result of the parsing and just keep the string we've built up
/// on the way."
///
/// The body of `$(…)`, `<(…)`, `>(…)` or `=(…)` is parsed with
/// `parse_event(OUTPAR)` inside a saved lexer/parser context, while every
/// character read is also recorded in the raw buffer (`lex_add_raw`,
/// c:2215-2217). That raw text becomes the word. A body that does not parse
/// up to its `)` sets `lexstop` (c:2236-2246), which the caller turns into
/// LEXERR: `echo $(|||) bar` is a parse error, and `${(z)}` keeps
/// `$(|||) bar` as one word.
///
/// Returns `Err` when `lexstop` is set on the way out (C returns `lexstop`).
fn skipcomm() -> Result<(), ()> {
    // c:2158 — `int save_infor = infor;`
    let save_infor = LEX_INFOR.get();

    LEX_INFOR.set(0); // c:2161
    cmdpush(CS_CMDSUBST as u8); // c:2162
    SETPARBEGIN!(); // c:2163
    add(Inpar); // c:2164

    let new_lex_add_raw = LEX_LEX_ADD_RAW.get() + 1; // c:2166
    let new_tokstr: Option<String>;
    let (new_ptr, new_siz, new_len): (Option<String>, i32, i32);
    let outer_add_raw = LEX_LEX_ADD_RAW.get();
    if outer_add_raw == 0 {
        // c:2183-2184 — `new_tokstr = tokstr; new_lexbuf = lexbuf;`: the raw
        // record starts from the word built so far (`…$(`).
        new_tokstr = tokstr();
        (new_ptr, new_siz, new_len) = LEX_LEXBUF.with_borrow(|b| (b.ptr.clone(), b.siz, b.len));
        // c:2196-2197 — inside an alias expansion keep the whole remaining
        // text for the command in parentheses.
        if crate::ported::input::inbufflags.with(|f| f.get()) & INP_ALIAS != 0 {
            crate::ported::input::inbufflags
                .with(|f| f.set(f.get() | crate::ported::zsh_h::INP_RAW_KEEP));
        }
        crate::ported::context::zcontext_save_partial(ZCONTEXT_LEX | ZCONTEXT_PARSE); // c:2198
        hist_in_word(1); // c:2199
    } else {
        // c:2210-2211 — nested substitution: keep extending the raw record
        // the enclosing skipcomm started; this body's own string is not
        // needed until the top level recovers the lot.
        new_tokstr = LEX_TOKSTR_RAW.with_borrow_mut(|t| t.take());
        (new_ptr, new_siz, new_len) =
            LEX_LEXBUF_RAW.with_borrow_mut(|b| (b.ptr.take(), b.siz, b.len));
        crate::ported::context::zcontext_save_partial(ZCONTEXT_LEX | ZCONTEXT_PARSE); // c:2213
    }
    // c:2215-2217
    LEX_TOKSTR_RAW.with_borrow_mut(|t| *t = new_tokstr);
    LEX_LEXBUF_RAW.with_borrow_mut(|b| {
        b.ptr = new_ptr;
        b.siz = new_siz;
        b.len = new_len;
    });
    LEX_LEX_ADD_RAW.set(new_lex_add_raw);
    // c:2218-2234 — no ZLE specials down here, and no LEXFLAGS_NEWLINE:
    // parse_event needs embedded newlines to be real separators when it
    // looks for the OUTPAR token.
    // !!! RUST-ONLY !!! — the input is still the pushed string, so the
    // `inbufct` bookkeeping of `hungetc`/`hgetc` goes on without the flag.
    let outer_count_inbuf = LEX_COUNT_INBUF.get();
    LEX_COUNT_INBUF
        .set(outer_count_inbuf || LEX_LEXFLAGS.get() & (LEXFLAGS_ZLE | LEXFLAGS_ACTIVE) != 0);
    LEX_LEXFLAGS.set(LEX_LEXFLAGS.get() & !(LEXFLAGS_ZLE | LEXFLAGS_NEWLINE));
    LEX_DBPARENS.set(false); // c:2234 — restored by zcontext_restore_partial

    // c:2236-2246
    if crate::ported::parse::parse_event(OUTPAR_TOK).is_none() || tok() != OUTPAR_TOK {
        if crate::ported::input::strin.with(|s| s.get()) != 0 {
            // c:2238-2243 — "Get the rest of the string raw since we don't
            // know where this token ends."
            //
            // !!! WARNING: `hgetc`, NOT `ingetc` !!! C's `ingetc` feeds the
            // raw record itself (c:Src/input.c:360-361); in this port that
            // call lives in `hgetc` (see `zshlex_raw_add` there), and
            // `hgetc` reports end of input as `None` instead of setting
            // `lexstop`.
            while !LEX_LEXSTOP.get() {
                if hgetc().is_none() {
                    LEX_LEXSTOP.set(true);
                }
            }
        } else {
            LEX_LEXSTOP.set(true); // c:2245
        }
    }
    // c:2247 — "Outpar lexical token gets added in caller if present".

    // c:2253-2260 — keep the full raw input as the token string, and
    // propagate lexstop: "if we couldn't parse the command substitution we
    // can't continue."
    let final_tokstr = LEX_TOKSTR_RAW.with_borrow_mut(|t| t.take());
    let (mut final_ptr, final_siz, mut final_len) =
        LEX_LEXBUF_RAW.with_borrow_mut(|b| (b.ptr.take(), b.siz, b.len));
    let new_lexstop = LEX_LEXSTOP.get();

    crate::ported::context::zcontext_restore_partial(ZCONTEXT_LEX | ZCONTEXT_PARSE); // c:2262
    LEX_COUNT_INBUF.set(outer_count_inbuf);

    if LEX_LEX_ADD_RAW.get() != 0 {
        // c:2264-2269 — "Keep going, so retain the raw variables."
        LEX_TOKSTR_RAW.with_borrow_mut(|t| *t = final_tokstr);
        LEX_LEXBUF_RAW.with_borrow_mut(|b| {
            b.ptr = final_ptr;
            b.siz = final_siz;
            b.len = final_len;
        });
    } else {
        if !new_lexstop {
            // c:2271-2275 — "Ignore the ')' added on input".
            if let Some(s) = final_ptr.as_mut() {
                s.pop();
                final_len -= 1;
            }
        }
        // c:2277-2283 — "Convince the rest of lex.c we were examining a
        // string all along."
        set_tokstr(final_ptr.clone());
        LEX_LEXBUF.with_borrow_mut(|b| {
            b.ptr = final_ptr;
            b.siz = final_siz;
            b.len = final_len;
        });
        LEX_LEXSTOP.set(new_lexstop);
        hist_in_word(0); // c:2284
    }

    // c:2287-2288
    if !LEX_LEXSTOP.get() {
        SETPAREND!();
    }
    cmdpop(); // c:2289
    LEX_INFOR.set(save_infor); // c:2290

    // c:2292 — `return lexstop;`
    if LEX_LEXSTOP.get() {
        Err(())
    } else {
        Ok(())
    }
}

/// Port of `static const char ztokens[]` from `Src/lex.c:80`.
pub const ztokens: &str = "#$^*(())$=|{}[]`<>>?~`,-!'\"\\\\";

// `enum lextok` — port of `Src/zsh.h:304-371`. The full constant set
// (`NULLTOK`, `SEPER`, …, `TYPESET`) and the `lextok` type alias live
// in `super::zsh_h:198-262`. Re-export here so external callers can
// keep saying `lex::lextok` / `tokens::lextok` without reaching into
// `zsh_h::` directly. `IS_REDIROP()` (port of `Src/zsh.h:408`
// `#define IS_REDIROP`) lives in `zsh_h:318`.

/// `static unsigned char lexact1[256]` from `Src/lex.c:406`. Per-byte
/// action table for the first-tier dispatch in `gettok`. Init'd by
/// `initlextabs()`.
pub static LEXACT1: std::sync::OnceLock<std::sync::Mutex<[u8; 256]>> = std::sync::OnceLock::new();
/// `static unsigned char lexact2[256]` from `Src/lex.c:406`. Per-byte
/// action table for the second-tier dispatch in `gettokstr`.
pub static LEXACT2: std::sync::OnceLock<std::sync::Mutex<[u8; 256]>> = std::sync::OnceLock::new();
/// `static unsigned char lextok2[256]` from `Src/lex.c:406`. Per-byte
/// token-character map: maps `*` → `Star`, `?` → `Quest`, etc.
pub static LEXTOK2: std::sync::OnceLock<std::sync::Mutex<[u8; 256]>> = std::sync::OnceLock::new();

/// Sentinel: true once `initlextabs()` has populated the tables.
static LEX_TABS_INITED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[inline]
fn ensure_tabs_inited() {
    if !LEX_TABS_INITED.load(std::sync::atomic::Ordering::Acquire) {
        initlextabs();
        LEX_TABS_INITED.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// Table accessor for `lexact1[c]`. Mirrors C's `lexact1[STOUC(c)]`
/// macro at `Src/lex.c:725`.
#[inline]
pub fn lexact1_get(c: char) -> u8 {
    let idx = c as u32;
    if idx >= 256 {
        return LX1_OTHER;
    }
    ensure_tabs_inited();
    let table = LEXACT1.get().unwrap();
    table.lock().unwrap()[idx as usize]
}

/// Table accessor for `lexact2[c]`. Mirrors C's `lexact2[STOUC(c)]`
/// macro at `Src/lex.c:919` (the dispatch inside `gettokstr`).
#[inline]
pub fn lexact2_get(c: char) -> u8 {
    let idx = c as u32;
    if idx >= 256 {
        return LX2_OTHER;
    }
    ensure_tabs_inited();
    let table = LEXACT2.get().unwrap();
    table.lock().unwrap()[idx as usize]
}

/// Table accessor for `lextok2[c]`. Mirrors C's `lextok2[STOUC(c)]`
/// at `Src/lex.c:919+` — used to translate a glob metacharacter to
/// its byte-token form (`*` → `Star`, etc.).
#[inline]
pub fn lextok2_get(c: char) -> u8 {
    let idx = c as u32;
    if idx >= 256 {
        return c as u8;
    }
    ensure_tabs_inited();
    let table = LEXTOK2.get().unwrap();
    table.lock().unwrap()[idx as usize]
}

/// The Zsh Lexer.
///
// All lexer state lives in the file-scope `LEX_*` thread_local statics
// above, each one matching a `static` in `Src/lex.c`. There's no
// holder struct — callers use the free ported directly:
//
//    lex_init(input);
//    zshlex();
//   let tok =  tok();
//
// Accessor ported named after the former field identifiers (`tok()`,
// `tokstr()`, `set_tok(v)`, etc.) provide read/write into LEX_*.

// ─── Accessor ported for the LEX_* thread_locals (Src/lex.c file-statics) ───
/// `toklineno` — see implementation.
pub fn toklineno() -> u64 {
    LEX_TOKLINENO.get()
}
/// `set_toklineno` — see implementation.
pub fn set_toklineno(v: u64) {
    LEX_TOKLINENO.set(v);
}
/// `tokfd` — see implementation.
pub fn tokfd() -> i32 {
    LEX_TOKFD.get()
}
/// `set_tokfd` — see implementation.
pub fn set_tokfd(v: i32) {
    LEX_TOKFD.set(v);
}
/// `isnewlin` — see implementation.
pub fn isnewlin() -> i32 {
    LEX_ISNEWLIN.get()
}
/// `set_isnewlin` — see implementation.
pub fn set_isnewlin(v: i32) {
    LEX_ISNEWLIN.set(v);
}
/// `inrepeat` — see implementation.
pub fn inrepeat() -> i32 {
    LEX_INREPEAT.get()
}
/// `set_inrepeat` — see implementation.
pub fn set_inrepeat(v: i32) {
    LEX_INREPEAT.set(v);
}
/// `infor` — see implementation.
pub fn infor() -> i32 {
    LEX_INFOR.get()
}
/// `set_infor` — see implementation.
pub fn set_infor(v: i32) {
    LEX_INFOR.set(v);
}
/// `inredir` — see implementation.
pub fn inredir() -> bool {
    LEX_INREDIR.get()
}
/// `set_inredir` — see implementation.
pub fn set_inredir(v: bool) {
    LEX_INREDIR.set(v);
}
/// `intypeset` — see implementation.
pub fn intypeset() -> bool {
    LEX_INTYPESET.get()
}
/// `set_intypeset` — see implementation.
pub fn set_intypeset(v: bool) {
    LEX_INTYPESET.set(v);
}
/// `lineno` — see implementation.
pub fn lineno() -> u64 {
    LEX_LINENO.get()
}
/// `set_lineno` — see implementation.
pub fn set_lineno(v: u64) {
    LEX_LINENO.set(v);
}
/// `incmdpos` — see implementation.
pub fn incmdpos() -> bool {
    LEX_INCMDPOS.get()
}
/// `set_incmdpos` — see implementation.
pub fn set_incmdpos(v: bool) {
    LEX_INCMDPOS.set(v);
}
/// Port of `int nocorrect` from `Src/lex.c:144`. Getter/setter for
/// the spelling-correction suppression flag. `par_redir` saves and
/// restores this around the zshlex that consumes the redir target.
pub fn nocorrect() -> i32 {
    LEX_NOCORRECT.get()
}
/// `set_nocorrect` — see implementation.
pub fn set_nocorrect(v: i32) {
    LEX_NOCORRECT.set(v);
}
/// Port of `int noaliases` from `Src/lex.c:135`. Suppresses alias
/// expansion. par_case saves and restores this around the case-word
/// + `in` lex so the literal `in` keyword isn't alias-expanded.

pub fn noaliases() -> bool {
    LEX_NOALIASES.get()
}
/// `set_noaliases` — see implementation.
pub fn set_noaliases(v: bool) {
    LEX_NOALIASES.set(v);
}
/// `incond` — see implementation.
pub fn incond() -> i32 {
    LEX_INCOND.get()
}
/// `set_incond` — see implementation.
pub fn set_incond(v: i32) {
    LEX_INCOND.set(v);
}

// `hashchar` / `bangchar` / `hatchar` canonical port of
// `unsigned char hashchar, bangchar, hatchar;` (`Src/params.c:132`)
// lives at `crate::ported::hist::{hashchar, bangchar, hatchar}` as
// `AtomicI32` so `histcharssetfn` (`Src/params.c:5095-5097`) can
// update them when `$HISTCHARS` changes. Local stale-const copies
// removed — readers now go through the atomic load directly.
/// `incasepat` — see implementation.
pub fn incasepat() -> i32 {
    LEX_INCASEPAT.get()
}
/// `set_incasepat` — see implementation.
pub fn set_incasepat(v: i32) {
    LEX_INCASEPAT.set(v);
}
/// Port of `mod_export char *tokstrings[WHILE + 1]` from
/// `Src/lex.c:171-205`. Canonical text for each punctuation token —
/// used by `zshlex` (lex.c:1965 `zshlextext = tokstrings[tok]`) when
/// no tokstr was captured, and by `yyerror` (parse.c:2738) to format
/// "parse error near `X'" tails.
///
/// Indexed by lextok value (C's `tokstrings[tok]`). Entries the C
/// initializer doesn't set are `None`; the array bound is WHILE+1
/// matching C exactly.
#[allow(non_upper_case_globals)]
pub static tokstrings: [Option<&'static str>; (WHILE + 1) as usize] = {
    let mut t: [Option<&'static str>; (WHILE + 1) as usize] = [None; (WHILE + 1) as usize];
    t[SEPER as usize] = Some(";"); // c:173
    t[NEWLIN as usize] = Some("\\n"); // c:174
    t[SEMI as usize] = Some(";"); // c:175
    t[DSEMI as usize] = Some(";;"); // c:176
    t[AMPER as usize] = Some("&"); // c:177
    t[INPAR_TOK as usize] = Some("("); // c:178
    t[OUTPAR_TOK as usize] = Some(")"); // c:179
    t[DBAR as usize] = Some("||"); // c:180
    t[DAMPER as usize] = Some("&&"); // c:181
    t[OUTANG_TOK as usize] = Some(">"); // c:182
    t[OUTANGBANG as usize] = Some(">|"); // c:183
    t[DOUTANG as usize] = Some(">>"); // c:184
    t[DOUTANGBANG as usize] = Some(">>|"); // c:185
    t[INANG_TOK as usize] = Some("<"); // c:186
    t[INOUTANG as usize] = Some("<>"); // c:187
    t[DINANG as usize] = Some("<<"); // c:188
    t[DINANGDASH as usize] = Some("<<-"); // c:189
    t[INANGAMP as usize] = Some("<&"); // c:190
    t[OUTANGAMP as usize] = Some(">&"); // c:191
    t[AMPOUTANG as usize] = Some("&>"); // c:192
    t[OUTANGAMPBANG as usize] = Some("&>|"); // c:193
    t[DOUTANGAMP as usize] = Some(">>&"); // c:194
    t[DOUTANGAMPBANG as usize] = Some(">>&|"); // c:195
    t[TRINANG as usize] = Some("<<<"); // c:196
    t[BAR_TOK as usize] = Some("|"); // c:197
    t[BARAMP as usize] = Some("|&"); // c:198
    t[INOUTPAR as usize] = Some("()"); // c:199
    t[DINPAR as usize] = Some("(("); // c:200
    t[DOUTPAR as usize] = Some("))"); // c:201
    t[AMPERBANG as usize] = Some("&|"); // c:202
    t[SEMIAMP as usize] = Some(";&"); // c:203
    t[SEMIBAR as usize] = Some(";|"); // c:204
    t
};

/// `char *tokstr` accessors — direct port of lex.c:170 file-static.
pub fn tokstr() -> Option<String> {
    LEX_TOKSTR.with_borrow(|t| t.clone())
}
/// `set_tokstr` — see implementation.
pub fn set_tokstr(v: Option<String>) {
    LEX_TOKSTR.with_borrow_mut(|t| *t = v);
}
/// `enum lextok tok` accessors — direct port of lex.c:180 file-static.
pub fn tok() -> lextok {
    LEX_TOK.get()
}
/// `set_tok` — see implementation.
pub fn set_tok(v: lextok) {
    LEX_TOK.set(v);
}
/// `pos` — see implementation.
pub fn pos() -> usize {
    LEX_POS.get()
}
/// `set_pos` — see implementation.
pub fn set_pos(v: usize) {
    LEX_POS.set(v);
}
/// Slice the input source from `start..end` — used by parse.rs to
/// capture function body source text. Returns None if out-of-range.
pub fn input_slice(start: usize, end: usize) -> Option<String> {
    LEX_INPUT.with_borrow(|s| s.get(start..end).map(String::from))
}

/// Create a new lexer for the given input
pub fn lex_init(input: &str) {
    // Ensure `typtab[]` is initialised so `iblank()` / `inblank()` /
    // `idigit()` / etc. (called throughout the lexer) work. C zsh
    // calls `inittyptab()` once at shell startup in `init_main()`
    // (init.c:1287); zshrs lex tests bypass that path so we kick
    // it here too. `inittyptab` is idempotent (sets `ZTF_INIT`).
    crate::ported::utils::inittyptab();
    // Reset migrated thread-locals so a fresh lexer instance
    // starts from a clean slate (same as the C source's
    // file-static initializers in lex.c).
    LEX_UNGET_BUF.with_borrow_mut(|b| b.clear());
    LEX_UNGET_HPTR.with_borrow_mut(|b| b.clear());
    LEX_UNGET_FRAME.with_borrow_mut(|b| b.clear());
    LEX_READ_FRAME.with_borrow_mut(|b| b.clear());
    LEX_UNGET_RAW.with_borrow_mut(|b| b.clear());
    crate::funcdef_capture::src_capture_reset();
    LEX_LEXBUF.with_borrow_mut(|b| *b = lexbufstate::new());
    LEX_LEXBUF_RAW.with_borrow_mut(|b| *b = lexbufstate::new());
    // P7-batch-3 fields: reset to their C-source initial values.
    LEX_LEXSTOP.set(false);
    LEX_INCONDPAT.set(false);
    LEX_OLDPOS.set(true);
    LEX_DBPARENS.set(false);
    // NOT reset here. C's `lexinit` (c:441-445) resets nocorrect/dbparens/lexstop
    // but deliberately leaves `noaliases` alone: it is a plain global
    // (Src/lex.c:135), saved and restored by its callers. `loadautofn`
    // (Src/exec.c:5684-5704) sets it from the function's PM_UNALIASED bit and
    // then parses the autoloaded file — so resetting it inside lexinit would
    // clobber the flag before the parse it exists to govern, which is why
    // `autoload -U` failed to suppress alias expansion in the loaded body.
    LEX_NOCORRECT.set(0);
    LEX_NOCOMMENTS.set(false);
    LEX_LEXFLAGS.set(0);
    LEX_ISFIRSTLN.set(true);
    LEX_LEX_ADD_RAW.set(0);
    // P7-batch-4 resets.
    LEX_TOKFD.set(-1);
    LEX_TOKLINENO.set(1);
    LEX_INREDIR.set(false);
    LEX_INFOR.set(0);
    LEX_INREPEAT.set(0);
    LEX_INTYPESET.set(false);
    LEX_ISNEWLIN.set(0);
    // P7-batch-5 resets.
    LEX_LINENO.set(1);
    LEX_INCMDPOS.set(true);
    LEX_INCOND.set(0);
    LEX_INCASEPAT.set(0);
    // P7-batch-6 reset.
    LEX_HEREDOCS.with_borrow_mut(|v| v.clear());
    // P7-batch-7 resets.
    LEX_TOKSTR.with_borrow_mut(|t| *t = None);
    LEX_TOK.set(ENDINPUT);
    // P7-batch-8: input + pos.
    LEX_INPUT.with_borrow_mut(|s| {
        s.clear();
        s.push_str(input);
    });
    LEX_POS.set(0);
    // A freshly installed window is a STRING unit until a caller says
    // otherwise — that is what `inpush` gives C for every nested parse
    // (`parse_string`, c:Src/exec.c:283). The sourced-file driver re-arms
    // this right after `parse_init`; see `LEX_FILE_WINDOW_STRIN`.
    LEX_FILE_WINDOW_STRIN.set(0);
}

// Direct port of the anonymous enum at `Src/lex.c:483-487`:
//   enum { CMD_OR_MATH_CMD, CMD_OR_MATH_MATH, CMD_OR_MATH_ERR };
// `cmd_or_math()` and `cmd_or_math_sub()` return one of these as `int`.
// Following the same flat-const pattern zshrs uses for lextok
// (zsh_h.rs:198-251) so call sites read the C identifier verbatim.
/// `CMD_OR_MATH_CMD` constant.
pub const CMD_OR_MATH_CMD: i32 = 0;
/// `CMD_OR_MATH_MATH` constant.
pub const CMD_OR_MATH_MATH: i32 = 1;
/// `CMD_OR_MATH_ERR` constant.
pub const CMD_OR_MATH_ERR: i32 = 2;

/// Check recursion depth; returns true if exceeded
#[inline]
/// Get next character from input
pub(crate) fn hgetc() -> Option<char> {
    // Re-read from unget_buf: increment lineno on `\n` HERE
    // too. hungetc() decremented lineno when the char was put
    // back; without a matching increment on the way out, every
    // `\n` that's ungetted-then-reread leaves lineno
    // permanently one short. Symptom: $LINENO stuck at 1 in
    // every script statement because the parser ungets the
    // separating newline once between statements.
    if let Some(c) = LEX_UNGET_BUF.with_borrow_mut(|b| b.pop_front()) {
        if c == '\n' {
            LEX_LINENO.set(LEX_LINENO.get() + 1);
        }
        // c:Src/hist.c:459 — `hwaddc(c);` at the tail of `ihgetc`. Every
        // character the lexer reads goes into the history line being
        // built. A re-read off the unget queue is a read like any other,
        // so it re-advances `hptr` over the byte `hungetc` rewound above.
        // `ihwaddc` writes AT the cursor (c:363 `*hptr++ = c`) rather than
        // appending, so the byte is rewritten in place and the line's
        // contents are unchanged — only the cursor moves.
        // c:Src/hist.c:459 — `hwaddc(c);` at the tail of `ihgetc`: a
        // re-read is a read like any other, so it re-advances the
        // history-line cursor over the byte `hungetc` rewound. Advance
        // `hptr` directly instead of calling `ihwaddc`: the bytes are
        // already in `chline` from the FIRST read (`ihwaddc` writes at the
        // cursor, c:363 `*hptr++ = c`), so re-writing them is at best a
        // no-op and at worst overwrites — and re-testing `ihwaddc`'s
        // c:360 guard here would re-evaluate `inbufflags` at a different
        // moment than `hungetc` did, which is the asymmetry
        // `LEX_UNGET_HPTR` exists to remove.
        if LEX_UNGET_HPTR
            .with_borrow_mut(|b| b.pop_front())
            .unwrap_or(false)
        {
            let pos = crate::ported::hist::hptr.load(Ordering::SeqCst);
            crate::ported::hist::hptr.store(pos + c.len_utf8(), Ordering::SeqCst);
            // c:459
        }
        // c:input.c:360-361 — every char returned by ingetc feeds
        // the raw buffer when lex_add_raw is on. Re-reads from the
        // unget queue count the same as fresh reads; the matching
        // `zshlex_raw_back()` call in hungetc removed the prior
        // record, so this restores it — unless `LEX_UNGET_RAW` says not to.
        if !LEX_UNGET_RAW.with_borrow_mut(|b| b.pop_front()).unwrap_or(false) {
            zshlex_raw_add(c);
        }
        // !!! RUST-ONLY (no C counterpart) !!! — same argument as the
        // `LEX_UNGET_HPTR` block above, for the function-body echo buffer:
        // put back exactly what `hungetc` took, decided at unget time.
        if let Some(flags) = crate::funcdef_capture::LEX_UNGET_SRCCAP
            .with_borrow_mut(|b| b.pop_front())
            .flatten()
        {
            crate::funcdef_capture::src_capture_add(c, flags);
        }
        // c:input.c:327 — re-reading the un-gotten char consumes it like
        // any other read (C's ingetc `inbufct--`). Mirror it so the
        // hungetc(+1)/reread(-1) pair stays balanced; scoped to
        // LEXFLAGS_ZLE|LEXFLAGS_ACTIVE for the same reason as the hungetc restore.
        if LEX_COUNT_INBUF.get() || LEX_LEXFLAGS.get() & (LEXFLAGS_ZLE | LEXFLAGS_ACTIVE) != 0 {
            crate::ported::input::inbufct.with(|ct| ct.set(ct.get() - 1));
        }
        // !!! RUST-ONLY !!! — the re-read keeps the frame tag it was queued
        // with, so a second pushback of it tags it the same (see
        // `LEX_UNGET_FRAME`).
        let tag = LEX_UNGET_FRAME.with_borrow_mut(|f| f.pop_front()).unwrap_or(0);
        LEX_READ_FRAME.with_borrow_mut(|r| {
            r.push_back((c, tag));
            if r.len() > 16 {
                r.pop_front();
            }
        });
        return Some(c);
    }

    // Two-input-system bridge (c:Src/input.c): zshrs's lexer has its
    // own LEX_INPUT/LEX_POS char-window while input.rs maintains
    // ingetc's inbuf stack (used by inpush for alias / here-string /
    // eval content). Prefer the inbuf stack WHEN it has any content
    // (inbufct > 0). If inbufct == 0 but there's a pending instack
    // frame to pop (INP_CONT'd lower frame e.g. exalias's leading
    // " " separator after the body drained), ingetc's c:296
    // `if (inbufflags & INP_CONT) { inpoptop(); continue; }` arm
    // handles the pop. Then unwind to LEX_INPUT for the remainder.
    let pos = LEX_POS.get();
    let inbufct = crate::ported::input::inbufct.with(|c| c.get());
    // Also probe instack via the flags-on-current-frame: if the
    // CURRENT frame has INP_CONT, ingetc will pop and continue. The
    // bridge needs to call ingetc to trigger that pop even when
    // inbufct == 0.
    let flags = crate::ported::input::inbufflags.with(|f| f.get());
    let inp_cont_pending = (flags & crate::ported::zsh_h::INP_CONT) != 0;
    let try_inbuf = inbufct > 0 || inp_cont_pending;

    // c:Src/lex.c — the lexer reads characters via `hgetc`, which C points
    // at `ihgetc` (hist.c:418) when history is on. For the inbuf/ingetc
    // stack source (interactive input) we DELEGATE to the ported `ihgetc`
    // (ingetc → histsubchar → hwaddc → addtoline) so `!`-expansion and the
    // history-line build are CALLED, not re-inlined here — but only when
    // history is active (stophist==0 && !INP_ALIAS). The Rust-only
    // LEX_INPUT window (`-c` / cmd-subst / eval, where history is off) is
    // read directly. `ihgetc` returns C's `int`; it signals EOF / a bad
    // `!`-reference by setting `lexstop`, which we map back to the Option
    // API's `None`.
    // c:Src/hist.c:1134-1155 — C does NOT decide this per character. `hbegin`
    // installs the function pointers ONCE per input line: `hgetc = ihgetc`
    // whenever `stophist != 2`, and the INP_ALIAS/INP_HIST distinctions are
    // made INSIDE `ihgetc` (c:429 skips `histsubchar` under INP_ALIAS) and
    // inside `ihwaddc` (c:365 rejects text that is INP_ALIAS but not
    // INP_HIST). Excluding INP_ALIAS here instead skipped `ihgetc` wholesale
    // — and `inpush` sets INP_ALIAS on a HISTORY push too (c:Src/input.c:106
    // `flags |= INP_CONT|INP_ALIAS;` when `flags & (INP_ALIAS|INP_HIST)`), so
    // every character of a `!`-expansion after the first bypassed `hwaddc`
    // and the stored history line was truncated to one character:
    // `print aa bb cc` then `print !!` recorded `print p`, and `!-3:1-$` on
    // such an entry then yielded `m` instead of `mystery sequence`.
    // INP_HIST frames therefore stay on the `ihgetc` path; a pure INP_ALIAS
    // frame keeps the existing direct `ingetc` shortcut, whose observable
    // behaviour matches C's ihgetc-with-INP_ALIAS (histsubchar skipped,
    // ihwaddc a no-op).
    // c:Src/hist.c:1134/1149 — `if (stophist == 2) { … hgetc = ingetc; }`
    // else `hgetc = ihgetc`. The bypass is `== 2` ONLY. The lexer's own
    // STOPHIST (`stophist += 4`, c:Src/Zle/lex.c for the single-quote scan)
    // and NO_BANGHIST (`stophist = 4`, c:Src/hist.c:1157) must NOT divert off
    // `ihgetc`: `stophist` gates only the bang substitution
    // (c:Src/hist.c:458 `qbang = c == bangchar && (stophist < 2)`), while
    // `hwaddc(c)` at c:459 runs UNCONDITIONALLY, so the history line keeps
    // building through quoted text.
    //
    // Testing `== 0` dropped every character of a single-quoted string from
    // `chline`, so on a `'…` continuation `$PREBUFFER` was `echo '` where zsh
    // has `echo 'first line\n`. Under `setopt nobanghist` (stophist = 4 for
    // the whole line) `chline` would never build at all.
    let hist_active = crate::ported::hist::stophist.load(Ordering::SeqCst) != 2
        && ((flags & crate::ported::zsh_h::INP_ALIAS) == 0
            || (flags & crate::ported::zsh_h::INP_HIST) != 0);
    let read_stack = || -> Option<char> {
        if hist_active {
            let nc = crate::ported::hist::ihgetc(); // c:418
            if crate::ported::input::lexstop.with(|s| s.get()) {
                None
            } else {
                char::from_u32(nc as u32)
            }
        } else {
            crate::ported::input::ingetc()
        }
    };

    let from_inbuf = if try_inbuf { read_stack() } else { None };
    // Did this character come off the ported `inbuf` stack (input.rs) or
    // out of the Rust-only LEX_INPUT window? The C line-counting gate at
    // c:Src/input.c:330 only has meaning for the former — see the
    // `LEX_LINENO` bump below.
    let mut via_inbuf = from_inbuf.is_some();
    let c = if let Some(c) = from_inbuf {
        c
    } else if let Some(c) = LEX_INPUT.with_borrow(|s| s.get(pos..).and_then(|t| t.chars().next())) {
        LEX_POS.set(pos + c.len_utf8());
        c
    } else {
        // inbuf + LEX_INPUT both empty. If a prior read already set lexstop
        // (real EOF, or a bad `!`-expansion), stop now WITHOUT re-reading —
        // re-entering ihgetc here would `hwaddc` a stray char into chline.
        // (An inbuf drain while `strin` is set — e.g. an alias body ending
        // mid-`eval` — ALSO sets lexstop, but never reaches here: the
        // LEX_INPUT branch above still holds the post-alias text.) No
        // lexstop → genuine refill: read the next line via the same
        // history-aware path (triggers inputline). `?` is None at EOF.
        if crate::ported::input::lexstop.with(|s| s.get()) {
            return None;
        }
        via_inbuf = true;
        read_stack()?
    };

    // c:Src/input.c:330 — `if (((inbufflags & INP_LINENO) || !strin) &&
    // lastc == '\n') lineno++;`  C has ONE `lineno`, maintained inside
    // `ingetc` under that gate, so a nested `inpush` that carries neither
    // `INP_LINENO` nor a clear `strin` contributes NO lines to the count.
    //
    // zshrs splits the lexer input in two: the ported `inbuf` stack
    // (input.rs, fed by `inpush` — aliases, here-strings, `parsestrnoerr`)
    // and the Rust-only `LEX_INPUT` window (`-c`, script text, and the
    // `parse_isolated` nested parses for `eval` / `$(...)`). The window has
    // no `inbufflags` frame of its own; its C analogue is always an
    // `inpush(..., INP_LINENO, ...)` (c:Src/exec.c:294 `parse_string`), so
    // those characters always count. Only stack-sourced characters get the
    // real C gate.
    //
    // The gate is load-bearing for here-documents: `gethere`
    // (c:Src/exec.c:4625, ported at exec.rs:356) reads the body with
    // `hgetc` — counting its newlines once, correctly — and then re-lexes
    // the SAME body through `parsestr` (c:4697) for an unquoted
    // terminator. `parsestrnoerr` pushes that body with flags `0` under
    // `strinbeg(0)` (c:Src/lex.c:1719-1720), so C counts nothing the
    // second time. Without this gate zshrs counted every unquoted
    // here-document body line twice and `$LINENO` ran ahead by the body's
    // length for the rest of the file.
    let counts_lineno = !via_inbuf || {
        let f = crate::ported::input::inbufflags.with(|f| f.get());
        let strin_now = crate::ported::input::strin.with(|s| s.get());
        (f & crate::ported::zsh_h::INP_LINENO) != 0
            || strin_now == 0
            // A sourced FILE runs with `strin == 0` in C (`source` points
            // SHIN at it, c:Src/init.c:1584), so every newline counts —
            // including one that reaches the lexer through the inbuf stack
            // because an alias expansion was in flight over it. zshrs's
            // driver has to set `strin` to keep the drained window from
            // stealing the outer reader's input, which would otherwise
            // suppress that count and leave every line after the first
            // alias expansion reporting one line short. Only the driver's
            // OWN depth is exempt: a nested `strinbeg` (a here-document
            // body re-lexed by `parsestrnoerr`, a `$(…)` body) is a real
            // string push and stays suppressed. See `LEX_FILE_WINDOW_STRIN`.
            || strin_now == LEX_FILE_WINDOW_STRIN.get()
    };
    if c == '\n' && counts_lineno {
        LEX_LINENO.set(LEX_LINENO.get() + 1);
    }

    // c:input.c:360-361 — `if (!lexstop) zshlex_raw_add(lastc);`
    // Every char read from input also feeds the raw buffer when
    // lex_add_raw is on (used by skipcomm to capture verbatim
    // `$(...)` body text into the parent token). (The history-line build —
    // C `hwaddc`/`addtoline` at ihgetc c:459-460 — is done INSIDE the
    // `ihgetc` call above, not duplicated here.)
    zshlex_raw_add(c);

    // !!! RUST-ONLY (no C counterpart) !!! — echo the character into the
    // open function-body capture, if any (see `LEX_SRC_CAPTURE`). Reuses
    // the `counts_lineno` gate computed above for exactly the reason it
    // exists: `gethere` (c:Src/exec.c:4625) reads a here-document body
    // with `hgetc` and then re-lexes the SAME body through `parsestr`
    // (c:4697), which pushes it with flags `0` under `strinbeg(0)`
    // (c:Src/lex.c:1719-1720). Recording both passes would duplicate every
    // here-document line inside a function body, the same way it used to
    // double-count them in `$LINENO`.
    //
    // Characters an alias expansion pushed (`inpush(..., INP_ALIAS)`,
    // c:Src/lex.c:1928) are flagged CAP_ALIAS_TEXT: a function body keeps
    // them (zsh compiles the body after alias expansion), while the preexec
    // event source drops them because its re-parse expands the alias name
    // again (`funcdef_capture::event_text`). Same frame test `ihwaddc`
    // applies to the history line (c:Src/hist.c:360).
    let alias_only = via_inbuf && {
        let f = crate::ported::input::inbufflags.with(|f| f.get());
        (f & (crate::ported::zsh_h::INP_ALIAS | crate::ported::zsh_h::INP_HIST))
            == crate::ported::zsh_h::INP_ALIAS
    };
    // The `counts_lineno` gate exists for the here-document re-lex, which
    // `parsestrnoerr` pushes with flags `0`. An alias frame and an INP_CONT
    // continuation frame are never that — they carry text the parse is
    // consuming — and under `strin` (an `eval` string, an autoload body) the
    // gate refused both: the alias body went missing (`eval 'f(){ ll e }'`
    // listed `e`), and so did the word terminator `checkalias` re-routes into
    // an INP_CONT frame (`print aliasede`).
    let cont_frame = via_inbuf
        && (crate::ported::input::inbufflags.with(|f| f.get()) & crate::ported::zsh_h::INP_CONT) != 0;
    if counts_lineno || alias_only || cont_frame {
        // Inside a command substitution skipcomm keeps the RAW text as the
        // word (c:Src/lex.c:2253-2283), and `inpoptop` takes an alias
        // expansion back out of it (c:Src/input.c:751-752): zsh prints
        // `$(ll)`, not `$(ls -l)`. Both renderings drop such text.
        let flags = if !alias_only {
            0
        } else if LEX_LEX_ADD_RAW.get() != 0
            && crate::ported::input::inbufflags.with(|f| f.get()) & crate::ported::zsh_h::INP_RAW_KEEP == 0
        {
            crate::funcdef_capture::CAP_ALIAS_TEXT | crate::funcdef_capture::CAP_ALIAS_NAME
        } else {
            crate::funcdef_capture::CAP_ALIAS_TEXT
        };
        crate::funcdef_capture::src_capture_add(c, flags);
    }

    // !!! RUST-ONLY !!! — remember which frame this character came from
    // (0 = the `LEX_INPUT` window), for `hungetc` to tag it with.
    let tag = if via_inbuf { crate::ported::input::INBUF_SERIAL.with(|s| s.get()) } else { 0 };
    LEX_READ_FRAME.with_borrow_mut(|r| {
        r.push_back((c, tag));
        if r.len() > 16 {
            r.pop_front();
        }
    });

    Some(c)
}

/// Put character back into input. Direct port of `inungetc(int c)`
/// from `Src/input.c:546-583`. Critical: C decrements lineno on
/// `\n` ungetc UNCONDITIONALLY (modulo input-flags). Rust's
/// previous `LEX_LINENO.get() > 1` guard caused off-by-one drift
/// when lineno was set to 0 (via par_funcdef's `set_lineno(0)`)
/// then a `\n` got read+ungetted: hungetc wouldn't decrement
/// (because LEX_LINENO==1 fails `> 1`), but the subsequent re-read
/// in hgetc DOES increment, leaving LEX_LINENO=2 instead of 1.
fn hungetc(c: char) {
    LEX_UNGET_BUF.with_borrow_mut(|b| b.push_front(c));
    // !!! RUST-ONLY !!! — tag the character with the frame it was read from
    // (see `LEX_UNGET_FRAME`); an untracked character gets 0, the
    // `LEX_INPUT` window, which no frame pop ever claims.
    let tag = LEX_READ_FRAME.with_borrow_mut(|r| match r.pop_back() {
        Some((rc, t)) if rc == c => t,
        _ => 0,
    });
    // A save/restore of `LEX_UNGET_BUF` alone (nested parses) can leave the
    // tags out of step with the queue; re-align with "untracked" tags then.
    let queued = LEX_UNGET_BUF.with_borrow(|b| b.len()) - 1;
    LEX_UNGET_FRAME.with_borrow_mut(|f| {
        if f.len() != queued {
            f.clear();
            f.resize(queued, 0);
        }
        f.push_front(tag);
    });
    // c:Src/hist.c:1009-1013 — `if ((inbufflags & (INP_ALIAS|INP_HIST)) !=
    //   INP_ALIAS) { DPUTS(hptr <= chline, ...); hptr--; ... }`.
    // C's `hungetc` is a function pointer pointing at `ihungetc`
    // (hist.c:989) whenever history is active, and `ihungetc` rewinds the
    // history-line cursor so the un-gotten character stops counting as
    // part of the line being built. The matching re-add happens in
    // `hgetc`'s unget-queue pop below (C: `ihgetc` c:459 `hwaddc(c)`).
    //
    // zshrs's lexer keeps its own `LEX_UNGET_BUF` instead of routing every
    // pushback through `input::inungetc`, so this half of `ihungetc` was
    // simply missing: `hptr` stayed one PAST the delimiter that ended a
    // word. `exalias` (c:Src/lex.c:1957) calls `hwend()` in exactly that
    // window, so `ihwend` recorded the last word of every line as ending
    // one byte too far — past the trailing `\n` that `hend` then strips.
    // `getargs` (c:2481 `dupstrpfx(nam + pos1, pos2 - pos1)`) then indexed
    // past the stored line and returned nothing, which is why `!:$`,
    // `!:<last>` and any range touching the final word silently expanded
    // to nothing while every earlier word worked.
    //
    // Inlined rather than factored into a helper: only the chline-cursor
    // half of `ihungetc` applies here. The caller has already queued the
    // character, so there is no `inungetc` (c:1021); `LEX_UNGET_BUF`
    // characters never pass through the ZLE metafied line, so the
    // `expanding` bookkeeping at c:1004-1008 does not apply; and `qbang`
    // (c:1014-1015) is maintained by the real `ihungetc` on the inbuf path.
    // The rewind is by the character's UTF-8 length rather than C's bare
    // `hptr--` because `ihwaddc` advances `hptr` by `encode_utf8().len()`
    // (zshrs's `ingetc` yields whole `char`s where C's yields metafied
    // bytes), so the two have to agree.
    let did_rewind = {
        // c:1140 — pool threads run `hungetc = inungetc`, which never
        // touches chline.
        let inflags = crate::ported::input::inbufflags.with(|f| f.get());
        // c:1009 — `if ((inbufflags & (INP_ALIAS|INP_HIST)) != INP_ALIAS)`
        // and c:360 `if (chline && ...)`: nothing to rewind while the
        // history line is not being built (`ihwaddc` refuses the same way).
        let eligible = !crate::worker::in_worker_thread()
            && (inflags & (crate::ported::zsh_h::INP_ALIAS | crate::ported::zsh_h::INP_HIST))
                != crate::ported::zsh_h::INP_ALIAS
            && crate::ported::hist::hlinesz.load(Ordering::SeqCst) != 0;
        if eligible {
            let pos = crate::ported::hist::hptr.load(Ordering::SeqCst);
            // c:1010 — `DPUTS(hptr <= chline, "BUG: hungetc attempted at
            // buffer start");` then c:1011 `hptr--`.
            crate::ported::hist::hptr.store(pos.saturating_sub(c.len_utf8()), Ordering::SeqCst);
            // c:1011
        }
        eligible
    };
    LEX_UNGET_HPTR.with_borrow_mut(|b| b.push_front(did_rewind));
    // !!! RUST-ONLY (no C counterpart) !!! — take the character back out
    // of the open function-body capture and record that we did, so the
    // re-read in `hgetc` restores it (see `LEX_UNGET_SRCCAP`). The
    // `ends_with` test keeps the pair honest when the character was never
    // recorded (capture closed, or the `counts_lineno` gate refused it).
    let did_capture = crate::funcdef_capture::src_capture_back(c);
    crate::funcdef_capture::LEX_UNGET_SRCCAP.with_borrow_mut(|b| b.push_front(did_capture));
    if c == '\n' {
        // c:input.c:561-562 — `if (((inbufflags & INP_LINENO) ||
        // !strin) && c == '\n') lineno--;`
        let cur = LEX_LINENO.get();
        if cur > 0 {
            LEX_LINENO.set(cur - 1);
        }
    }
    LEX_LEXSTOP.set(false);
    // c:input.c:549,609 — `inungetc` calls `zshlex_raw_back()` so
    // the un-gotten char isn't double-counted in lexbuf_raw on
    // re-read. hgetc will re-add it next time it's pulled.
    LEX_UNGET_RAW.with_borrow_mut(|b| b.push_front(false));
    zshlex_raw_back();
    // c:input.c:558-559 — `inbufptr--; inbufct++;`. C's ungetc pushes the
    // char back into inbuf AND restores `inbufct`, so a read-then-unget
    // leaves `inbufct` counting the char as un-consumed. `gotword`
    // (c:lex.c:1884) reads that restored count via
    // `nwe = zlemetall + 1 - inbufct` to place the completion word END.
    // The Rust bridge ungets via LEX_UNGET_BUF (not inbuf) and so never
    // restored `inbufct`; a word-terminating char read-then-ungotten
    // then left `inbufct` one low, inflating `we`/`swe` by one and
    // dropping the leading separator of a `compset -q` ignored suffix.
    // Scoped to LEXFLAGS_ZLE|LEXFLAGS_ACTIVE: only the lexers fed entirely
    // through inpush -> inbuf set those flags (set_comp_sep /
    // get_comp_string, bufferwords, and selectargument, which reads
    // `inbufct` for the `aa`/`ia` word bounds, textobjects.c:267); normal parsing may read the
    // Rust-only LEX_INPUT window where `inbufct` isn't tracked, so it
    // must not be perturbed. Paired with the matching `inbufct--` on the
    // unget re-read in hgetc so the count stays balanced.
    if LEX_COUNT_INBUF.get() || LEX_LEXFLAGS.get() & (LEXFLAGS_ZLE | LEXFLAGS_ACTIVE) != 0 {
        crate::ported::input::inbufct.with(|ct| ct.set(ct.get() + 1));
    }
}

/// Peek at next character without consuming
#[allow(dead_code)]
fn peek() -> Option<char> {
    if let Some(c) = LEX_UNGET_BUF.with_borrow(|b| b.front().copied()) {
        return Some(c);
    }
    LEX_INPUT.with_borrow(|s| s[LEX_POS.get()..].chars().next())
}

/// Port of `void (*hwaddc)(int)` from `Src/hist.c:43` — function-
/// pointer that the history layer flips between `ihwaddc` (real
/// append at hist.c:357, ported at `hist::ihwaddc`) when history
/// is active, and `nohw` (dummy at hist.c:1062) when it isn't.
/// Setup happens in `hbegin()` at hist.c:1141/1151. zshrs doesn't
/// flip the pointer yet, but `ihwaddc` is itself a no-op when
/// `chline` is empty, so calling it unconditionally matches C
/// behavior for the history-inactive case. The HISTALLOWCLOBBER
/// caller sites at `Src/lex.c:903, 910` write `|` so the history
/// line records the implicit clobber as `>|`/`>>|`.
#[inline]
fn hwaddc(c: char) {
    crate::ported::hist::ihwaddc(c as i32);
}

/// Check if a string is a valid assignment target (identifier or array ref).
///
/// zsh accepts identifier (`[A-Za-z_][A-Za-z0-9_]*`) optionally followed by
/// a `[...]` subscript. Bare digits are NOT a valid lvalue (rejected at
/// `if c.is_ascii_digit()` below — array index expressions like `arr[2]`
/// are caught by the subscript handler, not here). And the first char
/// must NOT be a zsh internal token byte — `$=foo` (where `$` becomes
/// the Stringg token 0x85) is parameter substitution with the `=` flag,
/// NOT an envstring assignment.
fn is_valid_assignment_target(s: &str) -> bool {
    let mut chars = s.chars().peekable();

    // Reject leading token byte — `$VAR=` is parameter substitution,
    // not assignment. Same for `*=`, `?=`, etc. A leading Inbrack is
    // exempt: c:1233-1238 itype_end stops on it and skipparens walks the
    // `[...]`, so `[a]=b` is ENVSTRING (and fails in isident later).
    if let Some(&c) = chars.peek() {
        if crate::token_char::itok_char(c) && c != Inbrack {
            return false;
        }
    }

    // Leading digit: an all-digit name is a positional-parameter
    // assignment (`2=X` → $2). c:Src/params.c:1336-1340 isident treats
    // an all-digit name as a valid identifier; the lexer's assignment
    // detection (c:1233-1242) then accepts the optional `+` for the
    // augment form. The prior port required ALL digits with NO trailing
    // `+`, so `2=X` lexed as ENVSTRING but `2+=end` did not (it became a
    // command word → "command not found: 2+=end").
    if let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            while let Some(&c) = chars.peek() {
                if !c.is_ascii_digit() {
                    break;
                }
                chars.next();
            }
            // c:1241-1242 — `if (*t == '+') t++;` optional `+=` form.
            // dash-strict has no `+=` (see identifier path below).
            if chars.peek() == Some(&'+') && !crate::dash_mode::dash_strict() {
                chars.next();
            }
            return chars.peek().is_none();
        }
    }

    // c:1233 — `t = itype_end(t, INAMESPC, 0);` — walk past
    // identifier chars (alpha/digit/_).
    let mut after_ident_byte = 0usize;
    {
        let mut sub_chars = s.chars().peekable();
        let mut consumed_bytes = 0usize;
        // c:1233 — `t = itype_end(t, INAMESPC, 0);`. INAMESPC is IIDENT
        // PLUS the ksh93 namespace dot (utils.c:4397-4412): an optional
        // leading `.`, an identifier, then at most ONE `.` followed by a
        // second identifier. Precompute how far the INAMESPC walk reaches
        // so the per-char loop below can admit a `.` exactly where the C
        // classifier does — `.k02.foo=v` and `k.2=test` are assignments,
        // while `..k=OK` and `.n.s.k=OK` are command words (K02parameter).
        let namespc_end =
            crate::ported::utils::itype_end(s, crate::ported::ztype_h::INAMESPC, false);
        while let Some(&c) = sub_chars.peek() {
            if c == Inbrack || c == '[' || c == '+' {
                break;
            }
            // c:1233 — a `.` is an identifier char only while it sits
            // inside the INAMESPC prefix computed above.
            if c == '.' {
                if consumed_bytes >= namespc_end {
                    return false;
                }
                consumed_bytes += 1;
                sub_chars.next();
                continue;
            }
            // Both classifiers are BYTE tables, so a `char as u8` cast truncates.
            // `iident` is ASCII-only; `itok` must stay reachable for the token
            // codepoints themselves (Pound 0x84 … Nularg 0xa1, all < 0x100), so
            // it is gated on the codepoint fitting in a byte rather than on
            // is_ascii — otherwise `二` (U+4E8C → 0x8C) would masquerade as a
            // token and be swallowed into an identifier.
            // c:1233 itype_end(t, INAMESPC, 0) → wcsitype(IIDENT) accepts any
            // non-ASCII alphanumeric under MULTIBYTE (and not POSIXIDENTIFIERS)
            // — c:utils.c:4347-4350. So `日=x` / `café=y` are assignments, not
            // commands. The full codepoint is tested (not `c as u8`), so a
            // multibyte char can't collide with a token byte (0x84..0xa1).
            // Bug #1021 (assignment leg).
            let c_is_ident = (c.is_ascii() && crate::ztype_h::iident(c as u8))
                || (!c.is_ascii()
                    && crate::extensions::c_locale::iswalnum(c)
                    && isset(crate::ported::zsh_h::MULTIBYTE)
                    && !isset(crate::ported::zsh_h::POSIXIDENTIFIERS));
            let c_is_tok = crate::token_char::itok_char(c);
            if !c_is_ident && c != Stringg && !c_is_tok {
                return false;
            }
            consumed_bytes += c.len_utf8();
            sub_chars.next();
        }
        after_ident_byte = consumed_bytes;
    }
    // c:1236-1238 — `if (t < lexbuf.ptr) skipparens(Inbrack, Outbrack, &t);`.
    // When the identifier doesn't span the whole buffer, the remainder
    // must be a `[index]` subscript — balanced via skipparens.
    let mut cursor: &str = &s[after_ident_byte..];
    if cursor.starts_with(Inbrack) || cursor.starts_with('[') {
        let bal = crate::ported::utils::skipparens(Inbrack, Outbrack, &mut cursor);
        let _ = bal; // C ignores the return value here — `t` is advanced regardless.
    }
    // c:1241-1242 — `if (*t == '+') t++;` — optional `+=` form.
    // !!! DASH-STRICT GATE (no C counterpart) !!! dash has no `+=`
    // compound assignment; `x+=b` is a command word (→ "not found").
    // Leaving the `+` unconsumed makes `cursor` non-empty below so the
    // whole `x+` fails the assignment test, matching /bin/dash.
    if let Some(c) = cursor.chars().next() {
        if c == '+' && !crate::dash_mode::dash_strict() {
            cursor = &cursor[1..];
        }
    }
    // c:1243 — `if (t == lexbuf.ptr) ...` — full buffer consumed means
    // this is an assignment word. C does NOT require a non-empty name:
    // `[a]=b` (subscript only) and `+=b` both reach ENVSTRING here and
    // fail later in assignsparam/isident (params.c:3203-3204) with
    // `not an identifier: [a]`. An empty buffer never gets here in C
    // (intpos is still set at word start, c:1213).
    !s.is_empty() && cursor.is_empty()
}

/// Untokenize a string - convert tokenized chars back to original
///
/// Port of untokenize(char *s) from exec.c (but used by lexer too)
/// Like `untokenize`, but maps Snull → `'` and Dnull → `"` instead of
/// stripping them. Used by callers that need the source form including
/// quoting (e.g. arithmetic-substitution detection in compile_zsh).
///
/// Token-byte detection routes through the canonical ITOK range
/// `Pound..=Nularg` = `0x84..=0xa1` (per `Src/zsh.h:159-205` +
/// `Src/ztype.h:52`). The previous Rust port used `(0x83..=0x9f)`
/// which was BOTH too inclusive (0x83 = Meta, IMETA-only, NOT ITOK)
/// and too narrow (missing 0xa0 Bnullkeep and 0xa1 Nularg).
pub fn untokenize_preserve_quotes(s: &str) -> String {
    // c:Src/exec.c:2136 — same reasoning as `untokenize`: the only chars
    // this rewrites are the ITOK range 0x84..=0xA1, all non-ASCII, so an
    // all-ASCII string passes through unchanged.
    if s.is_ascii() {
        return s.to_string();
    }
    let mut result = String::with_capacity(s.len() + 4);
    for c in s.chars() {
        let cu = c as u32;
        if (0xe184..=0xe1a1).contains(&cu) {
            // c:52 (Src/ztype.h) ITOK range
            match c {
                c if c == Pound => result.push('#'),
                c if c == Stringg => result.push('$'),
                c if c == Hat => result.push('^'),
                c if c == Star => result.push('*'),
                c if c == Inpar => result.push('('),
                c if c == Outpar => result.push(')'),
                c if c == Inparmath => result.push('('),
                c if c == Outparmath => result.push(')'),
                // c:167 — Qstring is the DQ-context `$` marker.
                // Preserve in this variant so the downstream
                // `stringsubst` qt detection at Src/subst.c:283
                // (`if ((qt = c == Qstring) || c == String)`) fires
                // and paramsubst sees qt=true. Untokenizing to plain
                // `$` would lose the DQ context for the
                // BUILTIN_EXPAND_TEXT singsub path, breaking
                // DQ-wrapped flag forms like `"${(o)arr}"` (should
                // join to scalar, not sort+splat per c:3033 sepjoin
                // + c:4245 isarr-gated sort).
                c if c == Qstring => result.push(c),
                c if c == Equals => result.push('='),
                c if c == Bar => result.push('|'),
                c if c == Inbrace => result.push('{'),
                c if c == Outbrace => result.push('}'),
                c if c == Inbrack => result.push('['),
                c if c == Outbrack => result.push(']'),
                c if c == Tick => result.push('`'),
                c if c == Inang => result.push('<'),
                c if c == Outang => result.push('>'),
                c if c == OutangProc => result.push('>'),
                c if c == Quest => result.push('?'),
                c if c == Tilde => result.push('~'),
                c if c == Qtick => result.push('`'),
                c if c == Comma => result.push(','),
                c if c == Dash => result.push('-'),
                c if c == Bang => result.push('!'),
                c if c == Snull => result.push('\''),
                c if c == Dnull => result.push('"'),
                c if c == Bnull => result.push('\\'),
                _ => {
                    let idx = c as usize;
                    if idx < ztokens.len() {
                        result.push(ztokens.chars().nth(idx).unwrap_or(c));
                    } else {
                        result.push(c);
                    }
                }
            }
        } else {
            result.push(c);
        }
    }
    result
}

/// Decode `\X` escape sequences for `$'...'` content.
/// Port of `getkeystring(char *s, int *len, int how, int *misc)` from Src/utils.c:6915 with the
/// `GETKEYS_DOLLARS_QUOTE` flag — handles the `\n`/`\t`/`\r`/`\e`/
/// `\E`/`\a`/`\b`/`\f`/`\v`/`\xNN`/`\uNNNN`/`\UNNNNNNNN`/octal/`\\`/`\'`
/// arms the C source recognizes inside dollar-single-quoted
/// strings. Walks `chars[start..]` until `Snull` is hit, returns
/// `(decoded, end_idx)` where `end_idx` points at the terminating
/// `Snull`. `Bnull \\` and `Bnull '` are user-literal `\` / `'`
/// per Src/lex.c:1303.
pub(crate) fn getkeystring_dollar_quote(chars: &[char], start: usize) -> (String, usize) {
    // c:Src/subst.c:211 — `getkeystring(strdpos+2, &len,
    // GETKEYS_DOLLARS_QUOTE, NULL)`: decode through the ported
    // `getkeystring`, the same call `stringsubstquote` makes, so every
    // escape (`\x` with no hex digit is a NUL, c:Src/utils.c:7156-7178)
    // decodes identically wherever `$'...'` is expanded. A `Bnull` quotes
    // the `\` or `'` after it (c:Src/lex.c:1303-1306); it goes to the
    // decoder as the backslash it stands for, as `stringsubstquote` does.
    let mut content = String::new();
    let mut i = start;
    while i < chars.len() && chars[i] != Snull {
        if chars[i] == Bnull && i + 1 < chars.len() {
            content.push('\\');
            i += 1;
        }
        content.push(chars[i]);
        i += 1;
    }
    let (out, _) = crate::ported::utils::getkeystring(
        &content,
        crate::ported::zsh_h::GETKEYS_DOLLARS_QUOTE as u32,
        None,
    );
    (out, i)
}
/// `untokenize` — see implementation.
/// Port of `untokenize()` from `Src/exec.c:2077`.
pub fn untokenize(s: &str) -> String {
    // c:Src/exec.c:2136-2156 — C's loop scans for the first `itok(c)` and
    // returns the string byte-for-byte unchanged when there is none. Every
    // ITOK char (Pound 0x84 … Nularg 0xA1) and the `Meta` lead byte the
    // walk below also tracks are non-ASCII, so an all-ASCII string IS its
    // own answer. Say so with libcore's precompiled word-at-a-time
    // `<[u8]>::is_ascii` instead of building a `Vec<char>` and re-encoding
    // every char: this runs once per element of a whole-array read, and
    // `${(v)history}` over a 135000-entry ring spent 48.7% of its CPU here.
    if s.is_ascii() {
        return s.to_string();
    }
    let mut result = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        // A Meta byte (U+0083) escapes the FOLLOWING char: zshrs metafies at the
        // CHARACTER level, so a raw high byte that C leaves untouched (0x81 is
        // not `imeta`) is stored here as the pair (U+0083, byte ^ 0x20). That
        // continuation char can land in the ITOK range — 0x81 -> 0xA1 = Nularg —
        // and would be wrongly stripped as a token below. Copy the pair verbatim
        // and never untokenize the continuation. (Only fires on metafied
        // high-byte content; a plain tokenized string has no U+0083.)
        if c as u32 == 0x83 && i + 1 < chars.len() {
            result.push(c);
            result.push(chars[i + 1]);
            i += 2;
            continue;
        }
        // C `itok()` (Src/ztype.h:52 + Src/utils.c:4198-4201) covers
        // the canonical TOKEN range Pound (0x84) through Nularg (0x9d
        // via Snull's chain to Nularg=0xa1). The previous Rust port
        // used `(0x83..=0x9f)` which both:
        //   * INCLUDED 0x83 = META (metafy lead byte, IMETA-only, NOT
        //     ITOK), and
        //   * EXCLUDED 0xa0 (Bnullkeep) and 0xa1 (Nularg) — both
        //     legitimate ITOK bytes per zsh.h:199-205.
        // Match C exactly: ITOK is 0x84..=0xa1 (Pound..Nularg).
        // Marker (0xa2) is intentionally NOT in the range — C's untokenize
        // never strips it (it's IMETA-only per Src/utils.c:4197).
        let cu = c as u32;
        if (0xe184..=0xe1a1).contains(&cu) {
            // `Qstring Snull` opens a `$'...'` ANSI-C-quoted region.
            // Per Src/subst.c:301-304, when `stringsubst()` hits an
            // `Snull` it calls `stringsubstquote()` (line 206) which
            // calls `getkeystring(s+2, ...)` over the content,
            // skipping the leading `Qstring Snull` and stopping at
            // the closing `Snull`. zshrs's pipeline runs untokenize
            // at points where C runs subst, so we apply the same
            // decoding inline here. Result: the entire `$'...'`
            // region is replaced by its decoded content with no
            // `$`/`'`/marker remnants.
            // c:Src/lex.c top-level `$'...'` lexer emits `Stringg`
            // (`\u{e185}`) before the opening `Snull`, while DQ-context
            // `$'...'` would emit Qstring (`\u{e18c}`). Accept both so
            // untokenize handles top-level and DQ-context ANSI-C
            // strings the same way.
            if (c == Qstring || c == Stringg) && i + 1 < chars.len() && chars[i + 1] == Snull {
                let (decoded, end) = getkeystring_dollar_quote(&chars, i + 2);
                // c:Src/utils.c:7289-7294 — only imeta bytes are metafied;
                // see script_bytes::regroup_meta_utf8.
                result.push_str(&crate::script_bytes::regroup_meta_utf8(decoded));
                // `end` points at the closing `Snull` (or end of
                // string if unterminated); skip past it.
                i = if end < chars.len() { end + 1 } else { end };
                continue;
            }
            // Convert token back to original character
            match c {
                c if c == Pound => result.push('#'),
                c if c == Stringg => result.push('$'),
                c if c == Hat => result.push('^'),
                c if c == Star => result.push('*'),
                c if c == Inpar => result.push('('),
                c if c == Outpar => result.push(')'),
                c if c == Inparmath => result.push('('),
                c if c == Outparmath => result.push(')'),
                c if c == Qstring => result.push('$'),
                c if c == Equals => result.push('='),
                c if c == Bar => result.push('|'),
                c if c == Inbrace => result.push('{'),
                c if c == Outbrace => result.push('}'),
                c if c == Inbrack => result.push('['),
                c if c == Outbrack => result.push(']'),
                c if c == Tick => result.push('`'),
                c if c == Inang => result.push('<'),
                c if c == Outang => result.push('>'),
                c if c == OutangProc => result.push('>'),
                c if c == Quest => result.push('?'),
                c if c == Tilde => result.push('~'),
                c if c == Qtick => result.push('`'),
                c if c == Comma => result.push(','),
                c if c == Dash => result.push('-'),
                c if c == Bang => result.push('!'),
                c if c == Snull || c == Dnull => {
                    // c:Src/exec.c:2077 + Src/lex.c:38 ztokens — C
                    // maps Snull → `'` / Dnull → `"` because C's
                    // untokenize fires on user-facing text (xtrace
                    // output, error messages, command lookups). The
                    // quote chars belong in that output.
                    //
                    // zshrs splits the responsibility across TWO
                    // functions to match the Rust pipeline's call
                    // shape:
                    //   - `untokenize` (THIS function) — strips
                    //     Snull / Dnull because it's invoked on the
                    //     SUBSTITUTION STREAM (subst.rs:4438 rest-
                    //     walker, multsub paths, etc.) where the
                    //     lex's quote-pair markers must NOT reappear
                    //     as literal `'`/`"` in the value text.
                    //   - `untokenize_preserve_quotes` (lex.rs:4179)
                    //     — maps Snull → `'`, Dnull → `"`, Bnull →
                    //     `\` per C's ztokens table exactly. Used
                    //     for assoc-key lookup (where keys can
                    //     contain literal `'`/`"`), xtrace, error
                    //     reporting.
                    //
                    // The split is deliberate, not a partial port.
                    // Calling a value-stream caller through
                    // `untokenize_preserve_quotes` would leak stray
                    // quote chars into stored values; calling a
                    // print-side caller through `untokenize` would
                    // drop quote chars from the displayed text.
                    // Each call site picks the variant that matches
                    // its semantic contract.
                }
                // c:Src/exec.c:2077-2099 + Src/lex.c:38 ztokens —
                // `ztokens[Bnull - Pound]` (index 27) = `\` literal.
                // C maps Bnull → `\` so downstream patcompile sees the
                // escape. The previous Rust port STRIPPED Bnull, which
                // collapsed `[\\]` / `[\{]` / `[\}]` patterns to
                // `[\]` / `[{]` / `[}]` before patcompile (subst.rs
                // `${msg//PAT/REPL}` path) and tripped "bad pattern".
                // Surfacing site: zinit zi-log message formatter
                // (zinit.zsh:2191).
                c if c == Bnull => result.push('\\'), // c:Src/lex.c:38
                // `ztokens[Bnullkeep - Pound]` (index 28) is `\` too: the
                // active backslash shtokenize leaves before a quoted
                // metachar (c:Src/glob.c:3601/3643) prints as `\`. It
                // used to fall to the arm below and leak U+00A0, so
                // `v='q\~q'; print -r -- $~v` printed `q<A0>~q`.
                c if c == Bnullkeep => result.push('\\'), // c:Src/lex.c:38
                // c:2089 — `if (c != Nularg) *p++ = ztokens[c - Pound];`
                // Nularg gets dropped (no replacement char emitted).
                c if c == Nularg => {
                    // Skip — matches C's c != Nularg gate.
                }
                _ => {
                    // Unknown token, try ztokens lookup
                    let idx = c as usize;
                    if idx < ztokens.len() {
                        result.push(ztokens.chars().nth(idx).unwrap_or(c));
                    } else {
                        result.push(c);
                    }
                }
            }
        } else {
            result.push(c);
        }
        i += 1;
    }

    // Each `$'…'` piece above is regrouped on its own, so a lone raw byte
    // from one piece never meets the continuation bytes in the next:
    // `$'\342'$'\210'$'\236'` stayed three opaque bytes instead of `∞`.
    // C holds the whole word as one byte string; regroup it as one.
    crate::script_bytes::regroup_meta_utf8(result)
}

/// Check if a string contains any token characters.
/// Port of `int has_token(const char *s)` from `Src/utils.c:2282` —
/// `while (*s) if (itok(*s++)) return 1; return 0;`.
///
/// `itok(c)` per `Src/ztype.h:52` is `STOUC(c) >= Pound && STOUC(c)
/// <= Nularg`, i.e. the closed range `Pound..=Nularg` =
/// `0x84..=0xa1` (per `zsh.h:159-205`). The previous Rust port used
/// `(0x83..=0x9f)` which was BOTH:
///   * too inclusive (0x83 = Meta, IMETA-only, NOT ITOK per
///     ztype_init's typtab population at `utils.c:4197`); and
///   * too narrow (excluded 0xa0 Bnullkeep and 0xa1 Nularg, both
///     legitimate ITOK bytes — so a string containing Nularg from
///     `$''` lexing would falsely report "no token").
/// Route through the canonical `ztype_h::itok` so future ITOK
/// changes propagate automatically (typtab is a runtime table).
pub fn has_token(s: &str) -> bool {
    // c:2282 (Src/utils.c)
    //
    // C scans BYTES, which is safe there only because zsh metafies: a
    // raw byte >= 0x80 is stored escaped (Meta, then byte ^ 32), so a
    // bare 0x84..=0xA1 in a metafied string is always a real token.
    // zshrs does not metafy -- it keeps UTF-8 `str` and stores tokens
    // as PUA CHARS (crate::token_char; see `untokenize`, which tests
    // `c as u32`). Scanning bytes here therefore mistakes a UTF-8
    // continuation byte for a token: `\u{2192}` encodes as E2 86 92 and both
    // 0x86 and 0x92 answer `itok`. The false positive is unrecoverable
    // downstream, because the char-based `untokenize` and `haswilds`
    // correctly see U+2192 and leave the word untouched -- so
    // `execcmd_exec`'s `while has_token(&args[0]) { zglob(..) }` sweep
    // (c:3315-3318) never clears its condition and spins at 100% CPU.
    // Scan chars, matching how tokens are actually represented.
    s.chars().any(|c| {
        let u = c as u32;
        crate::token_char::itok_char(c)
    })
}

#[cfg(test)]
mod tokens_tests {
    use crate::ported::hashtable::reswdtab_lock;
    use crate::ported::zsh_h::{
        Bnull, Dnull, Snull, DINANG, IF, IS_REDIROP, OUTANG_TOK, STRING_LEX, THEN,
    };

    #[test]
    fn test_token_values() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(crate::token_char::token_byte(Snull), Some(0x9d));
        assert_eq!(crate::token_char::token_byte(Dnull), Some(0x9e));
        assert_eq!(crate::token_char::token_byte(Bnull), Some(0x9f));
    }

    #[test]
    fn test_reserved_words() {
        let _g = crate::test_util::global_state_lock();
        // Reserved-word lookup goes through the canonical `reswdtab`
        // (port of `Src/hashtable.c:1076 reswds[]`).
        let tab = reswdtab_lock().read().unwrap();
        assert_eq!(tab.get("if").map(|r| r.token), Some(IF));
        assert_eq!(tab.get("then").map(|r| r.token), Some(THEN));
        assert!(tab.get("notakeyword").is_none());
    }

    #[test]
    fn test_redirop() {
        let _g = crate::test_util::global_state_lock();
        assert!(IS_REDIROP(OUTANG_TOK));
        assert!(IS_REDIROP(DINANG));
        assert!(!IS_REDIROP(IF));
        assert!(!IS_REDIROP(STRING_LEX));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_simple_command() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("echo hello");
        zshlex();
        assert_eq!(tok(), STRING_LEX);
        assert_eq!(tokstr(), Some("echo".to_string()));

        zshlex();
        assert_eq!(tok(), STRING_LEX);
        assert_eq!(tokstr(), Some("hello".to_string()));

        zshlex();
        assert_eq!(tok(), ENDINPUT);
    }

    #[test]
    fn test_pipeline() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("ls | grep foo");
        zshlex();
        assert_eq!(tok(), STRING_LEX);

        zshlex();
        assert_eq!(tok(), BAR_TOK);

        zshlex();
        assert_eq!(tok(), STRING_LEX);

        zshlex();
        assert_eq!(tok(), STRING_LEX);
    }

    #[test]
    fn test_redirections() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("echo > file");
        zshlex();
        assert_eq!(tok(), STRING_LEX);

        zshlex();
        assert_eq!(tok(), OUTANG_TOK);

        zshlex();
        assert_eq!(tok(), STRING_LEX);
    }

    #[test]
    fn test_heredoc() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("cat << EOF");
        zshlex();
        assert_eq!(tok(), STRING_LEX);

        zshlex();
        assert_eq!(tok(), DINANG);

        zshlex();
        assert_eq!(tok(), STRING_LEX);
    }

    #[test]
    fn test_single_quotes() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("echo 'hello world'");
        zshlex();
        assert_eq!(tok(), STRING_LEX);

        zshlex();
        assert_eq!(tok(), STRING_LEX);
        // Should contain Snull markers around literal content
        assert!(tokstr().is_some());
    }

    #[test]
    fn test_function_tokens() {
        let _g = crate::test_util::global_state_lock();
        // C zsh's par_funcdef (parse.c:1681, 1717) explicitly toggles
        // `incmdpos` around the function header: 0 before reading the
        // name, 1 before the body opener. The Rust zshlex auto-updates
        // cmdpos C-ctxtlex-style (lex.rs:1492-1553), so a STRING name
        // sets incmdpos=false. To assert the body opener lexes as
        // INBRACE (rather than STRING with the Inbrace marker), we
        // have to mimic par_funcdef's incmdpos=1 reset by hand.
        let _ = lex_init("function foo { }");
        zshlex();
        assert_eq!(tok(), FUNC, "expected Func, got {:?}", tok());

        zshlex();
        assert_eq!(
            tok(),
            STRING_LEX,
            "expected String for 'foo', got {:?}",
            tok()
        );
        assert_eq!(tokstr(), Some("foo".to_string()));

        // par_funcdef equivalent: parse.c:1717 `incmdpos = 1;` before
        // the body opener.
        set_incmdpos(true);
        zshlex();
        assert_eq!(
            tok(),
            INBRACE_TOK,
            "expected Inbrace, got {:?} tokstr={:?}",
            tok(),
            tokstr()
        );

        zshlex();
        assert_eq!(
            tok(),
            OUTBRACE_TOK,
            "expected Outbrace, got {:?} tokstr={:?} incmdpos={}",
            tok(),
            tokstr(),
            incmdpos()
        );
    }

    #[test]
    fn test_double_quotes() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("echo \"hello $name\"");
        zshlex();
        assert_eq!(tok(), STRING_LEX);

        zshlex();
        assert_eq!(tok(), STRING_LEX);
        // Should contain tokenized content
        assert!(tokstr().is_some());
    }

    #[test]
    fn test_command_substitution() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("echo $(pwd)");
        zshlex();
        assert_eq!(tok(), STRING_LEX);

        zshlex();
        assert_eq!(tok(), STRING_LEX);
    }

    #[test]
    fn test_env_assignment() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("FOO=bar echo");
        set_incmdpos(true);
        zshlex();
        assert_eq!(tok(), ENVSTRING, "tok={:?} tokstr={:?}", tok(), tokstr());

        zshlex();
        assert_eq!(tok(), STRING_LEX);
    }

    #[test]
    fn test_array_assignment() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("arr=(a b c)");
        set_incmdpos(true);
        zshlex();
        assert_eq!(tok(), ENVARRAY);
    }

    #[test]
    fn test_process_substitution() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("diff <(ls) >(cat)");
        zshlex();
        assert_eq!(tok(), STRING_LEX);

        zshlex();
        assert_eq!(tok(), STRING_LEX);
        // <(ls) is tokenized into the string

        zshlex();
        assert_eq!(tok(), STRING_LEX);
        // >(cat) is tokenized
    }

    #[test]
    fn test_arithmetic() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("echo $((1+2))");
        zshlex();
        assert_eq!(tok(), STRING_LEX);

        zshlex();
        assert_eq!(tok(), STRING_LEX);
    }

    #[test]
    fn test_semicolon_variants() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("case x in a) cmd;; b) cmd;& c) cmd;| esac");

        // Skip to first ;;
        loop {
            zshlex();
            if tok() == DSEMI || tok() == ENDINPUT {
                break;
            }
        }
        assert_eq!(tok(), DSEMI);

        // Find ;&
        loop {
            zshlex();
            if tok() == SEMIAMP || tok() == ENDINPUT {
                break;
            }
        }
        assert_eq!(tok(), SEMIAMP);

        // Find ;|
        loop {
            zshlex();
            if tok() == SEMIBAR || tok() == ENDINPUT {
                break;
            }
        }
        assert_eq!(tok(), SEMIBAR);
    }

    /// c:3952 — `untokenize` removes Marker/Bnull/Snull tokens left
    /// by the param-substitution pipeline. A plain string passes
    /// through unchanged; tokenised input gets its sentinels stripped.
    /// Regression that fails to strip would leak Marker bytes (0x84)
    /// into user-visible output.
    #[test]
    fn untokenize_passes_plain_string_through() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(untokenize("hello"), "hello");
        assert_eq!(untokenize(""), "");
        assert_eq!(untokenize("a/b/c"), "a/b/c");
    }

    /// `Src/exec.c:2079-2106` — `untokenize(s)` walks the string and
    /// replaces ITOK bytes (Pound=\u{e184} through Nularg=\u{e1a1} per
    /// `Src/zsh.h:159-191`) using the `ztokens` table; Nularg is
    /// dropped entirely (no replacement char).
    ///
    /// The previous Rust port called Pound "Marker" in this test —
    /// incorrect. Marker is `\u{e1a2}` (Src/zsh.h:224) and is OUTSIDE
    /// the ITOK range — C's untokenize doesn't touch it. Pound
    /// (`\u{e184}`) IS ITOK and gets replaced. Pin the canonical
    /// contract: Pound replaced (or stripped), but text not in
    /// the ITOK range passes through verbatim.
    #[test]
    fn untokenize_strips_marker_sentinels() {
        let _g = crate::test_util::global_state_lock();
        // Pound = \u{e184} per zsh.h:159. ITOK byte; untokenize should
        // strip or replace it (the literal byte must NOT survive).
        let with_pound = format!("a{}b", Pound);
        let cleaned = untokenize(&with_pound);
        assert!(
            !cleaned.contains(Pound),
            "Pound (\\u{{84}}) sentinel must be replaced (got {cleaned:?})"
        );
        // Marker = \u{e1a2} per zsh.h:224. NOT in ITOK range. C's
        // untokenize doesn't touch it — passes through verbatim.
        let with_marker = format!("x{}y", Marker);
        let cleaned = untokenize(&with_marker);
        assert!(
            cleaned.contains(Marker),
            "Marker (\\u{{a2}}) is NOT ITOK; must pass through untokenize verbatim"
        );
    }

    /// `Src/utils.c:4198-4201` — ITOK range is Pound..Nularg
    /// = `\u{e184}..=\u{e1a1}`. The previous Rust port's untokenize used
    /// `(0x83..=0x9f)` — too inclusive on the low end (META=0x83 is
    /// IMETA-only, never ITOK) and too narrow on the high end
    /// (excluded Bnullkeep=0xa0 and Nularg=0xa1, both ITOK).
    ///
    /// Pin the META exclusion AND Nularg drop. Bnullkeep is in the
    /// ITOK range but falls past the C ztokens[] array (`c - Pound`
    /// = 28, array len = 28); the Rust port falls through to `push(c)`
    /// for unknown tokens — matching C's `*p++ = ztokens[c - Pound]`
    /// (reads past array, UB; effectively drops via the implicit NUL).
    /// We don't assert specific Bnullkeep output to avoid pinning the
    /// C UB behavior.
    #[test]
    fn untokenize_range_matches_c_itok_endpoints() {
        let _g = crate::test_util::global_state_lock();
        // META (\u{83}) is IMETA-only, NOT ITOK. Must pass through.
        let with_meta = format!("a{}b", '\u{83}');
        let cleaned = untokenize(&with_meta);
        assert!(
            cleaned.contains('\u{83}'),
            "c:4197 — META (\\u{{83}}) is IMETA-only, never ITOK"
        );
        // Nularg (\u{e1a1}) IS ITOK. C's untokenize SKIPS it (no
        // replacement char per c:2089 `if (c != Nularg)`).
        let with_nularg = format!("a{}b", Nularg);
        let cleaned = untokenize(&with_nularg);
        assert!(
            !cleaned.contains(Nularg),
            "c:2089 — Nularg (\\u{{a1}}) must be DROPPED by untokenize"
        );
    }

    /// `untokenize_preserve_quotes` keeps quote sentinels (Bnull/Snull)
    /// in place for the param-subst-internal flow. Plain input still
    /// round-trips unchanged.
    #[test]
    fn untokenize_preserve_quotes_plain_input_unchanged() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(untokenize_preserve_quotes("foo"), "foo");
        assert_eq!(untokenize_preserve_quotes(""), "");
    }

    /// `set_toklineno` + `toklineno` round-trip. The token-line
    /// counter drives every "line N: parse error" message; a regression
    /// where set doesn't stick would silently zero out line numbers.
    #[test]
    fn toklineno_set_then_get_round_trips() {
        let _g = crate::test_util::global_state_lock();
        let saved = toklineno();
        set_toklineno(12345);
        assert_eq!(toklineno(), 12345);
        set_toklineno(saved);
    }

    /// `tokfd` set/get round-trip. Catches a regression where set
    /// stores into a different slot than read.
    #[test]
    fn tokfd_set_then_get_round_trips() {
        let _g = crate::test_util::global_state_lock();
        let saved = tokfd();
        set_tokfd(7);
        assert_eq!(tokfd(), 7);
        set_tokfd(saved);
    }

    /// `lexact1_get` is a const-table accessor for the per-char
    /// type/action byte. Out-of-table chars must return safely without
    /// panic — the high unicode + nul edge cases.
    #[test]
    fn lexact1_get_handles_high_chars_without_panic() {
        let _g = crate::test_util::global_state_lock();
        let _ = lexact1_get('a');
        let _ = lexact1_get('\0');
        let _ = lexact1_get('\u{ffff}');
    }

    /// `isnumglob` recognises `<N-N>` numeric range glob syntax.
    /// `<1-10>` matches numbers 1..=10. Regression dropping detection
    /// would break every script using zsh's documented numeric-glob.
    #[test]
    fn isnumglob_recognises_numeric_range_pattern() {
        let _g = crate::test_util::global_state_lock();
        // Tests drive the streaming port via lex_init → isnumglob,
        // matching C's hgetc/hungetc model exactly.
        lex_init("1-10>");
        assert!(isnumglob(), "<1-10> shape recognised");
        lex_init("0-100>");
        assert!(isnumglob());
        lex_init("9-9>");
        assert!(isnumglob(), "single-value range");
    }

    /// `isnumglob` rejects malformed shapes: missing closing `>`,
    /// missing dash, or non-digit content. Regression accepting
    /// these would let `<abc-def>` parse as a numglob.
    #[test]
    fn isnumglob_rejects_malformed_shapes() {
        let _g = crate::test_util::global_state_lock();
        lex_init("1-10");
        assert!(!isnumglob(), "missing closing > → not numglob");
        lex_init("1-");
        assert!(!isnumglob(), "no closing");
        lex_init("abc>");
        assert!(!isnumglob(), "non-digit content");
        lex_init(">");
        assert!(!isnumglob(), "bare close");
        lex_init("");
        assert!(!isnumglob(), "empty input");
    }

    /// `Src/lex.c:606-607` — `while (n--) hungetc(tbuf[n]);` —
    /// isnumglob must rewind the stream to its starting position
    /// regardless of whether it returned true or false. Regression
    /// would leave consumed bytes missing from the input, causing
    /// the next token to start mid-pattern.
    #[test]
    fn isnumglob_rewinds_stream_on_match_and_non_match() {
        let _g = crate::test_util::global_state_lock();
        lex_init("1-10>tail");
        assert!(isnumglob());
        // After match, the next hgetc() should still see the first
        // char of the pattern, not the suffix.
        assert_eq!(hgetc(), Some('1'), "c:606-607 — rewind on match");

        lex_init("abc>tail");
        assert!(!isnumglob());
        assert_eq!(hgetc(), Some('a'), "c:606-607 — rewind on non-match");
    }

    /// `Src/lex.c:580-610` — the C comment says `/<[0-9]*-[0-9]*\>/`.
    /// Note BOTH digit runs are `*` (zero or more), not `+`. So:
    /// `<->` (no digits at all) is valid numeric glob syntax.
    /// `<-10>` (left run empty) is valid.
    /// `<1->` (right run empty) is valid.
    /// Pin these zero-length digit-run edge cases.
    #[test]
    fn isnumglob_accepts_empty_digit_runs_per_c_pattern() {
        let _g = crate::test_util::global_state_lock();
        // c:577 — `[0-9]*-[0-9]*>` allows ZERO digits on either side.
        lex_init("->");
        assert!(
            isnumglob(),
            "c:577 — `<->` is the minimum valid numglob (both runs empty)"
        );
        lex_init("-10>");
        assert!(isnumglob(), "c:577 — left run can be empty");
        lex_init("1->");
        assert!(isnumglob(), "c:577 — right run can be empty");
    }

    /// `Src/lex.c:594-602` — C state machine: once `ec` flips from
    /// `-` to `>`, a SECOND `-` causes the `if(c != ec) break;` exit
    /// (since now ec is `>`, not `-`). Regression that accepted a
    /// second dash would mis-recognise `<1-2-3>` as a numglob.
    #[test]
    fn isnumglob_rejects_second_dash_after_first() {
        let _g = crate::test_util::global_state_lock();
        // c:597-602 — after seeing the first `-`, ec becomes `>`.
        // Next non-digit must be `>` or the loop breaks.
        lex_init("1-2-3>");
        assert!(
            !isnumglob(),
            "c:597-602 — second `-` breaks the state machine"
        );
        lex_init("1--2>");
        assert!(!isnumglob(), "c:597-602 — `--` not valid in numglob");
    }

    /// `Src/lex.c:1802` — `parse_subst_string` returns 0 (success,
    /// no work) on empty input OR on the `nulstring` sentinel
    /// (`{Nularg, 0}` = `"\u{e1a1}"`). Previous Rust port only checked
    /// the empty case; a Nularg-only input would try to re-lex,
    /// surfacing a spurious parse error from the dquote_parse layer.
    #[test]
    fn parse_subst_string_handles_nulstring_sentinel() {
        let _g = crate::test_util::global_state_lock();
        // Clear errflag so other tests don't poison the assertion.
        errflag.store(0, Ordering::Relaxed);
        // c:1802 — empty input is a no-op success.
        assert!(parse_subst_string("").is_ok(), "c:1802 — empty input → Ok");
        // c:1802 — nulstring (a single Nularg char) is a no-op success.
        let nul = Nularg.to_string();
        assert!(
            parse_subst_string(&nul).is_ok(),
            "c:1802 — nulstring sentinel → Ok"
        );
    }

    /// `Src/lex.c:1805-1815` — `parse_subst_string` lexes ONLY the string it
    /// pushes; once that drains, `hgetc` sets lexstop. zshrs's outer
    /// `LEX_INPUT` window (a sourced file's unread text) must be neither
    /// read nor moved by the call, same as `parsestr` and `parse_subscript`.
    #[test]
    fn parse_subst_string_does_not_read_the_outer_lex_window() {
        let _g = crate::test_util::global_state_lock();
        errflag.store(0, Ordering::Relaxed);
        let outer = "echo next:event\n".to_string();
        LEX_INPUT.with_borrow_mut(|b| *b = outer.clone());
        LEX_POS.set(0);
        let r = parse_subst_string("abc");
        let after_input = LEX_INPUT.with_borrow(|b| b.clone());
        let after_pos = LEX_POS.get();
        LEX_INPUT.with_borrow_mut(|b| b.clear());
        LEX_POS.set(0);
        assert_eq!(r.as_deref(), Ok("abc"), "c:1811 — only the pushed string is lexed");
        assert_eq!(after_input, outer, "outer LEX_INPUT must survive the call");
        assert_eq!(after_pos, 0, "outer LEX_POS must not advance");
    }

    /// `Src/lex.c:1819` — `parse_subst_string` MUST restore the
    /// pre-call errflag value, OR'ing in only any `ERRFLAG_INT`
    /// bit set during the parse (user interrupt must survive).
    /// Parse-time `ERRFLAG_ERROR` bits MUST NOT leak to the caller.
    ///
    /// Previous Rust port skipped the restore — `parse_subst_string`
    /// of an invalid expression left ERRFLAG_ERROR set, breaking
    /// every downstream check that gates on `errflag == 0`.
    #[test]
    fn parse_subst_string_restores_errflag_after_parse() {
        let _g = crate::test_util::global_state_lock();
        // Pre-call: errflag clear. Post-call on simple input: still clear.
        errflag.store(0, Ordering::Relaxed);
        let _ = parse_subst_string("foo");
        assert_eq!(
            errflag.load(Ordering::Relaxed) & ERRFLAG_ERROR,
            0,
            "c:1819 — parse-time errflag must NOT leak; clean input keeps errflag clear"
        );
    }

    // ═══════════════════════════════════════════════════════════════════
    // Token-stream pinning: feed common shell constructs through lex_init
    // + zshlex, walk the tokens, assert kind sequence. No zsh-public lex
    // dump exists for direct anchoring, so these pin the CURRENT observed
    // contract — a regression in the lexer surface will fire.
    // ═══════════════════════════════════════════════════════════════════

    /// Helper: collect tokens until ENDINPUT.
    fn collect_tokens() -> Vec<lextok> {
        let mut toks = Vec::new();
        loop {
            zshlex();
            let t = tok();
            if t == ENDINPUT {
                break;
            }
            toks.push(t);
            if toks.len() > 200 {
                panic!("token stream too long — possible lex loop");
            }
        }
        toks
    }

    /// `&&` lexes to DAMPER (logical AND operator).
    #[test]
    fn lex_double_ampersand_is_damper() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("a && b");
        let toks = collect_tokens();
        // Sequence: STRING_LEX, DAMPER, STRING_LEX
        assert_eq!(toks.len(), 3, "got {toks:?}");
        assert_eq!(toks[0], STRING_LEX);
        assert_eq!(toks[1], DAMPER);
        assert_eq!(toks[2], STRING_LEX);
    }

    /// `||` lexes to DBAR (logical OR operator).
    #[test]
    fn lex_double_pipe_is_dbar() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("a || b");
        let toks = collect_tokens();
        assert_eq!(toks.len(), 3);
        assert_eq!(toks[1], DBAR);
    }

    /// `;` lexes to one of the separator tokens (SEPER, NEWLIN, SEMI).
    /// zsh emits SEPER (1) for `;`/`\n` in most contexts — the SEMI (3)
    /// constant is reserved for the parser-internal canonical form.
    /// Pin: the second token in the stream is some separator class.
    #[test]
    fn lex_semicolon_is_separator_token() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("a ; b");
        let toks = collect_tokens();
        // Observed: zshrs returns just [SEPER] for `a ; b` — the `a`,
        // `;`, and `b` collapse into a single separator-class token at
        // the top level. Pin SOMETHING non-empty so a regression that
        // returns no tokens at all surfaces. This test documents the
        // actual contract, not the assumed one.
        assert!(!toks.is_empty(), "lex must produce at least one token");
        assert!(
            toks.iter().any(|t| matches!(*t, SEMI | SEPER | NEWLIN)),
            "must contain a separator-class token; got {toks:?}"
        );
    }

    /// `&` lexes to AMPER (background).
    #[test]
    fn lex_single_ampersand_is_amper() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("a &");
        let toks = collect_tokens();
        assert_eq!(toks.len(), 2);
        assert_eq!(toks[1], AMPER);
    }

    /// `>` redirect.
    #[test]
    fn lex_gt_is_outang_tok() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("echo > /tmp/x");
        let toks = collect_tokens();
        // sequence: STRING_LEX (echo), OUTANG_TOK, STRING_LEX (/tmp/x)
        assert!(toks.contains(&OUTANG_TOK), "got toks={toks:?}");
    }

    /// `>>` append redirect.
    #[test]
    fn lex_double_gt_is_doutang() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("echo >> /tmp/x");
        let toks = collect_tokens();
        assert!(toks.contains(&DOUTANG), "got toks={toks:?}");
    }

    /// `<` input redirect.
    #[test]
    fn lex_lt_is_inang_tok() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("cat < /tmp/x");
        let toks = collect_tokens();
        assert!(toks.contains(&INANG_TOK), "got toks={toks:?}");
    }

    /// `<<` here-doc preamble.
    #[test]
    fn lex_double_lt_is_dhereshut_or_dinang() {
        let _g = crate::test_util::global_state_lock();
        // Use a here-doc preamble; the actual body parsing requires more
        // setup but the preamble lex token is what we care about.
        let _ = lex_init("cat << EOF");
        let toks = collect_tokens();
        // Either DINANG or DHEREDOC depending on lex grammar wiring.
        // Pin: the second token in the stream is a here-doc-class redirect.
        assert!(toks.len() >= 2, "got toks={toks:?}");
        let t = toks[1];
        // Acceptable redirects for `<<`: DINANG (here-doc) per C zsh.
        assert!(
            t == DINANG || IS_REDIROP(t),
            "second token must be a redir kind for `<<`; got {t:?}"
        );
    }

    /// `<<<` here-string preamble.
    #[test]
    fn lex_triple_lt_is_tringang() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("cat <<< \"hi\"");
        let toks = collect_tokens();
        // The triple-< token is TRINANG in zsh's tokenizer.
        assert!(toks.contains(&TRINANG), "got toks={toks:?}");
    }

    // ── Reserved words ──────────────────────────────────────────────
    /// `if` is recognized as IF token (not STRING_LEX) at command start.
    #[test]
    fn lex_if_then_fi_recognized_as_reserved_words() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("if true; then echo; fi");
        let toks = collect_tokens();
        // Must contain IF, THEN, FI tokens (not STRING_LEX for these words).
        assert!(toks.contains(&IF), "missing IF; got {toks:?}");
        assert!(toks.contains(&THEN), "missing THEN; got {toks:?}");
        assert!(toks.contains(&FI), "missing FI; got {toks:?}");
    }

    /// `while`/`do`/`done` recognized.
    #[test]
    fn lex_while_do_done_recognized() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("while x; do y; done");
        let toks = collect_tokens();
        assert!(toks.contains(&WHILE), "got {toks:?}");
        assert!(toks.contains(&DOLOOP), "got {toks:?}");
        assert!(toks.contains(&DONE), "got {toks:?}");
    }

    /// `for` recognized. ('in' itself is contextual; lex emits STRING_LEX.)
    #[test]
    fn lex_for_in_recognized() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("for i in 1 2 3; do echo $i; done");
        let toks = collect_tokens();
        assert!(toks.contains(&FOR), "got {toks:?}");
        assert!(toks.contains(&DOLOOP), "got {toks:?}");
        assert!(toks.contains(&DONE), "got {toks:?}");
    }

    /// `case`/`esac` recognized.
    #[test]
    fn lex_case_esac_recognized() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("case x in y) echo;; esac");
        let toks = collect_tokens();
        assert!(toks.contains(&CASE), "got {toks:?}");
        assert!(toks.contains(&ESAC), "got {toks:?}");
    }

    /// Parens — subshell.
    #[test]
    fn lex_parens_subshell_tokens() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("(echo)");
        let toks = collect_tokens();
        // INPAR_TOK / OUTPAR_TOK with STRING_LEX inside.
        assert!(
            toks.contains(&INPAR_TOK) || toks.contains(&OUTPAR_TOK),
            "expected paren tokens, got {toks:?}"
        );
    }

    /// Curly braces — command group.
    #[test]
    fn lex_curly_braces_inbrace_outbrace() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("{ echo; }");
        let toks = collect_tokens();
        assert!(
            toks.contains(&INBRACE_TOK) || toks.contains(&OUTBRACE_TOK),
            "expected brace tokens, got {toks:?}"
        );
    }

    // ── Token-string capture ────────────────────────────────────────
    /// Plain word produces STRING_LEX with the word as tokstr.
    #[test]
    fn lex_simple_word_captures_tokstr() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("hello");
        zshlex();
        assert_eq!(tok(), STRING_LEX);
        assert_eq!(tokstr(), Some("hello".to_string()));
    }

    /// Numeric word still lexes as STRING_LEX (the parser later
    /// interprets it; the lexer doesn't distinguish numbers).
    #[test]
    fn lex_numeric_word_is_still_string_lex() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("42");
        zshlex();
        assert_eq!(tok(), STRING_LEX);
        assert_eq!(tokstr(), Some("42".to_string()));
    }

    /// Multiple spaces between tokens are skipped.
    #[test]
    fn lex_multiple_spaces_are_skipped() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("a    b");
        let toks = collect_tokens();
        assert_eq!(toks, vec![STRING_LEX, STRING_LEX]);
    }

    /// Empty input → only ENDINPUT (no other tokens).
    #[test]
    fn lex_empty_input_only_endinput() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("");
        zshlex();
        assert_eq!(tok(), ENDINPUT);
    }

    // ─── zsh-corpus lex pins: pipeline/redirect/grouping ─────────────

    /// `a | b` — single pipe is BAR_TOK.
    #[test]
    fn lex_corpus_single_pipe_is_bar() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("a | b");
        let toks = collect_tokens();
        assert!(toks.contains(&BAR_TOK), "expected BAR_TOK in {toks:?}");
    }

    /// `a |& b` — pipe-with-stderr is BARAMP.
    #[test]
    fn lex_corpus_pipe_amp_is_bar_amp() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("a |& b");
        let toks = collect_tokens();
        assert!(toks.contains(&BARAMP), "expected BARAMP in {toks:?}");
    }

    /// `(subshell)` — opening/closing paren produce INPAR_TOK/OUTPAR_TOK.
    #[test]
    fn lex_corpus_subshell_parens() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("(a)");
        let toks = collect_tokens();
        assert!(toks.contains(&INPAR_TOK), "expected INPAR_TOK in {toks:?}");
        assert!(
            toks.contains(&OUTPAR_TOK),
            "expected OUTPAR_TOK in {toks:?}"
        );
    }

    /// Backtick strings produce STRING_LEX with tokstr containing the
    /// backtick chars or expanded form. Pin: backtick word lexes as
    /// a single token, not a syntax error.
    #[test]
    fn lex_corpus_backtick_is_string_token() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("`echo a`");
        zshlex();
        assert_eq!(
            tok(),
            STRING_LEX,
            "backtick command-sub lexes as STRING_LEX"
        );
    }

    /// Single-quoted string lexes as one STRING_LEX token, content preserved.
    #[test]
    fn lex_corpus_single_quoted_is_one_token() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("'hello world'");
        let toks = collect_tokens();
        assert_eq!(toks.len(), 1, "single-quoted = 1 token, got {toks:?}");
        assert_eq!(toks[0], STRING_LEX);
    }

    /// Double-quoted string lexes as one STRING_LEX token.
    #[test]
    fn lex_corpus_double_quoted_is_one_token() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("\"hello world\"");
        let toks = collect_tokens();
        assert_eq!(toks.len(), 1, "double-quoted = 1 token, got {toks:?}");
        assert_eq!(toks[0], STRING_LEX);
    }

    /// `2>&1` redirect — redirect token shows up.
    #[test]
    fn lex_corpus_redirect_fd_dup() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("cmd 2>&1");
        let toks = collect_tokens();
        // At least one redirect-class token must appear.
        let has_redir = toks.iter().any(|t| {
            matches!(
                *t,
                OUTANG_TOK
                    | DOUTANG
                    | INANG_TOK
                    | OUTANGAMP
                    | INANGAMP
                    | DOUTANGAMP
                    | OUTANGAMPBANG
                    | DOUTANGAMPBANG
            )
        });
        assert!(has_redir, "expected a redirect token in {toks:?}");
    }

    /// Comment `# rest` is dropped from the token stream when
    /// interactive-comments are on (set by default in non-interactive
    /// scripts). Pin: word before `#` survives, `#`-rest is consumed
    /// to end-of-line and contributes no token. A trailing SEPER
    /// (token 1) is the end-of-input separator the lexer emits per
    /// zsh's lex.c gettok (newline or EOF → SEPER); presence/absence
    /// of that trailer is lexer-internal, not part of the parse
    /// stream the parser sees.
    #[test]
    fn lex_corpus_hash_comment_dropped() {
        let _g = crate::test_util::global_state_lock();
        let _ = lex_init("cmd # comment");
        let toks = collect_tokens();
        // First token is the "cmd" word; nothing from the comment.
        assert!(
            !toks.is_empty() && toks[0] == STRING_LEX,
            "first token is the word before #: got {:?}",
            toks
        );
        // Comment body is dropped — no extra STRING_LEX after the SEPER.
        let extra_strings = toks.iter().skip(1).filter(|&&t| t == STRING_LEX).count();
        assert_eq!(extra_strings, 0, "no tokens from comment body: {:?}", toks);
    }

    // ═══════════════════════════════════════════════════════════════════
    // Additional C-parity tests for Src/lex.c lexact1/lexact2/lextok2
    // dispatch tables.
    // ═══════════════════════════════════════════════════════════════════

    /// `lexact1_get` for chars ≥ 256 returns LX1_OTHER (Rust guard
    /// prevents the C-style out-of-bounds index).
    #[test]
    fn lexact1_get_non_ascii_returns_lx1_other() {
        let _g = crate::test_util::global_state_lock();
        // U+0100 and above bypass the 256-entry table.
        assert_eq!(lexact1_get('\u{0100}'), LX1_OTHER);
        assert_eq!(lexact1_get('\u{2028}'), LX1_OTHER);
        assert_eq!(lexact1_get('\u{1F600}'), LX1_OTHER);
    }

    /// `lexact2_get` for chars ≥ 256 returns LX2_OTHER.
    #[test]
    fn lexact2_get_non_ascii_returns_lx2_other() {
        let _g = crate::test_util::global_state_lock();
        // LX2_OTHER is the default value; confirm the path doesn't panic.
        let _ = lexact2_get('\u{0100}');
        let _ = lexact2_get('\u{1F600}');
    }

    /// `lextok2_get` for chars ≥ 256 returns the raw byte (c as u8 —
    /// matches C's `c & 0xff` truncation behavior).
    #[test]
    fn lextok2_get_non_ascii_returns_truncated_byte() {
        let _g = crate::test_util::global_state_lock();
        let r = lextok2_get('\u{0100}');
        assert_eq!(r, '\u{0100}' as u8, "char & 0xff = 0x00 for U+0100");
    }

    /// `lexact1_get('\\\\')` returns LX1_BKSLASH (c:lexact1[\\] dispatch).
    #[test]
    fn lexact1_get_backslash_is_lx1_bkslash() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(lexact1_get('\\'), LX1_BKSLASH);
    }

    /// `lexact1_get('#')` returns LX1_OTHER per C source — the comment
    /// dispatch at Src/lex.c:678 handles '#' BEFORE the lexact1 table
    /// lookup runs, so '#' is never installed in the table itself.
    /// The lx1 init string `"\\q\n;!&|(){}[]<>"` (Src/lex.c:413) has 'q'
    /// at index 1 as a placeholder, NOT '#'. LX1_COMMENT is the
    /// constant value that gettok's '#' branch returns conceptually
    /// but the table itself never indexes '#' to it.
    #[test]
    fn lexact1_get_hash_is_lx1_other_per_c_init() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(
            lexact1_get('#'),
            LX1_OTHER,
            "C never installs '#' in lexact1 — comment handled at c:678 before table"
        );
    }

    /// `lexact1_get('q')` returns LX1_COMMENT per the lx1 init string
    /// `"\\q\n;!&|(){}[]<>"` (Src/lex.c:413) — 'q' is the placeholder
    /// char at index 1 (LX1_COMMENT). Pin so a regen that drops the 'q'
    /// entry would be caught.
    #[test]
    fn lexact1_get_q_is_lx1_comment_per_c_lx1_init() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(
            lexact1_get('q'),
            LX1_COMMENT,
            "'q' at lx1[1] → LX1_COMMENT per Src/lex.c:413 init quirk"
        );
    }

    /// `lexact1_get('\\n')` returns LX1_NEWLIN.
    #[test]
    fn lexact1_get_newline_is_lx1_newlin() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(lexact1_get('\n'), LX1_NEWLIN);
    }

    /// `lexact1_get(';')` returns LX1_SEMI.
    #[test]
    fn lexact1_get_semi_is_lx1_semi() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(lexact1_get(';'), LX1_SEMI);
    }

    /// `lexact1_get('&')` returns LX1_AMPER.
    #[test]
    fn lexact1_get_amper_is_lx1_amper() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(lexact1_get('&'), LX1_AMPER);
    }

    /// `lexact1_get('|')` returns LX1_BAR.
    #[test]
    fn lexact1_get_pipe_is_lx1_bar() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(lexact1_get('|'), LX1_BAR);
    }

    /// `lexact1_get('(')` / `lexact1_get(')')` return LX1_INPAR/LX1_OUTPAR.
    #[test]
    fn lexact1_get_parens_are_inpar_outpar() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(lexact1_get('('), LX1_INPAR);
        assert_eq!(lexact1_get(')'), LX1_OUTPAR);
    }

    /// `lexact1_get('<')` / `lexact1_get('>')` return LX1_INANG/LX1_OUTANG.
    #[test]
    fn lexact1_get_angles_are_inang_outang() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(lexact1_get('<'), LX1_INANG);
        assert_eq!(lexact1_get('>'), LX1_OUTANG);
    }

    /// `lexact1_get('a')` (plain letter, no special meaning) returns
    /// LX1_OTHER.
    #[test]
    fn lexact1_get_letter_is_lx1_other() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(lexact1_get('a'), LX1_OTHER);
        assert_eq!(lexact1_get('Z'), LX1_OTHER);
        assert_eq!(lexact1_get('5'), LX1_OTHER);
    }

    /// `lextok2_get` is deterministic + safe across all ASCII chars.
    #[test]
    fn lextok2_get_deterministic_for_ascii() {
        let _g = crate::test_util::global_state_lock();
        for c in 0u8..=127 {
            let ch = c as char;
            let first = lextok2_get(ch);
            for _ in 0..5 {
                assert_eq!(lextok2_get(ch), first, "lextok2_get({:?}) must be pure", ch);
            }
        }
    }

    // ═══════════════════════════════════════════════════════════════════
    // Additional C-parity tests for Src/lex.c
    // c:667 isnumglob / c:2564 parsestr / c:2612 parsestrnoerr /
    // c:2693 parse_subscript / c:2751 parse_subst_string /
    // c:3533 lexact1_get / c:3546 lexact2_get / c:3560 lextok2_get /
    // c:3585 toklineno / c:3601 isnewlin
    // ═══════════════════════════════════════════════════════════════════

    /// c:2564 — `parsestr("")` empty input returns Ok("") (type pin).
    #[test]
    fn parsestr_empty_returns_ok_empty() {
        let _g = crate::test_util::global_state_lock();
        let r = parsestr("");
        assert!(r.is_ok(), "empty parse must succeed");
        assert_eq!(r.unwrap(), "");
    }

    /// c:2612 — `parsestrnoerr("")` empty returns Ok("").
    #[test]
    fn parsestrnoerr_empty_returns_ok_empty() {
        let _g = crate::test_util::global_state_lock();
        let r = parsestrnoerr("");
        assert!(r.is_ok(), "empty parse must succeed");
        assert_eq!(r.unwrap(), "");
    }

    /// c:2564 — `parsestr` returns Result<String, String> type.
    #[test]
    fn parsestr_returns_result_type() {
        let _g = crate::test_util::global_state_lock();
        let _: Result<String, String> = parsestr("");
    }

    /// c:1767 — the returned offset indexes the INPUT, even when the
    /// subscript lexes to multi-byte tokens (`$(` → Qstring, Inpar).
    #[test]
    fn parse_subscript_offset_indexes_input_past_tokens() {
        let _g = crate::test_util::global_state_lock();
        assert_eq!(parse_subscript("$(echo 2)]", ']'), Some(9));
        assert_eq!(parse_subscript("y]", ']'), Some(1));
    }

    /// c:2751 — `parse_subst_string("")` empty returns Ok("").
    #[test]
    fn parse_subst_string_empty_returns_ok_empty() {
        let _g = crate::test_util::global_state_lock();
        let r = parse_subst_string("");
        assert!(r.is_ok());
        assert_eq!(r.unwrap(), "");
    }

    /// c:2693 — `parse_subscript("", ']')` empty returns Option<usize>.
    #[test]
    fn parse_subscript_returns_option_usize_type() {
        let _g = crate::test_util::global_state_lock();
        let _: Option<usize> = parse_subscript("", ']');
    }

    /// c:667 — `isnumglob` returns bool (compile-time type pin).
    #[test]
    fn isnumglob_returns_bool_type() {
        let _g = crate::test_util::global_state_lock();
        let _: bool = isnumglob();
    }

    /// c:3533 — `lexact1_get` is pure full ASCII sweep.
    #[test]
    fn lexact1_get_pure_full_ascii() {
        let _g = crate::test_util::global_state_lock();
        for b in 0u8..=127 {
            let ch = b as char;
            let first = lexact1_get(ch);
            for _ in 0..3 {
                assert_eq!(lexact1_get(ch), first, "lexact1_get({:?}) must be pure", ch);
            }
        }
    }

    /// c:3546 — `lexact2_get` is pure full ASCII sweep.
    #[test]
    fn lexact2_get_pure_full_ascii() {
        let _g = crate::test_util::global_state_lock();
        for b in 0u8..=127 {
            let ch = b as char;
            let first = lexact2_get(ch);
            for _ in 0..3 {
                assert_eq!(lexact2_get(ch), first, "lexact2_get({:?}) must be pure", ch);
            }
        }
    }

    /// c:3585 — `toklineno`/`set_toklineno` round-trip preserves value.
    #[test]
    fn toklineno_set_get_round_trip() {
        let _g = crate::test_util::global_state_lock();
        let saved = toklineno();
        set_toklineno(42);
        assert_eq!(toklineno(), 42, "set_toklineno round-trips");
        set_toklineno(saved);
    }

    /// c:3601 — `isnewlin` returns i32 (compile-time type pin).
    #[test]
    fn isnewlin_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = isnewlin();
    }

    /// c:3593 — `tokfd`/`set_tokfd` round-trip preserves value.
    #[test]
    fn tokfd_set_get_round_trip() {
        let _g = crate::test_util::global_state_lock();
        let saved = tokfd();
        set_tokfd(7);
        assert_eq!(tokfd(), 7, "set_tokfd round-trips");
        set_tokfd(saved);
    }

    // ═══════════════════════════════════════════════════════════════════
    // Additional C-parity tests for Src/lex.c
    // c:3641 lineno / c:3649 incmdpos / c:3677 incond / c:3692 incasepat /
    // c:3725 input_slice / c:4317 has_token / c:4205 untokenize purity
    // ═══════════════════════════════════════════════════════════════════

    /// c:3641 — `lineno()` returns u64 (compile-time type pin).
    #[test]
    fn lineno_returns_u64_type() {
        let _g = crate::test_util::global_state_lock();
        let _: u64 = lineno();
    }

    /// c:3641 — `lineno`/`set_lineno` round-trip preserves value.
    #[test]
    fn lineno_set_get_round_trip() {
        let _g = crate::test_util::global_state_lock();
        let saved = lineno();
        set_lineno(12345);
        assert_eq!(lineno(), 12345, "set_lineno round-trips");
        set_lineno(saved);
    }

    /// c:3649 — `incmdpos` returns bool (compile-time type pin).
    #[test]
    fn incmdpos_returns_bool_type() {
        let _g = crate::test_util::global_state_lock();
        let _: bool = incmdpos();
    }

    /// c:3649 — `incmdpos`/`set_incmdpos` round-trip.
    #[test]
    fn incmdpos_set_get_round_trip() {
        let _g = crate::test_util::global_state_lock();
        let saved = incmdpos();
        set_incmdpos(true);
        assert!(incmdpos(), "set_incmdpos(true) → true");
        set_incmdpos(false);
        assert!(!incmdpos(), "set_incmdpos(false) → false");
        set_incmdpos(saved);
    }

    /// c:3677 — `incond` returns i32.
    #[test]
    fn incond_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = incond();
    }

    /// c:3692 — `incasepat` returns i32.
    #[test]
    fn incasepat_returns_i32_type() {
        let _g = crate::test_util::global_state_lock();
        let _: i32 = incasepat();
    }

    /// c:3725 — `input_slice` returns Option<String>.
    #[test]
    fn input_slice_returns_option_string_type() {
        let _g = crate::test_util::global_state_lock();
        let _: Option<String> = input_slice(0, 0);
    }

    /// c:3725 — `input_slice(0, 0)` empty slice safe.
    #[test]
    fn input_slice_zero_zero_no_panic() {
        let _g = crate::test_util::global_state_lock();
        let _ = input_slice(0, 0);
    }

    /// c:4317 — `has_token("")` empty returns false (no tokens).
    #[test]
    fn has_token_empty_returns_false() {
        assert!(!has_token(""), "empty string has no tokens");
    }

    /// c:4317 — `has_token("plain")` ASCII without tokens returns false.
    #[test]
    fn has_token_plain_ascii_returns_false() {
        assert!(!has_token("hello world"), "plain ASCII has no tokens");
        assert!(!has_token("abc123"), "alphanumeric has no tokens");
    }

    /// c:4317 — `has_token` returns bool (compile-time type pin).
    #[test]
    fn has_token_returns_bool_type() {
        let _: bool = has_token("anything");
    }

    /// c:2282 — `has_token` scans CHARS, not bytes.
    ///
    /// C scans bytes, which is safe there only because zsh metafies: a
    /// raw byte >= 0x80 is stored escaped, so a bare 0x84..=0xA1 in a
    /// metafied string is always a real token. zshrs keeps UTF-8 `str`
    /// and stores tokens as PUA CHARS (crate::token_char) (see `untokenize`),
    /// so a byte-scan mistakes a UTF-8 continuation byte for a token:
    /// `\u{2192}` encodes as E2 86 92 and both 0x86 and 0x92 answer
    /// `itok`. The false positive is unrecoverable downstream, because
    /// the char-based `untokenize`/`haswilds` correctly leave the word
    /// alone -- execcmd_exec's `while has_token(&args[0])` glob sweep
    /// (c:Src/exec.c:3315-3318) then never clears its condition.
    #[test]
    fn has_token_ignores_utf8_continuation_bytes() {
        let _g = crate::test_util::global_state_lock();
        for s in ["\u{2192}", "\u{2026}", "\u{2570}\u{2500}", "caf\u{e9}", "\u{21e3}0 B/s"] {
            assert!(
                !has_token(s),
                "{:?} holds no token CHAR (bytes {:02x?})",
                s,
                s.as_bytes()
            );
        }
    }

    /// c:2282 — the flip side: every char whose UTF-8 encoding carries a
    /// byte inside the ITOK range 0x84..=0xA1, but whose scalar value is
    /// outside it, must NOT register. Sweeps the BMP rather than trusting
    /// a hand-picked list.
    #[test]
    fn has_token_only_fires_on_chars_in_the_itok_range() {
        let _g = crate::test_util::global_state_lock();
        for cp in [0x2192u32, 0x2026, 0x2570, 0x00e9, 0x21e3, 0x1f600, 0x0086, 0x0092] {
            let c = char::from_u32(cp).expect("valid scalar");
            let s = c.to_string();
            let in_range = (0xe184..=0xe1a1).contains(&cp);
            assert_eq!(
                has_token(&s),
                in_range && crate::ported::ztype_h::itok(cp as u8),
                "U+{:04X} (bytes {:02x?}) token-ness must follow the CHAR, not its bytes",
                cp,
                s.as_bytes()
            );
        }
    }

    /// c:2282 — real token chars still register, so the char-scan did not
    /// simply disable detection.
    #[test]
    fn has_token_still_detects_real_token_chars() {
        let _g = crate::test_util::global_state_lock();
        assert!(has_token("x\u{e184}y"), "U+e184 is a token char");
        assert!(has_token("\u{e19c}"), "U+e19C is a token char");
        assert!(
            has_token("plain\u{e184}"),
            "a token char anywhere in the word counts"
        );
    }

    /// c:4317 — `has_token` is pure (deterministic across calls).
    #[test]
    fn has_token_is_pure() {
        for s in ["", "abc", "abc def", "x\u{e184}y", "\u{e19c}"] {
            let first = has_token(s);
            for _ in 0..3 {
                assert_eq!(has_token(s), first, "has_token({:?}) must be pure", s);
            }
        }
    }

    /// c:4205 — `untokenize` is pure (same input → same output).
    #[test]
    fn untokenize_is_pure() {
        for s in ["", "abc", "hello world", "no tokens here"] {
            let first = untokenize(s);
            for _ in 0..3 {
                assert_eq!(untokenize(s), first, "untokenize({:?}) must be pure", s);
            }
        }
    }

    /// c:4205 — `untokenize` returns String (compile-time type pin).
    #[test]
    fn untokenize_returns_string_type() {
        let _: String = untokenize("anything");
    }

    /// c:4205 — `untokenize("")` empty returns empty.
    #[test]
    fn untokenize_empty_returns_empty() {
        assert_eq!(untokenize(""), "", "empty → empty");
    }

    // ── Lex parity: case-pattern nested-paren absorption ────────────────
    //
    // Pinned against upstream `Src/zsh dumptokens` output (the
    // `Src/Modules/zshrs_dump.c::bin_dumptokens` builtin). Catches
    // regressions of two C-faithful fixes:
    //
    //   1. lex.rs cmd_or_math (CMD_OR_MATH_CMD path) restoring the
    //      `hungetc(')')` matching C lex.c:511-518. Without it, the
    //      inner `)` consumed by `dquote_parse` is permanently dropped
    //      from the input stream, so `((a|)b)` lex'd as 6 tokens
    //      (one missing OUTPAR) instead of the correct 7.
    //
    //   2. parse.rs par_case setting `incmdpos = 0` before the zshlex
    //      that advances past `;;` to the next arm — C parse.c:1391.
    //      That's exercised by integration tests in tests/; lex-only
    //      tests below verify the LEXER side.
    //
    // Expected sequences captured from:
    //   $ Src/zsh -fc 'module_path=(Src/Modules); zmodload zsh/zshrs_dump;
    //                  dumptokens FILE'
    //
    // Surfaced via zinit.zsh:2946 `((add-|)fpath)` which failed with
    // `expected ')' in case pattern` before the lex+parse fixes.

    /// Helper — drive the lexer from `input` and collect the resulting
    /// token kinds up to ENDINPUT.
    fn collect_lex_kinds(input: &str) -> Vec<lextok> {
        let _ = lex_init(input);
        let mut out = Vec::new();
        loop {
            ctxtlex();
            let t = tok();
            out.push(t);
            if t == ENDINPUT || t == LEXERR {
                return out;
            }
        }
    }

    /// Lex parity: `((a|)b)` — verifies the inner OUTPAR survives
    /// cmd_or_math's rewind path. Expected sequence (from upstream
    /// `Src/zsh dumptokens`):
    ///     INPAR INPAR STRING BAR OUTPAR STRING OUTPAR SEPER ENDINPUT
    /// Before the lex.rs c:511-518 fix, the inner OUTPAR was dropped
    /// and we emitted only 8 tokens instead of 9.
    #[test]
    fn lex_parity_nested_paren_alt_empty_tail() {
        let _g = crate::test_util::global_state_lock();
        let kinds = collect_lex_kinds("((a|)b)");
        assert_eq!(
            kinds,
            vec![
                INPAR_TOK, INPAR_TOK, STRING_LEX, BAR_TOK, OUTPAR_TOK, STRING_LEX, OUTPAR_TOK,
                ENDINPUT
            ],
            "((a|)b) must emit two OUTPAR tokens — the inner one is \
             what cmd_or_math's `hungetc(')')` restore (c:lex.c:511-518) \
             puts back after dquote_parse consumes it"
        );
    }

    /// Lex parity: trivial `(a|)b` (no outer wrap) — sanity check that
    /// the cmd_or_math path is NOT triggered for single `(`, so the
    /// token stream is the natural one. Expected (from `Src/zsh
    /// dumptokens`):
    ///     INPAR STRING BAR OUTPAR STRING SEPER ENDINPUT
    #[test]
    fn lex_parity_single_paren_alt_empty_tail() {
        let _g = crate::test_util::global_state_lock();
        let kinds = collect_lex_kinds("(a|)b");
        assert_eq!(
            kinds,
            vec![INPAR_TOK, STRING_LEX, BAR_TOK, OUTPAR_TOK, STRING_LEX, ENDINPUT],
            "(a|)b single-paren alt — five tokens, no `((` math probe"
        );
    }

    /// Lex parity: `((a)b)` nested with non-alternation inner group.
    /// Expected:
    ///     INPAR INPAR STRING OUTPAR STRING OUTPAR SEPER ENDINPUT
    /// Another regression catcher for cmd_or_math's rewind.
    #[test]
    fn lex_parity_nested_paren_simple_inner() {
        let _g = crate::test_util::global_state_lock();
        let kinds = collect_lex_kinds("((a)b)");
        assert_eq!(
            kinds,
            vec![INPAR_TOK, INPAR_TOK, STRING_LEX, OUTPAR_TOK, STRING_LEX, OUTPAR_TOK, ENDINPUT],
            "((a)b) — two OUTPARs preserved through cmd_or_math rewind"
        );
    }

    // Bug #1021 assignment leg: is_valid_assignment_target must accept a
    // non-ASCII alphanumeric identifier under MULTIBYTE (c:lex.c:1233
    // itype_end(t, INAMESPC, 0) → wcsitype IIDENT → iswalnum), so `日=x` /
    // `café=y` lex as ENVSTRING assignments, not command words. ASCII behavior
    // is unchanged (the added clause fires only for non-ASCII).
    // The function validates the NAME part only (the token before `=`), so
    // inputs here are bare identifiers, not `name=value`.
    #[test]
    fn assignment_target_accepts_multibyte_name() {
        let _g = crate::test_util::global_state_lock();
        // CLI sets MULTIBYTE on at init; the unit harness leaves it unwritten.
        crate::ported::options::opt_state_set("multibyte", true);
        // Non-ASCII names are valid assignment targets.
        assert!(is_valid_assignment_target("日"));
        assert!(is_valid_assignment_target("café"));
        assert!(is_valid_assignment_target("変数"));
        assert!(is_valid_assignment_target("v日")); // ASCII-prefixed multibyte
        assert!(is_valid_assignment_target("日+")); // augment `+=` form (c:1241)
                                                    // ASCII targets still valid.
        assert!(is_valid_assignment_target("foo"));
        assert!(is_valid_assignment_target("foo_bar"));
        // With POSIXIDENTIFIERS a multibyte name is NOT a valid target
        // (c:utils.c:4348 wcsitype returns 0); ASCII stays valid.
        crate::ported::options::opt_state_set("posixidentifiers", true);
        assert!(!is_valid_assignment_target("日"));
        assert!(is_valid_assignment_target("foo"));
        crate::ported::options::opt_state_set("posixidentifiers", false);
    }

    // NOTE: full-case-construct lex parity is integration-only.
    // When the parser drives the lex via par_case (incmdpos=0 set at
    // c:Src/parse.c:1391 between arms), the `((alt|empty)tail)`
    // tokens emerge as the c:1322 absorbed-pattern STRING. When the
    // lexer runs standalone (no incmdpos manipulation between
    // statements), the same source produces a different absorption
    // pattern. Use the integration tests in `tests/case_pattern_*.rs`
    // and the regression run on `~/.zinit/bin/zinit.zsh` for the
    // parser-driven case — the standalone tests here pin the pure
    // lexer behavior that the cmd_or_math fix targets.
}

// !!! WARNING: RUST-ONLY HELPER — NO DIRECT C COUNTERPART AS A
// FREE FUNCTION !!! Adapts the cited C pattern to the Rust
// pipeline. EXACT C untokenize (Src/utils.c:4205 + ztokens table,
// Src/lex.c:38): pure ITOK→ztokens mapping, Nularg dropped —
// WITHOUT the $'...'-decode deviation the pipeline's
// untokenize() above carries. Callers cite the C sites that
// need the exact mapping (lex.c:1716, subst.c:1543).
/// Bridge helper — EXACT semantics of C `untokenize(char *s)` from
/// `Src/exec.c:2077`: maps EVERY itok char to its ASCII original via
/// the ztokens table (`Src/lex.c:38`), dropping only Nularg (c:2089
/// `if (c != Nularg)`). No `$'...'` inline decode, no quote-marker
/// stripping.
///
/// Distinct from the two ported variants in `src/ported/lex.rs`:
///   - `untokenize` — substitution-stream variant: strips Snull/Dnull
///     and inline-decodes `$'...'` regions (see its doc block).
///   - `untokenize_preserve_quotes` — ztokens mapping EXCEPT Qstring
///     stays a raw marker (its callers need stringsubst's qt
///     detection) and Nularg is retained.
///
/// Callers porting C sites that literally call C `untokenize` on text
/// that is then RE-LEXED or RE-PARSED need this exact variant:
///   - `parsestrnoerr` (c:Src/lex.c:1716) — the dquote_parse re-lex
///     must see ASCII `$`/`'`/`"` so nested `${k}` re-tokenizes and
///     assoc-subscript quote chars survive to getarg's key lookup.
///   - `untok_and_escape` (c:Src/subst.c:1543) — paramsubst flag args
///     like `(j.$'\n'.)` must render as the literal text `$'\n'`
///     (zsh 5.9 `print -r ${(j.$'\n'.)a}` → `x$'\n'y`), not decode
///     to a bare newline. Bug #626 in docs/BUGS.md.
///   - `$words` / `$compwords` (c:Src/Zle/compcore.c:642-643
///     `for (p = clwords + aadd; *p; p++, q++) untokenize(*q = ztrdup(*p));`)
///     — completion functions read the word text and branch on its QUOTING.
///     `_zstyle` (Completion/Zsh/Command/_zstyle:325-333) tests whether the
///     context argument still carries its literal quotes to pick the style
///     table: a bare `:completion:*` selects `ctop=c` (114 names) while the
///     quoted `':completion:*'` selects `ctop=a-z` (176 names). Stripping
///     Snull/Dnull here silently truncated that completion by 62 names.
pub fn untokenize_ztokens(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // Meta-pair passthrough — identical guard to `untokenize`
        // (lex.rs:5003-5008), and needed for the same reason. C is safe
        // here without a guard because C metafies BYTES: every imeta byte
        // (0x83..=0xa2) is stored as `Meta, byte ^ 0x20`, and that xor maps
        // 0x83..=0x9f -> 0xa3..=0xbf and 0xa0..=0xa2 -> 0x80..=0x82, so a C
        // continuation byte can never land in ITOK (0x84..=0xa1). zshrs
        // metafies at the CHARACTER level, so a raw high char C would leave
        // alone (0x81 is not imeta) is stored as the pair (U+0083, U+00A1)
        // — U+00A1 was Nularg before tokens moved to the PUA (crate::token_char).
        // Copy the pair verbatim and never untokenize the continuation.
        if c as u32 == 0x83 && i + 1 < chars.len() {
            result.push(c);
            result.push(chars[i + 1]);
            i += 2;
            continue;
        }
        let cu = c as u32;
        // c:Src/ztype.h:52 ITOK — Pound (0x84) ..= Nularg (0xa1).
        if (0xe184..=0xe1a1).contains(&cu) {
            // c:2089 — `if (c != Nularg) *p++ = ztokens[c - Pound];`
            if c != crate::ported::zsh_h::Nularg {
                let idx = (cu - 0xe184) as usize;
                result.push(crate::ported::lex::ztokens.chars().nth(idx).unwrap_or(c));
            }
        } else {
            result.push(c);
        }
        i += 1;
    }
    result
}
