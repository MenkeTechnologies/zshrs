//! End-to-end regression tests for BUGS.md entries.
//!
//! Each fixed entry in `docs/BUGS.md` gets a subprocess parity test
//! here. If a fix regresses, the test fails before merge.
//!
//! Pattern mirrors `tests/recent_ports_parity.rs`: spawn the freshly
//! built `target/debug/zshrs` with `--zsh` and assert the stdout +
//! exit-code match the expected zsh-reference output.

#![allow(clippy::needless_raw_string_hashes)]
// Function names below preserve the literal zsh prompt-escape case
// (e.g. `%T` ≠ `%t`, `%D` ≠ `%d`) — non_snake_case is intentional.
#![allow(non_snake_case)]

use std::path::PathBuf;
use std::process::Command;

fn zshrs_bin() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_zshrs") {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return Some(pb);
        }
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    [
        manifest.join("target/debug/zshrs"),
        manifest.join("target/release/zshrs"),
    ]
    .into_iter()
    .find(|cand| cand.exists())
}

fn run_zshrs(script: &str) -> (i32, String, String) {
    let bin = match zshrs_bin() {
        Some(b) => b,
        None => {
            eprintln!("skip: zshrs binary not built");
            return (0, String::new(), String::new());
        }
    };
    let out = Command::new(&bin)
        .args(["--zsh", "-c", script])
        .env_remove("ZSHRS_CACHE")
        .env_remove("ZDOTDIR")
        .output()
        .unwrap_or_else(|e| panic!("spawn {bin:?}: {e}"));
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// `run_zshrs`, but the script travels in a file (`zshrs --zsh FILE`)
/// instead of a `-c` argument. Linux caps one argv string at
/// MAX_ARG_STRLEN (32 pages, 128 KiB), so a larger script fails to spawn
/// with E2BIG before zshrs ever runs.
fn run_zshrs_file(script: &str) -> (i32, String, String) {
    let bin = match zshrs_bin() {
        Some(b) => b,
        None => {
            eprintln!("skip: zshrs binary not built");
            return (0, String::new(), String::new());
        }
    };
    let file = tempfile::NamedTempFile::new().expect("script tempfile");
    std::fs::write(file.path(), script).expect("write script");
    let out = Command::new(&bin)
        .arg("--zsh")
        .arg(file.path())
        .env_remove("ZSHRS_CACHE")
        .env_remove("ZDOTDIR")
        .output()
        .unwrap_or_else(|e| panic!("spawn {bin:?}: {e}"));
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #5 — print -P %j %T %D{…} escape dispatch
// Fix: src/ported/prompt.rs::putpromptchar
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug5_percent_j_prints_job_count_not_literal() {
    let (ec, stdout, _) = run_zshrs(r#"print -P "%j""#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0, "exit 0");
    let trimmed = stdout.trim();
    assert_ne!(trimmed, "%j", "must NOT emit literal %j");
    assert!(
        trimmed.chars().all(|c| c.is_ascii_digit()),
        "%j must be a decimal job count, got {:?}",
        trimmed
    );
}

#[test]
fn bug5_percent_T_prints_hhmm_not_literal() {
    let (_, stdout, _) = run_zshrs(r#"print -P "%T""#);
    if zshrs_bin().is_none() {
        return;
    }
    let trimmed = stdout.trim();
    assert_ne!(trimmed, "%T", "must NOT emit literal %T");
    // zsh %T is %K:%M — hour has NO leading zero (zsh 5.9 at 00:50
    // prints "0:50"), so the shape is H:MM or HH:MM, 4-5 chars. The
    // old fixed len==5 assertion failed for ~10 hours of every day.
    let parts: Vec<&str> = trimmed.split(':').collect();
    assert_eq!(parts.len(), 2, "H:MM shape, got {:?}", trimmed);
    assert!(
        (1..=2).contains(&parts[0].len())
            && parts[1].len() == 2
            && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit())),
        "H:MM digits, got {:?}",
        trimmed
    );
}

#[test]
fn bug5_percent_D_braces_year_emits_4_digit_year() {
    let (_, stdout, _) = run_zshrs(r#"print -P "%D{%Y}""#);
    if zshrs_bin().is_none() {
        return;
    }
    let trimmed = stdout.trim();
    assert_ne!(trimmed, "%D{%Y}", "%D{{...}} must NOT emit literally");
    let year: u32 = trimmed
        .parse()
        .unwrap_or_else(|_| panic!("expected 4-digit year, got {:?}", trimmed));
    assert!(year >= 2025, "year >= 2025, got {}", year);
}

#[test]
fn bug5_percent_bang_prints_history_number_not_literal() {
    let (_, stdout, _) = run_zshrs(r#"print -P "%!""#);
    if zshrs_bin().is_none() {
        return;
    }
    let trimmed = stdout.trim();
    assert_ne!(trimmed, "%!", "must NOT emit literal %!");
    // Allow leading minus for negative histct (defensive); body must
    // be decimal.
    let body = trimmed.strip_prefix('-').unwrap_or(trimmed);
    assert!(
        body.chars().all(|c| c.is_ascii_digit()),
        "%! must be a (signed) decimal, got {:?}",
        trimmed
    );
}

#[test]
fn bug5_percent_star_prints_hhmmss() {
    let (_, stdout, _) = run_zshrs(r#"print -P "%*""#);
    if zshrs_bin().is_none() {
        return;
    }
    let trimmed = stdout.trim();
    assert_ne!(trimmed, "%*", "must NOT emit literal %*");
    // zsh %* is %K:%M:%S — hour has no leading zero (see %T note
    // above), so 7-8 chars depending on the hour.
    let parts: Vec<&str> = trimmed.split(':').collect();
    assert_eq!(parts.len(), 3, "H:MM:SS shape, got {:?}", trimmed);
    assert!(
        (1..=2).contains(&parts[0].len())
            && parts[1].len() == 2
            && parts[2].len() == 2
            && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit())),
        "H:MM:SS digits, got {:?}",
        trimmed
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #7 — local arr=( $=s ) word-split on IFS
// Fix: src/ported/builtin.rs::bin_typeset (=(…) paren-init handler)
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug7_local_array_dollar_equals_splits_on_colon_ifs() {
    let (ec, stdout, stderr) = run_zshrs(
        r#"f() { local s=a:b:c IFS=:; local -a arr=( $=s ); echo "n=${#arr[@]} first=${arr[1]}"; }; f"#,
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0, "exit 0 (stderr={:?})", stderr);
    assert!(
        stdout.contains("n=3"),
        "$= must split a:b:c on IFS=: into 3 fields, got {:?}",
        stdout
    );
    assert!(
        stdout.contains("first=a"),
        "first field must be 'a', got {:?}",
        stdout
    );
}

#[test]
fn bug7_typeset_a_array_dollar_equals_splits_on_default_ifs() {
    let (ec, stdout, stderr) = run_zshrs(
        r#"f() { local s="x y z"; typeset -a arr=( $=s ); echo "n=${#arr[@]} all=${arr[*]}"; }; f"#,
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0, "exit 0 (stderr={:?})", stderr);
    assert!(
        stdout.contains("n=3"),
        "$= must split 'x y z' on default IFS into 3 fields, got {:?}",
        stdout
    );
    assert!(
        stdout.contains("all=x y z"),
        "joined output must be 'x y z', got {:?}",
        stdout
    );
}

#[test]
fn bug7_plain_array_element_no_dollar_equals_passes_through() {
    let (ec, stdout, stderr) = run_zshrs(
        r#"f() { local x=hello; local -a arr=( $x world "literal text" ); echo "n=${#arr[@]} last=${arr[-1]}"; }; f"#,
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0, "exit 0 (stderr={:?})", stderr);
    // zsh truth (5.9, byte-verified): without $=, no splitting at
    // all — $x stays one word, the DQ "literal text" stays one word,
    // so n=3 and last is the intact quoted string. The old pin
    // asserted the broken split_whitespace pass (n=4) that has
    // since been fixed.
    assert!(
        stdout.contains("n=3 last=literal text"),
        "no splitting without $=, got {:?}",
        stdout
    );
}

#[test]
fn bug7_dollar_equals_on_unset_var_yields_empty_array() {
    let (ec, stdout, _) = run_zshrs(
        r#"f() { local -a arr=( $=zshrs_test_unset_var_xyz ); echo "n=${#arr[@]}"; }; f"#,
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0);
    assert!(
        stdout.contains("n=0"),
        "$= on unset var → empty array, got {:?}",
        stdout
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #563 — `zformat -F` (no args) error message format diverges
// Fix: src/ported/builtin.rs BUILTIN("zformat", ...) minargs 0→3,
// optstring "Faf"→None matching Src/Modules/zutil.c:2136.
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug563_zformat_minus_F_no_args_emits_canonical_not_enough_arguments() {
    let (ec, _stdout, stderr) = run_zshrs(r#"zformat -F"#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 1, "exit 1 expected");
    assert!(
        stderr.contains("not enough arguments"),
        "must emit canonical 'not enough arguments' (zsh dispatcher message), got stderr={:?}",
        stderr
    );
    assert!(
        !stderr.contains("missing arguments to"),
        "must NOT emit pre-fix Rust-only message, got stderr={:?}",
        stderr
    );
}

#[test]
fn bug563_zformat_minus_f_with_valid_args_still_works() {
    let (ec, stdout, stderr) =
        run_zshrs(r#"zformat -f r "[%n: %d]" n:Alice d:dept; print -- "$r""#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0, "exit 0 expected (stderr={:?})", stderr);
    assert!(
        stdout.contains("[Alice: dept]"),
        "valid zformat -f still substitutes, got stdout={:?}",
        stdout
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #568 — `read -A` on empty input yields 0-elem array
// Fix: src/ported/builtin.rs bin_read array branch pushes empty
// element when no splits produced, mirroring Src/builtin.c:6929.
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug568_read_minus_A_on_empty_input_yields_one_elem_empty_array() {
    let (_ec, stdout, _stderr) =
        run_zshrs(r#"read -A a </dev/null; echo "len=${#a} elem1=[${a[1]}]""#);
    if zshrs_bin().is_none() {
        return;
    }
    assert!(
        stdout.contains("len=1"),
        "read -A on EOF must yield 1-element array (matching zsh), got stdout={:?}",
        stdout
    );
    assert!(
        stdout.contains("elem1=[]"),
        "the single element must be empty string, got stdout={:?}",
        stdout
    );
}

#[test]
fn bug568_read_minus_A_on_real_input_still_splits_correctly() {
    let (_ec, stdout, _stderr) = run_zshrs(
        r#"echo "a b c" | { read -A a; echo "len=${#a} e1=${a[1]} e2=${a[2]} e3=${a[3]}"; }"#,
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert!(
        stdout.contains("len=3"),
        "non-empty input must still produce 3-element array, got stdout={:?}",
        stdout
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #572 — `print -S arg` emitted to stdout instead of silent
// Fix: src/ported/builtin.rs bin_print history branch now matches
// -s OR -S, mirroring Src/builtin.c:5047.
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug572_print_minus_S_does_not_emit_to_stdout() {
    let (ec, stdout, _stderr) = run_zshrs(r#"print -S "a""#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0, "exit 0 expected");
    assert_eq!(
        stdout, "",
        "print -S must save silently to history, not emit to stdout, got stdout={:?}",
        stdout
    );
}

#[test]
fn bug572_print_minus_S_with_multiple_args_rejects_per_c5058() {
    let (ec, _stdout, stderr) = run_zshrs(r#"print -S a b c"#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 1, "exit 1 when -S given >1 arg per c:5058-5061");
    assert!(
        stderr.contains("option -S takes a single argument"),
        "must emit canonical -S single-arg error, got stderr={:?}",
        stderr
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #573 — `*(Lr)` glob qualifier emits "no matches found"
// instead of zsh's "number expected".
// Fix: src/ported/glob.rs parse_range_spec emits zerr("number
// expected") + sets errflag when no digit follows; zglob skips the
// "no matches found" path when errflag is set. Mirrors qgetnum at
// Src/glob.c:826-834.
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug573_size_qualifier_no_digit_emits_canonical_number_expected() {
    // Use /tmp/_zg4 with at least one file so the glob would otherwise
    // produce matches.
    std::fs::create_dir_all("/tmp/_zg4_bug573_test").ok();
    std::fs::write("/tmp/_zg4_bug573_test/file_a", "").ok();
    let (ec, _stdout, stderr) = run_zshrs(r#"echo /tmp/_zg4_bug573_test/*(Lr)"#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 1, "exit 1 expected");
    assert!(
        stderr.contains("number expected"),
        "must emit canonical 'number expected' for malformed size qualifier, got stderr={:?}",
        stderr
    );
    assert!(
        !stderr.contains("no matches found"),
        "must NOT emit 'no matches found' once 'number expected' fires, got stderr={:?}",
        stderr
    );
    std::fs::remove_dir_all("/tmp/_zg4_bug573_test").ok();
}

#[test]
fn bug573_size_qualifier_with_digit_still_works() {
    std::fs::create_dir_all("/tmp/_zg4_bug573_ok").ok();
    std::fs::write("/tmp/_zg4_bug573_ok/file_a", "").ok();
    let (ec, stdout, stderr) = run_zshrs(r#"echo /tmp/_zg4_bug573_ok/*(L0)"#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0, "valid (L0) still works (stderr={:?})", stderr);
    assert!(
        stdout.contains("/tmp/_zg4_bug573_ok/file_a"),
        "0-byte file matches (L0), got stdout={:?}",
        stdout
    );
    std::fs::remove_dir_all("/tmp/_zg4_bug573_ok").ok();
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #565 — `echo -e "\0NNN"` octal escape literal passthrough
// Fix: src/ported/utils.rs getkeystring_with added `Some('0')` arm
// for the no-OCTAL_ESC path mirroring Src/utils.c:7156-7178.
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug565_echo_minus_e_zero_octal_decodes_byte() {
    let (ec, stdout, _stderr) = run_zshrs(r#"echo -e "\0101""#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0);
    assert!(
        stdout.starts_with("A"),
        "\\0101 must decode to 'A' (octal 101 = 65), got stdout={:?}",
        stdout
    );
}

#[test]
fn bug565_echo_minus_e_zero_octal_emits_NUL_byte() {
    let (_ec, stdout, _stderr) = run_zshrs(r#"echo -ne "x\0y" | od -An -c | head -1"#);
    if zshrs_bin().is_none() {
        return;
    }
    // od -c renders NUL as `\0` with 3 spaces of padding
    assert!(
        stdout.contains("\\0"),
        "embedded \\0 must be a real NUL byte in output, got od stdout={:?}",
        stdout
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #566 — `echo -e "\uNNNN"` / `echo -e "\UNNNNNNNN"` literal
// Fix: src/ported/utils.rs getkeystring_with added `Some('u')` (4-hex)
// and `Some('U')` (8-hex) arms mirroring Src/utils.c:7072-7138.
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug566_echo_minus_e_uppercase_U_unicode_8hex_decodes() {
    let (ec, stdout, _stderr) = run_zshrs(r#"echo -e "\U00000041""#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0);
    assert!(
        stdout.starts_with("A"),
        "\\U00000041 must decode to 'A', got stdout={:?}",
        stdout
    );
}

#[test]
fn bug566_echo_minus_e_lowercase_u_unicode_4hex_decodes() {
    let (ec, stdout, _stderr) = run_zshrs(r#"echo -e "A""#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0);
    assert!(
        stdout.starts_with("A"),
        "\\u0041 must decode to 'A', got stdout={:?}",
        stdout
    );
}

#[test]
fn bug566_echo_minus_e_unicode_supplementary_plane() {
    // U+1F600 = grinning face emoji (4-byte UTF-8: F0 9F 98 80)
    let (ec, stdout, _stderr) = run_zshrs(r#"echo -e "\U0001F600""#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0);
    let bytes = stdout.as_bytes();
    assert!(
        bytes.starts_with(&[0xF0, 0x9F, 0x98, 0x80]),
        "U+1F600 must emit UTF-8 F0 9F 98 80, got first bytes={:02x?}",
        &bytes[..bytes.len().min(8)]
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #567 — `$'\UNNNNNNNN'` ANSI-C-quoting 8-hex Unicode literal
// Fix: getkeystring_with's new `Some('U')` arm covers the
// double-quoted-echo repro path; getkeystring_dollar_quote in lex.rs
// already handled the canonical $'...' path.
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug567_ansi_c_quote_uppercase_U_decodes() {
    // The original repro: `zshrs --zsh -fc $'echo "\\U00000041"'`
    // which lands as `echo "\U00000041"` inside zshrs (double-quoted).
    let (ec, stdout, _stderr) = run_zshrs(r#"echo "\U00000041""#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0);
    assert!(
        stdout.starts_with("A"),
        "double-quoted \\U00000041 in echo must decode to 'A', got stdout={:?}",
        stdout
    );
}

#[test]
fn bug567_real_dollar_quote_uppercase_U_decodes() {
    // The actual `$'...'` ANSI-C path (lex.rs::getkeystring_dollar_quote).
    let (ec, stdout, _stderr) = run_zshrs(r#"echo $'\U00000041'"#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0);
    assert!(
        stdout.starts_with("A"),
        "$'\\U00000041' must decode to 'A', got stdout={:?}",
        stdout
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #562 — `${a:U}` / `${a:C}` / `${a:W}` silently accepted.
// Fix: src/ported/subst.rs::modify leaves the cursor on the offending
// text and the caller emits the unrecognized-modifier zerr per
// Src/subst.c:3797-3802. Two arms, both pinned below:
//   c:3799 `zerr("unrecognized modifier `%c\'", s[1])` when the
//          leftover starts with `:` and s[1] is not a token byte —
//          this covers `U`, `C` AND `W`, because an unusable pre-flag
//          rewinds to its own colon (c:4721, c:4727).
//   c:3801 `zerr("unrecognized modifier")` — bare, no letter — when
//          the leftover does not start with `:` (`${a:hX}`).
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug562_uppercase_U_modifier_emits_canonical_diagnostic() {
    let (ec, _stdout, stderr) = run_zshrs(r#"a=hello; echo "${a:U}""#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 1, "rc must be 1");
    assert!(
        stderr.contains("unrecognized modifier `U'"),
        "must emit canonical error with letter, got stderr={:?}",
        stderr
    );
}

#[test]
fn bug562_uppercase_C_modifier_emits_canonical_diagnostic() {
    let (ec, _stdout, stderr) = run_zshrs(r#"a=hello; echo "${a:C}""#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 1, "rc must be 1");
    assert!(
        stderr.contains("unrecognized modifier `C'"),
        "must emit canonical error with letter, got stderr={:?}",
        stderr
    );
}

#[test]
fn bug562_lone_W_preflag_without_modifier_emits_letter_diagnostic() {
    // `${a:W}` takes the LETTER form, not the bare one. Src/subst.c:4699
    // enters the `case 'W'` pre-flag arm, but every exit that fails to
    // settle on a modifier letter rewinds the cursor to the colon it
    // started from (c:4721 `*ptr = lptr; return;` in the switch default,
    // and c:4727-4728 for the `!c` exit). So back in modify()'s caller
    // the leftover text still begins with `:`, and c:3798-3799 takes the
    // `*s == ':' && !imeta(s[1])` branch:
    //     zerr("unrecognized modifier `%c'", s[1]);
    // Verified against the reference shell:
    //     $ zsh -fc 'a=hello; echo "${a:W}"'
    //     zsh:1: unrecognized modifier `W'
    //     rc=1
    let (ec, _stdout, stderr) = run_zshrs(r#"a=hello; echo "${a:W}""#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 1, "rc must be 1");
    assert_eq!(
        stderr, "zsh:1: unrecognized modifier `W\'\n",
        "must match zsh byte for byte, got stderr={:?}",
        stderr
    );
}

#[test]
fn bug562_trailing_junk_after_a_valid_modifier_emits_bare_error() {
    // The bare `unrecognized modifier` (no letter) arm at
    // Src/subst.c:3801 fires when the leftover text does NOT start with
    // a colon — i.e. a valid modifier ran and left junk glued to it.
    // `${a:hX}` is the canonical case: `h` is consumed, `X` remains, so
    // `*s != ':'` and C falls to the `else` arm. Verified:
    //     $ zsh -fc 'a=hello; echo "${a:hX}"'
    //     zsh:1: unrecognized modifier
    //     rc=1
    let (ec, _stdout, stderr) = run_zshrs(r#"a=hello; echo "${a:hX}""#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 1, "rc must be 1");
    assert_eq!(
        stderr, "zsh:1: unrecognized modifier\n",
        "the bare arm carries no letter, got stderr={:?}",
        stderr
    );
}

#[test]
fn bug562_valid_lowercase_modifier_still_works() {
    let (ec, stdout, _stderr) = run_zshrs(r#"a=hello; echo "${a:u}""#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0, "valid :u modifier must succeed");
    assert!(
        stdout.starts_with("HELLO"),
        "uppercase modifier output, got {:?}",
        stdout
    );
}

#[test]
fn bug562_substring_offset_still_works() {
    let (ec, stdout, _stderr) = run_zshrs(r#"a=hello; echo "${a:0:3}""#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0, "substring offset must still work");
    assert!(
        stdout.starts_with("hel"),
        "substring [0:3] must yield 'hel', got {:?}",
        stdout
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #187 — `f() { :; } > /file` redirect on fn-def: the file is
// created at CALL time, not at definition time (C: par_funcdef stores
// the redir chain on the funcdef, Src/parse.c; doshfunc applies it on
// entry, Src/exec.c — Shfunc.redir). zsh 5.9 reference output for the
// probe below: "notyet\nx\n", rc=0. Re-verified at HEAD 2026-06-12.
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug187_fn_def_redirect_applies_at_call_not_definition() {
    let (ec, stdout, stderr) = run_zshrs(
        r#"t=${TMPDIR:-/tmp}/zshrs_bug187_$$
command rm -f -- $t
f() { echo x; } > $t
[[ -e $t ]] || print notyet
f
print -r "$(< $t)"
command rm -f -- $t"#,
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0, "probe must exit 0 (stderr: {stderr:?})");
    assert_eq!(
        stdout, "notyet\nx\n",
        "file must NOT exist at definition time and must contain the \
         fn output after the call"
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #490 — `>&N` / `<&N` on an unopened fd errors with zsh's
// canonical diagnostic and rc=1 (C: the REDIR_MERGEOUT/MERGEIN dup
// path in Src/exec.c — dup fails EBADF → zwarn("%d: bad file
// descriptor") + execerr). zsh 5.9 reference: stderr
// "zsh:1: 5: bad file descriptor", rc=1, empty stdout.
// Re-verified at HEAD 2026-06-12.
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug490_write_to_invalid_fd_errors_rc1() {
    // Close fd 5 first: a CI runner can hand its children descriptors above 2.
    let (ec, stdout, stderr) = run_zshrs("exec 5>&-; print x >&5");
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 1, "rc=1 on >&5 with fd 5 unopened");
    assert_eq!(stdout, "", "nothing written on the failed dup");
    assert!(
        stderr.contains("5: bad file descriptor"),
        "canonical diagnostic, got {:?}",
        stderr
    );
}

#[test]
fn bug490_read_from_invalid_fd_errors_rc1() {
    let (ec, stdout, stderr) = run_zshrs("exec 5>&-; read x <&5");
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 1, "rc=1 on <&5 with fd 5 unopened");
    assert_eq!(stdout, "");
    assert!(
        stderr.contains("5: bad file descriptor"),
        "canonical diagnostic, got {:?}",
        stderr
    );
}

#[test]
fn bug490_valid_fd_dup_still_works() {
    let (ec, stdout, _stderr) = run_zshrs("print x >&1");
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0, "valid fd 1 dup must succeed");
    assert_eq!(stdout, "x\n");
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #631 — `(( a[i]++ ))` command exit status from element value
// Fix: src/extensions/compile_zsh.rs::compile_arith (subscripted branch)
// C ref: Src/exec.c:5267 `return (val.u.l == 0)`
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug631_assoc_postincr_unset_key_is_false() {
    // Post-increment value is the OLD value (0 for an unset key), so the
    // `(( ))` command exits 1 (false). This is the exact shape zinit's
    // `(( ZINIT[SOURCED]++ )) && return` reload-guard depends on.
    let (ec, out, _e) =
        run_zshrs("typeset -gA H; (( H[K]++ )) && echo RETURNED || echo CONTINUE; echo st=$?");
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0);
    assert_eq!(out, "CONTINUE\nst=0\n", "old value 0 → status 1 → && skips");
}

#[test]
fn bug631_assoc_postincr_nonzero_key_is_true() {
    let (_ec, out, _e) =
        run_zshrs("typeset -gA H; H[K]=5; (( H[K]++ )); echo st=$?; echo v=${H[K]}");
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(
        out, "st=0\nv=6\n",
        "old value 5 (non-zero) → status 0, one increment"
    );
}

#[test]
fn bug631_array_postincr_and_assign_zero() {
    // `(( a[3]++ ))` on an unset slot → status 1; `(( a[3]=0 ))` → status 1.
    let (_ec, out, _e) = run_zshrs(
        "typeset -ga A; (( A[3]++ )); echo p=$?; (( A[3]=0 )); echo z=$?; (( A[3]=42 )); echo n=$?",
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(
        out, "p=1\nz=1\nn=0\n",
        "value 0 → status 1, value 42 → status 0"
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #632 — `export -T` / `readonly -T` attribute on tied scalar
// Fix: src/ported/builtin.rs tied-param creation
// C ref: Src/builtin.c:2986-2999
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug632_export_tied_scalar_is_exported() {
    let (_ec, out, _e) = run_zshrs("export -T FOO foo; echo ${(t)FOO}");
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(out, "scalar-tied-export\n");
}

#[test]
fn bug632_export_tied_typeset_p_prints_export() {
    let (_ec, out, _e) = run_zshrs("export -T FOO foo=(a b); typeset -p FOO");
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(out, "export -T FOO foo=( a b )\n");
}

#[test]
fn bug632_readonly_tied_scalar_is_readonly_not_exported() {
    // The array side must NOT carry PM_EXPORTED; readonly -T carries
    // readonly onto both, export onto neither.
    let (_ec, out, _e) = run_zshrs("readonly -T BAR bar; echo ${(t)BAR}");
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(out, "scalar-readonly-tied\n");
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #633 — `__subexp_arr_*` scratch temp must not leak to paramtab
// Fix: src/extensions/subexp_cleanup.rs (RAII SubexpTempGuard)
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug633_array_subexp_temp_does_not_leak() {
    // The value must still be correct, and no `__subexp_arr_N` may remain
    // visible in `typeset -p` afterward.
    let (_ec, out, _e) = run_zshrs(
        "x=${(s: :)$(echo a b c)}; print -r -- \"$x\"; \
         typeset -p 2>/dev/null | grep -c '^typeset -a __subexp_arr'",
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(out, "a b c\n0\n", "value correct AND zero leaked temps");
}

#[test]
fn bug633_nested_array_subexp_temp_does_not_leak() {
    let (_ec, out, _e) = run_zshrs(
        "foo='a b c'; y=${${(s: :)foo}[2]}; print -r -- \"$y\"; \
         typeset -p 2>/dev/null | grep -c '^typeset -a __subexp_arr'",
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(out, "b\n0\n");
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #634 — `zle -l` vs `zle -lL` list forms (were swapped)
// Fix: src/ported/zle/zle_thingy.rs::scanlistwidgets
// C ref: Src/Zle/zle_thingy.c:533
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug634_zle_lL_emits_redefinable_form() {
    // -lL is the re-definable `zle -N name [fn]` form.
    let (_ec, out, _e) = run_zshrs("zle -N wa; zle -N wb mybody; zle -lL");
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(out, "zle -N wa\nzle -N wb mybody\n");
}

#[test]
fn bug634_zle_l_emits_abbreviated_form() {
    // plain -l is the abbreviated `name (fn)` form.
    let (_ec, out, _e) = run_zshrs("zle -N wa; zle -N wb mybody; zle -l");
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(out, "wa\nwb (mybody)\n");
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #635 — reading `${keymaps}` must not wipe keybindings
// Fix: zle_keymap.rs + zleparameter.rs lazy-init gate on emptiness
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug635_reading_keymaps_preserves_bindings() {
    // A prior `bindkey` initialises the keymaps; reading ${keymaps}
    // afterward must NOT re-run the destructive default_bindings().
    let (_ec, out, _e) = run_zshrs(
        "bindkey '^Xa' beep; print -l ${(o)keymaps} >/dev/null; \
         bindkey -L | grep -c '\\^Xa'",
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(
        out, "1\n",
        "the ^Xa binding must survive the ${{keymaps}} read"
    );
}

#[test]
fn bug635_reading_keymaps_still_lists_full_default_set() {
    // No #383 regression: a bare ${keymaps} read (no prior bindkey) still
    // lazily populates the standard nine keymaps.
    let (_ec, out, _e) = run_zshrs("print -l ${(o)keymaps}");
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(
        out, ".safe\ncommand\nemacs\nisearch\nmain\nvicmd\nviins\nviopp\nvisual\n",
        "bare ${{keymaps}} read still yields the full default keymap set"
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #636 — `[[ -n '[' ]]` conditional with a `[`/`]` operand
// Fix: src/ported/cond.rs::evalcond (dropped the bracket pre-filter)
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug636_conditional_n_with_bracket_operand() {
    // A literal `[` or `]` is a non-empty string, so `-n` is true and
    // `-z` is false — in `[[ ]]`, `[ ]`, and `test` alike.
    let (_ec, out, _e) = run_zshrs(
        "[[ -n '[' ]] && print aT || print aF; \
         [[ -n ']' ]] && print bT || print bF; \
         [[ -z '[' ]] && print cT || print cF; \
         [ -n '[' ] && print dT || print dF; \
         test -n ']' && print eT || print eF",
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(out, "aT\nbT\ncF\ndT\neT\n");
}

#[test]
fn bug636_autopair_pair_lookup_and_binding() {
    // End-to-end: autopair's `_ap-get-pair` uses `[[ -n $1 ]]` + an assoc
    // keyed on `[`/`]`; the close-pair key `]` must bind to autopair-close.
    // (Skips cleanly if the plugin isn't installed.)
    let home = match std::env::var("HOME") {
        Ok(h) => h,
        Err(_) => return,
    };
    let ap = format!("{home}/.zinit/plugins/hlissner---zsh-autopair/autopair.plugin.zsh");
    if !std::path::Path::new(&ap).exists() {
        eprintln!("skip: autopair not installed");
        return;
    }
    let (_ec, out, _e) = run_zshrs(&format!("source {ap} 2>/dev/null; bindkey ']'"));
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(
        out, "\"]\" autopair-close\n",
        "] must bind to autopair-close"
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #637 — anonymous functions must not persist in $functions
// Fix: src/fusevm_bridge.rs::call_function (post-invoke anon removal)
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug637_anonymous_function_does_not_persist() {
    let (_ec, out, _e) = run_zshrs(
        "before=${#functions}; () { : }; () { echo hi } arg >/dev/null; \
         print $before ${#functions}",
    );
    if zshrs_bin().is_none() {
        return;
    }
    // Both anon calls leave the function count exactly where it started.
    assert_eq!(out, "0 0\n");
}

#[test]
fn bug637_anonymous_function_preserves_exit_status() {
    // Removing the anon function must NOT clobber the body's $?.
    let (_ec, out, _e) = run_zshrs("() { return 3 }; print $?; () { false }; print $?");
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(out, "3\n1\n");
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #638 — `autoload -Uz /dir/name` names the function by basename
// Fix: src/ported/builtin.rs::add_autoload_function
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug638_autoload_full_path_names_by_basename() {
    use std::io::Write;
    // Create a function file in a temp dir and autoload it by full path.
    let dir = std::env::temp_dir().join(format!("zshrs_bug638_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let fpath = dir.join("myfunc");
    if let Ok(mut f) = std::fs::File::create(&fpath) {
        let _ = f.write_all(b"print loaded-body\n");
    }
    let (_ec, out, _e) = run_zshrs(&format!(
        "autoload -Uz {} 2>/dev/null; \
         print -rl -- ${{(M)${{(ok)functions}}:#*myfunc*}}; myfunc",
        fpath.display()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    if zshrs_bin().is_none() {
        return;
    }
    // Function named by BASENAME (not the full path), and it loads + runs.
    assert_eq!(out, "myfunc\nloaded-body\n");
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #641 — adjacent expansions: empty ${(M)…:#}${x} kept literal
// Fix: src/ported/subst.rs::paramsubst (expand raw-expansion suffix)
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug641_adjacent_expansion_after_empty_flag_strip() {
    let (_ec, out, _e) = run_zshrs(
        "x=HI; print -rn -- ${(M)0:#1}${x}; print; \
         typeset -A ICE=(); \
         [[ -n ${(M)${+ICE[wait]}:#1}${ICE[load]}${ICE[unload]} ]] && print T || print F",
    );
    if zshrs_bin().is_none() {
        return;
    }
    // ${x} expands to HI (not left literal), and the empty concat → F.
    assert_eq!(out, "HI\nF\n");
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #642 — funcdef ending in `} always { … }` with its own `}` at
// end-of-input (no trailing newline) dropped the always-block close from
// body_source, so ${functions[f]} re-parsed as
// `par_subsh: 'always' block missing }`. Trigger: the .zwc source path
// (getpermtext re-emits the file with no trailing newline).
// Fix: src/ported/parse.rs par_funcdef / NAME() body-slice — strip the
// trailing `}` only when it is the excess (unmatched) funcdef brace.
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug642_always_block_at_eof_keeps_close_brace() {
    use std::io::Write;
    // Write a funcdef whose body ends in a balanced `} always { … }` and
    // whose own closing `}` is the LAST byte of the file (no newline).
    let dir = std::env::temp_dir().join(format!("zshrs_bug642_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let fpath = dir.join("mini.zsh");
    if let Ok(mut f) = std::fs::File::create(&fpath) {
        // NOTE: no trailing newline after the final `}`.
        let _ = f.write_all(
            b"myfunc () {\n\tsetopt monitor || return\n\t{\n\t\tprint hello\n\t} always {\n\t\t(( $? )) && print cleanup\n\t}\n}",
        );
    }
    let (_ec, out, _e) = run_zshrs(&format!(
        "source {}; print -rn -- ${{functions[myfunc]}}",
        fpath.display()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    if zshrs_bin().is_none() {
        return;
    }
    // The rendered body must be brace-balanced (the always-block `}`
    // survives) and carry no parse-error text.
    assert!(
        !out.contains("missing"),
        "body_source lost the always-block close: {out:?}"
    );
    assert_eq!(
        out.matches('{').count(),
        out.matches('}').count(),
        "unbalanced braces in rendered body: {out:?}"
    );
    assert!(out.contains("always"), "always block dropped: {out:?}");
}

#[test]
fn bug642_funcdef_at_eof_with_brace_in_string() {
    use std::io::Write;
    // Guard the opposite failure mode: a body carrying an UNBALANCED
    // brace inside a string (`echo "{"`), with the funcdef `}` at EOF.
    // A naive "strip trailing `}` only when `}` > `{`" heuristic would
    // leave the funcdef `}` in place here (counts are equal) and the
    // re-parse would hit `parse error near }`. The fix strips the
    // funcdef `}` by position, not by brace balance.
    let dir = std::env::temp_dir().join(format!("zshrs_bug642b_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let fpath = dir.join("sb.zsh");
    if let Ok(mut f) = std::fs::File::create(&fpath) {
        let _ = f.write_all(b"sb () {\n\techo \"{\"\n}"); // no trailing newline
    }
    let (_ec, out, _e) = run_zshrs(&format!(
        "source {}; print -rn -- ${{functions[sb]}}",
        fpath.display()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    if zshrs_bin().is_none() {
        return;
    }
    assert!(
        !out.contains("near") && !out.contains("parse error"),
        "brace-in-string body left a stray funcdef `}}`: {out:?}"
    );
    // Rendered body is exactly the single statement, no funcdef braces.
    assert_eq!(out.trim(), "echo \"{\"", "unexpected render: {out:?}");
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #643 — deep recursion must not crash; FUNCNEST guard matches
// zsh (default 500) instead of the old depth-80 clamp.
// Fix: bins/zshrs.rs (512MB stack thread) + vm_helper.rs (raise ceiling)
// + exec.rs::doshfunc (FUNCNEST guard on FS_FUNC depth).
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug643_infinite_recursion_errors_gracefully_no_crash() {
    // Runaway recursion must produce zsh's graceful error with rc 1,
    // NOT a stack-overflow SIGSEGV/SIGABRT (exit 134/139).
    let (ec, _out, err) = run_zshrs("f(){ f; }; f");
    if zshrs_bin().is_none() {
        return;
    }
    assert!(
        err.contains("maximum nested function level reached"),
        "expected FUNCNEST error, got stderr: {err:?}"
    );
    // rc must be a normal shell status, never a crash signal.
    assert!(
        ec != 134 && ec != 139,
        "infinite recursion crashed (exit {ec}) instead of erroring"
    );
}

#[test]
fn bug643_deep_finite_recursion_completes() {
    // Depth well past the old 80 clamp but under FUNCNEST=500 must run
    // to completion (zsh does), not falsely abort.
    let (_ec, out, _err) =
        run_zshrs("f(){ (( $1 >= 300 )) && { print DONE300; return }; f $(($1+1)); }; f 0");
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(
        out.trim(),
        "DONE300",
        "deep recursion aborted early: {out:?}"
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #644 — ingetc was O(n²) per buffer (clone + chars().nth), so a
// large function body (p10k's 31KB `_p9k_init_icons` case) took tens of
// seconds to parse and froze the interactive shell.
// Fix: src/ported/input.rs::ingetc (byte-offset cache).
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug644_large_case_body_parses_in_linear_time() {
    // Build a big case with many wide branches — the exact shape that was
    // O(n²). Re-parse it via ${functions[f]} (getfunction → parse_string),
    // the read path that froze precmd. With the O(n²) regressed this takes
    // many seconds; linear it is well under a second even in debug.
    let filler: String = (0..150)
        .map(|i| format!("K{i} 'val{i}xxxxxxxxxxxxxxxxxxxx'"))
        .collect::<Vec<_>>()
        .join(" ");
    let branch = |name: &str| format!("({name}) icons=({filler}) ;;");
    let branches: String = (0..40)
        .map(|i| branch(&format!("mode{i}")))
        .collect::<Vec<_>>()
        .join("\n");
    let script = format!(
        "setopt extendedglob\nf() {{\ncase $1 in\n{branches}\n(*) icons=({filler}) ;;\nesac\n}}\nprint -rn -- ${{functions[f]}} | wc -c"
    );
    if zshrs_bin().is_none() {
        return;
    }
    let start = std::time::Instant::now();
    let (ec, out, err) = run_zshrs_file(&script);
    let elapsed = start.elapsed();
    assert_eq!(ec, 0, "exit 0 (stderr={err:?})");
    // The rendered body is non-trivial (thousands of bytes).
    let bytes: usize = out.trim().parse().unwrap_or(0);
    assert!(bytes > 1000, "rendered body too small: {out:?}");
    // Perf guard: the O(n²) version took tens of seconds for this size;
    // a generous ceiling still catches a regression without flaking.
    assert!(
        elapsed.as_secs() < 10,
        "large case body parse took {elapsed:?} — ingetc O(n²) regressed?"
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #649 — for-loop variable alias-expanded, breaking the parse
// Fix: src/ported/parse.rs::par_for (noaliases/nocorrect guard)
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug649_for_loop_variable_not_alias_expanded() {
    // The user's zpwr config sets `alias i='if [[ … ]]; then … fi'`.
    // When fzf's completion.zsh (`for i in {0..${#args[@]}}; do …`) is
    // parsed with that alias active, the loop VARIABLE `i` must NOT be
    // alias-expanded. It regressed because par_for read the variable in
    // command position, so exalias expanded `i` → `if`, and par_for saw
    // IF instead of the STRING name → "expected variable name in for".
    // `eval` reproduces the sourced-file timing (alias set BEFORE parse).
    if zshrs_bin().is_none() {
        return;
    }
    let script = "alias i='if [[ x ]]; then y; fi'\n\
                  eval 'g() { for i in {0..2}; do print -n \"v$i\"; done }'\n\
                  g";
    let (ec, out, err) = run_zshrs(script);
    assert_eq!(ec, 0, "exit 0 (stderr={err:?})");
    assert!(
        !err.contains("expected variable name in for"),
        "loop variable was alias-expanded: {err:?}"
    );
    assert_eq!(out.trim(), "v0v1v2", "for-loop body ran (stderr={err:?})");
}

#[test]
fn bug649_arith_for_and_for_paren_still_work() {
    // The fix must not regress the paren-form loops (an earlier
    // incmdpos=0 approach did): arith-for `for (( ))` and the short
    // for-paren `for x (list)` both rely on inherited command position.
    if zshrs_bin().is_none() {
        return;
    }
    let (ec1, out1, err1) = run_zshrs("for (( i=0; i<3; i++ )); do print -n n$i; done; print \"\"");
    assert_eq!(ec1, 0, "arith-for exit 0 (stderr={err1:?})");
    assert_eq!(out1.trim(), "n0n1n2", "arith-for (stderr={err1:?})");

    let (ec2, out2, err2) = run_zshrs("for x (p q r); do print -n $x; done; print \"\"");
    assert_eq!(ec2, 0, "for-paren exit 0 (stderr={err2:?})");
    assert_eq!(out2.trim(), "pqr", "for-paren (stderr={err2:?})");
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #650 — compinit never installed a `compdef` function
// Fix: ext_builtins::builtin_compinit installs a compdef stub;
//      fusevm_bridge BUILTIN_COMPDEF routes it to native builtin_compdef
// ════════════════════════════════════════════════════════════════════

// The compdef fix lives on the NATIVE compinit path (default mode); the
// shared `run_zshrs` uses `--zsh`, which runs the slow fpath shell
// compinit. Run these in default mode with an empty fpath (no scan).
fn run_zshrs_native(script: &str) -> (i32, String, String) {
    let bin = match zshrs_bin() {
        Some(b) => b,
        None => return (0, String::new(), String::new()),
    };
    let out = Command::new(&bin)
        .args(["-c", script])
        .env_remove("ZDOTDIR")
        .output()
        .unwrap_or_else(|e| panic!("spawn {bin:?}: {e}"));
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn bug650_compinit_defines_compdef_function() {
    // zsh's `compinit` defines `compdef` as a shell function; zshrs does
    // the scan natively and never installed it, so `${+functions[compdef]}`
    // stayed 0. zinit's `.zinit-compdef-replay` checks exactly that and
    // aborts with "compinit function hasn't been loaded, cannot do compdef
    // replay", and direct `compdef` calls hit "command not found: compdef".
    if zshrs_bin().is_none() {
        return;
    }
    let script = "fpath=()\n\
                  autoload -Uz compinit\n\
                  compinit -u -D 2>/dev/null\n\
                  print \"exists=${+functions[compdef]}\"\n\
                  compdef _pip pip\n\
                  print \"rc=$?\"";
    let (ec, out, err) = run_zshrs_native(script);
    assert_eq!(ec, 0, "exit 0 (stderr={err:?})");
    assert!(
        out.contains("exists=1"),
        "compdef function must exist: {out:?}"
    );
    assert!(out.contains("rc=0"), "compdef call must succeed: {out:?}");
    assert!(
        !err.contains("command not found: compdef"),
        "compdef must not be command-not-found: {err:?}"
    );
}

#[test]
fn bug650_user_compdef_override_still_wins() {
    // The stub must not shadow a genuine user/compsys compdef function.
    if zshrs_bin().is_none() {
        return;
    }
    let script = "fpath=()\n\
                  autoload -Uz compinit\n\
                  compinit -u -D 2>/dev/null\n\
                  compdef() { print \"USER:$*\"; }\n\
                  compdef _x y";
    let (ec, out, _err) = run_zshrs_native(script);
    assert_eq!(ec, 0);
    assert_eq!(
        out.trim(),
        "USER:_x y",
        "user compdef override must win: {out:?}"
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #651 — ${(P)<empty>} in a concatenated word dropped the word
// Fix: fusevm_bridge CONCAT_DISTRIBUTE(_FORCED) — empty array in a
//      concat contributes nothing (keeps surrounding literals)
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug651_p_flag_empty_keeps_surrounding_literals() {
    // `(P)` is compiled as a distribute expansion (CONCAT_DISTRIBUTE_FORCED);
    // when it indirects to an unset/empty SCALAR the value collapses to an
    // empty array, and the forced cartesian dropped the WHOLE word (incl.
    // literals): `x${(P)ZZ}y` → "" instead of zsh's "xy". p10k's
    // `typeset -g _$2=${(P)2}` then arrived as a bare `typeset`, dumping
    // every parameter ~217× (19 MB terminal flood → startup hang).
    if zshrs_bin().is_none() {
        return;
    }
    let (ec, out, err) = run_zshrs_native(
        "unset ZZ\n\
         print -r -- \"A:x${(P)ZZ}y\"\n\
         E=; T=E; print -r -- \"B:x${(P)T}y\"\n\
         b=(one two); bn=b; print -r -- \"C:x${(P)bn}y\"\n\
         s=(a ${(P)ZZ} b); print -r -- \"D:$#s\"\n\
         a=(); print -r -- \"E:x${^a}y\"",
    );
    assert_eq!(ec, 0, "exit 0 (stderr={err:?})");
    assert!(out.contains("A:xy"), "empty (P) keeps literals: {out:?}");
    assert!(
        out.contains("B:xy"),
        "set-empty (P) keeps literals: {out:?}"
    );
    assert!(
        out.contains("C:xone twoy"),
        "quoted array (P) joins: {out:?}"
    );
    assert!(out.contains("D:2"), "standalone (P) still removed: {out:?}");
    assert!(
        out.contains("E:xy"),
        "empty array concat keeps literals: {out:?}"
    );
}

#[test]
fn bug651_p_flag_empty_typeset_does_not_dump_params() {
    // The concrete hang trigger: typeset -g _NAME=${(P)unset} must assign
    // (empty) NOT dump every parameter.
    if zshrs_bin().is_none() {
        return;
    }
    let (ec, out, err) =
        run_zshrs_native("unset ZZ; typeset -g _f=${(P)ZZ}; print \"got=${+parameters[_f]}\"");
    assert_eq!(ec, 0, "exit 0 (stderr={err:?})");
    assert!(out.contains("got=1"), "_f assigned empty: {out:?}");
    // A full param dump has hundreds of lines; a clean run has one.
    assert!(
        out.lines().count() < 20,
        "no param dump: {} lines",
        out.lines().count()
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #652 — `<(cmd)` process substitution leaked a pipe fd (+child)
// Fix: fusevm_bridge::process_sub_in registers read_end in
//      PSUB_PENDING_FDS and reaps the child (note_psub_child)
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug652_process_substitution_does_not_leak_fds() {
    // `process_sub_in` kept the pipe read_end open for the whole shell
    // lifetime (never registered for close-after-command) and never
    // reaped the forked child. p10k's async worker / realtime clock run
    // `exec {fd}< <(cmd)` on every prompt, so each keystroke/redraw
    // leaked a pipe fd until the ~256-fd limit → the interactive shell
    // locked up (107 leaked pipes + 107 zombies observed live).
    if zshrs_bin().is_none() {
        return;
    }
    // 100 proc-subs, each explicitly closed. fd count must stay FLAT
    // (zsh: constant). The pre-fix port grew ~1 fd per proc-sub.
    let script = "for i in {1..100}; do exec {fd}< <(print hi); read l <&$fd; exec {fd}<&-; done\n\
                  print \"fds=$(ls /dev/fd | wc -l)\"";
    let (ec, out, err) = run_zshrs_native(script);
    assert_eq!(ec, 0, "exit 0 (stderr={err:?})");
    let fds: usize = out
        .split_once("fds=")
        .and_then(|(_, r)| r.split_whitespace().next())
        .and_then(|s| s.parse().ok())
        .unwrap_or(9999);
    // A leak would put this in the hundreds; a healthy shell keeps a
    // small constant handful.
    assert!(
        fds < 30,
        "process-sub fd leak: {fds} fds open after 100 proc-subs ({out:?})"
    );
}

#[test]
fn bug652_process_substitution_still_works() {
    if zshrs_bin().is_none() {
        return;
    }
    let (ec, out, err) = run_zshrs_native(
        "diff <(print -l a b c) <(print -l a b c) && print SAME\ncat <(print hello)",
    );
    assert_eq!(ec, 0, "exit 0 (stderr={err:?})");
    assert!(out.contains("SAME"), "diff of identical proc-subs: {out:?}");
    assert!(out.contains("hello"), "cat proc-sub: {out:?}");
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #1072 — `${(l:N:)#var}` dropped the padding.
// C runs the getlen block (Src/subst.c:3584-3615) and FALLS THROUGH to
// the padding blocks (c:4061+), so the decimal length gets padded.
// Fix: src/ported/subst.rs, getlen early-return path.
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug1072_left_pad_applies_to_length() {
    if zshrs_bin().is_none() {
        return;
    }
    let (ec, stdout, err) = run_zshrs(r#"foo=ab; print -r -- "${(l:5:)#foo}""#);
    assert_eq!(ec, 0, "exit 0 (stderr={err:?})");
    assert_eq!(stdout, "    2\n", "length padded to width 5");
}

#[test]
fn bug1072_right_pad_with_fill_applies_to_length() {
    if zshrs_bin().is_none() {
        return;
    }
    let (ec, stdout, err) = run_zshrs(r#"foo=ab; print -r -- "${(l:5::y:)#foo}""#);
    assert_eq!(ec, 0, "exit 0 (stderr={err:?})");
    assert_eq!(stdout, "yyyy2\n", "length padded with the fill string");
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #1073 — `(Z)` forced LEXFLAGS_ACTIVE so `${(Z::)v}` split.
// C's Z arm (c:2206-2237) only ORs sub-flag bits; the split test is
// `if (shsplit)` at c:3906.
// Fix: src/ported/subst.rs, `Z` flag arm + the split gate.
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug1073_Z_empty_subflags_does_not_split() {
    if zshrs_bin().is_none() {
        return;
    }
    let (ec, stdout, err) = run_zshrs(r#"v='a b'; print -rl -- ${(Z::)v}"#);
    assert_eq!(ec, 0, "exit 0 (stderr={err:?})");
    assert_eq!(stdout, "a b\n", "empty (Z::) sub-flag list must not split");
}

#[test]
fn bug1073_Z_comment_subflag_still_splits() {
    if zshrs_bin().is_none() {
        return;
    }
    let (ec, stdout, err) = run_zshrs(r#"v='a b'; print -rl -- ${(Z:c:)v}"#);
    assert_eq!(ec, 0, "exit 0 (stderr={err:?})");
    assert_eq!(stdout, "a\nb\n", "a non-empty sub-flag list splits");
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #1074 — bracket-delimited flag/qualifier arguments failed
// once the word was tokenized. get_strarg's delimiter switch
// (Src/subst.c:1366-1391) maps BOTH the raw ASCII brackets and the
// lexer's Inpar/Inang/Inbrace/Inbrack tokens.
// Fix: src/ported/subst.rs (get_strarg + l|r, s|j, I, Z, g arms),
//      src/ported/glob.rs (parse_uid_gid + the `e` qualifier arm).
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug1074_split_paren_delim_under_length_operator() {
    if zshrs_bin().is_none() {
        return;
    }
    let (ec, stdout, err) = run_zshrs(r#"s=aXbXc; print -r -- ${(ws(X))#s}"#);
    assert_eq!(ec, 0, "exit 0 (stderr={err:?})");
    assert_eq!(stdout, "3\n", "tokenized (X) must close on Outpar");
}

#[test]
fn bug1074_Z_flag_paren_delim() {
    if zshrs_bin().is_none() {
        return;
    }
    let (ec, stdout, err) = run_zshrs(r#"v='a b'; print -rl -- ${(Z(c))v}"#);
    assert_eq!(ec, 0, "exit 0 (stderr={err:?})");
    assert_eq!(stdout, "a\nb\n", "(Z(c)) closes on `)`");
}

#[test]
fn bug1074_g_flag_bracket_delim() {
    if zshrs_bin().is_none() {
        return;
    }
    let (ec, stdout, err) = run_zshrs(r#"v='a\tb'; print -r -- ${(g[o])v}"#);
    assert_eq!(ec, 0, "exit 0 (stderr={err:?})");
    assert_eq!(stdout, "a\tb\n", "(g[o]) closes on `]`");
}

#[test]
fn bug1074_flagerr_message_untokenizes_the_body() {
    if zshrs_bin().is_none() {
        return;
    }
    // c:2289 — flagerr untokenizes its copy before printing, so the
    // parens are visible rather than raw token bytes.
    let (_, _, err) = run_zshrs(r#"foo=ab; print -r -- ${(_(x))#foo}"#);
    assert!(
        err.contains("in '${(_(x))#foo}'"),
        "flagerr body must be untokenized, got {err:?}"
    );
}

// ════════════════════════════════════════════════════════════════════
// Function bodies defined from STDIN (`-s`) or an interactive prompt
// printed as `name () { }`.
//
// C zsh never stores function source: `par_funcdef` (Src/parse.c:1672)
// compiles the body into the `ecbuf` wordcode and `functions` rebuilds the
// text from it via `getpermtext`/`gettext2` (Src/text.c:189/296). zshrs's
// fusevm path builds no `Eprog`, so `printshfuncnode`
// (src/ported/hashtable.rs:1796) prints the raw source the parser kept —
// and that capture was a slice of the Rust-only `LEX_INPUT` window, which
// only exists for file / `-c` / `eval` input. Interactive and `-s` stdin
// input reaches the lexer through `hgetc` -> `ingetc` -> `inbuf`, so
// `LEX_POS` never moved and the body came out empty. C's `chline` is no
// substitute: `hbegin` (Src/hist.c:1119) leaves it NULL whenever the shell
// is not interactive-on-stdin.
//
// Fix: src/extensions/funcdef_capture.rs — echo every character `hgetc`
// returns into a capture buffer while a function body is being parsed.
// ════════════════════════════════════════════════════════════════════

/// Feed `script` on stdin with `--zsh -f -s` (the path with no `LEX_INPUT`).
fn run_zshrs_stdin(script: &str) -> String {
    use std::io::Write;
    let bin = match zshrs_bin() {
        Some(b) => b,
        None => return String::new(),
    };
    let mut child = Command::new(&bin)
        .args(["--zsh", "-f", "-s"])
        .env_remove("ZSHRS_CACHE")
        .env_remove("ZDOTDIR")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {bin:?}: {e}"));
    child
        .stdin
        .as_mut()
        .expect("stdin piped")
        .write_all(script.as_bytes())
        .expect("write stdin");
    let out = child.wait_with_output().expect("wait");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn funcdef_body_survives_stdin_input() {
    let out = run_zshrs_stdin("tom(){ pwd; id }\nfunctions tom\n");
    if zshrs_bin().is_none() {
        return;
    }
    // Exactly what `zsh -f -s` prints for the same input.
    assert_eq!(out, "tom () {\n\tpwd\n\tid\n}\n", "stdin funcdef body lost");
}

#[test]
fn funcdef_body_survives_stdin_multiline_and_heredoc() {
    // A multi-line body with a here-document: `gethere` (Src/exec.c:4625)
    // reads the body with `hgetc` and then RE-LEXES it through `parsestr`
    // (c:4697), so a naive echo buffer duplicates every here-doc line. The
    // capture reuses hgetc's `counts_lineno` gate (c:Src/input.c:330) to
    // record only the first pass.
    let out = run_zshrs_stdin("hd() {\n  cat <<END\nhello\nEND\n  pwd\n}\nfunctions hd\n");
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(
        out, "hd () {\n\tcat <<END\nhello\nEND\n\tpwd\n}\n",
        "stdin here-doc body wrong"
    );
}

#[test]
fn funcdef_body_survives_stdin_nested_definition() {
    // Nested funcdefs open two captures; the inner one must not swallow the
    // outer one's text, and closing the inner must not close the outer.
    let out = run_zshrs_stdin("outer(){ inner(){ echo deep }; inner }\nfunctions outer\n");
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(
        out, "outer () {\n\tinner () {\n\t\techo deep\n\t}\n\tinner\n}\n",
        "stdin nested funcdef body wrong"
    );
}

#[test]
fn funcdef_body_stdin_matches_file_and_dash_c() {
    // The three non-tty input paths must agree; before the fix only the
    // file and `-c` paths carried a body.
    let script = "q() { print \"a b\"; print 'c;d' }\nshort() print x\nfunction kw { print kw }\nfunctions q short kw\n";
    let from_stdin = run_zshrs_stdin(script);
    let (_ec, from_dash_c, _e) = run_zshrs(script);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(
        from_stdin, from_dash_c,
        "stdin and -c disagree on body text"
    );
    assert!(
        from_stdin.contains("print \"a b\"") && from_stdin.contains("print x"),
        "bodies missing: {from_stdin:?}"
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #1126 — (M)/(B)/(E)/(N)/(R) survive a nested ${…} pattern
// Fix: src/ported/subst.rs — the four strip arms read the per-paramsubst
// `sub_flags_bits` instead of the shared cell a nested paramsubst resets.
// ════════════════════════════════════════════════════════════════════

#[test]
fn strip_operand_flags_survive_a_braced_pattern_operand() {
    // `${(M)t##${~p}}` must yield the MATCHED prefix, exactly as the
    // equivalent unbraced `$~p` and literal-pattern spellings already did.
    // Reference values are `zsh -f` output for each line.
    let cases: [(&str, &str); 6] = [
        (r#"p=a; t=abc; print -r -- "${(M)t##${~p}}""#, "a\n"),
        (r#"p='a*'; t=abc; print -r -- "${(M)t##${~p}}""#, "abc\n"),
        (r#"p='(x|y)'; t=abc; print -r -- "${(M)t##${~p}}""#, "\n"),
        (r#"p=c; t=abc; print -r -- "${(M)t%%${~p}}""#, "c\n"),
        (r#"p=a; t=abc; print -r -- "${(B)t##${~p}}""#, "1\n"),
        (r#"p=a; t=abc; print -r -- "${(N)t##${~p}}""#, "1\n"),
    ];
    if zshrs_bin().is_none() {
        return;
    }
    for (script, want) in cases {
        let (_ec, out, err) = run_zshrs(script);
        assert_eq!(out, want, "{script:?} stderr={err:?}");
    }
}

#[test]
fn path_files_skips_split_keeps_a_dashed_word_whole() {
    // The exact expansion `_path_files` uses to peel leading `./` / `../`
    // components off the word. A word with no path component must yield
    // the empty string, or $PREFIX gets moved into the directory-prefix
    // list and file completion globs `-*` instead of `*`.
    if zshrs_bin().is_none() {
        return;
    }
    let (_ec, out, err) = run_zshrs(
        r#"setopt extendedglob; skips='((.|..)/)##'; t=-; print -r -- "[${(M)t##${~skips}}]"; t=./x; print -r -- "[${(M)t##${~skips}}]""#,
    );
    assert_eq!(out, "[]\n[./]\n", "stderr={err:?}");
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #1127 — an aliased command word kept the cursor word intact
// Fix: src/ported/lex.rs — checkalias undoes hungetc's LEXFLAGS_ZLE
// inbufct bump for the characters it re-routes into an INP_CONT frame.
// ════════════════════════════════════════════════════════════════════

/// With the command word aliased, the completion lexer must still hand the
/// completer the word under the cursor.
///
/// `checkalias` reads one character ahead (`Src/lex.c:1918-1927`) before it
/// pushes the alias body. zshrs's `hungetc` bumps `inbufct` for that character
/// under `LEXFLAGS_ZLE` (C's `inbufptr--; inbufct++`, `Src/input.c:558-559`),
/// expecting `hgetc`'s unget-pop to take the bump back on re-read; the
/// re-routing into an `INP_CONT` frame skipped that pop and `inpush` counted
/// the character a second time. `gotword` (`Src/lex.c:1884`) then placed the
/// word end one column short of the cursor, so `get_comp_string` returned an
/// EMPTY word and `$PREFIX` reached the completer as ''.
///
/// Driven through a pty: `get_comp_string` only runs under ZLE. The setup
/// lives in an rc file rather than being typed, so the only thing the editor
/// ever sees is the `tst -` + TAB this test is about.
#[test]
fn completion_lexer_finds_the_cursor_word_after_an_alias_expands() {
    use std::io::{Read, Write};
    use std::os::unix::io::FromRawFd;

    if zshrs_bin().is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("zshrs_alias_word_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    // `zle -C` gives a completion widget without pulling in compinit.
    std::fs::write(
        dir.join(".zshrc"),
        "alias tst='echo one two'\n\
         _probe() { print -rn -- \"<<[$PREFIX]>>\" >&2; compadd -- zz }\n\
         zle -C probe complete-word _probe\n\
         bindkey '^I' probe\n\
         PS1='@ '\n",
    )
    .expect("write rc");

    let mut master: libc::c_int = 0;
    let termp = std::ptr::null_mut::<libc::termios>();
    let winp = std::ptr::null_mut::<libc::winsize>();
    let pid = unsafe { libc::forkpty(&mut master, std::ptr::null_mut(), termp, winp) };
    assert!(pid >= 0, "forkpty failed");
    if pid == 0 {
        let zdot = std::ffi::CString::new(dir.to_string_lossy().as_ref()).unwrap();
        unsafe {
            libc::setenv(c"TERM".as_ptr(), c"dumb".as_ptr(), 1);
            libc::setenv(c"ZDOTDIR".as_ptr(), zdot.as_ptr(), 1);
            libc::setenv(c"HOME".as_ptr(), zdot.as_ptr(), 1);
        }
        let bin =
            std::ffi::CString::new(zshrs_bin().unwrap().to_string_lossy().as_ref()).unwrap();
        let i = std::ffi::CString::new("-i").unwrap();
        unsafe {
            libc::execl(
                bin.as_ptr(),
                bin.as_ptr(),
                i.as_ptr(),
                std::ptr::null::<libc::c_char>(),
            );
            libc::_exit(127);
        }
    }

    let mut f = unsafe { std::fs::File::from_raw_fd(master) };
    std::thread::sleep(std::time::Duration::from_millis(4000));
    // No newline: TAB must fire while `tst -` is the editor buffer.
    let _ = f.write_all(b"tst -\t");
    let _ = f.flush();

    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while std::time::Instant::now() < deadline {
        if String::from_utf8_lossy(&out).contains("]>>") {
            break;
        }
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(_) => break,
        }
    }
    unsafe {
        libc::kill(pid, libc::SIGKILL);
        let mut st = 0;
        libc::waitpid(pid, &mut st, 0);
    }
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out).replace('\r', "");
    let got = text
        .split("<<[")
        .skip(1)
        .filter_map(|rest| rest.split("]>>").next().map(str::to_string))
        .last()
        .unwrap_or_else(|| panic!("completion widget never ran; pty said: {text:?}"));
    assert_eq!(
        got, "-",
        "the aliased command word swallowed the cursor word; \
         completion saw an empty $PREFIX and every candidate matched"
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #1132 — `${a[@]}` / `$@` joined on a hardcoded space instead
// of `IFS[0]` in every `PREFORK_SINGLE` context
// Fix: src/extensions/compile_zsh.rs (the bare `$@`/`$*` emit and the
//      `${NAME[@]}` splice fast path) + src/fusevm_bridge.rs
//      (BUILTIN_ARRAY_JOIN_STAR's no-split argc)
// ════════════════════════════════════════════════════════════════════

/// c:Src/subst.c:4226 `if (isarr && ssub) { val = sepjoin(aval, NULL, 1); }`
/// — every `PREFORK_SINGLE` caller collapses an array-shaped expansion to one
/// `IFS[0]`-joined scalar, `[@]` and `$@` included, quoted or not.
///
/// Both fast paths reached `BUILTIN_ARRAY_JOIN_STAR` (or, for the bare `$@`,
/// `BUILTIN_GET_VAR_DQ`) with no way to say "joined, do not split", so the
/// joined string was immediately re-split on `IFS` and handed back as an
/// array — which then stringified with a hardcoded space. Only a non-empty,
/// non-space `IFS` exposed it: `IFS=` joins with `""` and has nothing to
/// split, and an unset `IFS` joins with `" "` and re-splits to the same
/// bytes, so both were accidentally right.
#[test]
fn bug1132_prefork_single_joins_at_sign_arrays_on_ifs_first_char() {
    // (script, expected stdout) — every line is `zsh -f -c` verified.
    let cases: &[(&str, &str)] = &[
        // Scalar-assignment RHS — c:Src/exec.c:2603 PREFORK_SINGLE.
        ("a=(x y); IFS=:; v=${a[@]}; print -r -- \"$v\"", "x:y\n"),
        ("a=(x y); IFS=:; v=\"${a[@]}\"; print -r -- \"$v\"", "x:y\n"),
        ("set -- x y; IFS=:; v=$@; print -r -- \"$v\"", "x:y\n"),
        ("set -- x y; IFS=:; v=\"$@\"; print -r -- \"$v\"", "x:y\n"),
        ("set -- x y; IFS=:; v=$*; print -r -- \"$v\"", "x:y\n"),
        // `typeset NAME=…` argument — the same c:2603 call site.
        ("a=(x y); IFS=:; typeset v=${a[@]}; print -r -- \"$v\"", "x:y\n"),
        // `[[ … ]]` operand — c:Src/cond.c:53 via singsub, c:Src/subst.c:520.
        ("a=(x y); IFS=:; [[ ${a[@]} == x:y ]] && echo HIT", "HIT\n"),
        ("set -- x y; IFS=:; [[ $@ == x:y ]] && echo HIT", "HIT\n"),
        // `case` word — c:Src/loop.c:611, likewise singsub.
        ("a=(x y); IFS=:; case ${a[@]} in x:y) echo HIT;; esac", "HIT\n"),
        ("set -- x y; IFS=:; case $@ in x:y) echo HIT;; esac", "HIT\n"),
        // A multi-char IFS still joins on IFS[0] only.
        ("a=(x y); IFS=::; v=${a[@]}; print -r -- \"$v\"", "x:y\n"),
        // c:Src/utils.c:3936-3945 sepjoin — a set-but-EMPTY IFS joins with "".
        ("a=(x y); IFS=; v=${a[@]}; print -r -- \"$v\"", "xy\n"),
        // …and an UNSET IFS joins with " ".
        ("a=(x y); unset IFS; v=${a[@]}; print -r -- \"$v\"", "x y\n"),
        // The join is the LAST step: `singsub` never reaches `globlist`, so
        // the joined value is not word-split even when it is full of IFS.
        ("a=('p q' r); IFS=:; v=${a[@]}; print -r -- \"$v\"", "p q:r\n"),
        // Command position is NOT PREFORK_SINGLE and must still splat.
        ("a=(x y); IFS=:; print -rl -- ${a[@]}", "x\ny\n"),
        ("a=(x y); IFS=:; print -rl -- \"${a[@]}\"", "x\ny\n"),
        ("set -- x y; IFS=:; print -rl -- \"$@\"", "x\ny\n"),
        ("f(){ print $#; }; a=(x y z); IFS=:; f \"${a[@]}\"", "3\n"),
        // …including prefork's unquoted empty-word removal (c:184-187).
        ("a=(x '' y); IFS=:; print -rl -- ${a[@]}", "x\ny\n"),
        // A typeset-family argument is PREFORK_SINGLE only when it is an
        // ASSIGNMENT. `local -a ${a[@]}` names the arrays to declare, so it
        // stays a splat — joining it declared the single name `p:q`.
        (
            "f(){ a=(p q); IFS=:; local -a ${a[@]}; typeset -p p q; }; f",
            "typeset -a p=(  )\ntypeset -a q=(  )\n",
        ),
        (
            "f(){ IFS=:; local -a $@; typeset -p p q; }; f p q",
            "typeset -a p=(  )\ntypeset -a q=(  )\n",
        ),
    ];
    for (script, want) in cases {
        let (code, out, err) = run_zshrs(script);
        assert_eq!(
            (code, out.as_str()),
            (0, *want),
            "script: {script}\nstderr: {err}"
        );
    }
}

/// c:Src/exec.c:4711-4718 `getherestr` is `singsub(&t); untokenize(t);` — the
/// fourth `PREFORK_SINGLE` caller. The here-string word compiled as an
/// ordinary argv word instead, so it globbed, brace-expanded, ran the
/// array-only `(o)` sort and joined on a space.
#[test]
fn bug1132_here_string_word_is_singsub_not_an_argv_word() {
    let cases: &[(&str, &str)] = &[
        // `untokenize` discards the glob and brace tokens rather than acting
        // on them, so both stay literal.
        ("cd /tmp && cat <<< /tmp/*(N[1])", "/tmp/*(N[1])\n"),
        ("cat <<< {a,b}", "{a,b}\n"),
        // PREFORK_SINGLE joins on IFS[0] and does not split afterwards.
        ("a=(x y); IFS=:; cat <<< ${a[@]}", "x:y\n"),
        ("a=(x y); IFS=:; cat <<< ${a[*]}", "x:y\n"),
        ("set -- x y; IFS=:; cat <<< $@", "x:y\n"),
        ("set -- x y; IFS=:; cat <<< \"$@\"", "x:y\n"),
        ("a=(x y); IFS=:; cat <<< pre${a[@]}post", "prex:ypost\n"),
        // c:Src/subst.c:4226 takes the `(o)` sort off the table entirely —
        // the sort block at c:4301-4326 sits inside `if (isarr)` below it.
        ("a=(c a b); IFS=:; cat <<< ${(o)a}", "c:a:b\n"),
        // Unaffected shapes: `~` still file-substitutes, quoting still holds,
        // and an explicit fd / varid target keeps working.
        ("v='a b'; cat <<< \"$v\"", "a b\n"),
        ("cat <<< 'lit *  {a,b}'", "lit *  {a,b}\n"),
        ("exec 3<<< line3; cat <&3", "line3\n"),
        ("exec {f}<<<hello; cat <&$f", "hello\n"),
        ("cat <<< $nope; print END", "\nEND\n"),
    ];
    for (script, want) in cases {
        let (code, out, err) = run_zshrs(script);
        assert_eq!(
            (code, out.as_str()),
            (0, *want),
            "script: {script}\nstderr: {err}"
        );
    }
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #1132 (second round) — the three gaps the first round left
// Fix: src/extensions/compile_zsh.rs (the `${NAME[KEY]}` ARRAY_INDEX
//      fast paths' ssub argc, and `$argv`/`${argv}` routed at the `$*`
//      fast path) + src/fusevm_bridge.rs (`array_index_lookup`'s
//      PREFORK_SINGLE, and BUILTIN_ARRAY_JOIN_STAR's SH_WORD_SPLIT gate)
// ════════════════════════════════════════════════════════════════════

/// c:Src/subst.c:4226 `if (isarr && ssub) { val = sepjoin(aval, NULL, 1); }`
/// applies to a RANGE subscript too: `${a[1,2]}` is array-shaped, so a
/// `PREFORK_SINGLE` caller joins it on `IFS[0]` and stops.
///
/// The `${NAME[KEY]}` fast path called `array_index_lookup`, which rebuilds
/// the body and hands it to the ported `paramsubst` with `pf_flags == 0` —
/// the ssub gate was there, the fast path just had no channel to reach it.
/// The range therefore came back as an array that later stringified with a
/// hardcoded space, so only the three `singsub` callers diverged; the scalar
/// assignment RHS takes a different route and was already right.
#[test]
fn bug1132_prefork_single_joins_range_subscripts_on_ifs_first_char() {
    // (script, expected stdout) — every line is `zsh -f -c` verified.
    let cases: &[(&str, &str)] = &[
        // `[[ … ]]` operand — c:Src/cond.c:53 via singsub (c:Src/subst.c:520).
        ("a=(x y z); IFS=:; [[ ${a[1,2]} == x:y ]] && echo HIT", "HIT\n"),
        ("a=(x y z); IFS=:; [[ ${a[1,-1]} == x:y:z ]] && echo HIT", "HIT\n"),
        // `case` word — c:Src/loop.c:611-612, likewise singsub.
        (
            "a=(x y z); IFS=:; case ${a[1,2]} in x:y) echo HIT;; esac",
            "HIT\n",
        ),
        // here-string word — c:Src/exec.c:4711 `getherestr`.
        ("a=(x y z); IFS=:; cat <<< ${a[1,2]}", "x:y\n"),
        ("a=(x y z); IFS=:; cat <<< ${a[2,3]}", "y:z\n"),
        // The two assignment callers were already correct; pin them so the
        // gate cannot regress them in the other direction.
        ("a=(x y z); IFS=:; v=${a[1,2]}; print -r -- \"$v\"", "x:y\n"),
        (
            "a=(x y z); IFS=:; typeset v=${a[1,2]}; print -r -- \"$v\"",
            "x:y\n",
        ),
        // Multi-char IFS joins on IFS[0] only.
        ("a=(x y z); IFS=::; [[ ${a[1,2]} == x:y ]] && echo HIT", "HIT\n"),
        // c:Src/utils.c:3936-3945 sepjoin — a set-but-EMPTY IFS joins with
        // "", an UNSET one with " ". Both were accidentally right before.
        ("a=(x y z); IFS=; [[ ${a[1,2]} == xy ]] && echo HIT", "HIT\n"),
        (
            "a=(x y z); unset IFS; [[ ${a[1,2]} == \"x y\" ]] && echo HIT",
            "HIT\n",
        ),
        // The join is the LAST step — `singsub` never reaches `globlist`, so
        // an element full of IFS bytes is not split back apart.
        (
            "a=('p q' r s); IFS=:; [[ ${a[1,2]} == 'p q:r' ]] && echo HIT",
            "HIT\n",
        ),
        // `@` / `*` as the subscripted BASE take the same fast path.
        ("set -- p q r; IFS=:; [[ ${@[1,2]} == p:q ]] && echo HIT", "HIT\n"),
        ("set -- p q r; IFS=:; [[ ${*[2,3]} == q:r ]] && echo HIT", "HIT\n"),
        // The other shapes `BUILTIN_ARRAY_INDEX` serves are scalars already,
        // so c:4226's join is a no-op for them — pin that it stays one.
        ("a=(x y z); IFS=:; [[ ${a[2]} == y ]] && echo HIT", "HIT\n"),
        (
            "typeset -A h; h=(k v); IFS=:; [[ ${h[k]} == v ]] && echo HIT",
            "HIT\n",
        ),
        ("a=(x y z); IFS=:; [[ ${a[(r)y]} == y ]] && echo HIT", "HIT\n"),
        ("a=(x y z); IFS=:; [[ ${a[(i)y]} == 2 ]] && echo HIT", "HIT\n"),
        ("s=hello; IFS=:; [[ ${s[2,4]} == ell ]] && echo HIT", "HIT\n"),
        // Command position is NOT PREFORK_SINGLE — the range still splats.
        ("a=(x y z); IFS=:; print -rl -- ${a[1,2]}", "x\ny\n"),
        ("a=(x y z); IFS=:; print -rl -- \"${a[1,2]}\"", "x:y\n"),
    ];
    for (script, want) in cases {
        let (code, out, err) = run_zshrs(script);
        assert_eq!(
            (code, out.as_str()),
            (0, *want),
            "script: {script}\nstderr: {err}"
        );
    }
}

/// c:Src/params.c:428-430 — `IPDEF9("*", &pparams, …)` and
/// `IPDEF9("argv", &pparams, …)` are ONE parameter, and the only shape
/// discriminator in the read path is c:Src/params.c:2251
/// `isvarat = (t[0] == '@' && !t[1])`, which sets `SCANPM_ISVAR_AT` (c:2272)
/// and hence `isarr = -1` (c:Src/subst.c:2917) for the literal name `@`
/// alone. So `$argv` expands exactly like `$*` — `"$argv"` is ONE word where
/// `"$@"` is N.
///
/// The compiler routed neither spelling at the `$*` fast path: `$argv` fell
/// through to the bare-`$NAME` path (right splat shape, but no c:4226 ssub
/// join), and `${argv}` fell through to the `${NAME}` path, whose plain
/// GET_VAR arm tests only `"@"`/`"*"` — so the name missed, the ordinary
/// parameter lookup found nothing, and the expansion came back EMPTY.
#[test]
fn bug1132_argv_expands_exactly_like_star() {
    let cases: &[(&str, &str)] = &[
        // The braced spelling used to expand to nothing at all.
        ("set -- x y; print -rl -- ${argv}", "x\ny\n"),
        ("set -- x y; print -rl -- \"${argv}\"", "x y\n"),
        ("set -- x y; IFS=:; v=${argv}; print -r -- \"$v\"", "x:y\n"),
        ("set -- x y; f(){ print -r -- $#; }; f \"${argv}\"", "1\n"),
        ("set --; print -r -- \"[${argv}]\"", "[]\n"),
        ("set -- x y; print -rl -- pre${argv}post", "prex\nypost\n"),
        // The bare spelling splatted correctly but never took c:4226's join.
        ("set -- x y; IFS=:; v=$argv; print -r -- \"$v\"", "x:y\n"),
        ("set -- x y; IFS=:; v=\"$argv\"; print -r -- \"$v\"", "x:y\n"),
        ("set -- x y; IFS=:; [[ $argv == x:y ]] && echo HIT", "HIT\n"),
        ("set -- x y; IFS=:; [[ ${argv} == x:y ]] && echo HIT", "HIT\n"),
        (
            "set -- x y; IFS=:; case ${argv} in x:y) echo HIT;; esac",
            "HIT\n",
        ),
        ("set -- x y; IFS=:; cat <<< $argv", "x:y\n"),
        ("set -- x y; IFS=:; cat <<< ${argv}", "x:y\n"),
        // `argv` is `*`, not `@`: quoted it is ONE word, and the join keeps
        // an empty positional's slot.
        ("set -- x y; print -rl -- \"$argv\"", "x y\n"),
        ("set -- x y; f(){ print -r -- $#; }; f \"$argv\"", "1\n"),
        (
            "set -- x '' y; IFS=:; v=\"${argv}\"; print -r -- \"$v\"",
            "x::y\n",
        ),
        // Unquoted it splats, with prefork's empty-word removal (c:184-187).
        ("set -- x y; print -rl -- $argv", "x\ny\n"),
        ("set -- x '' y; print -rl -- $argv", "x\ny\n"),
        ("set -- 'a b' c; IFS=:; print -rl -- $argv", "a b\nc\n"),
        ("set -- x y; f(){ print -r -- $#; }; f $argv", "2\n"),
        // The subscripted and length spellings have their own fast paths and
        // were already right; pin them against the canonicalisation.
        ("set -- x y; print -r -- ${#argv}", "2\n"),
        ("set -- x y; print -r -- ${argv[1]}", "x\n"),
        ("set -- x y; print -rl -- ${argv[@]}", "x\ny\n"),
    ];
    for (script, want) in cases {
        let (code, out, err) = run_zshrs(script);
        assert_eq!(
            (code, out.as_str()),
            (0, *want),
            "script: {script}\nstderr: {err}"
        );
    }
}

/// c:Src/subst.c:3912 — the join-then-split block is gated on
/// `ssub || spbreak || spsep || sep || quoted_array_with_offset`. For a plain
/// unquoted `${a[*]}` in command position none of those is set, so the block
/// does not run AT ALL: no join, no split, the element vector survives
/// untouched and `${a[*]}` is the same splat as `${a[@]}`. `spbreak`
/// (c:Src/subst.c:1707) is SH_WORD_SPLIT, and that is the only door in from
/// here.
///
/// `BUILTIN_ARRAY_JOIN_STAR` ran the join and the split unconditionally. The
/// round trip was invisible whenever it happened to be lossless, and wrong
/// whenever it was not: an element carrying an IFS byte came apart, and an
/// EMPTY `IFS` joined with `""` and then had no separator left to split on,
/// collapsing the whole array into one word.
#[test]
fn bug1132_unquoted_star_splice_keeps_its_elements_without_shwordsplit() {
    let cases: &[(&str, &str)] = &[
        // An EMPTY IFS has nothing to split the join back apart on.
        ("a=(x y); IFS=; print -rl -- ${a[*]}", "x\ny\n"),
        ("a=(x '' y); IFS=; print -rl -- ${a[*]}", "x\ny\n"),
        ("a=(x y); IFS=; f(){ print -r -- $#; }; f ${a[*]}", "2\n"),
        // An element carrying an IFS byte must not come apart — including
        // under the DEFAULT IFS, where the byte is a space.
        ("a=('p:q' r); IFS=:; print -rl -- ${a[*]}", "p:q\nr\n"),
        ("a=('p q' r); print -rl -- ${a[*]}", "p q\nr\n"),
        ("a=('p q' r); f(){ print -r -- $#; }; f ${a[*]}", "2\n"),
        ("a=('p q' r); print -rl -- pre${a[*]}post", "prep q\nrpost\n"),
        ("set -- 'p:q' r; IFS=:; print -rl -- ${*}", "p:q\nr\n"),
        // c:Src/subst.c:184-187 — the unquoted splat still drops empties.
        ("a=(x '' y); print -rl -- ${a[*]}", "x\ny\n"),
        // Shapes that were already right and must stay so.
        ("a=(x y); IFS=:; print -rl -- ${a[*]}", "x\ny\n"),
        ("a=(x y); IFS=:; print -rl -- \"${a[*]}\"", "x:y\n"),
        ("a=(x y); IFS=; print -rl -- \"${a[*]}\"", "xy\n"),
        ("a=(); IFS=:; print -r -- \"[${a[*]}]\"", "[]\n"),
        ("a=(only); IFS=:; print -rl -- ${a[*]}", "only\n"),
        ("s=hello; IFS=:; print -rl -- ${s[*]}", "hello\n"),
        (
            "typeset -A h; h=(k 'a b'); IFS=:; print -rl -- ${h[*]}",
            "a b\n",
        ),
        // SH_WORD_SPLIT is the one door into c:3912 from here, and it still
        // joins on IFS[0] and re-splits on IFS.
        (
            "a=('p:q' r); IFS=:; setopt shwordsplit; print -rl -- ${a[*]}",
            "p\nq\nr\n",
        ),
    ];
    for (script, want) in cases {
        let (code, out, err) = run_zshrs(script);
        assert_eq!(
            (code, out.as_str()),
            (0, *want),
            "script: {script}\nstderr: {err}"
        );
    }
}

/// c:Src/params.c:430 `IPDEF9("argv", &pparams, NULL, 0)` — the flag word is
/// 0, unlike c:392-393's `*` and `@` which carry PM_READONLY_SPECIAL. `argv`
/// is therefore the one spelling of the positional list that `unset` accepts.
///
/// c:Src/builtin.c:3952 `unsetparam_pm` → c:Src/params.c:3917-3920 the
/// PM_ARRAY arm of `stdunsetfn` is `pm->gsu.a->setfn(pm, NULL)`, which for a
/// `vararray_gsu` row is `arrvarsetfn`: c:4248 `char ***dptr = (char
/// ***)pm->u.data;` then c:4259-4260 `if ((pm->node.flags & PM_SPECIAL) && !x)
/// *dptr = mkarray(NULL);`. So the GLOBAL positional vector is replaced by an
/// empty array. The Rust `stdunsetfn` only cleared the node's own `u_arr`,
/// which nothing reads — zshrs keeps the vector in `builtin::PPARAMS`, the
/// same split `assignaparam` already mirrors for `argv=(…)`.
#[test]
fn bug1132_unset_argv_clears_the_positional_vector() {
    let cases: &[(&str, &str)] = &[
        ("set -- x y; unset argv; print -r -- \"[$@]\"", "[]\n"),
        ("set -- x y; unset argv; print -r -- $#", "0\n"),
        // All three spellings share the storage, so all three go empty.
        ("set -- x y; unset argv; print -r -- \"[$argv]\"", "[]\n"),
        ("set -- x y; unset argv; print -r -- \"[$*]\"", "[]\n"),
        // c:4260 leaves an EMPTY array, not a NULL — the vector is writable
        // again straight away.
        (
            "set -- x y; unset argv; set -- a b; print -r -- \"[$@]\"",
            "[a b]\n",
        ),
        (
            "set -- x y; unset argv; argv=(q); print -r -- \"[$@]\"",
            "[q]\n",
        ),
        // A function frame has its own positionals; the unset clears those.
        (
            "f(){ unset argv; print -r -- \"[$@] $#\"; }; f p q",
            "[] 0\n",
        ),
        // `$#` really is 0 afterwards, so `shift` refuses — c:Src/builtin.c
        // bin_shift's `count > arrlen(pparams)` guard.
        (
            "set -- x y; unset argv; shift 2>&1; print -r -- rc=$?",
            "zsh:shift:1: shift count must be <= $#\nrc=1\n",
        ),
    ];
    for (script, want) in cases {
        let (code, out, err) = run_zshrs(script);
        assert_eq!(
            (code, out.as_str()),
            (0, *want),
            "script: {script}\nstderr: {err}"
        );
    }
}

/// c:Src/params.c:1622-1640 — getarg's `word` branch counts WORDS but returns
/// a CHARACTER position: `return (a2 ? s : d + 1) - t;` (c:1640). That is the
/// whole reason a `(w)`/`(f)`/`(s.X.)` flag can appear on either side of a
/// range comma and can share a subscript with an ordinary numeric bound —
/// getindex calls `getarg` once per bound (c:2058 / c:2133) and both calls
/// hand back offsets into the same string.
///
/// The single-index spelling `${s[(w)2]}` is the SAME C code: c:2135
/// `end = we ? we : start` reuses the word-end offset getarg stashed at
/// c:1637-1638 (which it only stashes when the subscript is NOT a range,
/// `*tt != ','`). So the two spellings must agree — and in this port they did
/// not. The scalar word arm owned the whole subscript, could not read
/// `1,(w)2` as an integer, and answered the empty string; the mirror-image
/// spelling `${s[1,(w)2]}` never reached a word bound at all and defaulted to
/// the end of the string.
///
/// Second half of the same defect: c:1618 `r = mathevalarg(s, &s)` runs before
/// the word branch, so the number after a word flag is a math expression. The
/// single-index arm parsed it as a digit literal only, so `${s[(w)n]}` was
/// empty where the range spelling `${s[(w)n,(w)n+1]}` resolved `n` fine.
///
/// Every expectation below is upstream-master zsh output (5.9.999.3-test,
/// 8cc5eade5f, run with `-f`); it differs from zsh 5.9.2 only where noted.
#[test]
fn word_flag_subscript_bounds_return_character_positions() {
    let cases: &[(&str, &str)] = &[
        // Both bounds word-flagged — the shape that returned "".
        (
            "s='alpha beta gamma delta'; print -r -- \"${s[(w)1,(w)2]}\"",
            "alpha beta\n",
        ),
        (
            "s='alpha beta gamma delta'; print -r -- \"${s[(w)2,(w)3]}\"",
            "beta gamma\n",
        ),
        (
            "s='alpha beta gamma delta'; print -r -- \"${s[(w)2,(w)2]}\"",
            "beta\n",
        ),
        (
            "s='alpha beta gamma delta'; print -r -- \"${s[(w)1,(w)4]}\"",
            "alpha beta gamma delta\n",
        ),
        // c:1625-1626 — a negative word index counts from the end.
        (
            "s='alpha beta gamma delta'; print -r -- \"${s[(w)3,(w)-1]}\"",
            "gamma delta\n",
        ),
        (
            "s='alpha beta gamma delta'; print -r -- \"${s[(w)-2,(w)-1]}\"",
            "gamma delta\n",
        ),
        // Out-of-range word indices are empty, not clamped (upstream 54773);
        // zsh 5.9.2 clamped both and printed the whole string.
        (
            "s='alpha beta gamma delta'; print -r -- \"${s[(w)0,(w)9]}\"",
            "\n",
        ),
        // Mixed word bound + numeric bound, each direction.
        (
            "s='alpha beta gamma delta'; print -r -- \"${s[1,(w)2]}\"",
            "alpha beta\n",
        ),
        (
            "s='alpha beta gamma delta'; print -r -- \"${s[(w)2,-1]}\"",
            "beta gamma delta\n",
        ),
        (
            "s='alpha beta gamma delta'; print -r -- \"${s[(w)1,3]}\"",
            "alp\n",
        ),
        (
            "s='alpha beta gamma delta'; print -r -- \"${s[3,(w)1]}\"",
            "pha\n",
        ),
        // c:1479-1497 — an explicit `(s.X.)` separator, and c:1445-1448 `(f)`.
        (
            "t='a:b:c:d'; print -r -- \"${t[(ws.:.)2,(ws.:.)3]}\"",
            "b:c\n",
        ),
        ("t='a::b::c'; print -r -- \"${t[(ws.::.)1,(ws.::.)2]}\"", "a::b\n"),
        ("u=$'l1\\nl2\\nl3'; print -r -- \"${u[(f)2,(f)3]}\"", "l2\nl3\n"),
        // c:1476-1477 — `(p)` print-decodes the `(s…)` argument, it is not a
        // word flag on its own.
        ("p=$'a\\tb\\tc'; print -r -- \"${p[(pws.\\t.)1,(pws.\\t.)2]}\"", "a\tb\n"),
        // c:1618 — the index after a word flag is a math expression, in BOTH
        // the single-index and the range spelling.
        ("s='alpha beta gamma delta'; n=2; print -r -- \"${s[(w)n]}\"", "beta\n"),
        (
            "s='alpha beta gamma delta'; n=2; print -r -- \"${s[(w)n,(w)n+1]}\"",
            "beta gamma\n",
        ),
        // c:1631-1632 — nothing to find.
        ("e=''; print -r -- \"[${e[(w)1,(w)2]}]\"", "[]\n"),
        ("ws='   '; print -r -- \"[${ws[(w)1,(w)2]}]\"", "[]\n"),
        // The single-index spelling this shares its C code with must not move.
        ("s='alpha beta gamma delta'; print -r -- \"${s[(w)2]}\"", "beta\n"),
        ("s='alpha beta gamma delta'; print -r -- \"${s[(w)-1]}\"", "delta\n"),
        ("t='a::b'; print -r -- \"${t[(ws.:.)2]}\"", "b\n"),
        // …and neither must the plain character range that shares the arm.
        ("s='alpha beta gamma delta'; print -r -- \"${s[2,5]}\"", "lpha\n"),
        ("s='alpha beta gamma delta'; print -r -- \"${s[-3,-1]}\"", "lta\n"),
        // A pattern-search bound is still a pattern-search bound.
        ("s='alpha beta gamma delta'; print -r -- \"${s[(r)b*,(r)g*]}\"", "beta g\n"),
        // ── ARRAY side. c:Src/params.c:2276-2277 makes `v->scanflags`
        // non-zero for every array, so c:1622's word branch is dead there and
        // the subscript is the plain element index of c:1618. Same two
        // defects, same fix: the whole-subscript arm has to stand down for a
        // range, and the index is a math expression.
        ("a=(x y z); n=2; print -r -- \"${a[(w)n]}\"", "y\n"),
        ("a=(x y z); n=2; print -r -- \"${a[(p)n]}\"", "y\n"),
        ("a=(x y z); print -r -- \"${a[(w)1,2]}\"", "x y\n"),
        ("a=(x y z); print -r -- \"${a[(w)1,(w)2]}\"", "x y\n"),
        ("a=(x y z); n=2; print -r -- \"${a[(w)n,n+1]}\"", "y z\n"),
        // An element holding the separator proves the word flag really is
        // inert on an array — no join/split round trip happens.
        ("b=('p q' r s); print -r -- \"${b[(w)1,(w)2]}\"", "p q r\n"),
        ("b=('p q' r s); print -r -- \"${b[(ws.:.)1]}\"", "p q\n"),
        // The neighbouring array subscript forms that share these arms.
        ("a=(x y z); print -r -- \"${a[(e)1,2]}\"", "x y\n"),
        ("a=(x y z); print -r -- \"${a[(b:1:)1,3]}\"", "x y z\n"),
        ("a=(x y z); print -r -- \"${a[(n:1:)2]}\"", "y\n"),
        ("a=(x y z); print -r -- \"${a[1,2]}\"", "x y\n"),
        ("a=(x y z); print -r -- \"${a[(r)y,(r)z]}\"", "y z\n"),
        // ── c:Src/params.c:2001 `return down ? 0 : slen + 1;` — the miss
        // return for a SCALAR search bound. Both values put the slice outside
        // the string; the arm used to fall back to its DEFAULT bound instead,
        // turning a failed search into "the whole string". Only visible once
        // the word bound above resolved correctly, which is how it surfaced.
        ("a='a:b:c'; print -r -- \"[${a[(w)1,(R)y]}]\"", "[]\n"),
        ("a='a:b:c'; print -r -- \"[${a[1,(R)y]}]\"", "[]\n"),
        ("a='a:b:c'; print -r -- \"[${a[(ws.:.)1,(I)y]}]\"", "[]\n"),
        ("a='a:b:c'; print -r -- \"[${a[(f)1,(K)y]}]\"", "[]\n"),
        // A search bound that DOES match still resolves, in both directions.
        ("a=abcabc; print -r -- \"[${a[(r)b,(R)c]}]\"", "[bcabc]\n"),
        ("a=abcabc; print -r -- \"[${a[1,(r)c]}]\"", "[abc]\n"),
        // ── c:Src/params.c:1618 — a flag group that PARSED but ran no
        // search leaves getarg at `r = mathevalarg(s, &s)` over the text
        // AFTER the group. Both the range-bound evaluator and the
        // whole-subscript flag-strip arm got this wrong, the latter by
        // math-evaluating the range comma as the comma OPERATOR.
        ("a='alpha beta gamma'; print -r -- \"[${a[1,(e)1]}]\"", "[a]\n"),
        ("a='alpha beta gamma'; print -r -- \"[${a[1,(p)1]}]\"", "[a]\n"),
        ("a='alpha beta gamma'; print -r -- \"[${a[1,(n:1:)1]}]\"", "[a]\n"),
        ("a='alpha beta gamma'; print -r -- \"[${a[1,(b:1:)2]}]\"", "[al]\n"),
        ("a='alpha beta'; print -r -- \"[${a[1,(s.:.)2]}]\"", "[al]\n"),
        ("a='alpha beta gamma'; print -r -- \"[${a[(w)1,(e)3]}]\"", "[alp]\n"),
        ("a='alpha beta'; print -r -- \"[${a[()2,3]}]\"", "[lp]\n"),
        ("a='alpha beta'; print -r -- \"[${a[(e)2,3]}]\"", "[lp]\n"),
        // c:1498-1503 — an UNKNOWN flag letter rewinds instead, so the group
        // stays part of the math expression and the whole-subscript forms
        // that already worked must keep working.
        ("a=hello; print -r -- \"[${a[(s/l/)1]}]\"", "[h]\n"),
        ("a='alpha beta'; print -r -- \"[${a[(3, 2)]}]\"", "[l]\n"),
        ("a='alpha beta'; print -r -- \"[${a[(s.:.)2]}]\"", "[l]\n"),
        ("a='alpha beta'; print -r -- \"[${a[()2]}]\"", "[l]\n"),
        // ── c:Src/params.c:1409-1504 — the flag switch has cases for
        // r R k K i I w f e n b p s and NOTHING else. There is no `case
        // 'W'`, so `W` takes the c:1498-1503 `flagerr` rewind and the group
        // is re-read as MATH. This port had accepted `W` as a synonym for
        // `w` in three separate arms.
        // Run inside a subshell so the math error's errflag does not take the
        // whole `-c` script down; `done` proves the expansion produced no word
        // and the diagnostic went to stderr, exactly as `zsh -f` does.
        (
            "a=(x y z); ( print -r -- \"${a[(W)2]}\" ) 2>/dev/null; print -r -- done",
            "done\n",
        ),
        (
            "a='alpha beta'; ( print -r -- \"${a[(W)2]}\" ) 2>/dev/null; print -r -- done",
            "done\n",
        ),
        // Lower-case `(w)` and an explicit separator still skip empty fields
        // (c:Src/utils.c:3857-3863 findword collapses runs of `sep`).
        ("a='a::b'; print -r -- \"[${a[(ws.:.)2]}]\"", "[b]\n"),
    ];
    for (script, want) in cases {
        let (code, out, err) = run_zshrs(script);
        assert_eq!(
            (code, out.as_str()),
            (0, *want),
            "script: {script}\nstderr: {err}"
        );
    }
}

// ════════════════════════════════════════════════════════════════════
// A braced/unbraced subscript that EXPANDS to `@` or `*` is a KEY,
// not the whole-parameter splat.
// Fix: src/ported/subst.rs::paramsubst (`sub_is_splat`),
//      src/fusevm_bridge.rs::expanded_subscript_text
// ════════════════════════════════════════════════════════════════════

/// c:Src/params.c:2047-2054 — `getindex` decides the whole-parameter splat on
/// the RAW bracket text, before `getarg` runs `parsestr`/`singsub` on it
/// (c:1567-1592):
///
/// ```c
///     s = *pptr + 1;
///     if ((s[0] == '*' || s[0] == '@') && s + 1 == tbrack) {
///         ...  v->start = 0; v->end = -1;  s += 2;
///     } else {
///         start = getarg(&s, &inv, v, 0, &we, ...);
///     }
/// ```
///
/// Only a LITERAL one-character `[@]` / `[*]` splats. zshrs decided from the
/// SUBSTITUTED text, so `k='@'; ${h[$k]}` enumerated the whole hash instead of
/// reading the key `@`, and `${arr[$k]}` handed back every element instead of
/// the c:1618 `mathevalarg` error. Expected values below are `zsh -f` 5.9.
#[test]
fn expanded_at_or_star_subscript_is_a_key_not_the_splat() {
    let assoc = "typeset -A h=( '@' AT '*' STAR a 1 b 2 ); k='@'; s='*';";
    let cases: &[(&str, &str)] = &[
        // ── The defect: an EXPANDED `@`/`*` keys the hash (c:1583-1612).
        (&format!("{assoc} print -r -- ${{h[$k]}}"), "AT\n"),
        (&format!("{assoc} print -r -- ${{h[$s]}}"), "STAR\n"),
        (&format!("{assoc} print -r -- ${{h[${{k}}]}}"), "AT\n"),
        // Unbraced `$name[…]` reaches the same getindex (c:Src/subst.c:2800).
        (&format!("{assoc} print -r -- $h[$k]"), "AT\n"),
        // The shape flags read the key, not a splat.
        (&format!("{assoc} print -r -- ${{(k)h[$k]}}"), "@\n"),
        (&format!("{assoc} print -r -- ${{(o)h[$k]}}"), "AT\n"),
        (&format!("{assoc} print -r -- ${{#h[$k]}}"), "2\n"),
        (&format!("{assoc} print -r -- ${{+h[$k]}}"), "1\n"),
        // ── c:1618 — a non-hash target hands the text to `mathevalarg`, which
        // rejects `@`/`*` as operands. The subshell keeps the errflag off the
        // outer script; `done` proves no word was produced.
        (
            "arr=(x y z); k='@'; ( print -r -- ${arr[$k]} ) 2>/dev/null; print -r -- done",
            "done\n",
        ),
        (
            "arr=(x y z); k='*'; ( print -r -- ${arr[$k]} ) 2>/dev/null; print -r -- done",
            "done\n",
        ),
        (
            "str=abcdef; k='@'; ( print -r -- ${str[$k]} ) 2>/dev/null; print -r -- done",
            "done\n",
        ),
        (
            "arr=(x y z); k='@'; ( print -r -- $arr[$k] ) 2>/dev/null; print -r -- done",
            "done\n",
        ),
        // ── The LITERAL spelling still splats (c:2048's true branch). One
        // entry only: hash enumeration order is not part of this contract.
        ("typeset -A h=( a 1 ); print -r -- ${h[@]}", "1\n"),
        ("typeset -A h=( a 1 ); print -r -- ${h[*]}", "1\n"),
        ("typeset -A h=( a 1 ); print -r -- $h[@]", "1\n"),
        ("arr=(x y z); print -r -- ${arr[@]}", "x y z\n"),
        ("arr=(x y z); print -r -- \"${arr[*]}\"", "x y z\n"),
        // An ordinary expanded index is unaffected.
        ("arr=(x y z); k=2; print -r -- ${arr[$k]}", "y\n"),
        // c:2033-2038 — a QUOTED `["@"]` keeps the inull() marker at `s[0]`,
        // so it is neither the splat nor the bare key.
        ("typeset -A h=( '@' AT ); print -r -- \"[${h[\"@\"]}]\"", "[]\n"),
        // c:1449-1450 — the `(e)` exact-match group is the spelling the
        // bridge rebuilds an expanded subscript with; it must key the hash.
        (&format!("{assoc} print -r -- ${{(v)h[(e)$k]}}"), "AT\n"),
        // ── The positional pseudo-names take a separate compile fast path
        // (`$@[…]` / `$*[…]` / `$argv[…]`), which had no c:2048 rejection of
        // its own and so handed the LITERAL splat to the runtime as an
        // ordinary index. c:Src/params.c:385,386,423 — all three name the
        // same pparams vector.
        ("set -- a b c; print -r -- $argv[@]", "a b c\n"),
        ("set -- a b c; print -r -- $argv[*]", "a b c\n"),
        ("set -- a b c; print -r -- $@[@]", "a b c\n"),
        ("set -- a b c; print -r -- $*[@]", "a b c\n"),
        ("set -- a b c; print -r -- \"$argv[@]\"", "a b c\n"),
        ("set -- a b c; print -r -- \"$argv[*]\"", "a b c\n"),
        ("set -- a b c; print -r -- $argv[2]", "b\n"),
        ("set -- a b c; print -r -- $argv[2,3]", "b c\n"),
        ("set -- a b c; print -r -- $@[2]", "b\n"),
    ];
    for (script, want) in cases {
        let (code, out, err) = run_zshrs(script);
        assert_eq!(
            (code, out.as_str()),
            (0, *want),
            "script: {script}\nstderr: {err}"
        );
    }
}

// BUGS.md #1136 — `(S)` + `##` takes the LEFTMOST longest match
// Fix: src/ported/subst.rs — the (SUB_SUBSTR|SUB_LONG) scan compiles its
// pattern with PAT_NOANCH (c:Src/glob.c:2665) so `pattrylen` reports a
// PREFIX match at each start position instead of demanding a whole-slice
// match, which had made the scan find the RIGHTMOST occurrence.
// ════════════════════════════════════════════════════════════════════

#[test]
fn substr_longest_prefix_strip_scans_from_the_left() {
    // Reference values are `zsh -f` output for each line. `foobarfoo` has
    // `foo` at both ends, so leftmost vs rightmost is observable in the
    // remainder AND in the `(B)` index.
    let cases: [(&str, &str); 6] = [
        (r#"v=foobarfoo; print -r -- "${(S)v##foo}""#, "barfoo\n"),
        (r#"v=foobarfoo; print -r -- "${(BS)v##foo}""#, "1\n"),
        // Greedy at the leftmost position: `(o)##` matches `oo` at index 1.
        (
            r#"setopt extendedglob; v=foobarfoo; print -r -- "${(S)v##(o)##}""#,
            "fbarfoo\n",
        ),
        (
            r#"setopt extendedglob; v=foobarfoo; print -r -- "${(BS)v##(o)##}""#,
            "2\n",
        ),
        // The two shapes that coincided under the old whole-slice scan and
        // so could not catch the bug — pinned to keep them honest.
        (r#"v=foobarfoo; print -r -- "${(S)v##o*}""#, "f\n"),
        (r#"v=foobarfoo; print -r -- "${(MS)v##foo}""#, "foo\n"),
    ];
    if zshrs_bin().is_none() {
        return;
    }
    for (script, want) in cases {
        let (_ec, out, err) = run_zshrs(script);
        assert_eq!(out, want, "{script:?} stderr={err:?}");
    }
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #1137 — ksh93 drop-in: parenthesised substring offsets are an
// arithmetic error, and an empty replacement pattern never matches.
// Fix: src/ported/subst.rs, gated on korn_mode() && !pdksh_family().
// ════════════════════════════════════════════════════════════════════

/// Run a script under an explicit drop-in mode flag.
fn run_mode(mode: &str, script: &str) -> (i32, String) {
    let bin = match zshrs_bin() {
        Some(b) => b,
        None => return (0, String::new()),
    };
    let out = Command::new(&bin)
        .args([mode, "-f", "-c", script])
        .env_remove("ZSHRS_CACHE")
        .env_remove("ZDOTDIR")
        .output()
        .unwrap_or_else(|e| panic!("spawn {bin:?}: {e}"));
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn korn_dropin_takes_a_parenthesised_substring_offset() {
    if zshrs_bin().is_none() {
        return;
    }
    // This case used to assert the OPPOSITE: that `--ksh` rejects any paren
    // in the offset arithmetic. That was true of ksh93u+ 2012-08-01, the
    // /bin/ksh macOS froze, and of 93u+m 1.0.4. ksh93u+m changed it, and
    // measured across the four builds:
    //
    //     93u+  2012-08-01 (macOS /bin/ksh)      arithmetic syntax error
    //     93u+m 1.0.4  2022-10-22 (bookworm)     arithmetic syntax error
    //     93u+m 1.0.8  2024-01-01 (ubuntu 24.04) ${v:(-3):2} -> de
    //     93u+m 1.0.10             (brew ksh93)  same as 1.0.8
    //
    // zshrs targets the maintained 93u+m 1.0.x line — which is what both CI
    // runners install, so the emulation-parity matrix measures against it.
    for (script, want) in [
        (r#"v=abcdef; printf '%s\n' "${v:(-2)}""#, "ef\n"),
        (r#"v=abcdef; printf '%s\n' "${v:(-3):2}""#, "de\n"),
        (r#"v=abcdef; printf '%s\n' "${v:1+(1)}""#, "cdef\n"),
    ] {
        let (ec, out) = run_mode("--ksh", script);
        assert_eq!((ec, out.as_str()), (0, want), "--ksh: {script:?}");
    }
    // The space form every ksh has always accepted still works.
    let (ec, out) = run_mode("--ksh", r#"v=abcdef; print "${v: -3:2}""#);
    assert_eq!((ec, out.as_str()), (0, "de\n"), "space-offset form is valid ksh");

    // The other drop-ins were never gated and must stay put.
    for mode in ["--mksh", "--zsh", "--bash"] {
        let (ec, out) = run_mode(mode, r#"v=abcdef; printf '%s\n' "${v:(-2)}""#);
        assert_eq!((ec, out.as_str()), (0, "ef\n"), "{mode} must keep parens");
    }
}

#[test]
fn korn_dropin_matches_an_anchored_empty_replacement_pattern() {
    if zshrs_bin().is_none() {
        return;
    }
    // This case used to assert the OPPOSITE: that under `--ksh` an empty
    // pattern matches nothing, so `${v/#/X}` is a no-op. True of ksh93u+
    // 2012-08-01 and of 93u+m 1.0.4; ksh93u+m changed it:
    //
    //     93u+  2012-08-01 (macOS /bin/ksh)      [abc]
    //     93u+m 1.0.4  2022-10-22 (bookworm)     [abc]
    //     93u+m 1.0.8  2024-01-01 (ubuntu 24.04) [Xabc] / [abcX]
    //     93u+m 1.0.10             (brew ksh93)  same as 1.0.8
    //
    // zshrs targets 93u+m 1.0.x, so the anchored empty pattern prepends and
    // appends as zsh, bash and mksh already did.
    for (script, want) in [
        (r#"v=abc; print "[${v/#/X}]""#, "[Xabc]\n"),
        (r#"v=abc; print "[${v/%/X}]""#, "[abcX]\n"),
        // UNanchored `${v//X}` removes every `X`; `abc` has none, so it is
        // unchanged. Never gated, and not the empty-pattern case at all.
        (r#"v=abc; print "[${v//X}]""#, "[abc]\n"),
    ] {
        let (ec, out) = run_mode("--ksh", script);
        assert_eq!((ec, out.as_str()), (0, want), "--ksh: {script:?}");
    }
    // A NON-empty pattern still anchors, exactly as ksh93 does.
    let (_ec, out) = run_mode("--ksh", r#"v=abc; print "[${v/#a/X}]""#);
    assert_eq!(out, "[Xbc]\n", "--ksh keeps the anchor for a real pattern");
    let (_ec, out) = run_mode("--ksh", r#"v=abc; print "[${v/%c/X}]""#);
    assert_eq!(out, "[abX]\n", "--ksh keeps the end anchor too");

    // mksh, zsh and bash all prepend/append at the anchor.
    for mode in ["--mksh", "--zsh", "--bash"] {
        let (_ec, out) = run_mode(mode, r#"v=abc; printf '[%s]\n' "${v/#/X}""#);
        assert_eq!(out, "[Xabc]\n", "{mode} must keep the empty-pattern match");
    }
}

// A recursive glob fans out over a worker pool. `$(...)` forks, and a forked
// child inherits that pool's handles without its threads, so the same glob run
// inside the substitution waited on workers that did not exist. The script
// below hung forever before the pool was made per-process.
#[test]
fn recursive_glob_inside_command_substitution_after_a_parent_glob_does_not_hang() {
    let Some(bin) = zshrs_bin() else {
        eprintln!("skip: zshrs binary not built");
        return;
    };
    let tree = tempfile::tempdir().expect("tempdir");
    for dir in ["src/a", "src/b", "docs"] {
        std::fs::create_dir_all(tree.path().join(dir)).unwrap();
    }
    for file in ["src/a/main.rs", "src/b/util.rs", "docs/guide.md"] {
        std::fs::write(tree.path().join(file), "").unwrap();
    }
    let script = format!(
        "t={}; for f in $t/**/*(N); do :; done; n=$(for f in $t/**/*(N); do print -r -- $f; done | wc -l); print $n",
        tree.path().display()
    );
    let mut child = Command::new(&bin)
        .args(["--zsh", "-f", "-c", &script])
        .env_remove("ZSHRS_CACHE")
        .env_remove("ZDOTDIR")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn zshrs");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait") {
            break status;
        }
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("glob inside $(...) hung after a parent glob");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert!(status.success());
    let mut out = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take().unwrap(), &mut out).unwrap();
    // docs, docs/guide.md, src, src/a, src/a/main.rs, src/b, src/b/util.rs
    assert_eq!(out.trim(), "7");
}

/// #1173 — a chained search subscript on a scalar element
/// (`${h[k][(i)c]}`) was read as arithmetic and answered the first
/// character. zsh-async's `async_process_results` does
/// `pos=${BUF[$w][(i)$null]}`, so every spaceship prompt died with
/// "bad math expression".
#[test]
fn bug_1173_chained_search_subscript_on_scalar_element() {
    let script = r#"
typeset -A h; h[k]=abcabc; s=$'ab\0cd'; h[z]=$s; n=$'\0'
print ${h[k][(i)c]} ${h[k][(I)c]} ${h[k][(r)c]} ${h[k][(i)q]} ${h[k][(I)q]}
integer -l pos; pos=${h[z][(i)$n]}; print $pos"#;
    let (rc, out, err) = run_zshrs(script);
    assert_eq!(rc, 0, "stderr: {err}");
    assert_eq!(out, "3 6 c 7 0\n3\n");
}

/// #1174 — `command -v compdef` / `type compinit` reported a builtin before
/// the completion system was loaded, while calling it was command-not-found.
/// spaceship-prompt guards `compdef _spaceship spaceship` with
/// `command -v compdef`, so the guard passed and the call failed.
#[test]
fn bug_1174_compdef_not_a_builtin_before_compinit() {
    let script = r#"
command -v compdef; print a=$?
whence -w compinit; print b=$?
print c=${+builtins[compdef]}
autoload -Uz compinit; command -v compinit; print d=$?"#;
    let (rc, out, err) = run_zshrs(script);
    assert_eq!(rc, 0, "stderr: {err}");
    assert_eq!(out, "a=1\ncompinit: none\nb=1\nc=0\ncompinit\nd=0\n");
}

/// #1174 (second half) — a `[[ ]]` operand ending in `(#q…)` is globbed only
/// when EXTENDED_GLOB is set at RUN time (c:Src/glob.c:1191, `cond_subst`
/// passes nobareglob = 1); with it off the word is literal. zshrs decided at
/// compile time and died with `unknown file attribute: #`. A multi-match
/// operand is one sepjoined word (c:Src/cond.c:51), so `-n` is true.
#[test]
fn bug_1174_cond_globqual_operand_follows_runtime_extendedglob() {
    let script = r#"
f() { [[ -n *.nope(#qN^/) ]]; print off=$?; }
f
setopt extendedglob
f
d=$(mktemp -d); : > $d/a.x; : > $d/b.x
[[ -n $d/*.x(#q.) ]]; print multi=$?
[[ -z $d/*.y(#qN) ]]; print empty=$?
command rm -rf -- $d"#;
    let (rc, out, err) = run_zshrs(script);
    assert_eq!(rc, 0, "stderr: {err}");
    assert_eq!(out, "off=0\noff=1\nmulti=0\nempty=0\n");
}

/// #1175 — `builtin exec {fd}<file` / `builtin exec {fd}< <(…)` died with
/// `redirection with no command`. c:Src/exec.c:3380-3392 tries the null-exec
/// (`do_exec` → `nullexec = 1`) before the c:3397 error, and `builtin` does
/// not change that. zsh-autosuggestions' `_zsh_autosuggest_async_request`
/// opens its pipe with exactly this form.
#[test]
fn bug_1175_builtin_exec_with_only_redirections() {
    let script = r#"
f() {
  typeset -g FD CHILD
  builtin exec {FD}< <(echo 4242; echo -nE suggest)
  read CHILD <&$FD
  IFS='' read -rd '' -u $FD s
  builtin exec {FD}<&-
  print "rc=$? child=$CHILD got=[$s]"
}
f
builtin exec {G}</dev/null; (( G >= 10 )); print "G_ok=$?"; builtin exec {G}<&-"#;
    let (rc, out, err) = run_zshrs(script);
    assert_eq!(rc, 0, "stderr: {err}");
    assert_eq!(out, "rc=0 child=4242 got=[suggest]\nG_ok=0\n");
}

/// #1176 — an interactive process-substitution child leads its own process
/// group (c:Src/exec.c:5095/5148 `entersubsh(ESUB_ASYNC|ESUB_PGRP)`), so
/// `kill -TERM -$pid` reaches it. zsh-autosuggestions cancels its async request
/// that way; with the child left in the shell's group the kill failed with
/// `no such process`, the child kept running and wrote into the closed pipe:
/// `_zsh_autosuggest_async_request:36: write error: broken pipe`.
///
/// Needs MONITOR, hence a pty.
#[test]
fn bug_1176_interactive_procsub_child_leads_its_own_group() {
    use std::io::{Read, Write};
    use std::os::unix::io::FromRawFd;

    if zshrs_bin().is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("zshrs_procsub_pg_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(dir.join(".zshrc"), "PS1='@ '\nzmodload zsh/system\n").expect("write rc");

    let mut master: libc::c_int = 0;
    let pid = unsafe {
        libc::forkpty(
            &mut master,
            std::ptr::null_mut(),
            std::ptr::null_mut::<libc::termios>(),
            std::ptr::null_mut::<libc::winsize>(),
        )
    };
    assert!(pid >= 0, "forkpty failed");
    if pid == 0 {
        let zdot = std::ffi::CString::new(dir.to_string_lossy().as_ref()).unwrap();
        unsafe {
            libc::setenv(c"TERM".as_ptr(), c"dumb".as_ptr(), 1);
            libc::setenv(c"ZDOTDIR".as_ptr(), zdot.as_ptr(), 1);
            libc::setenv(c"HOME".as_ptr(), zdot.as_ptr(), 1);
        }
        let bin =
            std::ffi::CString::new(zshrs_bin().unwrap().to_string_lossy().as_ref()).unwrap();
        let i = std::ffi::CString::new("-i").unwrap();
        unsafe {
            libc::execl(bin.as_ptr(), bin.as_ptr(), i.as_ptr(), std::ptr::null::<libc::c_char>());
            libc::_exit(127);
        }
    }

    let mut f = unsafe { std::fs::File::from_raw_fd(master) };
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    // Wait for the first prompt (`@ `) so the line is typed into a live editor.
    let startup_deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while std::time::Instant::now() < startup_deadline
        && !String::from_utf8_lossy(&out).contains("@ ")
    {
        match f.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(500));
    out.clear();
    let _ = f.write_all(
        b"exec {fd}< <(echo $sysparams[pid]; sleep 20); read -u $fd p; \
          kill -TERM -$p; print KILLRC=$?\n",
    );
    let _ = f.flush();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while std::time::Instant::now() < deadline {
        if String::from_utf8_lossy(&out).contains("KILLRC=") {
            // the echo of the typed line contains the literal `KILLRC=$?`
            let s = String::from_utf8_lossy(&out);
            if s.matches("KILLRC=").count() >= 2 {
                break;
            }
        }
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(_) => break,
        }
    }
    unsafe {
        libc::kill(pid, libc::SIGKILL);
        let mut st = 0;
        libc::waitpid(pid, &mut st, 0);
    }
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out).replace('\r', "");
    assert!(
        text.contains("KILLRC=0"),
        "kill -TERM -$pid on the procsub child failed; pty said: {text:?}"
    );
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #1177 — `${name:-word}` default word: brace groups and `~`
// Fix: src/ported/subst.rs (multsub_operand adapter, prefork brace loop)
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug1177_default_word_brace_groups_expand() {
    let (ec, stdout, _) = run_zshrs(
        r#"x=(${:-{2..1}} ${:-{1..1}} ${:-{a,b}} ${u:-p{x,y}q} "${:-{a,b}}"); print -r -- ${(j:|:)x}"#,
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0, "exit 0");
    assert_eq!(stdout.trim(), "2|1|1|a|b|pxq|pyq|{a,b}");
}

#[test]
fn bug1177_default_word_tilde_expands_inside_nested_substitution() {
    let (ec, stdout, _) = run_zshrs(
        r#"HOME=/a/b/c; print -r -- ${${${:-~/..}:a}%/}/ ${${:-~/x}:h}; print -r -- "${:-~/x}""#,
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(ec, 0, "exit 0");
    assert_eq!(stdout, "/a/b/ /a/b/c\n~/x\n");
}

// ════════════════════════════════════════════════════════════════════
// BUGS.md #1097 — a `(/)` qualifier followed by trailing text is a fatal
// `bad pattern` (zsh 5.9.2), not a literal word
// ════════════════════════════════════════════════════════════════════

#[test]
fn bug1097_dir_qualifier_with_trailing_text_is_bad_pattern() {
    let tree = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(tree.path().join("sub")).expect("mkdir");
    std::fs::write(tree.path().join("f.c"), "").expect("touch");
    let dir = tree.path().display();
    // `_path_files:472` shape: the failure aborts the function, so the
    // `print` after it never runs; the `(-.)` form stays a literal.
    let (ec, stdout, stderr) = run_zshrs(&format!(
        r#"cd {dir}; setopt nonomatch; t=( *(-.):t:source ); print -r -- "$t"
f() {{ tmp1='*(-/):t:directories'; tmp1=( $~tmp1 ) 2>/dev/null; print after }}; f; print rc=$?"#
    ));
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(stdout, "*(-.):t:source\n");
    assert_eq!(ec, 1, "stderr: {stderr:?}");
}

/// In `--bash`, the right-hand side of `[[ x =~ RE ]]` is ONE word, so an
/// unquoted `|` is regex alternation. zsh's lexer ends the word at the `|` and
/// the parse failed ("parse error near `|'"), which killed `source
/// /usr/share/bash-completion/bash_completion` at its ssh helper
/// (`[[ $i =~ ^\~.*|^\/.* ]]`). A `|` AFTER the `]]` is still a pipe.
#[test]
fn bash_regex_rhs_takes_an_unquoted_alternation_bar() {
    if zshrs_bin().is_none() {
        return;
    }
    for (script, want) in [
        ("[[ b =~ ^a|^b ]] && echo m", "m\n"),
        ("[[ c =~ ^a|^b ]] && echo m || echo n", "n\n"),
        (r"i=/x; [[ $i =~ ^\~.*|^\/.* ]] && echo m", "m\n"),
        ("if ! [[ y =~ ^x$|^z$ ]]; then echo n; fi", "n\n"),
        ("[[ a =~ a ]] | cat; echo done", "done\n"),
        ("[[ a == a ]] && echo a | cat", "a\n"),
    ] {
        let (ec, out) = run_mode("--bash", script);
        assert_eq!((ec, out.as_str()), (0, want), "script: {script}");
    }
}

/// `[[ x =~ ((a)|b) ]]` — a regex whose first character is `(` followed by
/// another `(`. Under SH_GLOB (the `--bash`/`--sh` modes) the lexer took the
/// `((` for arithmetic even on the right of `=~`, so bash-completion's
/// `[[ $line =~ ((^|[^-])-[A-Za-z0-9?]…) ]]` died with "condition expected".
#[test]
fn bash_regex_rhs_may_start_with_a_double_paren() {
    if zshrs_bin().is_none() {
        return;
    }
    for script in [
        "[[ a =~ ((a)) ]] && echo m",
        "[[ a =~ ((^|x)a) ]] && echo m",
        "[[ ab =~ ((a))(b) ]] && echo m",
        "x=a; if [[ $x =~ ((a|b)) ]]; then echo m; fi",
    ] {
        for mode in ["--bash", "--sh"] {
            let (ec, out) = run_mode(mode, script);
            assert_eq!((ec, out.as_str()), (0, "m\n"), "{mode}: {script}");
        }
    }
    // A real command position keeps `((` as arithmetic.
    let (ec, out) = run_mode("--bash", "((1+1==2)) && echo m");
    assert_eq!((ec, out.as_str()), (0, "m\n"));
}

/// bash reads a parenthesised group inside a `[[ ]]` operand as one piece of
/// the word, so `<`, `>` and an empty `()` in it are text, not a redirection
/// or a function definition. Sourcing Debian's
/// /usr/share/bash-completion/bash_completion died in `_comp_compgen_help__parse`
/// on `[[ $option =~ ^([^=<{().[]|\.[A-Za-z0-9])+=? ]]` ("parse error near
/// `<'", then "near `()'"). Every expected value was measured with bash 5.2.37.
#[test]
fn bash_cond_group_keeps_angle_brackets_and_empty_parens() {
    if zshrs_bin().is_none() {
        return;
    }
    for (script, want) in [
        (
            r"[[ x =~ ^([^=<{().[]|\.[A-Za-z0-9])+=? ]] && echo m",
            "m\n",
        ),
        (
            r"[[ '--foo=' =~ ^([^=<{().[]|\.[A-Za-z0-9])+=? ]] && echo $BASH_REMATCH",
            "--foo=\n",
        ),
        ("[[ a =~ ^([^<]) ]] && echo m", "m\n"),
        ("[[ a =~ ^([^>]) ]] && echo m", "m\n"),
        ("[[ '<' =~ ^(a|<) ]] && echo m", "m\n"),
        ("[[ a =~ (<) ]] || echo n", "n\n"),
        ("[[ 'a()' =~ a() ]] && echo m", "m\n"),
        ("[[ a =~ (a()) ]] && echo m", "m\n"),
        ("[[ '(' =~ ^([()]) ]] && echo m", "m\n"),
        ("[[ a =~ ^([()]) ]] || echo n", "n\n"),
        ("shopt -s extglob; [[ a == @([^<]) ]] && echo m", "m\n"),
        // Outside the right-hand side nothing changes: a function definition
        // still splits off its `()`, and a redirect still redirects.
        ("f() { echo f; }; f", "f\n"),
        ("[[ a =~ a ]] >/dev/null && echo m", "m\n"),
    ] {
        let (ec, out) = run_mode("--bash", script);
        assert_eq!((ec, out.as_str()), (0, want), "script: {script}");
    }
    // Outside a group bash rejects the bare `<` too (syntax error, status 2).
    let (ec, _) = run_mode("--bash", "[[ a =~ ^[<] ]]");
    assert_ne!(ec, 0);
    // zsh ends the word at the `<` (`zsh -fc '[[ a =~ ^([^<]) ]]'` is a parse
    // error); the native mode keeps doing so.
    let (ec, _) = run_mode("--zsh", "[[ a =~ ^([^<]) ]]");
    assert_ne!(ec, 0);
}

/// bash nests inside `${...}` only on `${`: a bare `{` is an ordinary
/// character and the first `}` closes the expansion. zsh counted every brace,
/// so `${o%%[<{().[]*}` (bash-completion's `_parse_help`) ended in "closing
/// brace expected" and, being unterminated, swallowed the rest of the file.
/// Inside `[...]` the brace is a bracket member and must still match.
#[test]
fn bash_param_braces_nest_only_on_dollar_brace() {
    if zshrs_bin().is_none() {
        return;
    }
    for (script, want) in [
        (r#"o='--foo(bar)'; echo "${o%%[<{().[]*}""#, "--foo\n"),
        (r#"o='a{b'; echo "${o%%[{]*}""#, "a\n"),
        (r#"o='a{b'; echo "${o//[{]/X}" "${o#a[{]}""#, "aXb b\n"),
        (r#"v=; echo "${v:-{a}}""#, "{a}\n"),
        (r#"v=x; echo "${v:+{}}""#, "{}\n"),
        (r#"w='a{b}c'; echo "${w%%\{*}""#, "a\n"),
    ] {
        let (ec, out) = run_mode("--bash", script);
        assert_eq!((ec, out.as_str()), (0, want), "script: {script}");
    }
}

/// BUGS.md #1205 — without MULTIBYTE a match unit is one BYTE, in the matcher
/// (c:Src/pattern.c:1946) and in the `${…}` walkers (c:Src/glob.c:2958
/// `MB_METACHARINC`). zshrs walked characters, so every substitution below
/// kept whole characters (and `#` / `##` / `(M)` panicked on a cut).
/// Locale-independent cases only: `?`, a bracket of literal bytes, offsets.
#[test]
fn nomultibyte_substitutions_walk_bytes() {
    if zshrs_bin().is_none() {
        return;
    }
    let script = r#"hex() { printf %s "$1" | od -An -tx1 | tr -d ' \n'; echo; }
setopt extendedglob; x='aé漢z'; unsetopt multibyte
print -r -- ${x//?/.}
hex ${x#a?}
hex ${x%%?z}
hex ${(M)x#a?}
print -r -- ${x//[é]/X}
print -r -- ${(S)x//(#m)[^a]/<$MBEGIN>}
[[ $x = a?????z ]] && echo y
setopt multibyte
print -r -- ${x//?/.}
print -r -- ${x#a?}"#;
    let (ec, out, err) = run_zshrs(script);
    assert_eq!(
        (ec, out.as_str(), err.as_str()),
        (
            0,
            ".......\na9e6bca27a\n61c3a9e6bc\n61c3\naXX漢z\na<2><3><4><5><6><7>\ny\n....\n漢z\n",
            ""
        )
    );
}

/// #1204 — `epochtime` (c:Src/Modules/datetime.c:248-257) is a PM_ARRAY whose
/// `gsu.a` getfn computes the value; the node has no stored array. Bare,
/// quoted and `(…)`-assigned reads came back empty, so the manual's
/// `for secs nsecs in $epochtime` idiom ran zero times. The time values
/// themselves are not compared, only their shape.
#[test]
fn epochtime_bare_reads_call_the_array_getfn() {
    if zshrs_bin().is_none() {
        return;
    }
    let script = r#"zmodload zsh/datetime
a=($epochtime); print $#a
n=0; for s ns in $epochtime; do (( n++ )); [[ $s == <-> && $ns == <-> ]] && print digits; done; print $n
IFS=:; [[ "$epochtime" == <->:<-> ]] && print quoted; unset IFS
x=$epochtime; [[ $x == <->' '<-> ]] && print scalar
zmodload -F zsh/datetime -p:epochtime; a=($epochtime); print $#a ${+epochtime}
zmodload -F zsh/datetime +p:epochtime; a=($epochtime); print $#a
epochtime=(1 2)"#;
    let (ec, out, err) = run_zshrs(&format!("setopt extendedglob\n{script}"));
    assert_eq!(
        (ec, out.as_str(), err.as_str()),
        (
            1,
            "2\ndigits\n1\nquoted\nscalar\n0 0\n2\n",
            "zsh:9: read-only variable: epochtime\n"
        )
    );
}

/// BUGS.md #1207 — autoloading one zsh/zle builtin left its siblings'
/// autoload stubs in place in C (setbuiltins skips a never-added builtin,
/// c:Src/module.c:519-520); zshrs dropped them, so `bindkey` after `zle`
/// was "command not found" (autopair's init broke).
#[test]
fn zle_autoload_keeps_bindkey_stub() {
    if zshrs_bin().is_none() {
        return;
    }
    let (ec, out, err) = run_zshrs("f() { :; }; zle -N f; bindkey x f; bindkey x; whence -w vared");
    assert_eq!((ec, out.as_str(), err.as_str()), (0, "\"x\" f\nvared: builtin\n", ""));
}

/// BUGS.md #1199 — `--bash` `complete` is bash's complete.def: `-D` / `-E` /
/// `-I` pseudo-commands, `-o` / `-X` stored and printed, names quoted by
/// `sh_contains_shell_metas`, and `-p` walking bash's hash order (FNV-1 into
/// 512 buckets, newest first in a bucket). Expected output is bash 5.3's.
#[test]
fn bash_complete_prints_like_complete_def() {
    if zshrs_bin().is_none() {
        return;
    }
    let script = r#"f(){ :; }
complete -o nospace -o default -A function -abv -G '*.c' -W 'a b' -X '!*.x' -F f 'x y' '' z
complete -D -F f; complete -E -W "it's"; complete -I -c
complete -p
complete -r -D; complete -p -D; echo rc=$?
complete -o bogus q; echo rc=$?"#;
    let (ec, out) = run_mode("--bash", script);
    assert_eq!(
        (ec, out.as_str()),
        (
            0,
            "complete -c -I\n\
             complete -o default -o nospace -a -b -v -A function -G '*.c' -W 'a b' -X '!*.x' -F f 'x y'\n\
             complete -F f -D\n\
             complete -o default -o nospace -a -b -v -A function -G '*.c' -W 'a b' -X '!*.x' -F f z\n\
             complete -W 'it'\\''s' -E\n\
             complete -o default -o nospace -a -b -v -A function -G '*.c' -W 'a b' -X '!*.x' -F f ''\n\
             rc=1\nrc=2\n"
        )
    );
}

// ════════════════════════════════════════════════════════════════════
// `read -k` assigns the characters verbatim (Src/builtin.c:6722-6732);
// it never reaches the IFS line splitter, so a SPACE survives.
// `_read_comp` (^X^R) depends on it to accept `compadd a b`.
// ════════════════════════════════════════════════════════════════════

#[test]
fn read_minus_k_keeps_a_space_and_skips_ifs_split() {
    let (_ec, stdout, _stderr) = run_zshrs(
        r#"print -n " x" | { read -u0 -k key; print -r "[$key]"; }; print -n "a b" | { read -u0 -k3 one two; print -r "[$one][$two]"; }"#,
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(stdout, "[ ]\n[a b][]\n", "read -k must not IFS-split");
}

// ════════════════════════════════════════════════════════════════════
// `$historywords` carries HISTFILE entries, newest first: readhistfile
// divides each entry into words (Src/hist.c:2826-2834) and histwgetfn
// walks up from curhist-1 (Src/Modules/parameter.c:1222-1259).
// `_history-complete-older` (\e/) completes from this array.
// ════════════════════════════════════════════════════════════════════

#[test]
fn historywords_has_histfile_words_newest_first() {
    let (_ec, stdout, _stderr) = run_zshrs(
        r#"h=$(mktemp); print -rl -- "ls foo" "echo hello world" "grep x y" "true" >| $h; HISTSIZE=10; fc -R $h; print -r -- "${(j:,:)historywords}"; command rm -f $h"#,
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(stdout, "y,x,grep,world,hello,echo,foo,ls\n");
}

// ════════════════════════════════════════════════════════════════════
// `zshexit` sees the exit status, not the EXIT trap body's: dotrapargs
// ends a trap with no forced return by `lastval = olastval`
// (Src/signals.c:1212), and the trap body is `execode`, not a script end,
// so it owes no second `zshexit` (Src/builtin.c:6014-6016).
// ════════════════════════════════════════════════════════════════════

#[test]
fn zshexit_sees_exit_status_after_exit_trap() {
    let (ec, stdout, _stderr) =
        run_zshrs(r#"zshexit() { print -r -- "Z $?" }; trap 'print T' EXIT; exit 3"#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!((ec, stdout.as_str()), (3, "T\nZ 3\n"));
    let (ec, stdout, _stderr) =
        run_zshrs(r#"zshexit() { print -r -- "Z $?" }; TRAPEXIT() { print T }; false"#);
    assert_eq!((ec, stdout.as_str()), (1, "T\nZ 1\n"), "zshexit once, TRAPEXIT once");
}

// ════════════════════════════════════════════════════════════════════
// An interactive login `-c` shell that runs off the end of its string
// still reads `.zlogout`: the `-c` list runs `exiting`, so the EXIT trap
// fires first (Src/exec.c:1704-1710), then `zexit` (Src/init.c:1572)
// sources the logout files (Src/builtin.c:6000-6006) and calls zshexit.
// ════════════════════════════════════════════════════════════════════

#[test]
fn login_interactive_cmdarg_reads_zlogout_without_exit() {
    let Some(bin) = zshrs_bin() else { return };
    let home = tempfile::tempdir().expect("home");
    for f in [".zshenv", ".zprofile", ".zshrc", ".zlogin", ".zlogout"] {
        std::fs::write(home.path().join(f), format!("print -r -- {f}\n")).expect("rc file");
    }
    let run = |script: &str| {
        let out = Command::new(&bin)
            .args(["-l", "-i", "-c", script])
            .env_clear()
            .env("HOME", home.path())
            .env("ZDOTDIR", home.path())
            .env("PATH", "/usr/bin:/bin")
            .stdin(std::process::Stdio::null())
            .output()
            .expect("spawn zshrs");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert_eq!(
        run(r#"trap 'print T' EXIT; zshexit() { print Z $? }; false"#),
        ".zshenv\n.zprofile\n.zshrc\n.zlogin\nT\n.zlogout\nZ 1\n"
    );
    assert_eq!(
        run(r#"trap 'print T' EXIT; zshexit() { print Z $? }; exit 2"#),
        ".zshenv\n.zprofile\n.zshrc\n.zlogin\n.zlogout\nT\nZ 2\n"
    );
}

// ════════════════════════════════════════════════════════════════════
// `zsh --emulate sh|ksh` takes the Bourne startup branch of
// run_init_scripts (Src/init.c:1449-1471): `.profile` for a login shell,
// never `.zshenv`. And setupvals seeds `PS4='+ '` under that emulation
// (Src/init.c:1192), so an xtrace line is not a literal `+%N:%i> `.
// ════════════════════════════════════════════════════════════════════

#[test]
fn emulate_sh_reads_bourne_startup_files_and_terse_ps4() {
    let Some(bin) = zshrs_bin() else { return };
    let home = tempfile::tempdir().expect("home");
    std::fs::write(home.path().join(".zshenv"), "echo zshenv-read\n").expect(".zshenv");
    std::fs::write(home.path().join(".profile"), "echo profile-read\n").expect(".profile");
    let run = |args: &[&str]| {
        let out = Command::new(&bin)
            .args(args)
            .env_clear()
            .env("HOME", home.path())
            .env("PATH", "/usr/bin:/bin")
            .output()
            .expect("spawn zshrs");
        (
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    for mode in ["sh", "ksh"] {
        let (out, err) = run(&["--emulate", mode, "-c", "echo body; set -x; a=1"]);
        assert_eq!(out, "body\n", "--emulate {mode} must not read ~/.zshenv");
        assert_eq!(err, "+ a=1 \n", "--emulate {mode} PS4 default");
        let (out, _) = run(&["--emulate", mode, "-l", "-c", "echo body"]);
        assert_eq!(out, "profile-read\nbody\n", "--emulate {mode} login reads ~/.profile");
    }
}

// ════════════════════════════════════════════════════════════════════
// `$(( epochtime[1] ))` read 0: getstrvalue's PM_ARRAY arm read the
// stored array directly instead of `getvaluearr(v)` (Src/params.c:2369),
// which runs the node's own `gsu.a->getfn` — zsh/datetime's getcurrenttime.
// ════════════════════════════════════════════════════════════════════

#[test]
fn epochtime_element_in_arithmetic_uses_the_gsu_getfn() {
    let (_ec, stdout, _stderr) = run_zshrs(
        r#"zmodload zsh/datetime; print -r -- $(( epochtime[1] > 1700000000 )) $(( epochtime[2] >= 0 && epochtime[2] < 1000000000 ))"#,
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(stdout, "1 1\n");
}

// ════════════════════════════════════════════════════════════════════
// `TRAPERR` (the alternative name of TRAPZERR) fires: dotrap finds the
// function with `gettrapnode(sig, 0)` (Src/signals.c:1252), which also
// tries the `alt_sigs` names (Src/jobs.c:3164-3170).
// ════════════════════════════════════════════════════════════════════

#[test]
fn traperr_function_fires_on_a_failed_command() {
    let (ec, stdout, _stderr) = run_zshrs(r#"TRAPERR() { print FNERR $1 }; false; print after"#);
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!((ec, stdout.as_str()), (0, "FNERR 32\nafter\n"));
}

// ════════════════════════════════════════════════════════════════════
// multios: a `>&1` naming an already split stdout first closes that
// multio (`closemn`, Src/exec.c:3944-3945), so the dup copies the tee's
// pipe and every further `>&1` doubles the output.
// ════════════════════════════════════════════════════════════════════

#[test]
fn multios_repeated_dup_of_split_stdout_doubles() {
    let (_ec, stdout, _stderr) = run_zshrs(
        r#"setopt multios; count() { local n=0 l; while read -r l; do (( n++ )); done; print $n }
{ echo d >&1 } | count; { echo d >&1 >&1 } | count; { echo d >&1 >&1 >&1 } | count
echo d >&1 | count; echo d >&1 >&1 | count; echo d >&1 >&1 >&1 | count"#,
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(stdout, "1\n2\n4\n2\n4\n8\n");
}

// ════════════════════════════════════════════════════════════════════
// The `unexpand` drop-in follows GNU `unexpand()` (src/unexpand.c): with
// `-t`/`-a` a single blank that only happens to reach a tab stop stays a
// blank, so `one two three` is left alone at any tab width.
// ════════════════════════════════════════════════════════════════════

#[test]
fn unexpand_keeps_single_blanks_before_a_tab_stop() {
    let Some(bin) = zshrs_bin() else { return };
    let run = |flags: &str| {
        let out = Command::new(&bin)
            .args(["-f", "-c", &format!("PATH=/nonexistent; print -rn -- $'one two three\\n    indented line\\na  b   c\\tx       y\\n\\t  z\\n' | unexpand {flags}")])
            .env("ZSHRS_COREUTILS_SHADOWS", "1")
            .output()
            .expect("spawn zshrs");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert_eq!(run("-t4"), "one two three\n\tindented line\na  b   c\tx\t\ty\n\t  z\n");
    assert_eq!(run("-a"), "one two three\n    indented line\na  b   c\tx\ty\n\t  z\n");
    assert_eq!(run(""), "one two three\n    indented line\na  b   c\tx       y\n\t  z\n");
}

// ════════════════════════════════════════════════════════════════════
// An interactive shell reading commands from a pipe with no terminal
// (SHTTY == -1) went on past `bindkey`: loading zsh/zle runs the terminal
// probe, whose reads go to SHTTY (Src/Zle/termquery.c:254) and fail there.
// The port's getbyte fell back to fd 0, swallowed the rest of the script
// and the shell exited 1.
// ════════════════════════════════════════════════════════════════════

#[test]
fn piped_interactive_shell_runs_past_bindkey_without_a_tty() {
    use std::io::Write;
    use std::os::unix::process::CommandExt;
    let Some(bin) = zshrs_bin() else { return };
    let mut cmd = Command::new(&bin);
    cmd.args(["-f", "-i"])
        .env_clear()
        .env("HOME", std::env::temp_dir())
        .env("TERM", "xterm")
        .env("PATH", "/usr/bin:/bin")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    // A new session has no controlling terminal, so /dev/tty cannot open.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn().expect("spawn zshrs");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"print before\nbindkey -e\nprint after\n")
        .unwrap();
    let out = child.wait_with_output().expect("wait zshrs");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("before") && stdout.contains("after"), "stdout: {stdout:?}");
    assert_eq!(out.status.code(), Some(0));
}

// ════════════════════════════════════════════════════════════════════
// A heredoc delimiter containing `-` is stored as lexed, with the `-` as
// the Dash token (Src/parse.c:2296), and gethere untokenizes it before
// comparing body lines (Src/exec.c:4586). Matching against the tokenized
// form missed `END-BODY` and failed with "here document too large".
// Covers quoted, backslashed, partly quoted and `<<-` delimiters.
// ════════════════════════════════════════════════════════════════════

#[test]
fn heredoc_delimiter_with_dash_terminates_in_every_quoting_form() {
    let (ec, stdout, stderr) = run_zshrs(
        "x=X
cat <<END-BODY
1 $x
END-BODY
cat <<'END-BODY'
2 $x
END-BODY
cat <<\"END-BODY\"
3 $x
END-BODY
cat <<\\END-BODY
4 $x
END-BODY
cat <<-END-BODY
\t5 $x
\tEND-BODY
cat <<E\"ND-B\"ODY
6 $x
END-BODY
cat <<a-b-c
7 $x
a-b-c
cat <<END_BODY-
8 $x
END_BODY-
cat <<-'END-BODY'
\t9 $x
\tEND-BODY
print after",
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(stderr, "");
    assert_eq!(stdout, "1 X\n2 $x\n3 $x\n4 $x\n5 X\n6 $x\n7 X\n8 X\n9 $x\nafter\n");
    assert_eq!(ec, 0);
}

// ════════════════════════════════════════════════════════════════════
// `test` / `[` operands are plain untokenized words. evalcond's string
// comparison runs singsub on the right side (Src/cond.c:306), which in C
// leaves a token-free string unchanged; the port's stringsubst also
// expands a literal `$`, so `[ 'a$b' = 'a$b' ]` compared `a$b` against
// `a` and came out false.
// ════════════════════════════════════════════════════════════════════

#[test]
fn test_builtin_string_compare_keeps_a_literal_dollar() {
    let (_ec, stdout, _stderr) = run_zshrs(
        r#"b=X v='a$b'
[ 'a$b' = 'a$b' ] && print 1 || print 1 no
[ "$v" = "$v" ] && print 2 || print 2 no
[ "$v" != "$v" ] && print 3 no || print 3
test "$v" = 'a$b' && print 4 || print 4 no
[ 'a$(print x)' = 'a$(print x)' ] && print 5 || print 5 no
[ '$((1+1))' = 2 ] && print 6 no || print 6
[ X = $b ] && print 7 || print 7 no
[[ X == $b && '$b' == '$b' ]] && print 8 || print 8 no"#,
    );
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!(stdout, "1\n2\n3\n4\n5\n6\n7\n8\n");
}

// ════════════════════════════════════════════════════════════════════
// A pipeline's input seeds the input multio only for its last stage's
// own redirections (Src/exec.c:3775-3777). When that stage had none
// (`a | true`), the marker outlived the pipeline and the next command in
// the same sublist (`a | true && cat < f`) read the shell's stdin before
// `f`; with stdin an open pipe that blocked forever.
// ════════════════════════════════════════════════════════════════════

#[test]
fn input_redirect_after_pipeline_in_and_list_ignores_shell_stdin() {
    use std::io::Write;
    let Some(bin) = zshrs_bin() else { return };
    let run = |script: &str| {
        let mut child = Command::new(&bin)
            .args(["-f", "-c", script])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn zshrs");
        child.stdin.take().unwrap().write_all(b"LEAK\n").unwrap();
        let out = child.wait_with_output().expect("wait zshrs");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert_eq!(run("true | true && /bin/cat < /dev/null; print end"), "end\n");
    assert_eq!(run("true | true && read -r v < /dev/null; print v=$v"), "v=\n");
    assert_eq!(run("true | true && /bin/cat <<< x"), "x\n");
    // The last stage's own input redirection still joins the pipe.
    assert_eq!(run("print o1 | /bin/cat <<< o2"), "o1\no2\n");
}

// ════════════════════════════════════════════════════════════════════
// A long list is split into segment chunks, but one compound command
// compiles into a single chunk, whose constant pool a u16 operand
// addresses: 65,536 entries. Generated completion functions
// (clap_complete; pixi's `_pixi` is one ~10k-line `case`) repeat the same
// option specs per subcommand and used to take one slot per occurrence,
// so sourcing one panicked fusevm and killed the shell at startup. Equal
// strings now share a slot; a command with more distinct strings than
// the pool holds is a reported error, not an abort.
// ════════════════════════════════════════════════════════════════════

/// `source FILE` holding `body`, then print `after $?`; the file travels
/// on disk because these scripts are far past an argv string's size.
fn source_generated(body: &str) -> (i32, String, String) {
    let file = tempfile::NamedTempFile::new().expect("script tempfile");
    std::fs::write(file.path(), body).expect("write script");
    run_zshrs(&format!("source {}; print after $?", file.path().display()))
}

/// `f() { case $1 in … esac }` with one `(aN) arm(N) ;;` per `n`, then a
/// `(*)` arm that prints `ran`.
fn case_function(n: usize, arm: impl Fn(usize) -> String) -> String {
    let arms: String = (0..n).map(|i| format!("(a{i}) {} ;;\n", arm(i))).collect();
    format!("f() {{\ncase $1 in\n{arms}(*) print ran ;;\nesac\n}}\n")
}

#[test]
fn case_repeating_its_literals_past_the_pool_size_compiles() {
    let f = case_function(20_000, |_| {
        ": '--manifest-path=[The path to pixi.toml]' '*::args:_default'".to_string()
    });
    let (ec, stdout, stderr) = source_generated(&format!("{f}f zz\n"));
    if zshrs_bin().is_none() {
        return;
    }
    assert_eq!((ec, stdout.as_str(), stderr.as_str()), (0, "ran\nafter 0\n", ""));
}

#[test]
fn case_with_more_distinct_strings_than_the_pool_is_an_error() {
    let f = case_function(70_000, |i| format!(": s{i}"));
    let body = format!("{f}print unreached\n");
    let (ec, stdout, stderr) = source_generated(&body);
    if zshrs_bin().is_none() {
        return;
    }
    assert!(
        stderr.contains("too many distinct strings to compile: the limit is 65536"),
        "stderr: {stderr}"
    );
    assert_eq!((ec, stdout.as_str()), (0, "after 126\n"));
}
