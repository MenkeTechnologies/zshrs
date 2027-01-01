<p align="center">
  <img src="https://raw.githubusercontent.com/MenkeTechnologies/zshrs/main/docs/logo.svg" alt="zshrs" width="600">
</p>


[![CI](https://github.com/MenkeTechnologies/zshrs/actions/workflows/ci.yml/badge.svg)](https://github.com/MenkeTechnologies/zshrs/actions/workflows/ci.yml)
[![Crates.io](https://img.shields.io/crates/v/zshrs.svg)](https://crates.io/crates/zshrs)
[![Downloads](https://img.shields.io/crates/d/zshrs.svg)](https://crates.io/crates/zshrs)
[![Docs.rs](https://docs.rs/zshrs/badge.svg)](https://docs.rs/zshrs)
 [![Docs](https://img.shields.io/badge/docs-online-blue.svg)](https://menketechnologies.github.io/zshrs/)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

### `[THE FIRST JIT-COMPILED UNIX SHELL]`

> *"No fork, no problems."*

The first Unix shell to JIT-compile to native machine code. Bytecode alone is no longer a first: Nushell's IR compiler and evaluator landed in 0.96.0 and became its default evaluator in 0.98.0 — but that IR is interpreted, compiled per parse, and discarded at process exit. zshrs compiles every command (interactive, script, function, sourced file) to fusevm bytecode with fused superinstructions, hands hot blocks to a tiered Cranelift JIT that emits x86-64/aarch64 machine code, and persists the bytecode across processes in rkyv images. No shell before it ran shell source as native code. A drop-in zsh replacement written in Rust, across a 4-crate workspace (`zshrs` runtime + `zshrs-daemon` + `znative`, the published plugin-ABI SDK, + `zshrs-runtime`, a minimal crate whose only job is to emit `libzsh.a` for AOT linking without making `cargo install zshrs` build it; `compsys` was folded into the runtime), with the runtime split into a **strict 1:1 port directory** (`src/ported/` — every fn maps to a real `Src/<x>.c` zsh function, enforced by `tests/port_purity.rs`), **a non-port extensions directory** (`src/extensions/` — features zsh C does not have: AOT, daemon coordination, plugin/script/autoload caches, native fish-ported ZLE engines (syntax highlight, autosuggest, history search, autopair — ON by default in any shell that reads rc files, refused when `RCS` is unset so bare `zshrs -f` stays byte-identical to `zsh -f`; per-feature `false` in `[zle]` of `~/.zshrs/zshrs.toml` opts out), persistent worker pools, ZWC byte-code helpers), and a feature-gated recorder (`src/recorder/`). **ZLE widgets registered** in `IWIDGET_NAMES` (history navigation, vi find/repeat/marks, undo/redo, isearch, yank-pop, shell-aware word motion, region/visual mode, text objects, completion menu, $zle_highlight parsing), persistent worker pool, AOP intercept, **rkyv**-backed bytecode images (mmap hot path; the only persisted shell bytecode cache — zsh's `.zwc` is wordcode for zsh's own interpreter, Nushell's IR never leaves the process), **read-only SQLite mirrors** beside them for `dbview` / SQL inspection only (no cache semantics), and full zsh compatibility. Also **the first shell to expose its native-plugin interface as a stable, versioned, independently-published ABI** — third parties `cargo add znative`, ship a `cdylib`, and load it at runtime via `zmodload -R` (version-gated, mismatches refused). bash `enable -f` and zsh `zmodload` load native code too, but only compiled against the shell's private internal headers, welded to one build with no stable ABI; see [`docs/PLUGINS.md`](docs/PLUGINS.md). Also **the first shell in the Bourne lineage to ship a language server and a debug adapter in its own binary** — `zshrs --lsp` and `zshrs --dap`; Nushell (`nu --lsp`) and Elvish (`elvish -lsp`) got there first outside that lineage, but bash, zsh, ksh, dash and fish have neither, and their editor tooling (`bash-language-server`, `fish-lsp`, `vscode-bash-debug`) lives in separate Node/TypeScript projects that re-derive a parser the shell already has; zshrs's server answers from the shell's own lexer, parser and live compsys completers. And through its companion build [`zshrs-native`](https://github.com/MenkeTechnologies/zshrs-native), **the first shell with a version control system compiled into it** — `git` served natively as a builtin in the shell's own process, no fork, no exec, no PATH lookup. Since the Bourne shell in 1970 every Unix shell has run git as a foreign binary; BusyBox has no git applet, Nushell's `gstat` plugin is status-only and runs as a separate child process, and `git-shell` execs real git. The same build is also **the first shell with an fzf-compatible finder compiled in** — `arb --fzf` honors `FZF_DEFAULT_OPTS`, `FZF_DEFAULT_OPTS_FILE` and fzf's flag surface in-process, where zsh's key bindings, fzf-tab, fzf.fish and PSFzf all spawn the fzf binary. Elvish is the nearest miss: its histlist and location modes are real in-process fuzzy filtering, but they are shell-internal UI, not a finder that can filter a pipeline.

### [`Read the Docs`](https://menketechnologies.github.io/zshrs/index.html) &middot; [`Reference`](https://menketechnologies.github.io/zshrs/reference.html) · [`Coverage Report`](https://menketechnologies.github.io/zshrs/report.html) · [`strykelang`](https://github.com/MenkeTechnologies/strykelang) · [`fusevm`](https://github.com/MenkeTechnologies/fusevm) · [`compsys`](src/compsys/)

---

## Table of Contents

- [\[0x00\] Overview](#0x00-overview)
- [\[0x01\] Install](#0x01-install)
- [\[0x02\] No-Fork Architecture](#0x02-no-fork-architecture)
- [\[0x03\] Bytecode Compilation](#0x03-bytecode-compilation)
- [\[0x04\] Concurrent Primitives](#0x04-concurrent-primitives)
- [\[0x05\] AOP Intercept](#0x05-aop-intercept)
- [\[0x06\] Worker Thread Pool](#0x06-worker-thread-pool)
- [\[0x07\] RKYV cache layout](#0x07-rkyv-cache-layout)
- [\[0x08\] Exclusive Builtins](#0x08-exclusive-builtins)
- [\[0x09\] Shell Language Features](#0x09-shell-language-features)
- [\[0x0A\] Compatibility](#0x0a-compatibility)
- [\[0x0B\] Architecture](#0x0b-architecture)
- [\[0x0C\] Editor Integration](#0x0c-editor-integration)
- [\[0x0D\] Native Rust Plugins](#0x0d-native-rust-plugins)
- [\[0x0E\] Embedding](#0x0e-embedding)
- [\[0xFF\] License](#0xff-license)

---

## [0x00] OVERVIEW

zshrs replaces `fork + exec` with a persistent worker thread pool, compiles every command to [fusevm](https://github.com/MenkeTechnologies/fusevm) bytecodes, and **persists compiled chunks only in rkyv** under `~/.zshrs/` (`index.rkyv`, `autoloads.rkyv`, `scripts.rkyv`, `deparse.rkyv`, and the shards in `~/.zshrs/images/`; single-directory rule — every zshrs file lives under `$ZSHRS_HOME` / `~/.zshrs/`; see [`docs/DAEMON.md`](docs/DAEMON.md)). Beside that tree, **`catalog.db` and related SQL views are read-only mirrors** for inspection (`dbview`, ad-hoc SQL): daemon-hydrated, **never authoritative for cache hit/miss or execution**. They are not a second shell cache. **`history.db`** holds history only — it is unrelated to bytecode caching. The result: shell startup, command dispatch, globbing, completion, and autoloading are all faster by orders of magnitude.

```text
                 [ THE MENKE-TECH REVOLUTIONARY FLYWHEEL ]

                 ┌──────────────────────────────────────┐
                 │       UNIFIED METAMORPHIC FRONT      │
                 │  zshrs  •  8 Bourne Family Dialects  │
                 └──────────────────────────────────────┘
                                    │
                                    ▼
                 ┌──────────────────────────────────────┐
                 │         FUSEVM EXECUTION CORE        │
                 │  Tiered Cranelift JIT / AOT Compiler │
                 └──────────────────────────────────────┘
                                    │
                                    ▼
                 ┌──────────────────────────────────────┐
                 │        SECURE HARDWARE PORTAL        │
                 │ Pure Rust Safety • Zero Memory CVEs  │
                 └──────────────────────────────────────┘
```

The **8 Bourne-family dialects** are the emulation drop-ins `--zsh`, `--bash`, `--ksh`, `--mksh`, `--pdksh`, `--sh`/`--posix`, `--dash`, and `--ash` (the C-shell `--csh` mode is separate: csh syntax is translated to zsh text by `src/extensions/csh/` and run by the same engine, and is checked against tcsh by `tests/csh_parity.rs` and `parity-fuzz --shell csh`; the fish mode `--fish` works the same way, see [the fish drop-in](#the-fish-drop-in)). All eight compile through the same fusevm core, and each is verified against its **real reference shell** by the parity matrix in [`tests/emulation_parity.rs`](tests/emulation_parity.rs). The matrix compares stdout and exit status of `zshrs --X` with the real shell X over shared and per-dialect script corpora, plus two zsh-STYLE legs (`--sh --zsh`, `--ksh --zsh`) checked against real `zsh` running `emulate sh` / `emulate ksh` (the nine ways: zsh, bash, ksh, sh, dash, the two zsh-STYLE legs, mksh and ash, plus pdksh wherever a reference is installed). Each way runs the shared corpora plus its own: hand-written per-dialect corpora; generated operator grids (pattern removal, `-`/`:-`/`+`/`:+`/`=`/`:=` against unset, empty and set variables, arithmetic operators, `case` patterns, `test` operators, IFS splitting, `printf` conversions, positionals and exit statuses); a data file of cross-dialect scripts (`"$@"`/`"$*"` under several IFS values, nested expansions, `break N`, function scope, redirections and here-documents, the `set -e` matrix, traps, `read`, globbing, command substitution, `getopts`, quoting, `cd`/`umask`); and a data file of dialect scripts (arrays, string operators, `[[ ]]`, `(( ))`, brace expansion, here-strings, process substitution, `typeset`) tagged with the ways each was measured identical on — a script a shell does not have is left out of that shell's list, never edited. Every script runs in an empty scratch directory, so stray redirections cannot read or leave files. The ways run in parallel, each script has a 30 s wall-clock limit (a hung shell is a divergence, not a stuck job), and the run prints a per-way table of case counts, mismatches and the exact reference binary and release it measured against. Ways whose reference is absent are skipped (`ZSHRS_REQUIRE_REF_SHELLS` makes a missing required one fatal), and the `sh` way is skipped where `/bin/sh` is dash, since the `dash` way already covers it. Reference selection matters: it prefers the newest installed shell (Homebrew bash 5.3 and ksh93u+m ahead of macOS's bash 3.2 and ksh93u+ 2012), because zshrs advertises those versions; Linux CI builds the same bash 5.3.20 and ksh93u+m 1.0.10 from source ([`scripts/build_ref_shells.sh`](scripts/build_ref_shells.sh)), since distro packages lag them. Dialect differences it pins include: `$OPTARG`, `$UID`/`$EUID`, `$OSTYPE`/`$MACHTYPE`, `$COLUMNS`/`$LINES` and `$!` being unset where the real shell leaves them unset; `$10` meaning `${1}0` under sh/ksh; `break` outside a loop being a no-op; `"${@-w}"` with no positional parameters; `set -o` names dash does not have; octal and `\x` escapes in dash `echo`/`printf`; bash/dash/ash rejecting `printf '%n$'`; bash's `export -n`, `cd` operand errors and `exit abc` (status 2); per-shell usage-error statuses (`kill`, `ulimit`, `fg`, `umask`, `cd`); mksh's missing `**` and `{1..3}`; ksh93's missing `local`. zsh mode is additionally cross-checked against real `zsh` by a **differential fuzz harness** ([`bins/parity-fuzz.rs`](bins/parity-fuzz.rs)) that runs thousands of grammar-driven, seed-replayable snippets through both shells and flags any stdout/exit divergence.

---

## [0x01] INSTALL

```sh
# Via Homebrew tap (auto-bumped by each release)
brew tap MenkeTechnologies/menketech
brew install zshrs        # core: zshrs + zd
# OR
brew install zshrs-all    # umbrella: zshrs + zd + zshrs-recorder + zshrs-daemon

# From crates.io
cargo install zshrs
# `zsh` on crates.io is the same source under a second name, published at the
# same version by the same release. `zshrs` is the canonical one.

# From source — lean build, pure shell, no stryke dependency
git clone https://github.com/MenkeTechnologies/zshrs
cd zshrs && cargo build --release
# binary: target/release/zshrs

# Max-perf build (fat LTO, one codegen unit) — what the tagged release
# artifacts and Homebrew bottles are built with. Needs ~8 GB free RAM.
cargo build --profile dist
# binary: target/dist/zshrs

# Set as login shell
sudo sh -c 'echo "$(which zshrs)" >> /etc/shells'
chsh -s "$(which zshrs)"
```

---

## [0x02] NO-FORK ARCHITECTURE

Every operation that zsh forks for runs in-process. **Zero forks for builtins.**

| Operation | zsh | zshrs |
|-----------|-----|-------|
| `$(cmd)` | fork + pipe | In-process stdout capture via `dup2` |
| `<(cmd)` / `>(cmd)` | fork + FIFO | Worker pool thread + FIFO |
| `cat file` | fork + exec /bin/cat | **Builtin** — zero fork |
| `head`/`tail`/`wc` | fork + exec | **Builtin** — zero fork |
| `sort`/`find`/`uniq` | fork + exec | **Builtin** — zero fork |
| `date`/`hostname`/`uname` | fork + exec | **Builtin** — direct syscall |
| `sleep`/`mktemp`/`touch` | fork + exec | **Builtin** — zero fork |
| `xattr` operations | fork + exec xattr | **Direct syscall** — zero fork |
| `pmap`/`pgrep`/`peach` | fork N times to `sh -c` | **Worker pool** — a fresh `zshrs` per item (per chunk for the chunked forms), never `sh -c` |
| `git` (via [`zshrs-native`](https://github.com/MenkeTechnologies/zshrs-native)) | fork + exec /usr/bin/git | **Builtin** — zvcs linked in, zero fork |
| `fzf` (via [`zshrs-native`](https://github.com/MenkeTechnologies/zshrs-native)) | fork + exec the fzf binary | **Builtin** — arb's finder linked in, zero fork |
| `**/*.rs` | Single-threaded `opendir` | Parallel per-subdir descent on the rayon pool (`[glob] recursive_parallel`, default on) |
| `*(.x)` qualifiers | N serial `stat` calls | One parallel metadata prefetch |
| `rehash` | Serial `readdir` per PATH dir | Parallel scan across pool |
| `compinit` | Synchronous fpath scan | Background fpath scan on the worker pool |
| History write | Synchronous `fsync` | Fire-and-forget to pool |
| Autoload | Read file + parse every time | Bytecode mmap + zero-copy load from **rkyv** |
| Plugin source | Parse + execute every startup | Delta replay from **rkyv** image |

### Coreutils Builtins (Anti-Fork)

48 coreutils commands run in-process with zero fork overhead — the entries of `EXT_BUILTIN_NAMES` (`src/extensions/ext_builtins.rs`) that GNU coreutils also installs:

```
base64  basename  cat  cksum  comm  cut  date  dircolors  dirname  env
expand  expr  factor  fold  groups  head  id  link  logname  mkfifo
mktemp  nice  nl  nproc  paste  printenv  realpath  seq  sha256sum  shuf
sleep  sort  sum  tac  tail  tee  touch  tr  tsort  tty  uname  unexpand
uniq  unlink  users  wc  whoami  yes
```

Also in-process, outside that set: `arch`, `find`, `hostname`, `rev`, `tput`.

**Speedup: 2000-5000x** per invocation (2-5ms fork overhead → 0.001ms builtin call).

---

## [0x03] BYTECODE COMPILATION

Every command compiles to [fusevm](https://github.com/MenkeTechnologies/fusevm) bytecodes via a faithful port of zsh's lexer + parser:

```
Interactive command  ──► lex::zshlex ──► parse::parse ──► ZshCompiler ──► fusevm::Op ──► VM::run()
                         (port of    (port of      (original)
                          Src/lex.c)  Src/parse.c)
Script file (first)  ──► lex::zshlex ──► parse::parse ──► ZshCompiler ──► VM::run() ──► persist rkyv shard
Script file (cached) ──► index.rkyv + mmap shard ──► deserialize Chunk ──► VM::run()
                         (no lex, no parse, no compile)
Autoload function    ──► autoloads.rkyv ──► deserialize Chunk ──► VM::run()
                         (first call in a process compiles the definition
                          file and writes the chunk through; later processes
                          skip lex+parse+compile entirely. Each entry is
                          stamped with the resolved fpath directory and a
                          SHA-256 of the exact definition text, so an
                          edited function recompiles.)
```

Measured on `_git` (424 KB of shell, the largest completer in common use):
first `git <tab>` in a process **1.06 s → 0.56 s** once the chunk is
cached, and decoding that cached 4.6 MB chunk costs **229 µs** against
**318 ms** to parse + compile the file. The cache is bypassed for
`ksh_autoload`-style bodies and for `autoload` without `-U`, where the
compiled program is not a function of the file's bytes alone.

The write-through fills one entry per function actually called. To
compile the whole corpus up front — so the FIRST `ls -<TAB>` of a fresh
install is already an O(1) shard probe:

```zsh
zshrs --prewarm-autoloads            # every dir on $fpath
zshrs --prewarm-autoloads DIR ...    # just these
zd prewarm [DIR ...]                 # same, via the daemon
prewarm-autoloads [DIR ...]          # same, as a builtin inside a shell (default: its $fpath)
```

The local daemon's lifecycle is controlled from `zd`, with no daemon running required:

```zsh
zd daemon status      # JSON; exit 1 when not running
zd daemon start       # spawn zshrs-daemon detached, wait for the socket; idempotent
zd daemon stop        # returns once the socket is gone; idempotent
zd daemon restart     # stop, then start (new pid)
```

These act on `$ZSHRS_HOME` over the local Unix socket (`--url` does not redirect
them). `start` finds the binary via `$ZSHRS_DAEMON_BIN`, then beside the running
executable, then `$PATH`.

`zshrs-recorder` runs the pass at the end of every recording (skip it
with `--no-prewarm`), which is where it belongs: the parser walks
process-global lexer state, so this must never run beside a live ZLE.
Entries already current are skipped by a SHA-256 of their text, so a re-run
after installing one plugin reads and hashes each completer but compiles
only the new ones. Budget roughly
**6× the source size** — a 13k-completer directory compiles to 165 MB in
35 s (debug build).

Enabling the JIT is not the same as being compiled by it. `zshrs --tiers script.zsh` runs the script and then asks fusevm's own predicates — `is_block_eligible`, `block_jit_is_compiled`, `trace_is_compiled`, `find_jit_region` — which tier took each chunk, reporting the script body and every function body it dispatched. Chunks that reach neither tier list the op kinds responsible, so the output is a diagnosis (what to make native next) rather than a verdict.

The lexer and parser are direct ports from zsh's C source (`Src/lex.c`, `Src/parse.c`); only the bytecode compiler is original Rust. The 4-tier `ZshProgram → ZshList → ZshSublist → ZshPipe → ZshCommand` AST is preserved verbatim from zsh, ensuring per-construct behavior parity. The bytecode compiler targets the same `Op` enum that [strykelang](https://github.com/MenkeTechnologies/strykelang) uses. Both frontends share fused superinstructions, extension dispatch, and the Cranelift JIT path.

### Execution Pipeline

```
┌─────────────────────────────────────────────────────────────────────────┐
│  Script file                                                            │
│       │                                                                 │
│       ▼                                                                 │
│  ┌─────────────────────────────────────────────────────────────────┐   │
│  │ rkyv bytecode cache (images/*.rkyv + index.rkyv)                 │   │
│  │   lookup(path, mtime) → mmap'd fusevm::Chunk                     │   │
│  └─────────────────────────────────────────────────────────────────┘   │
│       │                                                                 │
│       ├─── HIT (100x faster) ────────────────────────┐                 │
│       │                                               │                 │
│       ▼ MISS                                          ▼                 │
│  lex+parse → ZshCompiler ────────► fusevm::Chunk            │
│                         │                             │                 │
│                         ▼                             │                 │
│                  persist_shard()                      │                 │
│                                                       │                 │
│       ┌───────────────────────────────────────────────┘                │
│       ▼                                                                 │
│  ┌─────────────────────────────────────────────────────────────────┐   │
│  │                    fusevm::VM::run()                            │   │
│  │                                                                 │   │
│  │  ┌───────────────────────────────────────────────────────────┐ │   │
│  │  │ JIT eligibility check                                     │ │   │
│  │  └───────────────────────────────────────────────────────────┘ │   │
│  │       │                                                         │   │
│  │       ├─── Block JIT (loops, branches) ──► Cranelift ──► x86-64│   │
│  │       │                                                         │   │
│  │       ├─── Linear JIT (straight-line) ──► Cranelift ──► x86-64 │   │
│  │       │                                                         │   │
│  │       ▼ Fallback                                                │   │
│  │  ┌───────────────────────────────────────────────────────────┐ │   │
│  │  │ Interpreter: jump table dispatch + fused superinstructions│ │   │
│  │  └───────────────────────────────────────────────────────────┘ │   │
│  └─────────────────────────────────────────────────────────────────┘   │
└─────────────────────────────────────────────────────────────────────────┘
```

| Tier | What | When |
|------|------|------|
| **rkyv image hit** | Skip lex/parse/compile | Warm script runs |
| **Block JIT** | Native x86-64 via Cranelift | Loops, conditionals |
| **Linear JIT** | Native x86-64 via Cranelift | Straight-line arithmetic |
| **Interpreter** | Jump table + superinstructions | Builtins, I/O, strings |

**Benchmark: 100x warm start speedup**

```
Cold (cache miss):  717ms  — lex + parse + compile + cache write + execute
Warm (cache hit):     7ms  — deserialize + execute
```

**Cross-shell benchmarks (zshrs vs zsh vs fish vs nushell, bash when present):**

```sh
bench/run.sh                       # all workloads
bench/run.sh --workload loop       # one workload
ZSHRS_BIN=/path/to/zshrs bench/run.sh
```

Release binary only (`target/release/zshrs`); the script refuses to run without it. Workloads (startup, arithmetic loop, function calls, string append, command substitution, external spawn, pipeline, glob) are written once per dialect (POSIX, fish, nushell) so each shell runs its native idiom for the same work. User config is skipped (`-f`, `--no-config`, `--no-config-file`). Output is a hyperfine Markdown table per workload in `bench/results.md`.

Mean wall time in milliseconds, lower is better. Release build of zshrs 0.13.27; hyperfine --warmup 3 --runs 15; Darwin 25.6.0 arm64; generated 2026-10-10 13:42:51 UTC. Source: `bench/results.md`.

| Workload | zshrs | zsh | fish | nu | bash | ksh | mksh | dash |
|:---|---:|---:|---:|---:|---:|---:|---:|---:|
| Startup (no-op) | 7.4 | 4.6 | 5.9 | 11.0 | 6.5 | 5.5 | 2.3 | 2.3 |
| Arithmetic loop (100000 iterations) | 178.4 | 122.3 | 1626.5 | 48.0 | 150.8 | 47.5 | 104.0 | 150.4 |
| Function calls (20000) | 124.8 | 107.6 | 353.8 | 26.8 | 59.2 | 16.9 | 31.0 | 51.3 |
| String append (5000) | 23.8 | 52.4 | 200.4 | 25.6 | 71.4 | 11.3 | 87.4 | 16.6 |
| Command substitution (500) | 90.3 | 268.9 | 18.9 | 707.2 | 281.6 | 5.3 | 209.9 | 229.1 |
| External command spawn (200 x /usr/bin/true) | 226.1 | 315.4 | 214.8 | 276.9 | 329.2 | 215.5 | 297.0 | 295.3 |
| Pipeline (seq 200000 \| sort -n \| uniq \| wc -l) | 57.1 | 54.7 | 54.5 | 58.9 | 54.4 | 57.8 | 54.2 | 53.0 |
| Glob (src/*/*.rs) | 7.0 | 3.9 | 3.5 | 7.7 | 4.5 | 3.9 | 1.9 | 2.0 |

**Recursive glob: zsh vs zshrs parallel vs zshrs serial:**

```sh
bench/rglob.sh                     # writes bench/results_rglob.md
bench/rglob.sh --warmup 5 --runs 30
```

`bench/rglob.sh` generates a directory tree, checks that each zshrs variant prints exactly the same sorted output as zsh, then times `print -rl -- <pattern>` under hyperfine. Only zsh and zshrs are compared: `**/` is zsh syntax and the other shells either lack it or give it different semantics. The serial row is zshrs with `[glob] recursive_parallel = false`, so the gap between the two zshrs rows is the parallel descent alone.

Mean wall time in milliseconds, lower is better. Release build of zshrs 0.13.34; zsh 5.9.2; 30000 files in 1100 directories; 18 logical cores; hyperfine --warmup 3 --runs 15; Darwin 25.6.0 arm64; generated 2026-10-13 21:24:48 UTC. Source: `bench/results_rglob.md`.

| Pattern | zsh | zshrs (parallel) | zshrs (serial) |
|:---|---:|---:|---:|
| `**/*` | 131.3 | 104.7 | 151.0 |
| `**/*.rs` | 89.1 | 58.4 | 99.6 |
| `**/*(.)` | 145.4 | 122.9 | 160.9 |

Parallel descent is 1.2x to 1.5x faster than zsh on this tree. Serial zshrs is slower than zsh on every pattern here, so the win comes from the fan-out, not from the single-threaded walk.

---

## [0x04] CONCURRENT PRIMITIVES

Full parallelism in the lean binary. No stryke dependency needed.

```zsh
# Async/await
id=$(async 'sleep 5; curl https://api.example.com')
result=$(await $id)

# Parallel map — ordered output
pmap 'gzip {}' *.log

# Parallel filter
pgrep 'grep -q TODO {}' **/*.rs

# Parallel for-each — unordered, fire as completed
peach 'convert {} {}.png' *.svg

# Barrier — run all, wait for all
barrier 'npm test' ::: 'cargo test' ::: 'pytest'

# Ported from stryke
puniq a b a c                          # distinct, first-occurrence order (or stdin lines)
psort -nr 10 9 100                     # parallel stable sort: -n numeric, -r reverse
pfirst 'test -x {}/zsh' /usr/bin /opt/homebrew/bin   # lowest-position item that passes
pany 'grep -q TODO {}' *.rs            # status 0 if any item passes, rest skipped
pmap_chunked 50 'gzip {}' *.log        # pmap, one shell process per 50 items
par_lines 'echo got {}' access.log     # mmap FILE, one command per line, file order
par_walk 'test -f {} && wc -l {}' src  # one command per file/dir under PATH, walk order
```

`puniq`, `psort`, `pfirst`, `pany`, `pmap_chunked`, `par_lines` and `par_walk` port strykelang's `par_list`, `par_lines` and `par_walk` algorithms (`src/extensions/par_ops.rs`). `pfirst` returns the lowest position that passes, not the first to finish. `pmap_chunked`, `par_lines` and `par_walk` hand items to a shell process over fd 3 (NUL-separated), so the command's own stdin is `/dev/null`. All of them run on a per-process rayon pool, so they also work inside `$(...)` and pipeline stages.

`pmap` / `pgrep` / `peach` substitute the `{}` placeholder with `${=__ZSHRS_P_ARG__}` (matching zsh `SH_WORD_SPLIT` on literal substitution) and run the template in a fresh `zshrs --zsh -c` process per item, the item passed in that environment variable. Items are scheduled on a per-process rayon pool (`fork_safe_pool`), so the builtins also work inside `$(…)` and pipeline stages; `pmap` and `pgrep` collect results in input order, `peach` streams them as they finish. `pmap_chunked`, `par_lines` and `par_walk` run a whole chunk of items in ONE process instead, reading them NUL-separated from fd 3.

---

## [0x05] AOP INTERCEPT

First shell with aspect-oriented programming:

```zsh
# Before — log every git command
intercept before git { echo "[$(date)] git $INTERCEPT_ARGS" >> ~/git.log }

# After — timing
intercept after '_*' { echo "$INTERCEPT_NAME took ${INTERCEPT_MS}ms" }

# Around — memoize
intercept around expensive_func {
    local cache=/tmp/cache_${INTERCEPT_ARGS// /_}
    if [[ -f $cache ]]; then cat $cache
    else intercept_proceed | tee $cache; fi
}
```

The `{ … }` body is a zshrs syntax extension — zsh cannot parse a bare `}`
as an argument. The lexer captures the span between the braces as raw
source, so the body keeps its own redirections, pipelines and
here-documents, and nothing in it is expanded until the advice fires.
`zshrs --zsh` turns the extension off and rejects the form exactly as
`/bin/zsh` does; `intercept before git 'code'` works in every mode.

Bound while advice runs: `$INTERCEPT_NAME`, `$INTERCEPT_ARGS`,
`$INTERCEPT_CMD`, plus `$INTERCEPT_MS`, `$INTERCEPT_US` and
`$INTERCEPT_STATUS` for `after`.

Advice fires for any command word: an external, a shell function, a builtin (`echo`, `cd`, `typeset`, …), a native command the host binary registers (such as an in-process `git`) or an alias. An alias is advised under its own name, with `$INTERCEPT_ARGS` holding the arguments typed after it (not the alias body); `intercept_proceed` and `after` advice run the expanded command. An alias named like its expansion (`alias ls='ls -G'`) is advised once, as the expanded command. `command NAME` and `builtin NAME` bypass advice, the same way they bypass functions; `break` and `continue` compile to jumps and are not advised. The `$INTERCEPT_*` parameters are unset again once the command has been dispatched. Intercepts are not consulted while advice itself runs, so advice may call the command it advises without recursing; the original command that `intercept_proceed` runs is an ordinary command again.

---

## [0x06] WORKER THREAD POOL

Persistent pool of [2-18] threads. Configurable:

```toml
# ~/.zshrs/zshrs.toml  (single-directory rule; configurable via $ZSHRS_HOME)
[worker_pool]
size = 8

[completion]
ast_cache = true

[history]
async_writes = true

[glob]
parallel_threshold = 32
recursive_parallel = true

[zle]                      # fish-ported editor engines, all default on
autosuggest = true
syntax_highlight = true
history_search = true
autopair = true

[provenance]               # value-lineage engine; default true, and inert
enabled = true             # until `provenance -m NAME` arms it
track_all = false          # true = arm every parameter and every shell
                           # function with no `-m` at all
```

---

## [0x07] RKYV CACHE LAYOUT

Compiled bytecode and plugin/autoload payloads live in **rkyv** under `~/.zshrs/` (`$ZSHRS_HOME`); shards go in `~/.zshrs/images/`:

| Path | Purpose |
|------|---------|
| **`index.rkyv`** | Top-level index: fq_name → shard id, generation, byte offset |
| **`images/{hash8}-*.rkyv`** | Mmap-ready shards (system, completions, plugins, scripts, `.zshrc`, …) |
| **`autoloads.rkyv`** | One compiled definition program per autoloaded function, keyed by name and stamped with the resolved fpath directory, a SHA-256 of the exact definition text, and the identity of the `zshrs` binary that compiled it. Each entry also records what the `$fpath` search found (the body it read and the state of the files it could have read there), so a later load is served by name with no `$fpath` search while the directory is still on `fpath` and those files are unchanged. The archive is validated in full once per file; `autoloads.rkyv.validated` records the identity that passed (inode, size, mtime, ctime and the validating binary), and a shell that finds it unchanged maps the shard without the walk |
| **`scripts.rkyv`** | A script run: one compiled chunk. A sourced file: the chunk of each event its loop executed, replayed without lexing. Keyed by path + mtime + build + the alias/option state the first run started from; a file that changes aliases or options itself is not stored |
| **`deparse.rkyv`** | Deparsed function bodies (the text `$functions` prints), keyed by a SHA-256 of the name, the body text and the option state the body is re-lexed under, and stamped with the identity of the `zshrs` binary that wrote them |

**SQLite (read-only mirrors)** — same directory, different job: daemon-maintained copies you can query with SQL or `dbview`. They are **not** the bytecode cache and are **not** read when deciding cache hit/miss or when running compiled code.

| Store | Purpose |
|-------|---------|
| **`catalog.db`** | Joinable mirror of catalog metadata (human / tooling reads only) |
| **`history.db`** | Command history persistence (orthogonal to bytecode caching — not a cache layer for compiled chunks) |
| **`zshrs_history.db`** | The interactive shell's own history index (FTS5 trigram search, frequency, per-command duration and exit status), next to the flat `zshrs_history` text mirror. WAL journal with `synchronous=NORMAL` and a 2 s busy timeout; every shell writes through a background writer thread, so accepting a command or drawing the prompt never waits on the file even when many panes run commands at once. Exit drains the queue (bounded at 3 s) |
| **Mirror / FTS views** | Optional SQL-side views of names and paths for `dbview` — read-only; see [`docs/DAEMON.md`](docs/DAEMON.md) |

Browse mirrors without SQL:

```zsh
dbview                        # list tables + row counts
dbview autoloads _git         # single function: source, body, bytecode status
dbview comps git              # search completions
dbview history docker         # search history
dbview scripts                 # compiled sourced scripts (scripts.rkyv); optional path substring; CACHED is the last run, hit or store
```

---

## [0x08] EXCLUSIVE BUILTINS

### Parallel Primitives (worker pool)

| Builtin | Description |
|---------|-------------|
| `async` / `await` | Ship work to pool, collect result |
| `pmap` | Parallel map with ordered output — worker pool, fresh `zshrs` per item |
| `pgrep` | Parallel filter — worker pool, fresh `zshrs` per item |
| `peach` | Parallel for-each, unordered — worker pool, fresh `zshrs` per item |
| `barrier` | Run all commands in parallel, wait for all |
| `puniq` / `psort` | Parallel distinct / stable sort of operands or stdin lines |
| `pfirst` / `pany` | Lowest-position / any item for which the command succeeds |
| `pmap_chunked` | `pmap` with one shell process per chunk of N items |
| `par_lines` / `par_walk` | One command per line of a file / per path of a tree, parallel, ordered output |

### AOP / Debugging

| Builtin | Description |
|---------|-------------|
| `intercept` | AOP before/after/around advice on any command |
| `intercept_proceed` | Call original from around advice |
| `doctor [--json]` | Full diagnostic: pool metrics, cache stats, bytecode coverage; `--json` prints the `zshrs --doctor --json` report (no startup benchmark) |
| `dbview` | Read-only browse of SQLite **mirrors**; `dbview scripts` lists the compiled-script rkyv shard entries |
| `profile` | In-process command profiling with nanosecond accuracy |
| `provenance` | Value lineage — where a parameter's bytes came from and every bytecode op that touched them, each stamped with file, line and wall clock; shell functions carry the same chain ([`docs/PROVENANCE.md`](docs/PROVENANCE.md)) |
| `zbanner` | ZSHRS logo, a box with the version and builtin totals, and a live line: daemon socket status plus this shell's function, alias, parameter and job counts. `zshrs --banner` prints it from outside a shell, daemon status only |

`ZSHRS_STARTUP_TRACE=1` turns on the startup phase timer: every startup phase
prints `[startup <ms since process start>] <label>` to stderr, ending with
`FIRST PROMPT PAINTED`, so time-to-first-prompt can be attributed to a phase
rather than guessed at. Inert without the variable (one `OnceLock<bool>` read
per mark), so ordinary launches stay silent. Measure the shell itself with
`ZSHRS_STARTUP_TRACE=1 zshrs -f -i`; drop the `-f` to see what the rc files
cost on top of it.

`provenance` (ported from strykelang's `mark` / `provenance` / `unmark`) answers
"where did this value come from?" for a running shell — an origin plus the op
chain the bytecode actually executed. No other shell records this: `typeset -p`
answers what a value *is*, `set -x` / `PS4` answer what *ran*, and every
provenance or taint-tracking system that answers the lineage question does it
from outside the shell.

```console
$ cat build.zsh
provenance -m ARCHIVE
REPORT=$(date +%Y-%m-%d)
ARCHIVE=${REPORT}.tar.gz
tar czf $ARCHIVE .
provenance ARCHIVE
$ zshrs build.zsh
ARCHIVE
  origin: cmdsubst "date +%Y-%m-%d" (build.zsh:2, 2026-08-18 11:22:03.908)
  ops:
     1. concat     "2026-08-18" ".tar.gz"                   build.zsh:3              11:22:03.908
     2. assign     ARCHIVE "2026-08-18.tar.gz"              build.zsh:3              11:22:03.908
     3. expand     $ARCHIVE "2026-08-18.tar.gz"             build.zsh:4              11:22:03.909
     4. exec       tar argv[2]                              build.zsh:4              11:22:03.909
```

Every row carries where and when it happened — file and line, the local
clock to the millisecond, and the enclosing shell function when the op
ran inside one (at its line in the file the function was *defined* in).

The chain covers the parameter's whole life, not one value: reassignment
appends an op and drops nothing, and a value arriving with its own lineage is
spliced in under an `origin` op.

Shell functions have chains of their own — definition site, every
redefinition, every call at the caller's line, and the `unfunction` that
ended it. `provenance -m NAME` arms whichever the name actually is, so a
function needs no extra flag; `-f` forces the function reading when a
parameter of the same name would otherwise win, and reads the chain
back:

```console
$ provenance -m greet          # arm it first — nothing is recorded until you do
$ greet; greet
$ provenance greet             # or `provenance -f greet`
greet()
  origin: function greet { MSG="hi $1" } (greet.zsh:2, 2026-08-18 11:48:01.139)
  ops:
     1. call       greet()                                  greet.zsh:3              11:48:01.139
     2. call       greet()                                  greet.zsh:4              11:48:01.140
```

The origin and every `redefine` carry the function's body (collapsed to one
line, truncated with `…`), so the chain shows what the body was and what it
was changed to. A `call` op carries the arguments the call was made with — `greet world`
records `greet(world)` — so repeated calls to one function stay
distinguishable; empty or whitespace-bearing arguments are single-quoted and
long lists are truncated with `…`.

Reading a name that was never armed is an error, not an empty chain —
`provenance -f greet` on its own answers `not tracked: greet()`.

### Language Model (`ai`, port of [`strykelang`](https://github.com/MenkeTechnologies/strykelang)'s `ai`)

`ai` calls a language model from inside the shell process. The answer streams
to stdout as it arrives, or lands in a parameter with `-v`/`-a` — the request
and the assignment happen in-process, where `reply=$(curl … | jq …)` costs two
forks, two execs, a pipe and a command substitution.

```zsh
ai explain the difference between '$@' and '$*'     # streamed to stdout
git diff --cached | ai -v msg -s 'Write a one-line commit message.'
ai -a steps list the steps to rotate a TLS cert     # one array element per line
ai -m claude-haiku-4-5 -t 256 -T 0 summarise: $text
ai -c                                               # cost + token report
```

With no prompt words, or a lone `-`, the prompt is read from stdin — so a
piped diff is the prompt only when no words follow `ai`; use `-s` for the
instruction.

| Flag | Meaning |
|------|---------|
| `-m MODEL` / `-P PROVIDER` / `-s SYSTEM` | model id, provider, system prompt |
| `-t N` / `-T FLOAT` / `-o SECS` | max output tokens, temperature, request timeout |
| `-v VAR` / `-a ARRAY` | assign to a scalar, or to an array one line per element (mutually exclusive) |
| `-b` | buffer instead of streaming |
| `-n` | bypass the response cache |
| `-k` | mark the system prompt `cache_control` (Anthropic prompt caching) |
| `-c` / `-H` / `-G` / `-K` | cost and token report, recent call history, current config, clear the cache |
| `-S key=value` | change a session default (the `[ai]` keys below) |
| `-M pattern=response` | install a mock: a prompt matching the regex answers `response` without a request |

Defaults come from `[ai]` in `~/.zshrs/zshrs.toml`:

```toml
[ai]
provider = "anthropic"            # anthropic | openai | local | ollama | gemini
model = "claude-opus-5"
api_key_env = "ANTHROPIC_API_KEY" # the NAME of the variable; the key itself stays in the environment
base_url = ""                     # local/ollama endpoint override
cache = true                      # in-process response cache
max_cost_run = 5.0                # USD ceiling for the shell process; 0 disables
max_tokens = 4096
timeout = 120
```

| Provider | Key | Endpoint |
|----------|-----|----------|
| `anthropic` (streams) | `$ANTHROPIC_API_KEY` (or whatever `api_key_env` names) | `api.anthropic.com` |
| `openai` | `$OPENAI_API_KEY` | `api.openai.com` |
| `local` / `compat` / `openai_compat` | `$ZSHRS_AI_LOCAL_KEY` | `base_url`, else `$ZSHRS_AI_BASE_URL`, else `localhost:1234` |
| `ollama` | — | `base_url`, else `$OLLAMA_HOST`, else `localhost:11434` |
| `gemini` / `google` | `$GOOGLE_API_KEY` or `$GEMINI_API_KEY` | `generativelanguage.googleapis.com` |

Every call is billed against `max_cost_run`, from a price table built into the
binary; once the process has spent that much, `ai` refuses rather than
calling. The buffered Anthropic path retries 429, 500, 502, 503 and 504 up to four
attempts with exponential backoff. `ZSHRS_AI_MODE=mock-only` makes a prompt
that no `-M` mock matches an error instead of a live call — what a test suite
wants. Exit status: 0 on success, 1 when the call failed (no key, HTTP or
transport error, cost ceiling), 2 for bad flags; the reason goes to stderr as
`zshrs: ai: <reason>`.

Nothing is recorded until `provenance -m` arms it — or until something
turns on track-everything mode, which arms every parameter write and
every function with no `-m` at all: `provenance -a` at runtime,
`[provenance] track_all = true` in `~/.zshrs/zshrs.toml` from startup, or
`ZSHRS_PROVENANCE_ALL=1` in the environment. Self-rewriting parameters
(`LINENO`, `RANDOM`, `status`, the positionals, …) stay out of it, and
4096 auto-armed names is the ceiling. `[provenance] enabled = false` (or
`ZSHRS_PROVENANCE=0`) refuses arming altogether.

### Unit Test Framework (port of [`strykelang`](https://github.com/MenkeTechnologies/strykelang))

| Builtin | Description |
|---------|-------------|
| `zassert_eq` / `zassert_ne` | Equality / inequality |
| `zassert_ok` / `zassert_err` / `zassert_true` / `zassert_false` | Truthiness |
| `zassert_gt` / `zassert_lt` / `zassert_ge` / `zassert_le` | Numeric ordering |
| `zassert_match` | Regex match |
| `zassert_contains` | Substring containment |
| `zassert_near` | Float approximate equality (epsilon) |
| `zassert_dies` | Passes when given shell command exits non-zero |
| `ztest_skip` | Mark current assertion skipped |
| `ztest_run` / `run_tests` | Print summary, roll counters into totals |
| `zshrs --ztest [paths]` | Worker-pool runner — fork-on-receive (one persistent worker per CPU, dispatches `test_*` / `t_*` files under `t/` or `tests/`) |
| `zshrs --ztest-worker` | Persistent worker subprocess (JSON over stdin/stdout) |

### Coreutils (Anti-Fork)

| Builtin | Description |
|---------|-------------|
| `cat` | Concatenate files — no fork |
| `head` / `tail` | First/last N lines — no fork |
| `wc` | Line/word/char count — no fork |
| `sort` / `uniq` | Sort and dedupe — no fork |
| `find` | Walk directories — no fork |
| `cut` / `tr` / `rev` | Text manipulation — no fork |
| `seq` | Number sequences — no fork |
| `tee` | Copy stdin to files — no fork |
| `date` | Current date/time — direct syscall |
| `sleep` | Delay — no fork |
| `mktemp` | Create temp file/dir — no fork |
| `hostname` / `uname` / `id` / `whoami` | System info — direct syscall |
| `touch` / `realpath` / `basename` / `dirname` | File ops — no fork |
| `zgetattr` / `zsetattr` / `zdelattr` / `zlistattr` | xattr ops — direct syscall |

---

## [0x09] SHELL LANGUAGE FEATURES

Every shell construct compiles to fusevm bytecode — no tree-walker dispatch lives in zshrs. The [full reference](https://menketechnologies.github.io/zshrs/reference.html) documents each entry with a runnable example.

### Control flow

```zsh
# Standard POSIX/zsh control structures — all compile to fusevm bytecode
if [[ -d $dir ]]; then …; elif [[ -f $dir ]]; then …; else …; fi
while (( i < 10 )); do …; done
until ping -c1 host >/dev/null; do sleep 1; done
for f in *.rs; do echo "$f"; done
for ((i=0; i<10; i++)); do …; done
case $cmd in start) … ;; stop) … ;; *) … ;; esac
select choice in build test deploy; do … done   # interactive numbered menu
coproc { while read l; do echo "ECHO: $l"; done } # bidirectional pipe
```

### Indexed arrays

```zsh
arr=(alpha beta gamma)            # literal
arr+=(delta epsilon)              # append
echo ${arr[1]}                    # alpha (1-based)
echo ${arr[-1]}                   # epsilon (negative from end)
echo ${arr[@]}                    # splice — N argv slots
echo ${#arr[@]}                   # length
for x in ${arr[@]}; do …; done    # iterate (flattens via BUILTIN_ARRAY_FLATTEN)
```

### Associative arrays

```zsh
typeset -A m                      # declare
m[name]=Alice; m[role]=eng        # set
echo "${m[name]}"                 # lookup
for k in "${(k)m}"; do echo $k; done   # keys
for v in "${(v)m}"; do echo $v; done   # values
```

### Parameter expansion flags (zsh-style)

```zsh
echo ${(L)var}                    # lowercase
echo ${(U)var}                    # uppercase
echo ${(j: :)arr}                 # join with space
echo ${(s:,:)scalar}              # split on comma → array
echo ${(f)$(cmd)}                 # split on newlines
echo ${(o)arr}                    # sort ascending
echo ${(O)arr}                    # sort descending
echo ${(P)ref}                    # indirect lookup
echo ${(jL)arr}                   # stack: join then lowercase
echo ${(s:,:U)scalar}             # stack: split then uppercase
```

### Parameter expansion forms

```zsh
${var:-default}                   # default if unset/empty
${var:=default}                   # assign default
${var:?msg}                       # error if unset
${var:+alt}                       # alternate if set
${#var}                           # length
${var:offset:length}              # substring
${var#pat} / ${var##pat}          # strip shortest/longest prefix
${var%pat} / ${var%%pat}          # strip shortest/longest suffix
${var/pat/repl} / ${var//pat/repl} # replace first/all
${var:u} / ${var:l}               # upper/lower case (zsh postfix)
```

### Background, async, coprocesses

```zsh
sleep 30 &                        # fork; child runs entersubsh(ASYNC|PGRP); parent gets Status(0)
jobs; fg %1; wait $!              # job control
async 'expensive-task' | xargs await   # worker-pool, no fork
coproc { body }                   # bidirectional pipe; $COPROC=[rd_fd, wr_fd]
echo hi >/dev/fd/${COPROC[2]}     # write to coproc stdin
read line </dev/fd/${COPROC[1]}   # read from coproc stdout
```

### Eval, dynamic dispatch, AOP

```zsh
eval 'echo $x'                    # single-quoted args defer expansion correctly
cmd=ls; $cmd -la                  # dynamic command name routes through host intercepts
intercept before git { …; }       # AOP advice fires for both literal and dynamic invocations
```

### Runnable demos

[`examples/demos/*.zsh`](examples/demos/) — 375 self-contained scripts, every
one pinned to the same zshrs binary that runs CI. Sixteen batches:

| Range | Theme |
|---|---|
| 01–30 | shell fundamentals (arithmetic, arrays, assoc, control flow, fn/recursion, brace + parameter expansion, parameter flags, heredocs, command/process subst, pipes, printf, traps, IFS, anon fn, positional args, typeset, pattern match) |
| 31–60 | data structures (stack, queue, set ops), sorting (bubble/insertion/selection/counting), search (binary), classic algorithms (matrix mul, roman, hanoi, collatz, happy, armstrong, perfect, rot13, atbash, GCD/LCM), zsh idioms (CSV, env, file tests, date, read loop, exit codes, atoi, mapfile) |
| 61–85 | zsh C-feature demos — each cites `Src/*.c`: `:h:t:r:e:a:A:s` modifiers (`Src/hist.c`), parameter flags `(M)(P)(Q)(V)(j)(s)(o)(O)(u)(L)(U)(C)(l)(r)` (`Src/subst.c paramsubst`), glob qualifiers `(.)(/)(@)(N)(om)(oL)` (`Src/glob.c`), extended glob `^pat ~ # ## (alt\|alt) **/*` (`Src/pattern.c`), associative-array advanced ops (`Src/params.c` PM_HASHED), array set ops `:\|`/`:*`, pattern-filter `${arr:#pat}` / `(M):#`, typeset -i base, `print -aC` columnar (`Src/builtin.c bin_print`), `print -P` prompt escapes (`Src/prompt.c`), `zparseopts` (`Src/Modules/zutil.c`), `zsh/mathfunc` (`Src/Modules/mathfunc.c`), `zsh/datetime` (`Src/Modules/datetime.c`), `setopt local_options`, `eval` + dynamic dispatch (`Src/builtin.c bin_eval`), anonymous fns (`Src/exec.c is_anonymous_function_name`), compound defaults, advanced brace expansion (`Src/glob.c bracecomplete`), history-style word modifiers, complex split/join, mini calc REPL |
| 86–110 | advanced runtime patterns — `setopt` exhaustive (`Src/options.c`), `read -A -d` (`Src/builtin.c bin_read`), printf format dispatch, `[[ … =~ … ]]` + `$match` (`Src/cond.c cond_match` + `Src/Modules/regex.c`), `type`/`whence`/`which` (`Src/builtin.c bin_whence`), `hash` cmd cache (`Src/builtin.c bin_hash`), C-style for with multi-counter (`Src/parse.c`), 2D-assoc emulation, case alternation + fallthrough `;&` (`Src/exec.c execcase`), fd redirection + `&>` + `tee` (`Src/exec.c addfd`), strict mode `set -euo pipefail`, variable indirection `(P)` + `eval`, coreutils builtins (anti-fork extension), negative+ranged indexing, zsh-features summary, subshell-vs-group scope, function introspection (`functions[]` assoc), EXIT/ERR/ZERR traps, arithmetic edge cases, dispatch table via assoc, 3-stage pipelines + `pipefail`, eval metaprogramming, globsubst/`=cmd`/nullglob, boolean truth tables, `getopts`+`until`+`repeat`+`time`+`break N` |
| 111–135 | extension + utility patterns — `let` builtin (`Src/builtin.c bin_let`), assignment forms (`Src/exec.c addvars`), `typeset -T` tied colon-arrays (`Src/params.c` PM_TIED), `local -x -g -i -r -a -A` modifiers, greedy `##`/`%%` strips (`Src/subst.c`), conditional numeric ops `-eq`/`-gt` (`Src/cond.c cond_val`), capture-aware replacement, recursive `**/` globs (`Src/glob.c`), background `&` + `wait` (`Src/jobs.c`), UTF-8 string handling, mini-cat/mini-grep/mini-wc (pure-zsh coreutils), URL encode/decode, JSON pretty-printer, XML entity escape, string trim/pad/center, CSV writer with proper quoting, assoc serialize/deserialize, INI file parser, `emulate -L sh\|ksh` (`Src/options.c bin_emulate`), ksh-style `@()/+()/!()` patterns (`Src/pattern.c`), `zstyle` context store (`Src/Modules/zutil.c bin_zstyle`), `compdef` completion signatures (`Src/Zle/compsys.c`), `bindkey` keymap API (`Src/Zle/zle_keymap.c`) |
| 136–160 | systems + algorithms + apps — `path[]` tied to `$PATH` (`Src/params.c` PM_TIED), named pipes via `mkfifo`, file-lock via `mkdir`-atomic, env manipulation deep, `kill -USR1/USR2` signal handling (`Src/signals.c`), ANSI 256-color + `print -P %F`, calculator engine over `$((…))`, todo-list CRUD, BFS over adjacency-list graph, finite state machine via transition map, topological sort over DAG, pomodoro timer w/ `EPOCHREALTIME`, inventory system, append-only event log with filter/aggregate, LRU cache w/ eviction, sorted-output priority queue, Bloom filter w/ 3-hash, trie (prefix tree), Levenshtein edit distance (DP), line-level + word-level diff, `{{var}}` template renderer, observer pattern w/ subscriber registry, deterministic `$RANDOM` (`Src/params.c randomgetfn` / seed + Fisher-Yates shuffle), bank-account ledger w/ journal, self-introspecting capabilities report |
| 161–185 | utilities + meta — `pushd/popd/dirs` directory stack (`Src/builtin.c bin_pushd`), `umask` + `ulimit` (`Src/builtin.c bin_umask`/`bin_ulimit`), `${(q)}` / `${(qq)}` / `${(qqq)}` / `${(qqqq)}` quoting flags (`Src/subst.c`), `${(z)}` shell-words split (`Src/lex.c`), `print -aC -N -f -P` advanced flags (`Src/builtin.c bin_print`), `(#i)`/`(#a)`/`(#m)` pattern flags (`Src/pattern.c`), pure-zsh `mini_find` w/ -type/-name predicates, mini Makefile-style build w/ dep DAG, Markdown→plain-text stripper, regex tester driver, moving avg + peak detection + cumulative sum + trend, password strength scoring, anagram finder via canonical-form grouping, integer-to-English-words (0..999999), ASCII charts (horizontal + vertical + histogram), Conway's Game of Life (4 generations), days-between calculator w/ leap-year + Zeller's congruence, DFS maze generator w/ seeded `$RANDOM`, lottery simulator w/ match histogram, multi-month calendar printer, 6 FizzBuzz styles + reverse-FizzBuzz + counts-in-1..100, progress bars + braille spinners, word-frequency w/ top-N + once-only + filtering, cron-expression matcher (`* */N 0`), final 185-demo recap |
| 186–210 | parsers + apps + meta — `alias`/`-g`/`-s` forms (`Src/builtin.c bin_alias`), `xxd`-style hex dump, IPv4 parser + validator + subnet math, HTTP status code lookup + classifier, ANSI escape stripper, retry-with-exponential-backoff, memoize wrapper w/ stats, log rotation w/ size threshold, URL parser (scheme/user/host/port/path/query/fragment), 4 toy hash functions (poly + djb2 + FNV-1a + Adler-32), Base64 encoder w/ url-safe variant, full RFC4180 CSV parser w/ quoted fields + escaped quotes + embedded newlines, naive YAML key:value parser, 256-color + truecolor palettes, milestone banner (200th demo), unit converter (length/weight/temp/time), expression tokenizer, subcommand dispatcher CLI, string-interpolation patterns, zsh-specific scripting idioms, advanced assoc-array iteration (sort/filter/partition/transform), TTL cache w/ GC, recursive directory walker w/ emoji + size + extension stats, map/filter/reduce composable pipeline, quine + reflective `${functions[name]}` + mutual recursion |
| 211–235 | apps + games + introspection — CSV→Markdown table, Markdown table renderer w/ alignment, SSH config parser (Host blocks), chess board renderer from FEN, Tic-Tac-Toe (3 scripted games + win detect), card deck (Fisher-Yates shuffle + poker classify), number-guess (binary-search vs random over 100 games), quiz game w/ scoring + grades, Mad-libs template engine, expense tracker w/ category totals + percentages, `set -x` xtrace + `$PS4` customization (`Src/builtin.c bin_set`), `$PS1`/`$PS2`/`$PS3`/`$PS4`/`$RPROMPT` config + expansion (`Src/prompt.c`), `$funcstack`/`$functrace` call-stack introspection (`Src/exec.c`), git-log parser (commit/author/date/subject), Nginx-log analyzer (status + IP + method + bytes), todo w/ categories + priorities + due dates, open-addressing hash table impl, RPN stack machine (ADD/MUL/DUP/SWAP/DROP), multi-field array search + filter + group-by, menu-driven app w/ sub-menus, text adventure (rooms + exits + path), time tracker w/ project totals + bar chart, word-chain game (last-letter→first-letter), persistent KV-store mock (load/save assoc), grand-finale 235-demo banner |
| 236–260 | hooks + cryptography + grids + parsers — `precmd`/`preexec`/`chpwd` hooks via `add-zsh-hook` (`Src/Functions/Misc/add-zsh-hook`), `autoload -Uz` from `fpath` (`Src/builtin.c bin_functions`), Dijkstra shortest-path on weighted graph A-F, Sudoku validator (rows/cols/3x3 blocks), Lights Out 5×5 puzzle w/ toggle propagation, Hangman game w/ 7-stage ASCII gallows, famous number sequences (Fibonacci/Catalan/Lucas/Bell/triangular/pentagonal/hexagonal/factorial), Sierpinski triangle (Pascal mod 2 + bitwise + carpet), Mandelbrot set ASCII (fixed-point math, 60×24), TOML parser (sections + key/value + dotted lookup), .env-file parser w/ quoted + comments + `export` prefix, shebang detector (env-style + direct-path classification), charset validator (ASCII/hex/b64/UUID/email/url/ident), whitespace normalizer (strip/collapse/expand/unexpand/EOL/squash), shopping cart w/ tax + discount + inventory check, Vigenère cipher (encrypt/decrypt/identity/tableau), Caesar cipher + ROT13 + brute-force, word-search 8-dir solver w/ flat-string grid, ASCII 7-segment digital clock, IPv6 parser (expand `::` + compress longest zero-run), recipe-unit converter (fractions + scaling + vol/mass), memory-match concentration grid, monoalphabetic substitution cipher w/ keyed alphabet + frequency analysis, Boggle 4×4 DFS solver w/ 52-word dict, final 260-demo banner v3 |
| 261–285 | crypto + graphs + games + zsh hooks — prime factorization (trial division + canonical form), Miller-Rabin probabilistic primality w/ deterministic witnesses, extended Euclidean + modular inverse + RSA-toy, A* pathfinding on ASCII grid w/ Manhattan heuristic, Kruskal's MST w/ union-find + path compression, Prim's MST grown from start, Floyd-Warshall all-pairs shortest paths, Bellman-Ford + negative-cycle detect, N-Queens count + render (n=1..7 vs OEIS A000170), 15-puzzle slide + inversion-count solvability, Towers of Hanoi w/ animated render + 2ⁿ-1 verification, Markdown→HTML single-pass tokenizer (headings/bold/italic/code/lists/links/fenced), HTTP request parser (method/path/query/headers/body/cookies), log format auto-detector (Apache CLF/JSON/syslog/nginx/logfmt), CSV inner+outer join + aggregation, Blackjack dealer-17 + hand-value w/ Ace soft/hard, dice probability + Yahtzee pattern classifier + χ² fairness, Rock-Paper-Scissors 6-strategy round-robin tournament, XOR cipher + frequency analysis + Hamming key-length probe, One-Time Pad w/ key-reuse weakness demo, periodic/precmd/preexec/chpwd hooks (`Src/init.c periodic_sched_cmd` + add-zsh-hook), positional params + `getopts` deep dive (`Src/params.c $argv` + `Src/builtin.c bin_getopts`), trap matrix (EXIT/ERR/ZERR/USR1/USR2/INT/TERM/HUP via `Src/signals.c install_handler`), atomic file write via tmp+rename + mkdir-lock + toy CAS, grand finale 285-demo banner v4 |
| 286–310 | trees + games + strings + zsh internals — segment tree (range sum + point update + 200-query stress), Fenwick BIT tree (prefix sum + inversion count via O(n log n)), KMP string matching (failure table + period detect + naive cross-check), Rabin-Karp rolling-hash w/ collision verification, Manacher's longest palindrome O(n) + palindromic-substring count, reservoir sampling Algorithm R (Fisher-Yates cross-check), probabilistic skip list (level distribution + contains), suffix array + Kasai LCP (longest repeated substring + unique-substring count + binary-search lookup), word ladder BFS over 80-word dict (cat→dog chains), Soundex phonetic hash (Robert/Ashcraft/Tymczak classics), Minesweeper flood reveal w/ adjacency histogram, Mastermind w/ black/white peg scoring + color-frequency analysis, Tic-tac-toe minimax (terminal-state scoring), Conway's Life animated multi-pattern (glider/blinker/block), 🎉 demo 300 milestone banner, URL template (RFC 6570: `{?q}`/`{+base}`/`{#anchor}`/`{/path}`), mini SQL SELECT parser + in-memory executor (WHERE/ORDER BY/LIMIT), `print -P`/`-v`/`-aC`/`-z`/`-l`/`-N` flags (`Src/builtin.c bin_print`), unalias/unset/unhash/unfunction w/ `-m` pattern flag (`Src/builtin.c bin_unhash`), `typeset -m`/`-i`/`-F`/`-T`/`-A` deep dive (`Src/builtin.c bin_typeset`), zle widget definitions + bindkey + keymaps + `BUFFER`/`CURSOR` (`Src/Zle/zle_main.c`), compdef + `_arguments` + zstyle contexts (`Src/Zle/compsys.c`), graph density study (Kruskal MST cost vs density% trials), finite state machine DSL (turnstile/traffic light/vending/TCP), grand finale 310-demo banner v5 |
| 311–335 | trees + DP + zsh deep dives — iterative BST (insert/contains/inorder via stack), AVL rotation logic (LL/RR/LR/RL cases), Bloom filter v2 + union/intersection, double-ended queue (sliding-window max + BFS), ring buffer w/ overwrite, IPv4 subnet calc (CIDR/mask/broadcast/contains), MAC address parser + OUI vendor DB, file checksums (Adler-32/DJB2/FNV-1a/sum16/XOR), anagram solver (canonical sort + grouping + phrases), leet speak basic + advanced + random, pig latin encode + reverse, zsh HISTFILE parser (extended `: ts:dur;cmd` + raw + freq stats), SSH known_hosts parser (plain + hashed + duplicate detect), brace expansion deep dive (numeric/alpha/nested/product/padded), `print -r/-R/-D/-aC/-P/-v/-u/-s/-z/-N/-m/-o/-O/-i/-e/-E` flags (`Src/builtin.c bin_print`), `compinit` + completion lifecycle (`Src/Zle/compsys.c`), `extended_glob` deep dive (`^`/`~`/`#`/`##`/`<a-b>`/`(#i)`/`(#a)` + qualifiers, `Src/pattern.c`), assoc array `(@kv)` flag + 2-dim + invert + merge (`Src/params.c PM_HASHED` + `Src/subst.c paramsubst`), max subarray (Kadane + circular + stock profit), LIS + LCS + edit distance DP, 0/1 knapsack + fractional comparison, coin change (min + count ways + reconstruction), topological sort (Kahn's + cycle detection w/ partial-order recovery), LRU cache (doubly-linked list + hash + working-set sim), grand finale 335-demo banner v6 |
| 336–360 | history math + parsers + ciphers + zsh metadata — Roman numeral encoder/decoder + validator, trie (insert/search/autocomplete/count_prefix/longest_common_prefix), Z-function + Z-based substring search + period detection, longest common substring DP + brute-force cross-check, longest palindromic subsequence DP + min-insertions, Nim game + XOR theorem + optimal-play strategy proof, peg solitaire + greedy solver, RFC 2822 date parser (email-header format) + epoch conversion, ISO 8601 parser (date/time/duration/week/ordinal), Pollard's rho factorization + Miller-Rabin small primality, continued fractions + sqrt approximation + golden ratio + Lagrange theorem, columnar transposition cipher + rail fence, color conversions (RGB↔HSL↔HSV + hex parse + 256-color mapping + luminance + WCAG contrast), `$ZSH_EVAL_CONTEXT` + `$FUNCNEST` + `$ZSH_SUBSHELL` (`Src/init.c eval_context` + `Src/exec.c` subshell counter), 🎉 demo-350 milestone banner, Sokoban small puzzle + push/wall semantics, text wrap (greedy + center + right + full-justify) + whitespace normalization, Unicode utilities (display width + byte count + JSON escape + hex escape), URL encode/decode RFC 3986 + URL parser + query string + form encoding, calendar (month grid + year overview + Zeller's congruence + leap year), disjoint-set union (path compression + grid islands + friendship circles), priority queue (min-heap + Dijkstra application + top-N stream), `$funcstack`/`$funcfiletrace`/`$functrace`/`$funcsourcetrace` (`Src/exec.c` func stack), comprehensive parameter expansion flags (`(U)`/`(L)`/`(C)`/`(j)`/`(s)`/`(o)`/`(O)`/`(q)`/`(qq)`/`(qqq)`/`(qqqq)`/`(M)`/`(P)` exhaustively, `Src/subst.c paramsubst`), grand finale 360-demo banner v7 |
| 361–367 | substantial functional demos (500+ LOC each) — comprehensive JSON parser (RFC 7159: tokenizer + AST + JSONPath + pretty-print), full XML parser (tags + attributes + CDATA + comments + entity decode + XPath subset), arithmetic expression evaluator (Shunting-yard tokenizer + RPN stack-based eval + variables + functions abs/min/max/sqrt), RFC 4180 CSV parser (state machine + quoted fields + embedded newlines + CRLF + custom delimiter + round-trip serializer), mini-Lisp interpreter (tokenizer + s-expression parser + closures + recursion + cond/let/lambda/define + lexical scope chain), Sudoku backtracking solver (row/col/3×3 block validation + algorithm reference), grand finale 367-demo banner v8 |
| 368–375 | codecs + interpreters + algorithms — Bencode encoder/decoder (BitTorrent wire format), Hamming(7,4) single-bit error-correcting block code, skyline problem (key-point outline from N building triples), Brainfuck interpreter (pure-zsh), Ackermann function (total non-primitive-recursive, Ackermann 1928 / Péter simplification), LZW (Lempel–Ziv–Welch) compression (the algorithm behind GIF + Unix `compress`), Elias gamma universal codes for positive integers, grand finale 375-demo banner v9 |

```bash
cargo run --bin zshrs -- --zsh examples/demos/10_fizzbuzz.zsh
cargo test --test examples_demos_ci          # full sweep, ~46s parallel
```

---

## [0x0A] COMPATIBILITY

- Full zsh script compatibility — runs existing `.zshrc`
- Full bash compatibility via emulation
- **Native fish-ported line-editor engines** (ON by default; every engine is refused when `RCS` is unset, so bare `zshrs -f` stays byte-identical to `zsh -f` for parity, and per-feature `false` in `~/.zshrs/zshrs.toml` `[zle]` opts out): syntax highlighting (lexer-driven command/keyword/quote/redirection/path coloring with command-validity and file-existence checks; the engine is the fish port, the palette and word-level classification are `fast-syntax-highlighting`'s — command-type ladder, brackets-by-nesting-level pass, glob/variable/path/option/math/here-string/case styles, secondary theme inside `$(…)`, and the `autoload` / `source` / `printf` chromas — so the native pass renders the same as the plugin it replaces), history autosuggestions (ghost text, accept with →/End, word-wise accept with forward-word), prefix/substring up-arrow history search, and bracket/quote auto-pairing (zsh-autopair port) — ports of the fish-shell Rust engines that zsh-syntax-highlighting, zsh-autosuggestions, and zsh-history-substring-search recreate in script. Existing plugin config applies (`ZSH_HIGHLIGHT_STYLES`, `ZSH_AUTOSUGGEST_*`, `HISTORY_SUBSTRING_SEARCH_*`, `AUTOPAIR_*`); the native engines stay authoritative even with the script plugins loaded (their config honored, their widgets subsumed); `ZSHRS_NATIVE_ZLE_FX=0` force-disables. Per-keystroke passes are wall-clock budgeted (`ZSHRS_ZLE_{HIGHLIGHT,AUTOSUGGEST}_BUDGET_MS`, default 8) so huge directories or PATHs can never lag typing
- Fish-style abbreviations
- **Builtins**: zsh's own ports plus zshrs extensions (the latter including the in-process coreutils and the parallel/async primitives listed above) — see the [Reference](https://menketechnologies.github.io/zshrs/reference.html) for the full catalog
- **Self-contained `fpath`** — zsh's whole function tree (`Completion/**` + `Functions/**`, flattened the way `make install` flattens it) is packed into the binary at build time and written to `~/.zshrs/functions` on first run, alongside zshrs's own per-builtin completions. That directory replaces the host zsh tree at that tree's index in an inherited `FPATH`, and sits last otherwise, so directories a config prepends out-rank it. The bundle is placed when the startup `fpath` is built (from the default or an inherited `FPATH`); a later `fpath=( … )` or `fpath+=( … )` stores exactly what was assigned, as in zsh. Host zsh installation directories are dropped — from the compiled-in default and from an inherited `FPATH` alike — so `<prefix>/share/zsh/<version>/functions` never shadows the bundle; `share/zsh/site-functions` (third-party completions) is kept. zshrs's `compinit`, `_git` and `_describe` are the ones it shipped with, and a Homebrew zsh upgrade cannot change how the shell completes. User and plugin directories are untouched. The tree is re-written when the bundle's content hash changes, not merely when the version does
- **`async_precmd` hook** — precmd-style functions registered here run on a pool worker thread instead of blocking the prompt, so a slow vcs status or network check never delays the prompt paint. The batch is serialized against the shell thread's own shell code — parameter scopes are one counter and one table, shared — so a widget, hook or command waits for a batch that is already running, and withdraws one the pool has not started yet (its hooks run at the next prompt). Plain typing never waits: builtin widgets open no scope. Registered the normal way, `add-zsh-hook async_precmd my_fn`: zshrs ships an `add-zsh-hook` whose hook list knows the name, since upstream's fixed list rejects it
- **Bundled `man` / `info`** — zsh's manual pages (`zsh`, `zshall`, `zshbuiltins`, `zshexpn`, `zshmisc`, `zshoptions`, `zshparam`, `zshzle`, `zshcompsys` …) and the Texinfo manual ship in the binary the same way, materialising to `~/.zshrs/man/man1` and `~/.zshrs/info`. Those directories are prepended to `MANPATH` and `INFOPATH` with an empty trailing entry, so the system's own search path is still spliced in and every other page on the machine keeps resolving. `man zshall` and `info zsh` work on a host with no zsh installed. zshrs's own pages (`zshrs`, `zshrsall`) ship beside them, and the bundled `zshall` `.so`-includes `zshrsall`, so `man zshall` documents the zshrs superset (zshrs-only builtins, daemon, AOT, intercepts, parity modes) after the zsh sections. `run-help`'s help database and the `newuser` script ship the same way, to `~/.zshrs/help` and `~/.zshrs/scripts`, with `HELPDIR` pointed at the former unless the user set one — zsh's own `run-help` hardcodes the help path of whichever zsh built it, which is dead on any other machine. `HELPDIR` is a shell parameter only, never exported: `run-help` is a shell function that reads it out of the parameter table, so there is nothing to put in a child's environment. Under `--zsh` none of this is published (no `MANPATH`/`INFOPATH` entries, no `HELPDIR`), matching zsh.
- ZWC precompiled function support
- Glob qualifiers, parameter expansion flags, completion system
- zstyle, ZLE widgets, hooks, modules
- Per-shell emulation drop-ins: `--zsh`, `--bash`, `--ksh`, `--mksh`, `--pdksh`, `--sh`/`--posix`, `--dash`, and `--ash`. `--mksh` (MirBSD ksh) and `--pdksh` (Public Domain ksh) share the `--ksh` base; `--ash` (Almquist shell) is `--dash` referenced against the current upstream dash (Homebrew dash 0.5.13.x) instead of `/bin/dash`: glob results sort by locale collation (`strcoll`, as dash 0.5.13's `msort` does), where `--dash` keeps `/bin/dash`'s byte order; an out-of-range integer in a `test` operand or an arithmetic variable read clamps to the 64-bit limit there (dash 0.5.13.1 dropped the `ERANGE` check in `atomax`), where `--dash` keeps `/bin/dash`'s "Illegal number" (status 2); `type` parses options as dash 0.5.13's `nextopt` does (a leading `--` is dropped and `type -a` is "Illegal option", status 2), where `--dash` looks `-a` and `--` up as names like `/bin/dash`. `--dash` is a strict Debian Almquist Shell mode — it applies the `sh` option presets and additionally rejects the zsh-only syntax dash has never had (`$'...'` ANSI-C quoting, `<<<` here-strings, `+=` compound assignment, `name=(...)` arrays, the `[[ ]]` reserved word, arith `**`/`,`, and `printf %q`) while using XSI `echo` — verified byte-for-byte against `/bin/dash`
- Startup files follow the emulated shell, not zsh, and every drop-in works as a real login shell (`argv[0]`-dash install, per-shell profile/rc/logout chain, `$ENV` / `$BASH_ENV`, bash's `--norc` / `--noprofile` / `--rcfile`, and bash's `$PS1` backslash escapes with `${var@P}`). Each row is verified against the reference binary — bash 5.3.15, ksh93, mksh, dash, tcsh, zsh 5.9 — not against its manual. See the login-shell coverage matrix below.
- Drop-in fidelity beyond zsh's own `emulate`: the bare POSIX-family modes match the REAL shell, not zsh's approximation of it. `--sh`/`--dash`/`--ash` use XSI `echo` (backslash escapes interpreted without `-e`, as both `/bin/sh` flavours and `dash` do) where zsh's `emulate sh` sets `BSD_ECHO`, and `--bash` accepts bash's own `set -o` names — including the six zsh has no option for (`posix`, `errtrace`, `functrace`, `history`, `keyword`, `nolog`) — reporting them through `set -o`, `set +o` and `$SHELLOPTS`. `--bash` also fires `trap … RETURN` when the installing function returns, prints `hash` and `enable` listings in bash's formats, lays `declare -f` compound bodies out as bash's `print_cmd` does, fills `BASH_SOURCE` / `BASH_LINENO` / `FUNCNAME` (with `main`) for `caller`, supports `wait -n`, `mapfile -d ''` / `-O`, and the `set -B/-h/-E/-H/-P/-T` letters with bash's `$-`, and expands braces before parameters (`x=; echo $x{,a}` prints an empty line). The same holds for the per-shell quirks zsh's `emulate` lacks: `--dash` rejects special-builtin function names, aborts on `exit abc` / `return abc`, treats a bare `read` as `arg count`, ignores arguments to `.`, and keeps a leading `//` in `cd` paths; `--ksh` decodes `print` / `echo -e` / `printf %b` escapes with ksh93's narrower set, accepts blanks in an assignment subscript (`h[a b]=1`) and scopes an EXIT trap to a `function name { … }` body; `--ksh` also expands stepped character ranges (`{a..e..2}`), rounds `printf %f` ties away from zero, gives `name() { typeset x; }` no local scope and keeps `a[1+1]=x` sparse; `--mksh` lists `typeset -p` in mksh's attribute order and supports `${v@Q}`; `--mksh` aborts on a `trap` usage error; and `cd -` / `~-` read `$OLDPWD` in every drop-in but the internal `oldpwd` in zsh. Where the real shells answer differently per platform, the drop-ins follow the HOST's reference, not one machine's: `--bash` prints `printf %a` as the host's libc prints a `long double` (glibc's x87 form `0x8p-3` for 1 on x86 Linux, `0x1p+0` elsewhere); `--ksh` computes `+ - * /`, comparisons and constants in the host's long double (a software x87 or binary128 float, so `$((1.0/3))` on x86_64 is the 80-bit `0.333333333333333333`), prints floats with the host's `LDBL_DIG` (15 digits on Apple arm64, 18 on x86_64, 33 on aarch64 Linux), pads `%a` to the host's long double (12 or 28 hex digits), converts an overflowing result with the host CPU's cast (`2**63` is `9223372036854775807` on arm64 and `9.22337203685477581e+18` on x86), and on x86 dies of SIGFPE for `INT64_MIN / -1` as ksh93 does; `--dash` on Linux decodes `\e` in `echo`, a printf format and `%b` (Debian's `0008-Support-e-in-echo-and-printf-builtins.diff`, upstream after 0.5.12) where Apple's `/bin/dash` prints the two characters; `read` and `cd` take only the letters each shell accepts (`read -q`, `cd -q` are usage errors with that shell's status), a zshrs builtin the reference cannot resolve at all is "command not found" (`print`, `setopt`, `float` in `--bash`; `declare`, `local` in `--ksh`), and `--mksh` on Linux follows Debian's build of the 2025 upstream snapshot, which has no `cat` builtin (so `hash` lists `cat` after a run) and turns `utf8-mode` on from a UTF-8 `LC_ALL`/`LC_CTYPE`/`LANG` in a non-interactive shell (`MKSH_EARLY_LOCALE_TRACKING`), where mksh R59c counts bytes. Adding `--zsh` (`--sh --zsh`, `--ksh --zsh`) selects zsh-STYLE emulation instead: the option deltas a real zsh installs for `emulate sh` / `emulate ksh`, referenced against zsh itself. `--zsh-compat` is a legacy alias of `--zsh`. zsh's own `--emulate MODE` is also accepted: it must be the first option word, and runs zsh with a full `emulate MODE` installed before any later option word is read.

#### Login-shell coverage matrix

Every drop-in is usable as a real login shell — installed by symlinking the
binary under the target shell's name and letting `login(1)` / `sshd` exec it
with a leading dash on `argv[0]`:

```sh
ln -s /path/to/zshrs ~/bin/bash    # the NAME selects the personality
# add the path to /etc/shells, then
chsh -s ~/bin/bash
```

The symlink's NAME is what selects the personality — the same `argv[0]`
inference C zsh does at `Src/init.c:1869+` — so install one link per shell you
want to stand in for. Each row names the binary its behaviour was measured
against:

| drop-in | symlink name | login shell starts it as | verified against |
|---|---|---|---|
| `--bash` | `bash` | `-bash` | GNU bash 5.3.15 |
| `--ksh` | `ksh` | `-ksh` | ksh93 (AT&T; macOS `/bin/ksh`) |
| `--mksh` | `mksh` | `-mksh` | mksh (MirBSD Korn shell) |
| `--pdksh` | `pdksh` | `-pdksh` | not installed here — rules taken from OpenBSD `ksh(1)` |
| `--sh` / `--posix` | `sh` | `-sh` | `/bin/sh` (bash 3.2 in sh mode on macOS, dash on Debian) |
| `--dash` / `--ash` | `dash` / `ash` | `-dash` / `-ash` | dash |
| `--csh` | `csh` | `-csh` | tcsh (macOS `/bin/csh`) |
| `--fish` | `fish` | `-fish` | fish 4.x |
| `--zsh` | `zsh` | `-zsh` | zsh 5.9 |

Terminals that bootstrap their own shell integration pick the shell by the
binary's file name too. Warp accepts only `zsh`, `bash`, `fish` and `pwsh`
(`ShellType::from_name` in warpdotdev/warp) and starts any other login shell
as its default zsh instead, so point Warp's startup shell (Settings → Features
→ Session) at a `zsh`-named link such as `~/bin/zsh`. Warp launches it as
`exec -a -zsh <path> -g --no-rcs` and then sources the rc files itself.

In `~/.warp/settings.toml` the key Warp reads is `new_session_shell_override`,
with the `custom` variant:

```toml
[session]
new_session_shell_override = { custom = "/path/to/zsh" }
```

`startup_shell_override` is only a fallback for when that key is unset, and
`{ executable = "…" }` resolves only to a shell listed in `/etc/shells`; any
other path silently starts the system default. Warp shows a "slow bootstrap"
banner when the `Bootstrapped` hook takes longer than 7 seconds. The session
still works.

The whole table below is re-checked against those binaries by the startup-file
parity + fuzz harness on every run. `$ENV` is expanded (parameter, command,
arithmetic and tilde substitution) before use in every shell that reads it.

| drop-in | login shell reads | interactive non-login reads | non-interactive reads | on login exit |
|---|---|---|---|---|
| `--bash` | `/etc/profile`, then the first readable of `~/.bash_profile`, `~/.bash_login`, `~/.profile` | `/etc/bash.bashrc` (where shipped), `~/.bashrc` | `$BASH_ENV` | `~/.bash_logout` |
| `--ksh` | `/etc/profile`, `~/.profile`, then the interactive file | `/etc/ksh.kshrc` (where shipped), `$ENV` — default `~/.kshrc` | — | — |
| `--mksh` | `/etc/profile`, `~/.profile`, then the interactive file | `$ENV`, or `~/.mkshrc` when `$ENV` is unset | — | — |
| `--pdksh` | `/etc/profile`, `~/.profile`, then the interactive file | `$ENV` — no default | — | — |
| `--sh` / `--posix` | `/etc/profile`, `~/.profile`, then the interactive file | `$ENV` — no default | — | — |
| `--dash` / `--ash` | `/etc/profile`, `~/.profile`, then the interactive file | `$ENV` — no default | — | — |
| `--csh` | the non-login files, then `/etc/csh.login`, `~/.login` | `/etc/csh.cshrc`, then `~/.tcshrc` or `~/.cshrc` | same as interactive — csh reads its rc file either way | `~/.logout`, `/etc/csh.logout` |
| `--fish` | same as interactive — fish reads its configuration for every invocation | the `conf.d/*.fish` snippets of `~/.config/fish`, the system directory (`$__fish_sysconf_dir`: `/etc/fish`, or the installed fish's own) and `$__fish_vendor_confdirs`, the first of each name only; then `config.fish` of the system directory and of `~/.config/fish` (`$XDG_CONFIG_HOME` honoured) | same as interactive | — |
| `--zsh` | `/etc/zprofile`, `~/.zprofile`, then the interactive files | `/etc/zshrc`, `~/.zshrc` | `/etc/zshenv`, `~/.zshenv` (read on every invocation) | `~/.zlogout`, `/etc/zlogout` |

Rules that differ per shell, each measured rather than assumed:

| behaviour | bash | ksh / mksh / pdksh / sh / dash | csh | zsh |
|---|---|---|---|---|
| interactive **login** shell also reads the interactive rc file | no — profile only | yes | yes | yes |
| login by `argv[0]` dash alone, non-interactive, reads the profile | **no** — needs `-i` or an explicit `--login` | yes | yes | yes |
| `-f` means | `noglob` | `noglob` | no-rcs | no-rcs |
| suppress every startup file | `--norc --noprofile`, or `--no-rcs` | `--no-rcs` | `--no-rcs` | `-f` / `--no-rcs` |
| `$PS1` escapes | backslash (`\u`, `\h`, `\w`, `\$`, …), plus `${var@P}` | literal text | literal text | `%` escapes |
| `$prompt` trailing-component count | n/a | n/a | after the directive: `%c3`, `%C2`, `%.2` | before it: `%3c` |
| bracketed paste (`\e[?2004h`) | yes | no | no | yes |
| OSC 133 shell-integration marker | no | no | no | yes |
| zsh partial-line `%` marker (`PROMPT_SP`) | no | no | no | yes |
| zshrs's own line-editor engines (autosuggestion ghost text, input syntax highlighting, history search, autopair) | off | off | off | on |

Startup state beyond the files — also per-shell, also measured:

The Korn column targets the **maintained** ksh93u+m 1.0.10 line, not AT&T
ksh93u+ 2012 (which macOS still ships as `/bin/ksh`). The two differ in both
rows below: the 2012 line shipped 19 default aliases and printed a labelled
`user\t0m0.00s` for `times`, and 93u+m ships neither. Following the
maintained fork also fails safer — omitting an alias leaves a command
resolving to its builtin, whereas inventing one shadows a real command.

| behaviour | bash | ksh93 | mksh / pdksh | dash / ash / sh | zsh |
|---|---|---|---|---|---|
| default aliases | none | none | 11 (`autoload`, `functions`, `r`, …) | none | 2 (`run-help`, `which-command`) |
| `alias` listing form | `alias NAME='value'` | `NAME=value` | `NAME=value` | `NAME=value` | `NAME=value` |
| `export -p` / `readonly -p` | `declare -x NAME="v"` / `declare -r` | `export NAME=v` | `export NAME=v` | `export NAME='v'` | zsh's own |
| `times` fraction | milliseconds | milliseconds, seconds zero-padded | centiseconds, seconds zero-padded | microseconds | centiseconds |
| `times` seconds field | `% 60` | `% 60` | `% 60` | `% 60` | `% clock-tick` (zsh's own arithmetic) |
| `kill -l` | `%2d) SIG%s`, five per row | every slot to NSIG-1, one bare name per line (`IOT` for 6, `SIG<n>` where unnamed) | two columns with the `strsignal` text | every slot from `0` to NSIG-1, one per line (the number where unnamed) | one space-separated line, then the real-time signals on Linux |
| `hash` | `hits`/`command` table | `name=path` | `name=path` (reached via its own `hash` alias → `alias -t`) | the bare path | `name=path` |
| `set -o` | 27 names, `name<TAB>state` | 38 names under "Current option settings", POSITIVE sense (`clobber on`) | 35 names in four column-major columns | 17 names under "Current option settings" (18 on Linux, where Debian's dash adds `privileged`) | zsh's ~180 |
| `set +o` | `set -o NAME` per line | one line: `set --default` + the non-default ON options | one line: `set -o .reset -o NAME …` | `set -o NAME` per line | zsh's form |
| `trap -l` | the `kill -l` table | rejected, exit 2 | rejected, exit 1 | rejected, exit 2 | silent no-op, exit 0 |
| error in a special builtin | continues (exit 2 from the builtin) | aborts the script | aborts | aborts | continues |

A privileged shell (effective uid ≠ real uid) reads no user file at all; the
Korn and Bourne drop-ins take `/etc/suid_profile` in place of the profile pair.

The zshrs-original line-editor engines are off in every parity mode, `--zsh`
included, and on only when zshrs is being itself. None of the shells zshrs
stands in for renders autosuggestion ghost text or colours the command line
as you type, so a drop-in that did could not look like its reference.
`ZSHRS_NATIVE_ZLE_FX` overrides the default in both directions: `=1` brings
the engines back inside a drop-in, `=0` turns them off natively. The OSC 133
shell-integration markers follow the shell zshrs stands in for instead (see
below), and `ZSHRS_NATIVE_ZLE_FX` does not change them.

#### Terminal shell integration (OSC 133 / OSC 7 / OSC 2)

zshrs marks the prompt, the command line and each command's output itself, so
terminals and multiplexers that read FinalTerm marks (zellij, kitty) can jump
between prompts, select a command's output and flag failed commands, with no
integration script to source. The marks follow zsh's development tree
(`Src/Zle/termquery.c`) with two changes: the shell id is written as a
well-formed `aid=` (zsh's copy overwrites the key), and `D` carries the exit
status, as fish sends it.

| when | native zshrs | `--fish` (fish 4.10's bytes) |
|---|---|---|
| before the prompt | `\e]133;A;cl=m;aid=<id>\e\\` | `\e]133;A;click_events=1\e\\` |
| inside the prompt text | `\e]133;P;k=i\e\\` (PS1), `k=s` (PS2), `k=r` (RPS1/RPS2) | — |
| editing starts | `\e]133;B\e\\` | `\e]133;B\e\\` |
| before the command runs | `\e]133;C\e\\` | `\e]133;C;cmdline_url=<URL-escaped line>\e\\` |
| after the command (also for a line that exits the shell, under `--fish`) | `\e]133;D;<status>\e\\` | `\e]133;D;<status>\e\\` |
| at startup and on each directory change | `\e]7;file://<host><pwd>\e\\` | — |
| before each prompt | title: `\e]2;<directory>\e\\` | title: see the next row |
| before each prompt, and after `C` with the line | before a command: title `\e]2;<command line>\e\\` | title: `\e]0;<fish_title>\e\\` (and `\e]1;<fish_tab_title>\e\\` when defined), then `\e[m`, then `\r` after `C` |

Under `--fish` the line in `cmdline_url=` and the title is the text as typed,
not its zsh translation. As in fish, the title comes from `fish_title` (loaded
from the installed fish's embedded functions) or, without one, fish's default
`<command>   <directory>`; the marks follow fish's `mark-prompt` feature, and
the drop-in asks the terminal its name (XTVERSION, unless `query-term` is off)
so that a Konsole answer turns them off unless `omit-term-workarounds` is on.
`$fish_features` is read at startup with fish's rules (`no-` prefixes, version
groups such as `4.0`, `all`).

The rest of the terminal traffic around a `--fish` prompt is fish 4.10's too.
At startup it sends fish's queries (the kitty keyboard flags `\e[?u`,
XTVERSION, the background colour, the `indn` and `query-os-name` XTGETTCAP
capabilities, primary device attributes) and waits for the device attributes
reply; with `query-term` off, `TERM=dumb`, under Midnight Commander or with
stdout not a terminal it sends none. Before each prompt it asks for the
background colour and the cursor position again, and while a line is edited
it turns on bracketed paste, colour theme reports (`\e[?2031h`) and a keyboard
protocol: the kitty protocol (`\e[=5u`) when the terminal answered the kitty
query, otherwise xterm's modifyOtherKeys and the application keypad
(`\e[>4;1m\e=`), with fish's exceptions for tmux, WezTerm, old iTerm2 and
Midnight Commander. All of it is turned off again before the command runs. A
key report in either protocol is read as the bytes the keymaps bind (kitty's
`\e[99;5u` is Ctrl-C and interrupts the line), a report with no such bytes and
the replies to the queries are dropped, and a reply still on its way when a
line is accepted is read before the command runs. In place of zsh's
`PROMPT_CR` and `PROMPT_SP` the line before a prompt is fish's: after a command
whose output did not end in a newline, a dim `⏎` marks it and the prompt
starts on the next line.

The native title is zshrs's own (zsh writes none). At a prompt it is the
directory as `%~` shows it, cut to `…/` and the last three components when it
has more; while a command runs it is the command line, control characters
replaced by spaces, at most 256 characters. It is written before `precmd` and
`preexec` run, so a hook or theme that sets its own title still decides it.
None is written when `$TERM` is unset or `dumb`.

Every other drop-in, `--zsh` included, writes none of them, because zsh 5.9,
bash, ksh, dash and tcsh do not. Natively, `.term.extensions` switches them off
as in zsh: `.term.extensions=(-integration)` for all of them, or one at a time
with `-integration-prompt`, `-integration-output`, `-integration-pwd` or
`-integration-title`. The
first OSC 7 is written before `.zshrc` runs, so a `-integration` set there
stops every later mark but not that one; zsh behaves the same.

POSIX requires that "if there is an error in a special built-in utility …
the shell shall abort", and ksh93u+m, mksh and dash all do — `readonly -X`,
`export -X` or `shift 99` end the script. bash only does so under `set -o
posix`, and zsh never does, so the drop-ins follow their own shell. The
boundary is an ERROR, not a non-zero status: `eval false`, `trap "" BOGUS`
and `unset novar` return normally in every one of them, and the harness pins
those negatives so the rule cannot widen into "any failing special builtin
kills the script".

Three known divergences are deliberate rather than pending. `ulimit -a` still
uses zsh's layout in every mode: the four shells disagree on the resource
SET as well as the labels (bash 11 rows, ksh93 24, mksh 10, dash 10), and the
set is platform-dependent, so a faithful table has to be built per platform
rather than captured from one machine. And `--ksh`'s `echo` interprets
backslash escapes: ksh93's `echo` deliberately follows the host's
`/bin/echo`, so it interprets on Linux/SysV and does not on macOS — the
drop-in follows the XSI convention rather than encoding one platform's.
Finally `set -X` is accepted in every mode: zsh takes `-X` as a valid option
letter and so does zshrs, where ksh93 and dash reject it — matching that
needs a per-shell table of valid `set` letters, which is not built.

### The fish drop-in

`zshrs --fish` runs fish syntax. As with `--csh`, input (`-c` strings, script files, stdin, prompt lines and the startup files) is parsed whole by `src/extensions/fish/` and rewritten into zsh text that the ordinary engine runs, so fish scripts get the bytecode VM, the worker pool and the native line editor (autosuggestion and highlighting stay on in this mode; bracket and quote auto-pairing is off, since fish does not do it). A script is parsed before anything runs, so a syntax error anywhere prevents the first command, as in fish (status 127). `zshrs --fish-translate FILE|-` prints the translation. The command line is fish's too: `-c` and `-C` (each may be repeated, and all but the last `-c` run first), `-n`, `-N`, `-P`, `-i`, `-l`, `-v`, `--features`, clusters and `--option=value` forms, with fish's messages for a wrong option. `-f` means `--no-config` after `zshrs --fish`, and `--features` when the shell is started under the name `fish`. The profiling options are not supported.

fish variables are lists, and are zsh arrays. An unquoted `$x` expands to its elements with empty ones kept and to no words when unset; `"$x"` joins with a space; `$x[2]`, `$x[-1]`, `$x[2..4]` and `$x[1 3]` index by fish's slice rules (an index outside the list selects nothing, so it is no word unquoted and is left out of a quoted join; a range starting outside the list is clamped to it, and runs backwards when only its start is negative); `$x.txt` distributes over the elements. A word with several lists and brace groups multiplies out in fish's order: command substitutions vary slowest, leftmost first, then variables with the last varying slowest, then brace groups, fastest (`{a,b}$l` with `l=(1 2)` is `a1 b1 a2 b2`). A brace group keeps blanks and separators inside its word (`{a, b}`, `{a;b,c}`); a group with no `,` and no variable directly in it is literal text, spaces and all (`{a}`, `{}`, `{a b}`), and in a live group the spaces at the ends of each alternative are dropped. An unquoted space in an index inside a live group (`{$x[1 2],z}`) is fish's "Invalid index value": the command, or the whole pipeline, does not run and `$status` is 121. `(cmd)` splits on newlines only, with no words for empty output (`(cmd | string collect)` stays one word). A substitution runs in the current shell, as in fish: a `cd`, a global or function variable set inside it and a function it defines stay afterwards, its `set -l` names do not, and `status is-command-substitution` is true inside it. Errors are reported as fish reports them: an unmatched wildcard (the command does not run, status 124) and an unknown command (127) name the file and line (`fish:` for `-c` and the prompt), show the source line (as written, in a function too) with a caret under the word, and list the function calls (with their arguments), command substitutions and sourced files they happened in and the line each was entered on, which `status print-stack-trace` also prints; like fish, these reports go to the shell's standard error, which the redirections of the command or block they happened in do not move (`nosuch 2>/dev/null` still reports); a substitution whose last command failed that way fails the command around it (`Unmatched wildcard`, `Unknown command`). `functions -D` names `stdin` for a function defined in `-c` text. `set` lists variables as fish does (values quoted when a list has several or a value holds a space, escaped otherwise, cut at 64 characters; variables imported from the environment, `__CF_…` too, listed; `set -U` lists the universal file's, an inherited `LC_ALL` with its own value, and, without `-f`, share/config.fish's `$__fish_vendor_completionsdirs`/`functionsdirs`/`confdirs` and `$__fish_added_user_paths`), and under `-f` (fish's `--no-config`) universal variables are neither read nor written, as in fish; `-f` is also fish's private mode, as `--no-config` is: `$fish_private_mode` is 1, `$fish_history` empty and `history merge` refused, where without it neither variable is set; `functions` with no name lists what `functions -n` lists; `$pipestatus[…]` reads the statuses of the command before it however many words index it, and a command substitution and a function start with the caller's `$pipestatus`; `printf` stops at a `\x`/`\u` escape with no hex digit (`missing hexadecimal number in escape`, status 1) and `string escape` quotes or backslash-escapes control characters as fish does; `set` maps onto `typeset`/`local` (`-l`, `-g`, `-x`, `-e`, `-q`, `-a`, `-p`, `x[2]` element forms); A path variable (a name ending in `PATH`, or `LANGUAGE`, or one set with `set --path`; `--unpath` undoes it) is split on `:` when it is set or imported from the environment, and joined with `:` in `"$x"` and in the environment; other exported lists are joined with a space. `$PATH` is `$path`. Names that would collide with zsh special parameters (`path`, `status`, `options`, `functions`, ...) are kept under a prefix, so `for path in $list` does not rewrite `$PATH`.

Control flow (`if`/`else if`, `while`, `for`, `switch`/`case`, `begin`, `function` with `--argument-names`, `and`/`or`/`not`, `&&`/`||`), redirections (`2>&1`, `&>`, `>?`), `read`, `alias`, `abbr` and `source`/`eval` (which translate their input) are translated. `switch` expands its value as an argument (a wildcard is matched, a value that is more than one word is fish's "Expected at most one argument" error, status 2) and a `case` pattern takes `\*` as a literal star. A wildcard in a word whose variables are empty is no word, not an unmatched wildcard. A stand-in for a function fish ships (`history`, `isatty`, `cd`, ...) loads that function's description on its first call, as fish autoloads it then. `string`, `math`, `count`, `contains`, `path` and `test`/`[` (fish's own expression grammar and statuses) are in-process commands (`fancy-regex` for `-r`, iterated by PCRE2's global-substitution rules for `string replace -ra`; `string`, `math`, `count` and `path` read stdin only when their own stdin is redirected); `status` (including `is-block`, `job-control`, `features` and `test-feature` with `$fish_features` applied, `current-command`/`current-commandline` set while an interactive line runs; an unknown subcommand is an error), `type`, `functions` (`-d` descriptions, `-D`/`-Dv` details), `random`, `fish_add_path`, `argparse` (flags, `=`, `=?`, `=+`, `-n`, `-i`, `-s`), `prevd`/`nextd`/`dirh`, `history`, `emit` with `function --on-event` (`fish_prompt`, `fish_preexec`, `fish_postexec` and `fish_exit` map onto the zsh hooks) and `echo -s` are zsh functions installed ahead of the first input. `set -l` is scoped to the block, function or script it is in and is invisible to the functions that scope calls (`--no-scope-shadowing` functions see it), `set -g` beside a local of the same name writes a separate global the local keeps hiding, `set -f`, and a scopeless `set` in a function of a name with no global, make a function-scoped local, `set -e`/`set -q` honour `-l`/`-g`, `set NAME[…]` pads with empty elements and rejects out-of-range and mismatched indexes (status 2), `set -e NAME[…]` drops only the indexes in range, an operand like `l[$i]` is one operand per element (erased one after another, each counted by `set -q`), a local erased in a nested block or behind `and`/`or` leaves `$x` reading the next scope out, variables named at run time (`set $n …`, `$$n`, `eval`) see the same locals as the names written out, `set -e -U` erases only the universal variable (status 4 when the universal file does not have it), an assignment that works leaves `$status` as it was, a no-match wildcard skips the command with status 124 (a `for` list becomes empty), a `for`, `begin` or `switch` that runs no command leaves `$status` as it was, and a word with several list variables varies the first fastest, `set` refuses contradicting options (status 2), a `for` variable is local to its scope, `exit`/`return` inside a command substitution ends the shell or function, and `string` writing to a reader that has gone returns 1, all as in fish. `set_color` is in-process and writes the escape sequences fish 4.10 writes: one SGR per call, colours by fish's names or `RGB` hex, the 256-colour or 16-colour nearest match when the terminal lacks 24-bit colour (`COLORTERM`, `TERM`, `fish_term24bit`, `fish_term256`), `--bold`/`--dim`/`--italics`/`--reverse`/`--strikethrough`/`--underline=STYLE` with their `=off` forms, `--underline-color`, `--print-colors`, and fish's errors for an unknown colour or option. `function -V NAME` keeps the value `NAME` had when the function was defined; `read -t` splits the line into words as fish's tokenizer does; `$status` inside a `set` is the status before it; `not` of an unknown command is still 127. A function starts with the caller's `$status` and `$pipestatus`, and a function named by a variable (`$f`) autoloads from its file in the shell itself, as a literal name does. `fish_prompt` and `fish_right_prompt` drive the prompt: fish's own `fish_prompt` and `fish_config` load from the installed fish (a plain stand-in is used when there is none), the prompt runs in the shell, not a subshell, so the globals it sets stay, it sees the status and pipeline statuses of the line just run (an empty line keeps the previous ones), and `$status_generation` counts the lines run, so the default prompt shows `[1]` and `[0|1]` with fish's bold as fish does. An interactive shell loads fish's default theme (`fish_config theme choose default --no-override`, after migrating old universal theme variables) unless `-f` (fish's `--no-config`) is given. Behaviour is checked against fish 4.10 by `tests/fish_parity.rs` and by the differential fuzzer (`parity-fuzz --shell fish`, under **Differential fuzz** below). `set` refuses contradictory options (several scopes, `-x` with `-u`, `--show` with a scope) with fish's message and status 2; `read` returns 0 whenever it read anything, and `read -z` keeps the record's trailing newline, splits it on whitespace for several variables or `-a`, and gives the last variable the rest; `` survives a function at the head of a pipeline; `functions -D`, `type` and `history append`/`delete`/`merge` answer for the shell-side stand-ins as for the real functions; in a script `commandline` has no buffer, `fg` has no job (status 2) and `vared` needs exactly one name.

Events and jobs follow fish. `function` takes `--on-event`, `--on-variable`, `--on-signal`, `--on-job-exit` and `--on-process-exit`, checks its options with fish's messages, and accepts a name that is computed when the definition runs. Handlers run after the current job, as in fish, and get fish's arguments: `fish_preexec` and `fish_postexec` the line as typed, `fish_exit` the status. `block` holds events back until the end of the innermost `begin`, `if`, loop, `switch`, function or sourced file around it (`--global`: until `block --erase`); what it held runs after the next job. `jobs`, `fg`, `bg`, `wait` and `disown` are in-process commands over the shell's own job list (`src/extensions/fish/jobs.rs`). `return` and `exit` bring a number outside 0-255 into range as fish does (`return 300` is 255, `return -1` is 255), and an unhandled SIGHUP ends the shell with status 129. No command of a pipeline or background job starts unless all of them are there (`touch f | nosuch` leaves no `f`, and its status is 127), and the user's `fish_command_not_found` is run in the shell itself.

Names that are special in zsh only (`path`, `options`, `PPID`, `LINENO`, `FPATH`, `SECONDS`, `PS1`, `HISTSIZE`, ...) are ordinary variables, unset until the script or the environment sets them. An exported list is written to the environment joined with spaces, or with `:` for a path variable.

Tab completion follows fish. An interactive `--fish` shell runs compsys (zshrs's own parallel `compinit`, not the zsh script, since fish has no compinit to match; dump at `$ZSHRS_HOME/fish.zcompdump`) with the `_fish_complete` completer ahead of `_complete`, so the argument of a command is completed from fish definitions: `complete` lines in `config.fish` and `conf.d`, `<cmd>.fish` autoloaded from `$fish_complete_path`, and the completion scripts fish ships, which fish 4 keeps inside its binary and which are read from an installed `fish` with `status get-file` and cached under `$ZSHRS_HOME/fish-data`. Functions those scripts call (`__fish_seen_subcommand_from`, `__fish_git_*`, ...) and functions in `$fish_function_path` autoload on first use. The matcher (`src/extensions/fish/complete.rs`) follows fish 4.10: short, long (`-l`) and old-style (`-o`) options, `-r`/`-x`/`-f`/`-F`/`-k`, `--wraps` chains, `-n` conditions and `-a` lists run in the current shell with `commandline` reporting the line being completed, `--opt=value`, fuzzy matching with fish's ranking (`-v` offers `--verbose`), and `complete -C` printing in fish's order. A command no fish definition covers gets zsh's completer for its arguments. The command word, `$variables` and `~user` complete as in fish too: executables, directories, functions (with their `--description`), builtins and abbreviations with fish's descriptions; every variable described `Variable: VALUE` with the value escaped as fish escapes it; `Home for USER`. A path whose directories do not exist as typed is matched a directory at a time, so `s/e/f` completes to `src/extensions/fish.rs`, and a path through a variable keeps the variable (`$HOME/Doc` → `$HOME/Documents/`). `cd` completes directories, through `$CDPATH`; a word with `=` or `:` (`--file=`, `a:b`) also completes files after the last one that is not backslashed or inside an open quote, below the option's own values; executables are described from the whatis database (`__fish_describe_command`); the files are fish's own, ranked with the other candidates, not zsh's `_files`. Wildcards (`*.m`, `s*/ext`), brace expansions (`{src,doc}`) and variables in a word (`"$HOME"`, `$PATH[1]/`) are expanded first and the results completed as fish completes them; `.` and `..` are offered once a dot is typed, the word after a redirection (`>`, `2>`, `<?`) completes files, a word in an unclosed quote (`"sp a`) completes as one word and the quote is closed after a finished match (`"$US` → `"$USER" `), a match goes in escaped as fish escapes it (a control character as `\n`, `\t`, `\cg`; a tab in a file name starts its description, as in fish), and nothing completes inside a comment. Completion works inside a fish `(…)` substitution and after `and`/`or`/`not`/`begin`. The list under the line is fish's pager (`src/extensions/fish/pager.rs`, drawn by zsh's list code): matches in fish's order as `match  (description)` cells in at most six columns, descriptions lined up per column and cut with `…` when they do not fit, a long word shown from its last `/` (`…/name`), options with the same description sharing a cell under a bare `-` (`-q  --quiet  --silent`), and the list shown also after the matches' common prefix goes in. The first TAB shows at most half the rows under the line and says `…and N more rows`; the next TAB shows the rest (`rows 1 to N of M` when they do not all fit), and the TAB after a list selects the first match, as fish's pager does: TAB and the arrow keys move, Shift-TAB moves back, Enter takes the selection without running the line, and Escape puts back the word as typed; Up from the first match ends the selection with the word as typed and the list still shown, and the next Up or Down selects the last or the first match. Editing the line (typing, deleting, moving by words, the history searches) takes the list down, as fish ends its paging. Shift-TAB is fish's complete-and-search: the pager opens with a `search:` field and its first match selected, and what is typed filters the list, matching each completion and its description fuzzily as fish does (`af` keeps `…/afclip`, `par` keeps `-p  (Make parent directories as needed)`, `(no matches)` when nothing is left); the line-editing keys (backspace, Ctrl-A/E/B/F/K/U/W/T/D) edit the field, and TAB shows a list cut short in full. The pager is painted in fish's colours, from the `fish_pager_color_*` variables with fish's fallbacks (`selected_` and `secondary_` roles fall back to the plain ones, everything to `fish_color_normal`): the prefix shown before each completion (bold and underlined by default), the completion, the description (yellow italic), odd rows in the secondary roles, the selected cell in the selected ones (reversed), and the progress lines (`…and N more rows`, `rows A to B of N`, `(no matches)`) in `fish_pager_color_progress`. The space after a match stays whatever is typed next (`README.md |`). Without a `fish` on `PATH` only the directories on the search paths are used, and `-f` (fish's `--no-config`) leaves the search paths unset, as in fish.

Known differences: `bind` maps keys onto zle widgets (fish function names or a command string run as a widget; `src/extensions/fish/key.rs` reads and prints key names as fish does), the user's bindings are kept apart from the presets, which are listed from fish's own key binding functions while zle's keymap is what acts on them, and `commandline` works inside such a widget; `set -U` variables are stored in fish's own `fish_variables` file (shared with fish itself), and other running shells pick changes up at their next prompt (an erased variable is not removed from a shell that already has it); `history` keeps each line as typed (not its zsh translation), lists newest first with each command once, through a pager on a terminal as fish does, and supports `search` (`-e`, `-p`, `-c`, `-n`, `--color=always|never|auto`), `delete`, `clear`, `save` and `merge`; the lines are syntax-coloured as fish colours them on a terminal and with `--color=always` (`src/extensions/fish/highlight.rs`: fish's tokenizer, statement structure and argument colouring, each role's face from its `fish_color_*` variable with fish's fallbacks, written as the escape sequences fish writes; checked against fish 4.10 on every line of fish's own function files, and with a theme using bold, dim, italics, reverse, underline styles and RGB colours on 24-bit and 256-colour terminals). `--fish` neither reads nor writes `$HISTFILE`, which is zsh's (and bash's) file, not fish's history. `builtin NAME` runs fish's builtin NAME (`builtin set`, `builtin type`, `builtin history`), not zsh's builtin of that name, and a zsh builtin fish does not have (`print`, `typeset`, `zstyle`, ...) is an unknown command, free for a function or a program. The builtins take fish's options through one port of its option parser, `string`, `math`, `path`, `read`, `argparse`, `ulimit`, `abbr` and `commandline` among them, and report a wrong one in fish's words with the place in the source. `eval` runs its text where it stands: a `return` in it leaves the function around it, a `break` or `continue` the loop. The name of a directory alone (`/etc`, `..`, `~/src`, `sub/`) changes to it. A function fish itself defines (`cd` aside: `pushd`, `prevd`, `cdh`, `fish_add_path`, `funcsave`, `vared`, ...) is loaded from the installed `fish` on first use. Abbreviations are expanded as they are typed, by Space, Enter, `;`, `|`, `&`, `<`, `>` and `)`, with `--position`, `--command`, `--regex`, `--function` and `--set-cursor` as in fish, and the history keeps the expansion; in a script they do nothing, as in fish. `$fish_trace` writes each command to standard error as fish does; a function defined before the shell first met that name is not traced inside, and functions that feed each other in a pipeline run at once, so their lines may mix. Not done: a `return` inside `eval` in a pipeline ends only that stage, `argparse` in a block sets its variables for the whole function, and a variable whose name starts with a digit cannot be exported.

### Test corpus parity

Counts measured 2026-10-27 at `7467218ed8` with `cargo test --test <suite> -- --list | rg -c ': test$'` (debug build).

| Suite | Tests | Coverage |
|-------|-------|----------|
| `parity` | 49,500 | Differential assertions against the zsh oracle — expansion, completion, builtins, modules, job control, diagnostics |
| `zsh_construct_corpus` | 396 | Every sh/zsh construct outside modules |
| `no_tree_walker_dispatch` | 174 | Behavioral pins for the no-tree-walker invariant |
| `zsh_corpus_via_new_pipeline` | 123 | Native lex+parse+ZshCompiler path |
| `zsh_parser_probe` | 87 | AST-shape probes for every construct |
| `compile_zsh_smoke` | 29 | Per-construct bytecode-level smoke |
| `tree_walker_absent` | 8 | Source-level absence checks (anti-regression) |
| `ztst_runner` | 97 tests (77 files / 2,796 chunks) | Real `.ztst` files from upstream zsh — see [Compatibility measurement](#compatibility-measurement) for the chunk-level score |
| **Total** | **50,317** | excluding `ztst_runner`; see below for the ztst figure |

### Compatibility measurement

Three independent measurements, all re-runnable. The oracle is the zsh
development tree the port follows (upstream master, the C source its `c:`
citations point at), not a released zsh. `tests/parity/oracle.rs` resolves it
once per run: `$ZSHRS_ORACLE_ZSH`, then `~/.cache/zshrs/zsh-oracle/bin/zsh`
(built from `~/forkedRepos/zsh` by `scripts/build_zsh_oracle.sh`, with its
modules and function library), then the
system zsh, so a machine without the build still runs the suite against a
released zsh. CI builds the same tree at a pinned commit
(`.github/actions/zsh-oracle`, cached per runner) for the Test and Emulation
parity jobs and the fuzz modes whose
divergences from 5.9.2 are upstream changes (loop, pcre, special, trap, func,
subscript, prompt, jobs). The current build reports `ZSH_VERSION=5.9.999.3-test`,
`ZSH_PATCHLEVEL=zsh-5.9.0.3-test-476-g8cc5ead`.

zshrs itself reports the release it targets (`ZSH_VERSION=5.9.2`), pins `zparseopts`
and `zformat` to that release's semantics, and writes `.zwc` files whose header carries
that version, which a shell of another version refuses. The tests that pin one of those
compare against a second reference, the zsh 5.9.2 release:
`tests/parity/oracle.rs` `release_zsh_path()` resolves `$ZSHRS_RELEASE_ZSH`, then
`~/.cache/zshrs/zsh-5.9.2/bin/zsh`, then a system zsh, and returns it only when it reports
exactly zshrs's `$ZSH_VERSION`; with none, those tests skip. Build it with
`ZSHRS_ORACLE_PREFIX=$HOME/.cache/zshrs/zsh-5.9.2 scripts/build_zsh_oracle.sh <tree checked out at zsh-5.9.2>`;
CI builds it with the same `.github/actions/zsh-oracle` action (`commit: zsh-5.9.2`).

Other behaviour upstream changed after 5.9.2 follows the development tree when zshrs runs
under its own name, and keeps the 5.9.2 answer only when it is started as `zsh` (argv[0]
`zsh`, a drop-in installed under that name; `emulating_592()` in
`src/extensions/emulation_startup.rs`). Examples: `let "1+"` returns 2, not 1; math and
`kill` say `invalid character` / `invalid pid`, not `illegal …`; and `( break )` inside a
loop reports `not in same subshell as first enclosing loop`.

**Differential parity suite** — [`tests/parity/`](tests/parity) is the largest
measurement here: hand-written assertions run against the oracle, comparing
stdout, exit status and (for diagnostics) stderr.

```
scripts/build_zsh_oracle.sh      # once, and after the zsh tree moves
cargo test --test parity
```

Last full run against the master oracle (2026-10-04, recorded in commit
`93fed55c6d`): **49,116 passed, 140 failed**. All 140 were upstream master
changes zshrs had not ported yet when the oracle switched from the system
5.9.2 binary; the ports follow as their own commits (`typeset -n` rules,
`(w)` out-of-range subscripts, `${v/pat/rep}` quoting, the restricted-shell
removal, message wording). Ignored cases are documented gaps, each
`#[ignore]`d with a citation and an entry in [`docs/BUGS.md`](docs/BUGS.md).

**Differential fuzz** — [`bins/parity-fuzz.rs`](bins/parity-fuzz.rs) generates
seed-replayable snippets per grammar mode, runs them through both shells, and
flags any stdout/exit divergence. Every case is re-confirmed 3x (`--verify 3`)
so a single load-induced flake cannot register as a divergence.

```
parity-fuzz --mode <mode> --count 300 --verify 3 --timeout-ms 20000
parity-fuzz --shell csh --count 300 --verify 3     # zshrs --csh vs tcsh, csh grammar
parity-fuzz --shell fish --count 3000 --verify 3   # zshrs --fish vs fish --no-config, fish grammar
parity-fuzz --mode expand --shell dash --count 800 --verify 3   # expansion semantics vs a real Bourne shell
```

`--mode expand` is the one mode every Bourne-family target runs: it generates expansion
probes (field splitting under IFS variants, `"$@"` / `"$*"` and their unquoted forms,
the `-` `=` `?` `+` operators, `#` `##` `%` `%%` with variable patterns, arithmetic,
command substitution, quoting, tilde) in the dialect the `--shell` target's reference
implements (POSIX, ksh, or bash). CI runs it against the zsh-referenced legs with an
empty baseline; the real-shell legs are run by hand because their references differ
by version between machines.

`--shell fish` has a grammar of its own and ignores `--mode`: `set` scopes and list
indexing, `string`, `math`, `path`, `argparse`, `read`, events, `abbr`, `alias`,
`eval`/`source`, redirections, function introspection, the status rules of blocks and
loops, and what an exported local or a `return` leaves behind. The reference is `fish --no-config`; CI runs it against a pinned fish release
with an empty baseline.

| | zsh oracle | emulation targets |
|---|---|---|
| Cases | 22,500 (75 modes) | 2,100 (7 shells) |
| Divergences | **3 (0.01%)** | 0 (0%) |
| Modes/targets at zero | **74 of 75** | -- |

All residual zsh-mode divergence is in one mode, and every case is an upstream
zsh defect rather than a port gap (sweep of 2026-10-23, `--count 300 --verify 3`,
each mode against the oracle CI uses for it):

| Mode | Count | Root cause |
|---|---|---|
| `unicode` | 3 | All under `unsetopt multibyte`, all upstream. `${(ml:8::.:)j}` (2): zsh reads past the string, so its output depends on adjacent memory. `${(C)j}` (1): zshrs emits zsh's bytes, but zsh leaks a raw 0x97 (`Quest`) into a glob and errors `no matches found`. Byte semantics themselves match (BUGS.md #1205). |

Two further notes on reading this table:

- `prompt` shows 0 divergences but a reproducible ~10-12% timeout rate at a
  20 s limit; the harness reports timeouts separately and does not attribute
  a side.
- Run the sweep DETACHED (`nohup`, CI, a supervisor) and the shell inherits
  `SIGQUIT` as `SIG_IGN`. zsh records that as an ignored trap and lists
  `trap -- '' QUIT` (`c:Src/init.c:1444-1445`), and an inherited `SIGHUP`
  ignore clears the `HUP` option (`c:1451-1452`). zshrs reached neither,
  because its `-c` and script-file dispatch bypass `init_signals`; the
  `trap` mode reported ~114/300 in that context and 0 in a foreground
  shell. Fixed by porting just those two records onto the bypass paths
  (`src/extensions/startup_signals.rs`) — NOT by calling `init_signals`
  there, which also installs C's SIGCHLD handler and regresses pipeline
  and job reaping badly (measured: `pipeline` 0 -> 139). Converging those
  dispatch paths onto `zsh_main` is still the structurally correct fix.
  The recording is ZSH-only and gated off in the drop-in modes: with both
  signals inherited-ignored, `trap` prints the QUIT line in zsh, both
  signals SIG-prefixed in bash, and nothing at all in dash/ksh/sh.

Per emulation target, out of 300 each: `ksh`, `mksh`, `pdksh`, `bash`, `sh`, `dash` and
`ash` are all 0, and the `--mode stateful` and `--mode expand` sweeps (1,000 cases per target per seed; seeds 404, 6006 and 90909 on `main` at `3228635206`) found none either. Every earlier sweep at a fresh seed turned up one to three new rule-level divergences, fixed as they were found, so another seed can still find one. The `dash` and `ash` references are `/bin/dash` (the dash the parity
corpus pins); the Homebrew dash 0.5.13 differs from it in `getopts`, `$'…'`, `echo` escapes
and `alias` output, and is not a target. The fuzzer starts zshrs under the reference's path
(`argv[0]`), because `caller` and `${BASH_SOURCE[0]}` in a `-c` string report it. The zsh-style legs
are compared against `zsh -c 'emulate sh -c …'` (byte parity with that is their contract, including its exit status: a script that leaves an error pending exits 1 there, as `emulate -c` does). The emulation modes
are held to a weaker contract than zsh mode -- exit-status *sign* rather than exact code --
because the reference shells disagree with each other on exact codes.

**zsh's own test suite, against zsh** -- [`scripts/ztst_compsys.py`](scripts/ztst_compsys.py)
runs every `Test/*.ztst` file of a built zsh tree twice, once with zsh as the
shell under test and once with zshrs, and counts only the assertions zsh itself
passes in that build:

```
scripts/ztst_compsys.py --zsh-build <built zsh tree> --core            # zshrs
scripts/ztst_compsys.py --zsh-build <built zsh tree> --core --baseline # zsh
```

Against zsh 5.9.2 built from the `zsh-5.9.2` tag, `main` at `ac1f990a20` plus the
closed-stdout and bare-`cd` fixes of `5cdd9381c5` passes 2,057 of the 2,057
assertions zsh passes (core suite 1,879 of 1,879, completion suite `Y01`-`Y03`
178 of 178); another 41 core assertions pass in zshrs that fail in zsh. The cargo, TAB, surface
and `--zsh` fuzz measurements (49,300 cargo parity tests pass, 468 of 488
TAB screens match, 1,275 of 1,289 names match) are in
[`docs/parity_report.html`](docs/parity_report.html).

**Upstream ztst corpus, in-tree runner** -- the `.ztst` files copied into this
repo from zsh's development tree, run by
[`tests/ztst_runner.rs`](tests/ztst_runner.rs) with no zsh oracle:

```
cargo test --test ztst_runner -- --nocapture   # per-file chunk tallies
```

**2,612 of 2,796 chunks pass**; 123 fail, 61 skip across 77 files
(`ZTST_TIMEOUT_MS=20000`, debug build, `main` at `ac1f990a20` plus the
`5cdd9381c5` fixes). This corpus tracks zsh's development tree and has no oracle,
so it also scores assertions a released zsh fails: run through
`scripts/ztst_compsys.py --baseline` on the same tree, zsh 5.9.2 passes 2 of
`K01nameref`'s 133 assertions. The oracle-backed figure is the one to quote.

Read the cargo line with care: the 77 file-level tests report `ok`
unconditionally. `run_ztst` prints `NOTE: N failures … (baseline mode — not
failing CI)` and never asserts, so "77 passed, 0 failed" measures nothing. The
chunk tally — summed from the per-file lines under `--nocapture`, or printed
whole by `cargo test --test ztst_runner -- --ignored ztst_summary --nocapture` —
is the real figure. On a loaded machine a file's `%prep` can exceed the timeout
and report every chunk failed; rerun that file alone before believing it.

`tests/gen/ztst_failures.rs` pins the chunks that failed in the 2026-10-03 run
(`179f500e66`) as `#[ignore]`d tests; it has not been regenerated for the
`ac1f990a20` run below. Regenerate with
`cargo test --test ztst_runner -- --ignored gen_ztst_failures`.
Files with failing chunks in the `ac1f990a20` run: `A07control` 2, `C02cond` 2,
`D04parameter` 1, `E03posix` 1, `K01nameref` 5, `V01zmodload` 41, `V10private` 1,
`V12zparseopts` 12, `W02jobs` 7, `W03jobparameters` 2, `X04zlehighlight` 16,
`X06termquery` 11, `Y01completion` 2, `Y03arguments` 6, `Y05describe` 1,
`Y06values` 1, `Y07call_program` 3, `Z01is-at-least` 1, `Z04zgetopt` 8. This runner
scores `f`-flagged chunks, which document zsh bugs, as failures when zshrs gives
the correct answer. `X06termquery` fails because zle does not send
terminal queries yet.

The gap between the fuzz figure and the ztst figure is intentional and worth
reading carefully: the fuzzer samples the grammar it knows how to generate,
while ztst samples what zsh's own authors thought worth testing. The ztst
number is the one that predicts daily-driver trust.

---

## [0x0B] ARCHITECTURE

The codebase is **structurally divided into ported code vs extensions**, with the boundary mechanically enforced by `tests/port_purity.rs`. Bots, contributors, and humans all read [`docs/PORT.md`](docs/PORT.md) before writing a single line.

```
                  ┌────────────────────────────────────────────────────────────────┐
                  │            zshrs workspace: ., daemon, znative, runtime        │
                  ├──────────────────────────────────────────┬─────────────────────┤
                  │          src/ (runtime crate)            │ vendor/zsh: packed  │
                  │  ┌────────────────────────────────────┐  │ into the binary by  │
                  │  │  src/ported/  — STRICT PORT        │  │ build.rs (functions,│
                  │  │  every .rs ↔ a real Src/<x>.c file │  │ man1, info, help)   │
                  │  │  every fn carries `/// Port of …`  │  │ vendor/fish: porting│
                  │  │  enforced by tests/port_purity.rs  │  │ ref only (unshipped)│
                  │  │  builtins/ · zle/ · modules/ ·     │  ├─────────────────────┤
                  │  │  hist · jobs · params · pattern ·  │  │  daemon/            │
                  │  │  signals · glob · subst · math ·   │  │  zshrs-daemon — IPC │
                  │  │  prompt · utils · init · …         │  │  · HTTP · OpenAPI · │
                  │  └────────────────────────────────────┘  │  fsnotify · cache · │
                  │  ┌────────────────────────────────────┐  │  zsource/zhistory/  │
                  │  │  src/extensions/ — NON-PORT        │  │  zjob builtins      │
                  │  │  features zsh C does NOT have:     │  ├─────────────────────┤
                  │  │  AOT · plugin/script/autoload      │  │  src/compsys/       │
                  │  │  cache · fish_features · worker    │  │  completion system, │
                  │  │  pool · zwc · arith_compiler ·     │  │  mirrors zsh's      │
                  │  │  hooks · keymaps · widgets ·       │  │  Completion/ tree   │
                  │  │  daemon_presence · log · …         │  │                     │
                  │  └────────────────────────────────────┘  │                     │
                  │  ┌────────────────────────────────────┐  │                     │
                  │  │  src/recorder/  (feature gate)     │  │                     │
                  │  │  AOP intercept; #[cfg(recorder)]   │  │                     │
                  │  │  → absent from a default build;    │  │                     │
                  │  │  release zshrs is built with it    │  │                     │
                  │  │  (--features recorder,zd)          │  │                     │
                  │  └────────────────────────────────────┘  │                     │
                  ├──────────────────────────────────────────┴─────────────────────┤
                  │    bins/  (shipped: zshrs, zshrs-recorder, zd)                 │
                  │     zshrs            zshrs-recorder         zd                 │
                  │     (always built)   (--features recorder)  (--features zd)    │
                  ├────────────────────────────────────────────────────────────────┤
                  │                      fusevm (bytecode VM)                      │
                  │            fused superinstructions · JIT                       │
                  └────────────────────────────────────────────────────────────────┘
```

### Directory rule (PORT.md)

| Directory | Rule | Enforcement |
|-----------|------|-------------|
| `src/ported/` | **Strict 1:1 port.** Every `.rs` mirrors a real upstream zsh `Src/<x>.c`; every top-level `fn` carries `/// Port of <cname>() from Src/<file>.c:NNNN`; no invented helpers; **directory and file set FROZEN** (no new files allowed). | `tests/port_purity.rs` |
| `src/compsys/ported/` | **1:1 mirror of zsh's `Completion/` tree.** Engine functions (`Base/{Completer,Core,Utility,Widget}`, `Zsh/Context`, plus engine-only entries in `Unix/Type`, `Zsh/Type`, `Zsh/Command`, `Unix/Command`, and top-level `compinit`/`compdump`) are ported to Rust as `<name>.rs` and carry a `Port of _<NAME>` header citing the upstream shell source. End-user shell completers (`*/Command`, `Zsh/Function`, end-user type files) are **copied as-is alongside** the Rust ports — same dir layout, same filename, no `.rs` extension — and dispatched via the `_call_function` bridge. Regenerate the coverage report with `scripts/gen_compsys_port_report.py`. | per-fn tests; doc-comment shell-source citations; `gen_compsys_port_report.py` |
| `src/extensions/` | **Non-port only.** Features zsh C demonstrably does *not* have. Must not duplicate or shadow any port. | `port_purity` exempts the 1:1 file rule for this directory only |
| `src/recorder/` | **Feature-gated.** Every symbol `#[cfg(feature = "recorder")]`; deleted by rustc when off. | `Cargo.toml` `required-features = ["recorder"]` on the `zshrs-recorder` bin |

---

## [0x0C] EDITOR INTEGRATION

zshrs ships an **LSP server** and **DAP debug adapter** built into the
binary, plus a **JetBrains IDE plugin** that drives both.

**First Bourne-lineage shell with a language server in its own binary.**
The idea is not new outside that lineage — Nushell has `nu --lsp` and
Elvish has `elvish -lsp` (since 0.18.0), and Endo (v0.1.0, F#-inspired,
not POSIX) ships LSP plus DAP. Inside it, no shell does: bash, zsh, ksh,
dash and fish ship neither `--lsp` nor `--dap`. `bash-language-server`
and `fish-lsp` are separate Node/TypeScript packages that reimplement a
parser the shell already has, zsh has no mainstream server at all, and
`vscode-bash-debug` is a VS Code extension shelling out to the external
`bashdb` script. Because the server *is* the shell, zshrs's LSP answers
from the same lexer, parser, option table and compsys completers the
interactive shell uses — including live `_git` / `_docker` / `_ssh`
completion inside the editor (see below), which no shell language server
of any lineage does.

### CLI flags

```sh
zshrs --doctor               # full diagnostic report: shell health, caches,
                             # performance (not available in the --zsh /
                             # --posix drop-ins)
zshrs --doctor --json        # the same report as one JSON object
                             # (`doctor --json` inside a shell prints it too,
                             # with `startup_benchmark` null)
zshrs --banner               # logo, version, builtin totals, daemon status
zshrs --dump-tokens FILE     # one TOKNAME<tab>TOKSTR line per lexer token
zshrs --dump-ast FILE        # parser AST as a canonical S-expression
zshrs --dump-wordcode FILE   # wordcode emitter output (EPROG / WORDS / WC[i] / STRS)
zshrs --dump-zwc ZWCFILE [FN]  # inspect a compiled .zwc (list, or one function)
                             # FILE may be `-` for stdin on the dumpers above
zshrs --disasm ...           # print fusevm opcodes for each compiled unit
                             # before the VM runs it (execution continues)
zshrs --lsp                  # LSP server over stdio
zshrs --dap HOST:PORT        # DAP debugger; TCP connect-back to IDE listener
zshrs --dap                  # DAP debugger over stdio (executable-spawned clients)
zshrs --dump-reflection      # JSON dump of builtins / keywords / options
zshrs --dump-reference-html # the same corpus as HTML chapter sections
                             # (one <article> per name)
zshrs --names                # every canonical name --docs knows, one per line
zshrs --gen-docs [PATH] [--out DIR]
                             # Markdown module docs for each shell source
                             # under PATH (default .), written to DIR
                             # (default docs/)
zshrs --tiers FILE           # run the script, then report which fusevm
                             # execution tier took each chunk
zshrs --prewarm-autoloads [DIR ...]
                             # compile every _* completer on $fpath (or
                             # DIR) into ~/.zshrs/autoloads.rkyv; prints
                             # a one-line JSON summary
zshrs --csh-translate FILE|- # print the zsh translation of a csh script
zshrs --fish-translate FILE|- # print the zsh translation of a fish script
zshrs --ztest [-j N] [-q] [PATH ...]
                             # run the builtin unit-test framework
zshrs --dump-plugins         # JSON dump of the plugins the last recorded
                             # session sourced, grouped by manager (zinit /
                             # oh-my-zsh / prezto / antidote / antigen /
                             # zplug); the daemon fills plugins.db from each
                             # recorder shard, so it is empty until one is
                             # ingested; feeds the IDE's External Libraries view
zshrs --docs                 # the reference book: the zshrs manual,
                             # the language reference (docs/reference.html;
                             # not in a crates.io build, which
                             # leaves it out for the size limit)
                             # and the whole zsh manual (every
                             # builtin, option, parameter, expansion,
                             # widget, completion style, module), paged in
                             # the terminal (j/k pages, ]/[ chapters, }/{
                             # parts, t contents, / search, ? keys); every screen
                             # has the logo, a page / topics / chapter
                             # status box and a key line, as `stryke docs`
zshrs --docs <name>          # render the LSP hover card for <name>, or its
                             # manual entry (widgets, styles, flags, …)
                             # (--color always|never forces ANSI on or off)
zshrs --docs --toc | --list | --search PAT | <page>
                             # print the contents, the topics, the
                             # matching topics, or one page of the book
zshrs --fmt [-w] [-t] [-i N] [FILE…]
                             # format zsh source: block-structure
                             # reindent + idiomatic spacing (dedupe
                             # runs; a;b → a; b, a&&b → a && b,
                             # a|b → a | b, cmd& → cmd &, x;; → x ;;,
                             # f () → f(), bare then/do join onto
                             # the opener as '; then'/'; do' per the
                             # zsh + OMZ style guides), heredoc-safe,
                             # idempotent. Indent defaults to 4
                             # spaces per level; editor tabSize and
                             # CLI -i N override explicitly.
                             # stdin→stdout with no files; -w rewrites
                             # in place; -i sets indent width (default
                             # 4); -t indents with tabs
```

The editor-integration flags (`--lsp`, `--dap`, `--dump-reflection`,
`--dump-plugins`, `--docs`, `--fmt`) dispatch from `bins/zshrs.rs` into
`src/extensions/lsp.rs`, `dap.rs`, `plugin_cache.rs`, `docs_book.rs` and
`fmt.rs`. The LSP and DAP modules are dependency-free additions
(no `lsp-server` / `lsp-types` / `dap-types` crates) — Content-Length
framing + JSON-RPC are hand-rolled on top of `serde_json` to keep the
default build lean.

### LSP capabilities (`zshrs --lsp`)

| Capability                          | Trigger                                  |
|-------------------------------------|------------------------------------------|
| `completion`                        | builtins, keywords, options, special vars, in-file functions **plus live compsys matches** — the same `_git` / `_docker` / `_ssh` completers a Tab press drives, so `git ch` completes `checkout` and `git checkout ` lists branches (see `docs/IN_EDITOR_COMPSYS_COMPLETION.md`). Writing a completer is covered too: inside an `_arguments` spec, the action field offers completer names and the inline action forms (`(list)`, `((val\:desc))`, `->state`) |
| `hover`                             | markdown cards for builtins / keywords / options / special vars |
| `definition` / `references`         | function names declared in the open document |
| `documentHighlight`                 | same scan as references                  |
| `documentSymbol`                    | `function foo`, `foo()`, `alias`, `local`/`typeset`/`export` |
| `foldingRange`                      | `{ … }` / `do … done` / `case … esac` blocks + ≥3 `#` comment runs |
| `rename` (with `prepareRename`)     | word-boundary aware replace across document |
| `semanticTokens/full`               | comment / string / number / keyword / variable / function classes |
| `formatting`                        | full syntax-aware reindent + idiomatic spacing (`src/extensions/fmt.rs`, same engine as `--fmt`): if/fi, do/done, case arms, `{ }`, `( )`, `[[ ]]`, continuations; whitespace dedupe and canonical `;` `&&` `\|\|` `\|` `&` `;;` spacing with quote/`${…}`/fd-redirect/glob-pattern guards; heredoc bodies verbatim |
| `publishDiagnostics`                | brace + block matching, unclosed strings, lights up on `didOpen` / `didChange` / `didSave` |

Trigger characters for completion: `$`, `{`, `-`, `:`. Optional
`ZSHRS_LSP_LOG=<path>` env var dumps every request/response for debugging.

Compsys completion reads the recorded environment from the canonical
rkyv shard (`~/.zshrs/images/*-recorder.rkyv`) — `compdef` map, `fpath`,
autoload stubs, `zstyle` — so it needs `zshrs-recorder` to have run at
least once; without a shard the LSP still completes everything else in
the table above. Completers that shell out (`git for-each-ref` behind
`git checkout <tab>`) run with their subprocess killed at the request
deadline, and never inherit the editor's stdin/stdout.

### DAP capabilities (`zshrs --dap [HOST:PORT]`)

Two transports, same DAP server: `--dap HOST:PORT` connects back to the IDE's
TCP listener (JetBrains; keeps stdout free for the script), while bare `--dap`
serves DAP over stdio for clients that spawn the adapter as an executable
(e.g. VS Code's `DebugAdapterExecutable`).

| Request                               | Behaviour                               |
|---------------------------------------|-----------------------------------------|
| `initialize` / `configurationDone`    | capability advertisement (configurationDone, evaluate-for-hovers, terminate), emits `initialized` event |
| `setBreakpoints`                      | line breakpoints stored per canonical path (matched against the launched program), ack with `verified: true` |
| `setExceptionBreakpoints` / `source`  | acked, no effect                        |
| `launch`                              | runs `<program>` **in-process** with `args` as `$@`, `cwd` applied; the compiler emits `BUILTIN_SET_LINENO` at every top-level statement and its handler calls `dap.rs::check_line`, which pauses the executor on a matching breakpoint; `stopOnEntry` pauses at the first statement |
| `threads` / `stackTrace`              | one thread, one frame (the launched program at the current `$LINENO`) |
| `scopes` / `variables`                | three scopes: Locals (ref 1), Specials (ref 2, zsh special parameters), Environment (ref 3) |
| `evaluate`                            | runs `zshrs -c <expr>` in a fresh process, returns stdout (stderr on failure); does not see the paused script's locals |
| `continue`                            | resumes the paused executor          |
| `next` / `stepIn`                     | resumes and pauses at the next top-level statement (no frame-depth tracking) |
| `stepOut`                             | resumes, same as `continue`          |
| `pause`                               | pauses at the next statement, emits `stopped { reason: "pause" }` |
| `disconnect` / `terminate`            | quits the script; after `launch`, a watchdog ends a debuggee blocked in a child when `terminateDebuggee` is true (the default) |
| program stdout / stderr               | fd 1 / fd 2 captured and streamed as DAP `output` events |
| script exit                           | `exited { exitCode }` then `terminated` |

Remaining work: a multi-frame call stack (`stackTrace` synthesizes one frame;
walk-back needs funcstack reflection), step-out and step-over with frame depth,
and `evaluate` against the paused executor's scope.

### JetBrains plugin (`editors/intellij/`)

```sh
cd editors/intellij
JAVA_HOME=$(/usr/libexec/java_home -v 17) ./gradlew buildPlugin
# → build/distributions/zshrs-intellij-<version>.zip
```

Install via *Settings → Plugins → ⚙ → Install Plugin from Disk…*.

Plugin features:

- **File types**: `.zsh` + every dot-rc (`.zshrc`, `.zshenv`, `.zlogin`,
  `.zlogout`, `.zprofile`, `.zpreztorc`).
- **Hand-rolled lexer** with 45 independently-themeable color slots
  (*Settings → Editor → Color Scheme → zshrs*).
- **LSP client** auto-starts `zshrs --lsp` on first file open. Hover,
  completion, goto-definition, references, rename, document symbols,
  semantic tokens, folding, formatting, diagnostics — all wired.
- **Run configurations** with toggles for `-f`/`-x`/`-v`/`--disasm`/
  `--dump-ast` and a compat-mode picker (`zsh` / `bash` / `ksh` /
  `posix` / default `zshrs`).
- **Debugger** over DAP TCP socket: line breakpoints from the gutter,
  step over/into/out/pause, frames panel with source navigation,
  variables panel (scalars + arrays + assoc arrays), Evaluate dialog,
  Console streaming program stdout in real time.
- **Reflection tool window** (right edge) — left-click any name to open
  the ANSI-rendered `zshrs --docs <name>` card.
- **Settings → Tools → zshrs** — point at a non-PATH `zshrs` binary, set
  LSP extra args + env, configure file extensions, control auto-restart.

Requires a paid JetBrains IDE on 2025.2+ (RustRover, IDEA Ultimate,
GoLand, PyCharm Pro, WebStorm, RubyMine, PhpStorm, CLion, Rider,
DataGrip, Aqua) because the platform LSP API is not in Community
editions.

### Other LSP / DAP clients

The stdio LSP and TCP DAP servers are protocol-conformant — any
LSP/DAP client works:

```toml
# Helix — ~/.config/helix/languages.toml
[language-server.zshrs]
command = "zshrs"
args = ["--lsp"]

[[language]]
name = "bash"
language-servers = ["zshrs"]
file-types = ["zsh", "zshrc", "zshenv", "zlogin", "zlogout", "zprofile"]
```

```lua
-- Neovim (nvim-lspconfig style)
require("lspconfig").configs.zshrs = {
  default_config = {
    cmd = { "zshrs", "--lsp" },
    filetypes = { "zsh", "sh" },
    root_dir = function() return vim.fn.getcwd() end,
  },
}
require("lspconfig").zshrs.setup({})
```

```jsonc
// VS Code — keybindings.json + a small extension that spawns `zshrs --lsp`
// over stdio works the same as any LSP-backed extension.
```

See [`editors/intellij/README.md`](editors/intellij/README.md) for the
JetBrains plugin's full architecture, debugger internals, and limitation
list.

---

## [0x0D] NATIVE RUST PLUGINS

Every shell before zshrs runs plugins as interpreted scripts. zshrs is
the first JIT-compiled Unix shell, and the first that **hosts plugins written
in a native compiled language** (Rust), loaded at runtime with no
recompile of the shell. A plugin is an ordinary `cdylib` the shell
`dlopen`s through a stable, versioned **C ABI** (the
[`znative`](znative/) crate). Nothing about Rust's unstable
layout, allocator, or panic ABI crosses the boundary — only
`#[repr(C)]` data.

```rust
// src/lib.rs — crate-type = ["cdylib"], deps: znative
use znative::{declare_plugin, Args, Host};
use std::os::raw::c_int;

fn rhello(host: &Host, args: &Args) -> c_int {
    let pwd = host.getvar("PWD").unwrap_or_default();
    host.print(&format!("hello, {} (pwd={pwd})\n", args.rest().join(" ")));
    0
}

declare_plugin! {
    name: "hello",
    version: "0.1.0",
    builtins: { "rhello" => rhello },
}
```

```bash
cargo build                              # → target/debug/libhello.dylib (.so on Linux)

# Inside zshrs:
zmodload -R ./target/debug/libhello.dylib   # load
zmodload -R                                  # list loaded plugins
rhello world                                 # native command, no fork, no interpreter
zmodload -uR hello                           # unload by name
```

Plugin commands resolve after real builtins and shell functions, before
PATH lookup — the same slot zsh uses for `zmodload -ab` autoloaded
builtins. The host API a plugin can call back through: `print`, `eval`
(run shell code), `getvar` / `setvar` (shell scalars), `getfunction` /
`addfunction` (read a function's deparsed body / define one — also
deparse-as-a-service), and `register_builtin`.

### Installing plugins with `znative`

`zmodload -R` is the primitive; **`znative`** is the package manager built
on it. One line per plugin in your `.zshrc` — it installs on the first
shell start (clone → `cargo build --release` for native plugins →
`zmodload -R`) and then loads from a content-addressed store, zero-network,
every start after:

```bash
znative load MenkeTechnologies/zshrs-forgit    # native (Rust) plugin, self-installing
znative load zsh-users/zsh-autosuggestions     # zsh script plugins work too
```

Sources also take `github:owner/repo`, `git+URL@ref`, and `path:DIR`.
Manage the store with `znative list` / `info` / `update` / `remove`. Full
reference: [`docs/ZNATIVE.md`](docs/ZNATIVE.md).

Plugins can also provide **native (Rust) completions** — a
`completions:` block in `declare_plugin!` wires a Rust generator into
zsh's completion system (compsys), so `mycmd <TAB>` runs your Rust code to
produce candidates. See [`examples/plugin-complete/`](examples/plugin-complete/).

**Porting existing zsh plugins:** [`docs/PORTING_ZSH_PLUGIN.md`](docs/PORTING_ZSH_PLUGIN.md)
is a construct-by-construct zsh→Rust guide, worked end-to-end on
[**forgit**](examples/plugin-forgit/) (the git+fzf plugin, ported
command-for-command: `ga glo gd gcf gclean gss gcp grh gi`) and — for the
harder *self-reentrant* case — [**git-fuzzy**](examples/plugin-git-fuzzy/)
(fzf calling back into the tool per keystroke, with a `--listen` live-reload
watcher).

### vs bash / zsh native plugins

Native runtime plugins aren't new — bash `enable -f file.so name` and zsh
`zmodload` both load native builtins. The difference is the *interface*:

|                    | script plugin (`.zsh`) | bash `enable -f` / zsh module | zshrs Rust plugin |
| ------------------ | ----------------- | ----------------- | ----------------- |
| Artifact           | `.zsh` (interpreted) | `.so` built in the shell's tree | `.dylib`/`.so` `cdylib` |
| Build against      | nothing (sourced) | the shell's **private** internal headers | published `znative` crate |
| Stable ABI         | n/a | **none** — welded to one shell build, no version gate | versioned, load-time checked |
| Distribution       | a file to source | rebuild per shell release | one crates.io SDK crate |
| Speed              | interpreted | native | native |
| Third-party viable | yes (scripts only) | **rare** (needs shell source) | **yes** (`cargo add`) |

bash and zsh load native code only through their **internal** C APIs — you
compile against the shell's private headers, with no stable ABI and no
version gate, so a plugin is welded to one build and can crash a
mismatched one. That's why neither has meaningful third-party native
plugins. zshrs exposes a stable, published, versioned ABI (`cargo add
znative`), version-gated at load — first shell to make its
native-plugin interface an independently-published ABI package instead of
its own build-tree internals.

A runnable example lives in [`examples/plugin-hello/`](examples/plugin-hello/).
Full guide: [`docs/PLUGINS.md`](docs/PLUGINS.md); package manager: [`docs/ZNATIVE.md`](docs/ZNATIVE.md).

---

## [0x0E] EMBEDDING

The library crate is `zsh`. One function runs a program from Rust and
returns its output (Unix only):

```rust
pub fn run_program(src: &str, input: &str) -> Result<String, String>
```

- Each call forks a child that runs `src` like `zsh -f -c src`: not
  interactive, no ZLE, no job control, and no startup file read, not even
  `/etc/zshenv` (which `zsh -f` still reads). `$0` is `zshrs` and
  `$ZSH_EXEPATH` is unset, since the running executable is the host's.
  Every call starts from a clean shell (unless the host runs zshrs
  in-process; see below); nothing it sets survives into the next call.
- `input` is the program's stdin (fd 0); `read` and external commands see it.
- Returns everything written to stdout (fd 1) by builtins and external
  commands alike. Nothing reaches the host's terminal.
- Exit status 0, including an explicit `exit 0`, returns `Ok(stdout)`. A
  nonzero status (parse error, failed last command, `exit N`) or death by a
  signal returns `Err` naming the status or signal, followed by the
  program's stderr.
- Callable from any thread; concurrent calls run in parallel, each in its
  own process.
- The call returns once every process holding the program's stdout or
  stderr has closed it, as `$(…)` does: a background job that keeps them
  open delays the return.
- Unix only: it is built on `fork()`.

**Fork safety.** The child is a fork of the host without `exec`, and
`fork()` copies only the calling thread: a lock another host thread held at
that instant stays locked in the child, and the child hangs if it takes it.
`src/embed.rs` lists what `run_program` does about each lock it can reach.
What remains is up to the host:

- **`std::env::set_var` on another thread.** Rust's environment functions
  share one process-wide lock, which `set_var` holds for writing. The child
  reads variables with `std::env::var` while starting up, so a fork taken
  during a concurrent `set_var` hangs the child on that lock. The parent's
  own snapshot of the environment, taken as the call starts, races the same
  write. Do not modify the environment while a call can be starting.
- **A custom `#[global_allocator]`.** The system allocators (macOS
  libmalloc, glibc malloc) reset their locks across `fork()`; the child
  allocates from its first line on, so an allocator that does not do the
  same can hang it.
- **More than one `tracing` dispatcher.** The child installs a no-op
  dispatcher, so no event reaches the host's subscriber. But once the host
  has registered more than one dispatcher, registering a new callsite takes
  tracing-core's dispatcher-list lock, which another host thread may have
  held at fork time.
- **The panic hook and NSS.** The child replaces the panic hook with
  `std::panic::set_hook`, which takes the hook lock for writing; a host
  thread that was panicking at fork time held it. Without an inherited
  `$HOME`, shell startup (`ShellExecutor::new`) looks up the home directory
  through `getpwuid`, whose NSS / libinfo internals have their own locks; a host thread
  inside `getpwuid` or `getpwnam` at fork time can hang the child there.
- **A host that also runs zshrs in-process.** zshrs keeps parameters,
  options, aliases and functions in process-wide tables. `run_program`
  isolates calls only because the host never touches those tables; a host
  that runs zshrs code itself hands its state to every child (which then
  no longer starts from a clean shell), and a lock on those tables held by
  another host thread at fork time can hang the child.

```rust
let out = zsh::run_program(r#"read name; print "hello, $name""#, "world\n")?;
assert_eq!(out, "hello, world\n");
```

---

## [0xFF] LICENSE

MIT — Copyright (c) 2026 [MenkeTechnologies](https://github.com/MenkeTechnologies)

zshrs's own code is MIT. `src/ported/` is a port of the zsh C source and
`vendor/zsh/` is bundled from zsh, so those parts also carry zsh's licence
(copyright the Zsh Development Group), and four bundled completion functions
are GPL. The licence text and the file list are in [NOTICE.md](NOTICE.md),
which ships with every distribution.

Original-authorship record + portability stance:
[CREATORS.md](CREATORS.md). Maintainer governance + protected
invariants: [MAINTAINERS.md](MAINTAINERS.md).

**This is a legacy, not a battle.** The canonical register of what
originated here is [docs/INVENTIONS.md](docs/INVENTIONS.md) —
twenty-nine entries, each filtered by three tests: it exists in
the tree with a name you can type, no other shell does the thing
at all (with the near misses named), and it is an idea another
project could inherit rather than a file layout or a flag. The
same document lists what was cut and why, including claims that
did not survive a prior-art check. The synthesis it covers
(compiled-shell architecture with both bytecode and native code
persisted, recorder-owns-rebuild AOP intercept, purity analysis
splitting cacheable config from replayed config, the singleton
daemon owning every mutation, session-persistent supervised jobs
with bidirectional ptmx attach, cross-shell pub/sub + named-lock
builtins, bytecode-level value lineage, AOP advice as a shell
primitive, a stable published plugin ABI) is prior art for the
shell-design commons under the MIT grant.
Future shells — bash, fish, nushell, elvish, oil, xonsh, murex,
projects that don't exist yet — should inherit any of it. The
protected invariants in `MAINTAINERS.md` guard upstream
identity, not the ideas.

**Ports must credit zshrs as the invention source in their
docs** — a one-line attribution in your README / design doc /
release notes. Suggested wording:

> Inspired by / ported from
> [zshrs](https://github.com/MenkeTechnologies/zshrs) by
> MenkeTechnologies.

Ideas can't be copyrighted so this is an ask, not an
MIT-enforced clause; honoring it keeps the legacy traceable.
See [CREATORS.md § Legacy](CREATORS.md#legacy) +
[§ Attribution expectation](CREATORS.md#attribution-expectation)
for the full list + suggested forms.
