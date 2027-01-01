# The fish drop-in (`zshrs --fish`)

`zshrs --fish` runs fish syntax with fish's behaviour. The reference is fish 4.10.

Input (`-c` strings, script files, stdin, prompt lines and startup files) is parsed
whole by `src/extensions/fish/` and rewritten into zsh text that the ordinary engine
runs, so fish scripts get the bytecode VM and the native line editor. A script is
parsed before anything runs: a syntax error anywhere prevents the first command
(status 127), as in fish.

- [Starting it](#starting-it)
- [Startup files](#startup-files)
- [Variables and expansion](#variables-and-expansion)
- [Control flow and functions](#control-flow-and-functions)
- [Builtins](#builtins)
- [Events](#events)
- [Jobs and pipelines](#jobs-and-pipelines)
- [Errors and tracing](#errors-and-tracing)
- [At the prompt](#at-the-prompt)
- [Tab completion](#tab-completion)
- [What uses an installed fish](#what-uses-an-installed-fish)
- [Known differences](#known-differences)
- [How it is checked](#how-it-is-checked)

## Starting it

```sh
zshrs --fish                      # interactive
zshrs --fish script.fish a b      # a script; $argv is a b
zshrs --fish -c 'set l a b; count $l'
zshrs --fish-translate FILE|-     # print the zsh translation
ln -s /path/to/zshrs ~/bin/fish   # the name `fish` selects the mode too
```

A binary started as `-fish` is a login shell, so the link can be listed in
`/etc/shells` and used with `chsh`.

The options are fish's. After `zshrs --fish` the shared zsh options (`-o NAME`,
`--no-rcs`) are accepted too, and an unknown option is reported by zshrs; started as
`fish`, in fish's words:

| option | meaning |
|---|---|
| `-c`, `--command` | run a command; may be repeated |
| `-C`, `--init-command` | run a command after the configuration, before the rest; may be repeated |
| `-N`, `--no-config` | read no startup files |
| `-n`, `--no-execute` | parse the script without running it |
| `-P`, `--private` | private mode: history is neither read nor written |
| `-i`, `-l`, `-v` | interactive, login, version |
| `--features LIST` | feature flags, as in `$fish_features` |

- **`-f` depends on the name.** After `zshrs --fish` it means `--no-config`. When the
  shell is started as `fish` it is fish's own `-f`, `--features`.
- `--no-config` is also private mode and turns universal variables off, as in fish.
- The profiling options (`--profile`, `--profile-startup`, `--print-rusage-self`) are
  refused with a message and the command still runs.

## Startup files

Read for every invocation, not only interactive ones, unless `--no-config` is given:

1. `conf.d/*.fish` of the user directory (`~/.config/fish`, or
   `$XDG_CONFIG_HOME/fish`), then of the system directory (`$__fish_sysconf_dir`:
   `/etc/fish`, or the installed fish's own), then of `$__fish_vendor_confdirs`. Names
   are sorted within a directory, and only the first file of each name is read.
2. `config.fish` of the system directory.
3. `config.fish` of the user directory.

An error in one of them names the file and line.

## Variables and expansion

Every variable is a list.

```fish
set l 1 2 3 4
echo $l[2..3]        # 2 3
echo $l[-1..1]       # 4 3 2 1
echo "[$l[9]]"       # []
echo $l.txt          # 1.txt 2.txt 3.txt 4.txt
set l 1 2
echo {a,b}$l         # a1 b1 a2 b2
```

**Expansion**

- An unquoted `$x` keeps empty elements, and is no word when unset. `"$x"` joins with a
  space.
- An index outside the list selects nothing. A range that starts outside is clamped, and
  runs backwards when only its start is negative.
- A word with several lists and brace groups multiplies out in fish's order: command
  substitutions vary slowest (leftmost first), then variables (the last slowest), then
  brace groups.
- A brace group with no `,` and no variable directly in it is literal text (`{a}`, `{}`).
  In a live group blanks are allowed and trimmed at the ends of each alternative
  (`{a, b}`).
- `(cmd)` and `$(cmd)` split on newlines only; empty output is no word, and
  `(cmd | string collect)` stays one word.
- A substitution runs in the current shell: a `cd`, a global and a function made inside
  it stay afterwards; its `set -l` names do not.
- An unmatched wildcard skips the command with status 124; a `for` or `set` list
  becomes empty.

**Scopes (`set`)**

- `-l` is local to its block, function or script, and is invisible to the functions that
  scope calls (a `--no-scope-shadowing` function sees it). `-f` is function scope, `-g`
  global, `-U` universal.
- A scopeless `set` changes the variable where it exists. Otherwise it makes one local to
  the function, or a global outside any function.
- `set NAME[…]` pads with empty elements; `set -e NAME[…]` drops the indexes in range.
- An assignment that works leaves `$status` as it was.
- Contradicting options (two scopes, `-x` with `-u`) are refused with status 2.
- Universal variables are kept in fish's own `fish_variables` file, shared with fish.

**Exporting**

- A path variable (a name ending in `PATH`, `LANGUAGE`, or one set with `--path`) is
  split on `:` when set or imported, and joined with `:` in `"$x"` and in the
  environment. Other lists are exported joined with a space.

**Names**

- Names that are special only in zsh (`path`, `options`, `PPID`, `LINENO`, `SECONDS`,
  `PS1`, `HISTSIZE`, …) are ordinary variables, so `for path in $list` does not touch
  `$PATH`.

## Control flow and functions

`if`/`else if`, `while`, `for`, `switch`/`case`, `begin`, `and`/`or`/`not`, `&&`/`||`/`!`
and the redirections (`2>&1`, `&>`, `>?`, `<?`) work as in fish.

- A `switch` value that expands to more than one word is an error with status 2. In a `case` pattern `\*` is a
  literal star.
- A `for`, `begin` or `switch` that runs no command leaves `$status` as it was.
- `return` and `exit` bring a number outside 0–255 into range as fish does (`return 300`
  gives 255).
- `exit` or `return` inside a command substitution ends the shell or the function.
- `function` takes `-a`/`--argument-names`, `-d`, `-w`, `-V`, `--no-scope-shadowing` and
  the `--on-…` options. A function starts with the caller's `$status`.
- Functions autoload from `$fish_function_path`, also when named by a variable (`$f`).
- The name of a directory alone (`/etc`, `..`, `~/src`, `sub/`) changes to it.

## Builtins

These run in the shell process and take fish's options through one port of its option
parser, so a wrong option is reported in fish's words.

| area | commands |
|---|---|
| text and data | `string`, `math`, `path`, `count`, `contains`, `random`, `printf`, `echo` |
| variables and input | `set`, `read`, `argparse` |
| tests | `test`, `[` (fish's expression grammar), `status`, `type` |
| functions and code | `functions`, `function`, `source`, `eval`, `alias`, `abbr`, `builtin`, `command` |
| events and jobs | `emit`, `block`, `jobs`, `fg`, `bg`, `wait`, `disown`, `ulimit` |
| line editor | `bind`, `commandline`, `complete`, `history`, `set_color` |

- `eval` runs its text where it stands: a `return` in it leaves the function around it, a
  `break` or `continue` the loop.
- `string -r` uses `fancy-regex`, with PCRE2's rules for repeated replacement.
- `set_color` writes the escape sequences fish writes, reduced to 256 or 16 colours when
  the terminal lacks 24-bit colour.
- `builtin NAME` runs fish's builtin. A zsh builtin fish does not have (`print`,
  `typeset`, `zstyle`, …) is an unknown command, free for a function or a program.
- fish's own functions (`cdh`, `funcsave`, `vared`, `fish_add_path`, …) load from the
  installed fish on first use.

## Events

```fish
function greet --on-event ping
    echo got $argv
end
emit ping 1 2        # got 1 2
```

`function` takes `--on-event`, `--on-variable`, `--on-signal`, `--on-job-exit` and
`--on-process-exit`. Handlers run after the current job. `fish_prompt`, `fish_preexec`,
`fish_postexec` and `fish_exit` fire at their points in the prompt cycle: the exec events
get the line as typed, `fish_exit` the status. `block` holds events back until the end of
the scope it is in, or with `--global` until `block --erase`; what it held then runs.

## Jobs and pipelines

No command of a pipeline or background job starts unless all of them are there:

```fish
touch f | nosuch     # status 127, and no file f
```

An unknown command runs the user's `fish_command_not_found`, in the shell itself. A
program that cannot be executed is reported with fish's reason and status. An unhandled
SIGHUP ends the shell with status 129.

## Errors and tracing

Errors are in fish's format: the file and line, the source line with a caret under the
word, and the functions, substitutions and sourced files it happened in.

```
fish: Unknown command: nosuch
fish: 
function in; nosuch; end; function out; in; end; out
             ^~~~~^
in function 'in'
in function 'out'
```

These reports go to the shell's own standard error, so `nosuch 2>/dev/null` still
reports, as in fish. `status print-stack-trace` prints the same stack.

`set fish_trace 1` writes each command to standard error before it runs.

## At the prompt

- **Prompt.** `fish_prompt`, `fish_right_prompt` and `fish_title` drive it. They run in
  the shell, not a subshell, and see the status and pipeline statuses of the last line.
- **Editing.** Autosuggestions and syntax highlighting are on; bracket and quote
  auto-pairing is off, since fish does not do it.
- **Abbreviations** expand as they are typed (Space, Enter, `;`, `|`, `&`, `<`, `>`,
  `)`), with `--position`, `--command`, `--regex`, `--function` and `--set-cursor`.
  History keeps the expansion. In a script they do nothing.
- **Key bindings.** `bind` maps keys to fish function names or command strings, and
  `commandline` works inside them. User bindings are kept apart from the presets, which
  are fish's own emacs and vi sets.
- **History** keeps each line as typed. `history` has `search`, `delete`, `clear`,
  `save`, `merge` and `append`, and colours lines with the `fish_color_*` variables.
  `$HISTFILE` is neither read nor written.
- **Theme.** fish's default theme is loaded unless `--no-config` is given.
- **Terminal.** Prompt marks, titles, startup queries and keyboard protocols are fish's;
  see [Terminal shell integration](../README.md#terminal-shell-integration-osc-133--osc-7--osc-2).

## Tab completion

Arguments are completed from fish definitions: `complete` lines in the startup files,
`<cmd>.fish` files on `$fish_complete_path`, and the scripts fish ships. A command no
fish definition covers gets zsh's completer.

**What is completed**

- Options, `--wraps` chains, `-n` conditions and `-a` lists, `--opt=value`, and fuzzy
  matches in fish's ranking (`-v` offers `--verbose`).
- Command names with descriptions, `$variables` with their values, and `~user`.
- Paths a directory at a time (`s/e/f` gives `src/extensions/fish…`), through variables,
  wildcards and braces. `cd` completes directories, through `$CDPATH`.
- Words inside an open quote, after a redirection, inside `(…)`, and after
  `and`/`or`/`not`/`begin`.

**The pager**

| key | effect |
|---|---|
| TAB | show the list (at first at most half the rows), then all of it, then select the first match |
| TAB, arrows / Shift-TAB | move / move back |
| Enter | take the selection without running the line |
| Escape | put back the word as typed |
| Shift-TAB with no list | open the pager with a `search:` field that filters as you type |

Colours come from the `fish_pager_color_*` variables. The completion dump is
`$ZSHRS_HOME/fish.zcompdump`.

## What uses an installed fish

fish 4 keeps its functions and completion scripts inside its binary. zshrs reads them
from the `fish` on `PATH` and caches them under `$ZSHRS_HOME/fish-data`. Without one the
language and the builtins above still work, a plain prompt is used, and only the
function and completion files on the search paths are found.

## Known differences

| case | fish | `zshrs --fish` |
|---|---|---|
| `cmd 12>file` (descriptor 10 and up) | the command gets the descriptor | the file is opened, the command does not get it |
| `set LANG a b` | two elements | one value |
| `exit N` in a `fish_exit` handler | the shell's exit status is kept | `N` replaces it |
| `--on-variable` handler run by `set -e` | sees the previous `$status` | sees 0 |
| substitutions in a pipeline with an unknown command | are run | are not run |
| `return` in a block or `eval` piped onward | leaves the function | ends only that stage |
| `$pipestatus` read in a function at the head of a pipeline | the caller's statuses | a single status |
| `argparse` inside a block | its variables are local to the block | they are set for the whole function |
| an unexported local over an exported global | hides it from commands | commands see the global |
| exporting a name that starts with a digit | exported | not exported |
| `$fish_trace` | traces every function | functions defined before the shell first met the name are not traced inside |
| universal variable erased by another shell | removed at once | stays in a shell that already has it |

Changes to universal variables made by other shells are picked up at the next prompt.
Some regular-expression error messages are worded differently. Entries with more detail
are in [`BUGS.md`](BUGS.md).

## How it is checked

- `cargo test --test fish_parity` runs the scripts in `tests/data/fish_parity/` and the
  lines in `tests/data/fish_one_liners.txt` through both shells and compares them. Where
  fish is not installed the comparisons are skipped.
- `parity-fuzz --shell fish --count 3000 --verify 3` compares generated programs. CI runs
  it against a pinned fish release with an empty baseline.
