//! What the completion engine hands a completion function, and what it puts
//! on the line, for a bare `compadd` widget (no compsys involved).
//!
//! Each case installs `_f` as a `complete-word` widget, types a line, presses
//! TAB, and dumps the buffer, the cursor and `$st` (whatever `_f` recorded)
//! from inside a widget.
//!
//! Skip pattern: no-ops silently when `zsh` isn't on PATH or when
//! `zsh/zpty` will not load. Harness contract: `zpty_probe`.

use crate::zpty_probe::{assert_same_dump, dump_widget, sq, DUMP_KEY_PUMPED, OPEN_PUMPED};

/// Records `$words`/`$CURRENT`/context before the matches are added.
const WORDS: &str = "st=\"$CURRENT:${(j:,:)${(@qq)words}}:$compstate[context]\"";
/// Records the unambiguous string and the cursor in it, after they are added.
/// Reading `nmatches` first makes the engine build its permanent match list.
const UNAMBIGUOUS: &str =
    "st=\"$compstate[nmatches]:$compstate[unambiguous]:$compstate[unambiguous_cursor]\"";

/// TAB on `left` with the cursor before `right`, completed by a widget whose
/// body is `body`.
fn tab(body: &str, left: &str, right: &str) -> String {
    let back = "\\C-b".repeat(right.chars().count());
    type_keys(
        body,
        &[&format!("{}$'{back}\\t'", sq(&format!("{left}{right}")))],
    )
}

/// Types each of `keys` (shell words) at a widget whose body is `body`,
/// letting the shell finish with one before sending the next.
fn type_keys(body: &str, keys: &[&str]) -> String {
    let writes: String = keys
        .iter()
        .map(|k| format!("zpty -w -n w {k}; pump\n"))
        .collect();
    format!(
        "{OPEN_PUMPED}
zpty -w w {}
zpty -w w 'setopt completeinword; zle -C t complete-word _f; bindkey \"^I\" t'
{}
pump
{writes}{DUMP_KEY_PUMPED}",
        sq(&format!("_f() {{ {body} }}")),
        dump_widget("\"BUF=[$BUFFER] CUR=[$CURSOR] ST=[$st]\""),
    )
}

/// c:Src/Zle/compcore.c:604-616 / 636-645 / 751 — the name half of an
/// assignment is not one of `$words`, and CURRENT counts without it.
#[test]
fn words_in_an_assignment_value_leave_out_the_name() {
    for (left, right) in [("v=x", ""), ("v=(a b", ""), ("v=x", " z")] {
        assert_same_dump(
            &tab(&format!("{WORDS}; compadd -- xyz"), left, right),
            &format!("$words and $CURRENT for `{left}`"),
        );
    }
}

/// c:Src/Zle/zle_tricky.c:1708 — the text of a subscript or an arithmetic
/// expression is tokenized, so a `$name` in it is a parameter context (and
/// c:577-590 then keeps `$words`).
#[test]
fn a_parameter_inside_a_subscript_or_arithmetic_completes() {
    for left in ["print $path[$HO", "print $((1+$HO", "v[$HO"] {
        assert_same_dump(
            &tab(&format!("{WORDS}; compadd -- HOME foo"), left, ""),
            &format!("completing the parameter in `{left}`"),
        );
    }
}

/// c:Src/Zle/compcore.c:2137 — `${name` typed without its brace gets one.
#[test]
fn an_open_brace_parameter_is_closed() {
    assert_same_dump(
        &tab("compadd -e -- HOME", "print ${HO", ""),
        "completing `${HO` closed the brace",
    );
}

/// c:Src/Zle/compcore.c:2040-2071 — the `compadd -C` entry does not take part
/// in the unambiguous string.
#[test]
fn the_all_matches_entry_is_not_part_of_the_unambiguous_string() {
    assert_same_dump(
        &tab(&format!("compadd -C -- x; {UNAMBIGUOUS}"), "print f", ""),
        "$compstate[unambiguous] with only the `compadd -C` entry",
    );
}

/// c:Src/Zle/compcore.c:2697-2714 — a `-s` suffix takes over the last, empty
/// part of the match, so the common end of the matches survives next to it and
/// matches with different suffixes have no common string at all.
#[test]
fn a_hidden_suffix_joins_the_end_of_the_match() {
    for body in [
        "compadd -s z -- fo f.o.o",
        "compadd -s z -- foo_baz; compadd -- foo_baz",
    ] {
        assert_same_dump(
            &tab(&format!("{body}; {UNAMBIGUOUS}"), "print f", ""),
            &format!("`{body}`"),
        );
    }
}

/// c:Src/Zle/zle_tricky.c:1170 — the line is lexed with LEXFLAGS_ZLE alone, so
/// an unfinished `((` keeps only its text as the word, and a nested quote inside
/// an open `"${` (c:1215-1227, an even number of quotes) is no word at all: the
/// function is not called.
#[test]
fn unfinished_arithmetic_and_quoted_brace_parameters_lex_as_in_zsh() {
    for (left, right) in [("(( $HO", ""), ("print \"${PA", "\""), ("print \"${HO", "")] {
        assert_same_dump(
            &tab(&format!("{WORDS}; compadd -- HOME PATH"), left, right),
            &format!("`{left}` before `{right}`"),
        );
    }
}

/// c:Src/Zle/compcore.c:2318-2369 — what a matcher matched of the `-p`/`-s`
/// affix is what goes into the unambiguous string, not the affix's own text.
#[test]
fn a_matched_path_affix_contributes_its_matched_parts() {
    for (body, left, right) in [
        ("compadd -p a/ -M 'l:|=* r:|=*' -- foo", "print /", ""),
        (
            "compadd -p ab/ -M 'm:{a-z}={A-Z}' -- foo fob",
            "print a",
            "",
        ),
        // `-Q`: the prefix is already quoted (c:2288-2291).
        (
            "compadd -Q -p '$HOME/' -M 'r:|/=* r:|=*' -- foo fob",
            "print $HOME/",
            "",
        ),
        (
            "compadd -s b/c -M 'r:|/=* r:|=*' -- foo fob",
            "print f",
            "/",
        ),
        (
            "compadd -s bcd -M 'm:{a-zA-Z}={A-Za-z}' -- foo fob",
            "print f",
            "CD",
        ),
    ] {
        assert_same_dump(
            &tab(&format!("{body}; {UNAMBIGUOUS}"), left, right),
            &format!("`{body}` on `{left}` before `{right}`"),
        );
    }
}

/// c:Src/Zle/zle_tricky.c:1123-1125 — the text around an open brace is
/// forgotten when the next completion starts. Kept, it filtered out every match
/// on the lines typed after one `{a,f<TAB>`.
#[test]
fn completing_in_an_open_brace_does_not_affect_later_completions() {
    assert_same_dump(
        &type_keys(
            "compadd -S ' ' -- foobar",
            &["'print {a,f'$'\\t'", "$'\\C-u''print f'$'\\t'"],
        ),
        "a completion on a plain line after one inside `{a,`",
    );
}

/// A `}` right after the cursor in an unfinished `$(` is read, pushed back and
/// read again (c:Src/lex.c:1457-1469); losing count of it never ended.
#[test]
fn a_brace_after_the_cursor_in_a_command_substitution_terminates() {
    assert_same_dump(
        &tab("compadd -- foobar", "print $(f", "}"),
        "`print $(f` before `}`",
    );
}

/// c:Src/jobs.c:582 — the window size is re-read when a foreground job ends.
/// Inside a widget that repaints the prompt, which reads the job table: a
/// shell still holding the table there never comes back. The first `stty` gives
/// the 0x0 pty a real size, without which c:1905 ignores the change.
#[test]
fn a_resize_during_a_widgets_command_does_not_hang() {
    assert_same_dump(
        &tab(
            "stty rows 24 cols 80 </dev/tty; stty cols 97 </dev/tty; st=$COLUMNS; compadd -- foobar",
            "print foo",
            "",
        ),
        "the widget finished after its command resized the terminal",
    );
}
