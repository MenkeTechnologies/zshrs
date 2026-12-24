# zsh's own parameters are ordinary, unset variables in fish.
for v in SECONDS RANDOM OPTIND OPTARG UID EUID GID EGID PPID LINENO HISTSIZE SAVEHIST HISTCMD WORDCHARS TMPPREFIX NULLCMD READNULLCMD FUNCNEST OSTYPE MACHTYPE VENDOR CPUTYPE TTY TTYIDLE MAILCHECK LOGNAME OLDPWD TIMEFMT ARGC ZSH_VERSION ZSH_NAME ZSH_PATCHLEVEL ZSH_ARGZERO ZSH_SUBSHELL ZSH_EVAL_CONTEXT TRY_BLOCK_ERROR TRY_BLOCK_INTERRUPT FIGNORE PSVAR MODULE_PATH PS1 PS2 PS3 PS4 PROMPT PROMPT2 RPS1 RPROMPT SPROMPT IFS KEYTIMEOUT LISTMAX LOGCHECK WATCH WATCHFMT HISTCHARS histchars FPATH CDPATH MANPATH MAILPATH USERNAME HOST KEYBOARD_HACK PROMPT_EOL_MARK REPLY BAUD COLUMNS LINES TERM HOME USER SHLVL PWD PATH LANG SHELL commands functions options aliases parameters module_path prompt psvar signals fignore cdpath fpath manpath mailpath watch pipestatus status argv ENV STTY TERMINFO DIRSTACKSIZE ZDOTDIR ZSHRS_VERSION zsh_eval_context zle_bracketed_paste zsh_scheduled_events
 if set -q $v; echo -n "$v=set "; end; end; echo
echo "$LOGNAME|$OLDPWD|$FPATH|$TTY|$HOST|$SECONDS"; count $FPATH $LOGNAME
env | string match -rg '^((?:LOGNAME|OLDPWD|FPATH|TTY|HOST|SECONDS|PPID|LANG|HOME|TERM)=.*)' | sort
function f; set SECONDS 5 6; echo $SECONDS; set HOME /x; set LANG C; end; f; echo "[$SECONDS] $HOME $LANG"
set PPID 7; echo $PPID; set -a PPID 8; count $PPID; set -gx PPID 1 2; env | string match 'PPID=*'; echo $PPID[2]
function g; set -lx FPATH a b; env | string match 'FPATH=*'; end; g; LOGNAME=zz env | string match 'LOGNAME=*'
set n RANDOM; set $n q; echo $$n $RANDOM; set -q RANDOM; echo $status; set -e RANDOM; set -q RANDOM; echo $status
set path 1 2; set | string match 'path*'; set -g TERM dumb; echo $TERM; set -gx HOME /tmp; echo ~ $HOME; set COLUMNS 40; echo $COLUMNS
set -gx FIGNORE 1 2; env | string match "FIGNORE=*"; set LINENO x; echo $LINENO
