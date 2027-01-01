# Parity Tests

`cargo test --test '*parity*' --no-fail-fast` runs zshrs's hand-written parity
corpus: tests that spawn real `zsh` and `zshrs` processes and compare
whole-shell state. Read failures from a serial run (`--test-threads=1`):
the tests are load sensitive, and a parallel full-suite run reports failures
that pass when re-run alone.

Two pitfalls worth remembering. `cargo test`
spawns its shells with SIGQUIT already ignored, exactly like `nohup`, so
a `config_state_parity` failure was the single line
`[TRAPS] only in zsh  : trap -- '' QUIT`. They passed when run
individually from an interactive shell and failed as a suite.

`binary_parity`'s three daemon-RPC tests (`zcompdump_byte_identical_roundtrip`,
`zcompdump_synthesize_format`, `zstyle_canonical_roundtrip`) pass once
`cargo build -p zshrs-daemon` has run. Cargo does not hand
`CARGO_BIN_EXE_zshrs-daemon` to the root crate's integration tests, so the
fallback path expects the binary pre-built; without it they fail for a
harness reason, not a code gap. Build the daemon before reading this suite.

zshrs keeps zsh's lexer tokens (the bytes `0x84`–`0xA2`, `Src/zsh.h:159-224`)
as Private Use Area chars at `TOKEN_BASE` (U+E100) + the C byte, U+E184–U+E1A2
(`src/token_char.rs`; the base clears the Powerline glyphs U+E0A0–U+E0A2), so
real U+0084–U+00A2 text (NBSP, `¡`, `¢`, NEL, C1 controls) never reads as a token.
The older U+0084–U+00A1 encoding mangled those chars under `(q)`, `(V)` and
`(qqqq)`, and on the line-at-a-time stdin path.

## Relationship to the other measurements

This suite is zshrs's own parity corpus. Other measurements look at
compatibility from different angles; read them together (the Compatibility
measurement section of `README.md` carries the current figures):

- **Differential fuzz** (`bins/parity-fuzz.rs`) — generated cases against
  real zsh, per mode; `--matrix` runs every dialect against its reference shell.
- **zsh's own test suite** (`scripts/ztst_compsys.py --core`, oracle zsh 5.9.2
  from the `zsh-5.9.2` tag). Detail in `docs/parity_report.html`.
- **In-tree ztst corpus** (`tests/ztst_runner.rs`, no oracle).
- **Emulation matrix** (`tests/emulation_parity.rs`) — nine ways (`zsh`, `bash`,
  `ksh`, `sh`, `dash`, `mksh`, `ash`, plus the zsh-style `--sh --zsh` and
  `--ksh --zsh` legs, and `pdksh` when a reference is installed), each against
  its real reference shell, comparing stdout and exit status. Corpora: shared
  portable scripts, per-dialect hand-written corpora, generated operator grids,
  a cross-dialect data file (`tests/data/emulation_extra_cases.txt`) and a
  dialect data file tagged per way (`tests/data/emulation_dialect_cases.txt`),
  plus `tests/data/emulation_mined_cases.txt` in the same format: rows found by
  differential probing per way (POSIX builtins, redirections, quoting, here-docs,
  bash/ksh/mksh builtins, the options each `emulate` mode flips).
  Ways run in parallel, scripts run in an empty scratch directory with a 30 s
  limit, and the run prints a per-way table naming the reference binary and
  release. The newest installed reference is preferred (bash 5.3, ksh93u+m).

  The matrix pins no known open divergence at the moment; each earlier one was
  a separate per-shell rule and now has a case in the dialect data file:
  unquoted `$@` / `$*` with empty arguments under a non-default IFS, an alias
  defined on one line of a `-c` string and used on the next, a bare `()` and
  anonymous functions (syntax errors in the real shells; mksh reads `()` as a
  null command), sparse-array slicing `${a[@]:off}` in bash and ksh93 (by
  index), ksh93's `${v:-"q r"}` splitting inside double quotes, and bash's
  `{ ; }` syntax error.

- **fish drop-in** (`tests/fish_parity.rs`, `parity-fuzz --shell fish`) — fish has a
  grammar of its own, so `--fish` is not a way of the matrix. Script files
  (`tests/data/fish_parity/`) and one-liners (`tests/data/fish_one_liners.txt`) run
  through `fish --no-config` and `zshrs --fish -f`; the fuzzer generates fish
  programs. What still differs is listed in [`FISH.md`](FISH.md#known-differences).

The oracle-backed ztst figure is the largest measure of remaining debt; the
other suites sample narrower slices of the language.
