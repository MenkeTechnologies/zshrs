//! Two defects found under `--fish`, both in the zsh core and both measured here
//! against the reference zsh:
//!
//! * a typeset array assignment (`local -a c=("${a[@]}")`, `typeset -A h=(…)`) is
//!   handed to bin_typeset as one word with the elements separated by `\x1f`
//!   (fusevm_bridge BUILTIN_TYPESET_PAREN_PACK), so an element that itself held
//!   `\x1f` was split in two, and an assoc value holding `\x1fKEY` grew a stray key;
//! * `break $n`/`continue $n` with an unquoted `$n` that expands to nothing is the
//!   bare command (the empty word is removed), not a count of 0.

use std::path::PathBuf;
use std::process::Command;

fn zshrs_bin() -> PathBuf {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_zshrs") {
        return PathBuf::from(p);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("debug").join("zshrs")
}

fn zsh_available() -> bool {
    Command::new(crate::oracle::zsh_path()).arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
}

/// stdout, stderr (with the script name prefix dropped) and the exit status.
fn run(bin: &str, args: &[&str], script: &str) -> (String, String, i32) {
    let o = Command::new(bin).args(args).arg(script).env_remove("ZSHRS_CACHE").output().expect("shell");
    let err = String::from_utf8_lossy(&o.stderr).lines().map(|l| l.split_once(':').map_or(l, |(_, r)| r).to_string()).collect::<Vec<_>>().join("\n");
    (String::from_utf8_lossy(&o.stdout).into_owned(), err, o.status.code().unwrap_or(-1))
}

fn assert_parity(script: &str) {
    if !zsh_available() {
        return;
    }
    let want = run(crate::oracle::zsh_path(), &["-fc"], script);
    let got = run(zshrs_bin().to_str().unwrap(), &["--zsh", "-f", "-c"], script);
    assert_eq!(got, want, "divergence on script:\n{script}");
}

#[test]
fn an_element_holding_the_pack_separator_stays_one_element() {
    assert_parity(r#"a=($'x\x1fy' z); f(){ local -a c=("${a[@]}"); typeset -a d=("${a[@]}"); print -r -- ${#c} ${#d} ${(qqqq)c}; }; f"#);
    assert_parity(r#"f(){ local -a q=($'p\x1eq' "" r $'s\x1f'); print -r -- ${#q} ${(qqqq)q}; }; f"#);
    assert_parity(r#"f(){ typeset -A h=(a $'1\x1fstatus' $'k\x1e2' x); print -r -- ${#h} ${(qqqq)h[a]} ${h[status]-none} ${h[$'k\x1e2']}; }; f"#);
}

#[test]
fn an_empty_unquoted_loop_count_is_no_count() {
    assert_parity(r#"e=; for i in 1 2; do print $i; continue $e; print no; done; print rc=$?"#);
    assert_parity(r#"e=; for i in 1 2; do for j in a b; do print $i$j; break $e; done; done"#);
    // a quoted empty count is still a count of 0
    assert_parity(r#"for i in 1 2; do continue ""; done; print rc=$?"#);
}
