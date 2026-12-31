builtin setopt bsd_echo no_banghist no_multios no_equals interactive_comments no_shwordsplit no_ksharrays
__fish_echo() {
  local nl=1 sep=' ' esc= a i c out
  while (( $# )); do
    a=$1
    if [[ $a == -- ]]; then builtin shift; break; fi
    [[ $a =~ '^-[nseE]+$' ]] || break
    for (( i = 2; i <= ${#a}; i++ )); do
      c=${a[i]}
      case $c in n) nl= ;; s) sep= ;; e) esc=1 ;; E) esc= ;; esac
    done
    builtin shift
  done
  out=${(pj.$sep.)@}
  # fish reads `\0` and up to three octal digits; zsh reads `\0` with up to three digits differently
  if [[ -n $esc ]]; then
    builtin setopt localoptions extendedglob
    # `\c` ends the output, newline included; an escape fish does not know is kept as written
    if [[ $out == *'\c'* ]]; then out=${out%%\\c*}; nl=; fi
    out=${out//(#b)\\([^abefnrtvxc0-7\\])/\\\\$match[1]}
    while [[ $out == (#b)(*)\\0([0-7](#c1,3))(*) ]]; do
      out=$match[1]\\x${(l:2::0:)${$(( [##16] 8#$match[2] ))#16#}}$match[3]
    done
  fi
  if [[ -n $esc ]]; then builtin print -n -- "$out"; else builtin print -rn -- "$out"; fi
  [[ -n $nl ]] && builtin print
  return 0
}
# where the running code is, for fish's error messages (fish/report.rs): the blocks it is
# in, its file (the script's, a sourced file's, a function's own), the command being
# run, the source a function or substitution came from, and the last expansion error
typeset -g __fish_tl=0 __fish_td=0 __fish_file=${ZSH_SCRIPT-} __fish_at= __fish_srcfn= __fish_src= __fish_xe=0 __fish_xerr=0 __fish_xa= __fish_xt= __fish_nf= __fish_nfile= __fish_handover= __fish_prompt_st=0 __fish_prompt_ps=0 __fish_ran=0
typeset -ga __fish_npa=()
typeset -g __fish_bt=
# `CMD || __fish_st VAR`: the status of CMD into VAR (where the text cannot say `$?`)
__fish_st() { local __s=$?; typeset -g $1=$__s; return $__s }
# `__fish_lm[NAME]=PARAM` that keeps the status (emit.rs `register`)
__fish_reg() { local __s=$?; __fish_lm[$1]=$2; return $__s }
_() { builtin print -rn -- "${(j::)@}" }
__fish_builtin_q() { local n; for n; do [[ -n ${(M)${(f)"$(__fish_builtin_names)"}:#$n} ]] || return 1; done }
# `builtin -n` and `builtin -q NAME…` (true when one of them is a builtin)
__fish_builtin_query() {
  local a query= names= n
  while [[ ${1-} == -?* ]]; do
    a=$1; builtin shift
    case $a in
      --) break ;;
      --query) query=1 ;;
      --names) names=1 ;;
      -h|--help|-*h*) __fish_print_help builtin; return 0 ;;
      -[qn]*) [[ $a == *q* ]] && query=1; [[ $a == *n* ]] && names=1 ;;
      *) builtin print -u2 -r -- "builtin: $a: unknown option"; return 2 ;;
    esac
  done
  if [[ -n $query && -n $names ]]; then
    builtin print -r -u2 -- 'builtin: invalid option combination, --query and --names are mutually exclusive'
    return 2
  fi
  if [[ -n $names ]]; then __fish_builtin_names; return; fi
  for n; do __fish_builtin_q $n && return 0; done
  return 1
}
__fish_command_query() {
  local quiet= all= find= n r=127
  local -a hits __fish_go __fish_ga
  __fish_getopt command +hasqv all=a help=h query=q quiet=q search=s -- "$@" || return
  for n in $__fish_go; do
    case $n in
      h) __fish_print_help command; return 0 ;;
      a) all=1 ;;
      q) quiet=1 ;;
    esac
  done
  for n in "${__fish_ga[@]}"; do
    hits=(${(f)"$(builtin whence -p ${all:+-a} -- $n 2>/dev/null)"})
    (( ${#hits} )) || continue
    r=0
    [[ -n $quiet ]] && return 0
    if [[ -n $all ]]; then builtin print -rl -- $hits; else builtin print -r -- $hits[1]; fi
  done
  return $r
}
__fish_pwd() {
  local o how=
  local -a __fish_go __fish_ga
  __fish_getopt pwd hLP help=h logical=L physical=P -- "$@" || return
  for o in $__fish_go; do
    case $o in
      h) __fish_print_help pwd; return 0 ;;
      *) how=$o ;;
    esac
  done
  # (fish counts the options as well)
  if (( ${#__fish_ga} )); then builtin print -u2 -r -- "pwd: expected 0 arguments; got $#"; return 2; fi
  builtin pwd ${how:+-$how}
}
breakpoint() {
  if (( $# )); then builtin print -u2 -r -- "breakpoint: expected 0 arguments; got $#"; return 2; fi
  return 1
}
# `$name[tokens]`: the elements fish's parse_slice (expand.rs) selects, stored in the
# array DEST. Usage: __fish_index DEST NAME 'TOKENS', or __fish_index DEST - 'TOKENS'
# VALUE… for a list that is not a named parameter ($argv). Negative indices count from
# the end; an index outside the list selects nothing; `a..b` runs in either direction,
# forced backwards when only `a` is negative and forwards when only `b` is, otherwise
# clamped to the last element (a range wholly past the end is skipped); an empty `a` is
# 1 for the first index, an empty `b` is -1.
# fish's feature flags (fish 4.9.3 crates/feature-flags METADATA), in fish's order:
# NAME GROUP READ-ONLY DESCRIPTION
__fish_feature_meta=(
  stderr-nocaret 3.0 1 '^ no longer redirects stderr (historical, can no longer be changed)'
  qmark-noglob 3.0 0 '? no longer globs'
  regex-easyesc 3.1 0 "string replace -r needs fewer \\'s"
  ampersand-nobg-in-token 3.4 0 '& only backgrounds if followed by a separator'
  remove-percent-self 4.0 0 '%self is no longer expanded (use $fish_pid)'
  test-require-arg 4.0 0 'builtin test requires an argument'
  mark-prompt 4.0 0 'write OSC 133 prompt markers to the terminal'
  ignore-terminfo 4.1 1 'do not look up $TERM in terminfo database (historical, can no longer be changed)'
  query-term 4.1 0 'query the TTY to enable extra functionality'
  omit-term-workarounds 4.3 0 'skip workarounds for incompatible terminals'
)
typeset -gA __fish_feature_flags=(stderr-nocaret on qmark-noglob on regex-easyesc on ampersand-nobg-in-token on remove-percent-self off test-require-arg off mark-prompt on ignore-terminfo on query-term on omit-term-workarounds off)
__fish_features() {
  local n g r d
  for n g r d in "${__fish_feature_meta[@]}"; do
    printf '%-23s %-3s %s %s\n' $n $__fish_feature_flags[$n] $g "$d"
  done
}
# fish's set_from_string (feature-flags lib.rs:220-251): comma-separated entries,
# `no-` inverts one, a name that is no feature is a group (`4.0`) or `all`, and a
# read-only feature never changes; an unknown name is ignored
__fish_features_apply() {
  builtin setopt localoptions extendedglob
  local s e name val n g r d
  for s; do
    for e in ${(s:,:)s}; do
      e=${${e##[[:space:]]#}%%[[:space:]]#}
      [[ -n $e ]] || continue
      if [[ $e == no-* ]]; then name=${e#no-} val=off; else name=$e val=on; fi
      for n g r d in "${__fish_feature_meta[@]}"; do
        if [[ -n ${__fish_feature_flags[$name]+x} ]]; then
          [[ $n == $name && $r == 0 ]] && __fish_feature_flags[$n]=$val
        elif [[ ( $g == $name || $name == all ) && $r == 0 ]]; then
          __fish_feature_flags[$n]=$val
        fi
      done
    done
  done
  __fish_pself=$$
  [[ $__fish_feature_flags[remove-percent-self] == on ]] && __fish_pself=%self
  return 0
}
# `status current-command` / `current-commandline`: the program name and nothing,
# except while an interactive line runs (fish reader.rs:6398-6402, 6428-6438)
__fish_status_command=fish
__fish_status_commandline=
# when jobs get a process group of their own: `interactive`, `full` or `none`
typeset -g __fish_job_control=interactive
# record subcommand $1 of `status`; a second one is an error
__fish_status_sub() {
  if [[ -n $sub ]]; then
    builtin print -u2 -r -- "status: $sub $1: options cannot be used together"; return 1
  fi
  sub=$1
}
status() {
  local o sub= mode= setmode= file level=1
  local -a __fish_go __fish_ga
  # (its own options end at the subcommand's name for `get-file -x` and the like as well)
  __fish_getopt status L:cbilfnhj:t help=h current-filename=f current-line-number=n filename=f fish-path=P is-block=b is-command-substitution=c is-full-job-control=F is-interactive=i is-interactive-job-control=I is-interactive-read=R is-login=l is-no-job-control=N job-control:=j level:=L line=n line-number=n print-stack-trace=t -- "$@" || return
  while (( $#__fish_go )); do
    o=$__fish_go[1]; builtin shift __fish_go
    case $o in
      h) __fish_print_help status; return 0 ;;
      L) level=$__fish_go[1]; builtin shift __fish_go
         if [[ $level != (|-|+)<-> ]]; then builtin print -u2 -r -- "status: $level: invalid integer"; return 2; fi
         if [[ $level == -* || ${#level} -gt 10 || $level -gt 2147483647 ]]; then builtin print -u2 -r -- "status: Invalid level value '$level'"; return 2; fi ;;
      j) __fish_status_sub job-control || return
         mode=$__fish_go[1] setmode=1; builtin shift __fish_go
         if [[ $mode != (full|interactive|none) ]]; then builtin print -u2 -r -- "status: Invalid job control mode '$mode'"; return 1; fi ;;
      c) __fish_status_sub is-command-substitution || return ;;
      b) __fish_status_sub is-block || return ;;
      i) __fish_status_sub is-interactive || return ;;
      l) __fish_status_sub is-login || return ;;
      f) __fish_status_sub filename || return ;;
      n) __fish_status_sub line-number || return ;;
      t) __fish_status_sub stack-trace || return ;;
      P) __fish_status_sub fish-path || return ;;
      F) __fish_status_sub is-full-job-control || return ;;
      I) __fish_status_sub is-interactive-job-control || return ;;
      R) __fish_status_sub is-interactive-read || return ;;
      N) __fish_status_sub is-no-job-control || return ;;
    esac
  done
  set -- "$__fish_ga[@]"
  if (( $# )); then
    case $1 in
      current-(basename|dirname|filename|function|line-number)) o=${1#current-} ;;
      buildinfo) o=build-info ;;
      print-stack-trace) o=stack-trace ;;
      basename|build-info|current-command|current-commandline|dirname|features|filename|fish-path|function|get-file|is-block|is-breakpoint|is-command-substitution|is-full-job-control|is-interactive|is-interactive-job-control|is-interactive-read|is-login|is-no-job-control|line-number|list-files|language|job-control|stack-trace|terminal|terminal-os|test-feature|test-terminal-feature) o=$1 ;;
      *) builtin print -u2 -r -- "status $1: invalid subcommand"; return 2 ;;
    esac
    __fish_status_sub $o || return
    builtin shift
  fi
  case $sub in
    '')
      [[ -o login ]] && builtin print -r -- 'This is a login shell' || builtin print -r -- 'This is not a login shell'
      case $__fish_job_control in
        interactive) builtin print -r -- 'Job control: Only on interactive jobs' ;;
        none) builtin print -r -- 'Job control: Never' ;;
        *) builtin print -r -- 'Job control: Always' ;;
      esac
      __fish_error trace
      return 0 ;;
    get-file|list-files) __fish_status_file $sub "$@"; return ;;
    features) __fish_features; return ;;
    language)
      case ${1-} in
        '') o=default
            for mode in LANGUAGE LC_ALL LC_MESSAGES LANG; do
              [[ -n ${(P)mode-} ]] && { o="$mode variable"; break }
            done
            builtin print -r -- "Active languages (source: $o):"$'\n  Fluent: en\n  gettext:' ;;
        list-available) builtin print -r -- en ;;
        set|unset) ;;
        *) builtin print -u2 -r -- "status language: $1: invalid subcommand"; return 2 ;;
      esac
      return 0 ;;
    job-control|test-feature|test-terminal-feature)
      if [[ -z $setmode ]] && (( $# != 1 )); then
        builtin print -u2 -r -- "status $sub: expected 1 arguments; got $#"; return 2
      fi ;;
    *) if (( $# )); then builtin print -u2 -r -- "status $sub: expected 0 arguments; got $#"; return 2; fi ;;
  esac
  case $sub in
    job-control)
      [[ -n $setmode ]] || mode=$1
      if [[ $mode != (full|interactive|none) ]]; then
        builtin print -u2 -r -- "status job-control: Invalid job control mode '$mode'"; return 1
      fi
      __fish_job_control=$mode ;;
    test-feature) [[ -n ${__fish_feature_flags[$1]-} ]] || return 2; [[ ${__fish_feature_flags[$1]} == on ]] ;;
    test-terminal-feature)
      if [[ $1 != scroll-content-up ]]; then
        builtin print -u2 -r -- "status test-terminal-feature: unrecognized feature '$1'"; return 2
      fi
      return 1 ;;
    is-interactive) [[ -o interactive ]] ;;
    is-login) [[ -o login ]] ;;
    is-command-substitution) (( ${+__fish_incs} )) ;;
    # (the translation answers the common spellings, where the block is known)
    is-block) [[ -n $__fish_srcfn ]] ;;
    is-breakpoint|is-interactive-read) return 1 ;;
    is-full-job-control) [[ $__fish_job_control == full ]] ;;
    is-interactive-job-control) [[ $__fish_job_control == interactive ]] ;;
    is-no-job-control) [[ $__fish_job_control == none ]] ;;
    filename|basename|dirname)
      file=${__fish_srcfile:-$__fish_file}
      if [[ $file != (-|embedded:*) && ! -f $file ]]; then builtin print -r -- 'Standard input'
      else
        case $sub in
          filename) builtin print -r -- $file ;;
          basename) builtin print -r -- ${file:t} ;;
          dirname) builtin print -r -- ${file:h} ;;
        esac
      fi ;;
    current-command) builtin print -r -- $__fish_status_command ;;
    current-commandline) builtin print -r -- $__fish_status_commandline ;;
    function) [[ $level == 1 && -n $__fish_srcfn ]] && builtin print -r -- $__fish_srcfn || builtin print -r -- 'Not a function' ;;
    fish-path) builtin print -r -- '@ZSHRS@' ;;
    line-number) builtin print -r -- ${${__fish_at%% *}:-1} ;;
    stack-trace) __fish_error trace ;;
    build-info)
      builtin print -rl -- 'Build system: CMake' 'Version: @FISH_VERSION@' 'Target (and host): @TARGET@' 'Profile: release' 'Features: localize-messages' '' ;;
    terminal) builtin print ;;
    terminal-os) return 1 ;;
  esac
}
# sort the arguments by code point, as fish sorts variable names, into the caller's
# __srt (the C collation is local to this function: the listing shows the user's LC_ALL)
__fish_cpsort() { local LC_ALL=C; __srt=("${(@o)@}") }
__fish_set_list() {
  # locals are `__`-prefixed: they show up in $parameters while this runs and are skipped
  local __sc= __nm= __ex= __lg= __n __k __line __v __t __fish_ev
  local -a __vals __out __in __srt
  local __hasin=
  for __k; do [[ $__k == --in=* ]] && __hasin=1; done
  for __k; do
    case $__k in
      --universal) __sc=U ;;
      --global) __sc=g ;;
      --local) __sc=l ;;
      --names) __nm=1 ;;
      --long) __lg=1 ;;
      --in=*) __in=(${=__k#--in=}) ;;
      --export) __ex=1 ;;
      --*) ;;
      -*) for __v in ${(s::)__k#-}; do
            case $__v in g) __sc=g ;; U) __sc=U ;; l) __sc=l ;; n) __nm=1 ;; L) __lg=1 ;; x) __ex=1 ;; esac
          done ;;
    esac
  done
  # the universal scope is the file's (its variables are globals here as well)
  if [[ $__sc == U ]]; then
    __fish_uvar_list ${__nm:+-n} ${__ex:+-x} ${__lg:+-L}
    return 0
  fi
  local __own="(${(j:|:)${(@k)__fish_zmap[(R)_fish_v_*]}})"
  __fish_cpsort "${(@k)parameters}"
  for __n in "${__srt[@]}"; do
    __k=$__n
    case $__n in
      _fl_top_*) __k=${__n#_fl_top_}; [[ $__sc == g ]] && continue; [[ -n $__hasin ]] && continue ;;
      _fl<->_*) __k=${__n#_fl<->_}; [[ $__sc == g ]] && continue; [[ -n $__hasin && -z ${__in[(r)$__n]} ]] && continue ;;
      __fx_*) continue ;;
      # this function's own locals and the shell's scratch variables
      __sc|__nm|__ex|__lg|__n|__k|__line|__v|__t|__vals|__out|__in|__srt|__hasin|__virtual|__own|__fn|__fv) continue ;;
      __fx_*|__fc<->|__fa<->|__fi<->_<->|__fish_?(|?)(|?)(|?)|__fish_(srcfile|srcfn|argv|argv_opts|argflags|ipf<->|hist_app|abbr_keys)) continue ;;
      # every other `__` name is a user's (fish's own scripts set many), bar what this file made
      __fish_uvar_*|__fish_inh_*|__fish_(bin|cache|config|data|help|man|sysconf|user_data)_dir) continue ;;
      __*) (( ${+__fish_internal[$__n]} )) && continue; [[ $__sc == l ]] && continue ;;
      _fish_v_*) __k=${__n#_fish_v_}; [[ $__sc == l ]] && continue ;;
      _fish_x|_fl*|.*) continue ;;
      # zsh's own parameters (their fish namesakes are `_fish_v_NAME`)
      ${~__own}) [[ $__sc != l && ${+parameters[__fx_$__n]} == 1 ]] || continue ;;
      # zsh's own parameters, which fish does not have (unless they came from the
      # environment, as anything exported does)
      INFOPATH|ZSH_*|signals)
        [[ $__sc != l && ${parameters[$__n]} == *export* ]] || continue ;;
      chpwd_functions|precmd_functions|preexec_functions|zshexit_functions|periodic_functions|*_functions) continue ;;
      dirprev|dirnext) (( ${#${(P)__n}} )) || continue ;;
      PWD) [[ -n $__ex ]] || continue ;;
      # fish has these only when they came from the environment (zsh sets OLDPWD
      # itself, unexported)
      SHLVL) [[ $__sc != l && ${parameters[$__n]} == *export* ]] || continue ;;
      path) __k=PATH; [[ $__sc == l ]] && continue ;;
      cdpath) __k=CDPATH; [[ $__sc == l ]] && continue ;;
      manpath) __k=MANPATH; [[ $__sc == l ]] && continue ;;
      # (what `argparse` set in the function)
      _flag_*|argv_opts) [[ $__sc != l || -n $__hasin && ${(Pt)__n} == *local* ]] || continue ;;
      *) [[ $__sc == l ]] && continue ;;
    esac
    __t=${(Pt)__n}
    [[ $__t == *association* || ( $__t == *special* && $__t != *export* ) ]] && continue
    [[ -n $__ex && $__t != *export* ]] && continue
    if [[ -n $__nm ]]; then __out+=($__k); continue; fi
    # the path variables are lists in fish: their elements, from the tied arrays
    if [[ $__n == (PATH|CDPATH|MANPATH) ]]; then __vals=("${(@P)${(L)__n}}")
    elif (( ${+parameters[__fx_$__n]} )); then __vals=("${(@P)${:-__fx_$__n}}")   # an exported list
    elif [[ $__t == array* ]]; then __vals=("${(@P)__n}")
    else __vals=("${(P)__n}"); fi
    __line=$__k
    # (a variable whose one element is empty lists with no value, as one with none)
    if (( ${#__vals} > 1 )) || [[ -n ${__vals[1]-} ]]; then
      __fish_escape_var "${__vals[@]}"; __line+=" $__fish_ev"
    fi
    # `set` shortens a long value to 60 characters and an ellipsis; `set -L` does not
    if [[ -z $__lg ]] && (( ${#__line} - ${#__k} - 1 > 64 )); then
      __line="$__k ${__line[$(( ${#__k} + 2 )),$(( ${#__k} + 61 ))]}…"
    fi
    __out+=($__line)
  done
  # a function's own `argv` is always local to it
  if [[ -n $__hasin ]]; then
    if (( ${#__fish_av} > 1 )) || [[ -n ${__fish_av[1]-} ]]; then
      __fish_escape_var "${__fish_av[@]}"; __out+=("argv $__fish_ev")
    else __out+=(argv); fi
    __fish_cpsort "${__out[@]}"; __out=("${__srt[@]}")
  fi
  if [[ $__sc != l ]]; then
    # variables fish has that no zsh parameter stands for
    local -A __virtual=(
      _ '' __fish_bin_dir ${__fish_bin_dir[1]} __fish_cache_dir ${__fish_cache_dir[1]}
      __fish_config_dir ${__fish_config_dir[1]} __fish_data_dir ${__fish_data_dir[1]}
      __fish_help_dir ${__fish_help_dir[1]} __fish_man_dir ${__fish_man_dir[1]}
      __fish_sysconf_dir ${__fish_sysconf_dir[1]} __fish_user_data_dir ${__fish_user_data_dir[1]}
      argv '' fish_bind_mode default fish_killring ''
      fish_terminal_color_theme '' history '' hostname $__fish_virt_hostname[1]
      pipestatus 0 status 0 status_generation 0 COLUMNS ${COLUMNS:-80} LINES ${LINES:-24}
      EUID $EUID IFS x
    )
    (( ${+__fish_virt_fish_private_mode} )) && __virtual[fish_private_mode]=${__fish_virt_fish_private_mode[1]-}
    (( ${+__fish_virt_fish_history} )) && __virtual[fish_history]=${__fish_virt_fish_history[1]-}
    for __k in ${(k)__virtual}; do
      [[ -n $__ex ]] && continue
      (( ${+__out[(r)$__k]} )) && continue
      [[ -n ${(M)__out:#$__k( *|)} ]] && continue
      if [[ -n $__nm ]]; then __out+=($__k)
      elif [[ $__k == IFS ]]; then __out+=('IFS \n\ \t')
      elif [[ -n ${__virtual[$__k]} ]]; then __fish_escape_var "${__virtual[$__k]}"; __line="$__k $__fish_ev"
        if [[ -z $__lg ]] && (( ${#__line} - ${#__k} - 1 > 64 )); then __line="$__k ${__line[$(( ${#__k} + 2 )),$(( ${#__k} + 61 ))]}…"; fi
        __out+=($__line)
      else __out+=($__k); fi
    done
    # fish lists SHLVL among the exported variables (no value) even when it
    # inherited none and a non-interactive shell left it unset
    [[ -n $__ex ]] && (( ! ${+SHLVL} )) && __out+=(SHLVL)
    __fish_cpsort "${__out[@]}"; __out=("${__srt[@]}")
  fi
  (( ${#__out} )) && builtin print -rl -- "${(@)__out}"
  return 0
}
# `read` without its assignments (read.rs); on a terminal the line is asked for here
__fish_read() {
  local __fish_rdl __fish_rdp __fish_rdc __fish_rdh __fish_rdq= s
  local -a o=(-r)
  builtin unset __fish_rdl
  __fish_readn "$@"; s=$?
  (( s == 200 )) || return $s
  [[ -n $__fish_rdq ]] && __fish_rdp=$(__fish_eval "$__fish_rdq")
  [[ -n $__fish_rdh ]] && o+=(-s)
  (( __fish_rdc )) && o+=(-k $__fish_rdc)
  if IFS= builtin read $o "__fish_rdl?$__fish_rdp"; then s=0; else s=1; fi
  [[ -n $__fish_rdh ]] && builtin print -u2
  if (( s )); then __fish_readn "$@" </dev/null; else __fish_readn "$@"; fi
}
# the assignments, to names that were not known before it ran
__fish_read_set() {
  local i
  for (( i = 1; i <= $#__fish_rdn; i++ )); do
    __fish_set_dynamic ${__fish_rds:+-$__fish_rds} "$__fish_rdn[i]" "${(@P)${:-__fish_rd$i}}"
  done
}

__fish_set_show() {
  # (names of its own: the variable shown may be called anything)
  local __fish_lz=$1 __fish_ln=$2 __fish_lt __fish_lk=${3-global} __fish_lx=${4-unexported} __fish_lo __fish_li
  local -a __fish_lvals
  [[ ${+parameters[$__fish_lz]} == 1 ]] || return 0
  __fish_lt=${(Pt)__fish_lz}
  [[ $__fish_lz == _fl* ]] && __fish_lk=local
  [[ $__fish_lt == *export* || ( $__fish_lz == __fx_* && ${(Pt)__fish_ln} == *export* ) ]] && __fish_lx=exported
  if [[ $__fish_lt == array* ]]; then __fish_lvals=("${(@P)__fish_lz}")
  elif [[ $__fish_lx == exported ]] && __fish_is_pathvar $__fish_ln $__fish_lz; then __fish_lvals=("${(@s.:.)${(P)__fish_lz}}")
  else __fish_lvals=("${(P)__fish_lz}"); fi
  local __fish_lw="with ${#__fish_lvals} elements"
  case $__fish_ln in
    PATH|CDPATH|MANPATH)
      [[ ${(Pt)__fish_ln} == *export* || ${(t)PATH} == *export* ]] && __fish_lx=exported
      __fish_lw="a path variable with ${#__fish_lvals} elements" ;;
    *) __fish_is_pathvar $__fish_ln $__fish_lz && __fish_lw="a path variable with ${#__fish_lvals} elements" ;;
  esac
  case $__fish_ln in
    FISH_VERSION|PWD|SHLVL|_|fish_kill_signal|fish_killring|fish_pid|history|hostname|pipestatus|status|status_generation|version) __fish_lw+=' (read-only)' ;;
  esac
  builtin print -r -- "\$${__fish_ln}: set in $__fish_lk scope, $__fish_lx, $__fish_lw"
  for (( __fish_li = 1; __fish_li <= ${#__fish_lvals}; __fish_li++ )); do __fish_show_value "${__fish_lvals[__fish_li]}"; builtin print -r -- "\$${__fish_ln}[$__fish_li]: |$__fish_shown|"; done
  [[ $__fish_lx == exported ]] && __fish_lo=$(__fish_inherited $__fish_ln) && __fish_show_value "$__fish_lo" && builtin print -r -- "\$${__fish_ln}: originally inherited as |$__fish_shown|"
  return 0
}
# `set -lx NAME` in a block. The array SLOT keeps what NAME was, for the end of the block:
# U nothing, P a path list, E a parameter of the engine's, T a list tied to its exported
# scalar, F the list of one no longer tied, A an array, V one in `_fish_v_NAME`, S a scalar; then whether it was
# exported, and the values. A name the engine has a use for is kept in `_fish_v_NAME`.
__fish_lx_push() {
  local __fish_ls=$1 __fish_ln=$2 __fish_lx=unexported __fish_lf=__fx_$2
  local __fish_lt=${(Pt)__fish_ln}
  [[ $__fish_lt == *export* ]] && __fish_lx=exported
  case $__fish_ln in
    PATH|CDPATH|MANPATH) __fish_lf=${(L)__fish_ln}; set -A $__fish_ls P $__fish_lx "${(@P)__fish_lf}"; return ;;
    HOME|TERM|COLUMNS|LINES|LANG|LC_*)
      if [[ -n $__fish_lt ]]; then set -A $__fish_ls E $__fish_lx "${(P)__fish_ln}"; else set -A $__fish_ls U; fi
      return ;;
  esac
  # (a parameter tied by the engine, `FIGNORE`, is none of fish's)
  local __fish_lp=_fish_v_$__fish_ln
  if [[ $__fish_lt == *tied* && ${+parameters[$__fish_lf]} == 1 ]]; then set -A $__fish_ls T $__fish_lx "${(@P)__fish_lf}"
  elif (( ${+parameters[$__fish_lf]} )); then set -A $__fish_ls F $__fish_lx "${(@P)__fish_lf}"
  elif (( ${+parameters[$__fish_lp]} )); then set -A $__fish_ls V unexported "${(@P)__fish_lp}"
  elif [[ -z $__fish_lt || $__fish_lt == *special* ]]; then set -A $__fish_ls U
  elif [[ $__fish_lt == array* ]]; then set -A $__fish_ls A $__fish_lx "${(@P)__fish_ln}"
  else set -A $__fish_ls S $__fish_lx "${(P)__fish_ln}"
  fi
}
# (does nothing for an empty SLOT: the declaration never ran, or the variable was erased)
__fish_lx_pop() {
  local __fish_ls=$1 __fish_ln=$2 __fish_lx=+x __fish_lp=' ' __fish_lf=__fx_$2
  local -a __fish_lv=("${(@P)__fish_ls}")
  (( $#__fish_lv )) || return 0
  set -A $__fish_ls
  [[ $__fish_lv[2] == exported ]] && __fish_lx=-x
  case $__fish_lv[1] in
    P) set -A ${(L)__fish_ln} "${(@)__fish_lv[3,-1]}"; return ;;
    E) typeset -g $__fish_lx $__fish_ln="$__fish_lv[3]"; return ;;
    T)
      if [[ ${(Pt)__fish_ln} != *tied* ]]; then
        __fish_is_pathvar $__fish_ln && __fish_lp=:
        builtin unset $__fish_ln $__fish_lf 2>/dev/null
        typeset -gxT $__fish_ln $__fish_lf $__fish_lp
      fi
      typeset -g $__fish_lx $__fish_ln
      set -A $__fish_lf "${(@)__fish_lv[3,-1]}"
      return ;;
  esac
  builtin unset $__fish_ln $__fish_lf _fish_v_$__fish_ln 2>/dev/null
  case $__fish_lv[1] in
    V) typeset -ga _fish_v_$__fish_ln; set -A _fish_v_$__fish_ln "${(@)__fish_lv[3,-1]}" ;;
    F) typeset -ga $__fish_lf; set -A $__fish_lf "${(@)__fish_lv[3,-1]}" ;;
    A) typeset -ga $__fish_ln; set -A $__fish_ln "${(@)__fish_lv[3,-1]}" ;;
    S) typeset -g $__fish_lx $__fish_ln="$__fish_lv[3]" ;;
  esac
  return 0
}
# `set -g NAME` there: SLOT KIND exported|unexported|'' VALUE… (KIND for one that was unset
# or is a list now)
__fish_lx_global() {
  local __fish_ls=$1 __fish_lk=$2 __fish_lx=$3
  local -a __fish_lv=("${(@P)__fish_ls}")
  [[ $__fish_lv[1] == [PET] && $__fish_lx != exported ]] && __fish_lk=$__fish_lv[1]
  set -A $__fish_ls $__fish_lk ${__fish_lx:-${__fish_lv[2]:-unexported}} "${@[4,-1]}"
}
# `set -S NAME`: the global the block's local hides
__fish_lx_show() {
  local -a __fish_lv=("${(@P)1}")
  (( $#__fish_lv > 1 )) || return 0
  local __fish_lx=$__fish_lv[2]
  __fish_lv=("${(@)__fish_lv[3,-1]}")
  __fish_set_show __fish_lv $2 global $__fish_lx
}
# `set -S`: all of them
__fish_set_show_all() {
  local n z
  for n in ${(f)"$(__fish_set_list --names)"}; do
    if (( ${+parameters[__fx_$n]} )); then z=__fx_$n; else z=${__fish_zmap[$n]-$n}; fi
    [[ $n == status ]] && continue
    __fish_set_show $z $n
  done
}
# (report.rs `too_deep` is fish's limit, on the script's own functions)
FUNCNEST=6000
typeset -gA __fish_fnsrc __fish_fnlines __fish_fnline __fish_fnfile __fish_aliases __fish_fndesc __fish_fnshadow
# fish variable name -> zsh parameter, for names only known at run time (`$$name`)
typeset -gA __fish_zmap=(PATH path CDPATH cdpath MANPATH manpath hostname __fish_virt_hostname)
for __n in path cdpath fpath manpath mailpath module_path signals options commands functions aliases parameters history widgets keymaps modules nameddirs userdirs galiases saliases funcstack jobtexts builtins reswords status prompt psvar watch; do
  [[ -n ${__fish_zmap[$__n]+x} ]] || __fish_zmap[$__n]=_fish_v_$__n
done
builtin unset __n
# variables fish always has that no zsh parameter stands for: readable through `$$name`
typeset -ga __fish_virt_status_generation=(0) __fish_virt_fish_killring=() __fish_virt_history=() __fish_virt_fish_bind_mode=(default) __fish_virt_IFS=($'\n \t') __fish_virt_hostname=()
# `--no-config` (`-f`) is also fish's private mode: fish_private_mode is 1 and
# fish_history empty; otherwise neither is set
[[ -o rcs ]] || typeset -ga __fish_virt_fish_private_mode=(1) __fish_virt_fish_history=('')
__fish_zmap+=(fish_history __fish_virt_fish_history IFS __fish_virt_IFS status '?' status_generation __fish_virt_status_generation fish_killring __fish_virt_fish_killring history __fish_virt_history fish_bind_mode __fish_virt_fish_bind_mode fish_private_mode __fish_virt_fish_private_mode)
(( COLUMNS )) || COLUMNS=80
(( LINES )) || LINES=24
# fish's abbr: the abbreviations are kept by abbr.rs
__fish_abbr() {
  __fish_abbr_run "$@" || return
  # the keys that expand them, once there is one
  [[ -o interactive && -z ${__fish_abbr_keys-} && $1 != (-*[eqls]*|--erase|--query|--list|--show|--rename) ]] || return 0
  (( $# )) || return 0
  typeset -g __fish_abbr_keys=1
  local m k
  builtin zle -N __fish_insert_and_expand
  builtin zle -N accept-line __fish_accept_line
  for m in emacs viins; do
    for k in ' ' ';' '|' '&' '>' '<' ')'; do builtin bindkey -M $m -- "$k" __fish_insert_and_expand; done
  done
  return 0
}
# the abbreviation the cursor (less $1 characters) is on, replaced (reader.rs
# `reader_expand_abbreviation_at_cursor`)
__fish_expand_abbr() {
  local -a __fish_ab
  __fish_abbr_match "$BUFFER" $(( CURSOR - $1 )) ${2-} || return
  # START END TOKEN, then a replacement, its kind and its cursor marker for each match
  local from=$__fish_ab[1] to=$__fish_ab[2] token=$__fish_ab[3] text left
  integer i at=$CURSOR
  for (( i = 4; i <= ${#__fish_ab}; i += 3 )); do
    text=$__fish_ab[i]
    if [[ $__fish_ab[i+1] == function ]]; then
      text=$("$text" "$token") || continue
    fi
    (( at = at - to + from + ${#text} ))
    if [[ -n $__fish_ab[i+2] && $text == *"$__fish_ab[i+2]"* ]]; then
      left=${text%%"$__fish_ab[i+2]"*}
      text=$left${text#*"$__fish_ab[i+2]"}
      at=$(( from + ${#left} ))
    fi
    BUFFER=${BUFFER[1,from]}$text${BUFFER[to+1,-1]}
    CURSOR=$at
    return 0
  done
  return 1
}
__fish_insert_and_expand() { builtin zle .self-insert; __fish_expand_abbr 1; return 0 }
__fish_accept_line() { __fish_expand_abbr 0 execute; builtin zle .accept-line }
# Is the fish variable NAME a path variable? `set --path` / `--unpath` record it (`:` /
# ` `); otherwise the name decides (variable_should_auto_pathvar,
# env/impl/environment.rs:46).
__fish_is_pathvar() {
  # (a second argument is the parameter it is in, which may have a flag of its own)
  [[ -n $2 ]] && (( ${+__fish_pathvars[$2]} )) && { [[ ${__fish_pathvars[$2]} == : ]]; return }
  (( ${+__fish_pathvars[$1]} )) && { [[ ${__fish_pathvars[$1]} == : ]]; return }
  [[ $1 == *PATH || $1 == LANGUAGE ]]
}
# fish's colon_split (env/impl/environment.rs:37): every value split on `:`, an empty
# value staying one empty element, into __fish_csv. __fish_pvsplit NAME VALUE… splits
# only for a path variable. Both keep the status they were called with.
__fish_colon_split() {
  local __s=$? __e
  __fish_csv=()
  for __e; do __fish_csv+=("${(@s.:.)__e}"); done
  return $__s
}
__fish_pvsplit() {
  local __s=$? __n=$1
  builtin shift
  if __fish_is_pathvar $__n; then __fish_colon_split "$@"; else __fish_csv=("$@"); fi
  return $__s
}
# Is NAME in the universal variable file?
__fish_uvar_has() {
  # (none under -f, fish's --no-config, which leaves the universal file alone)
  [[ -o rcs && -r $__fish_uvar_file ]] || return 1
  local __l
  for __l in "${(@f)$(<$__fish_uvar_file)}"; do
    [[ $__l == SETUVAR\ * ]] || continue
    __l=${__l#SETUVAR }
    while [[ $__l == --* ]]; do __l=${__l#* }; done
    [[ ${__l%%:*} == $1 ]] && return 0
  done
  return 1
}
# `set NAME[idx…] value…` (MODE `set`; `slice` for -a/-p, which fish refuses),
# `set -e NAME[idx…]` (MODE `erase`) and `set -q NAME[idx…]` (MODE `query`, which adds
# the indexes out of range to __fish_nq), as fish's builtins/set.rs does them:
# split_var_and_indexes reads the index list against the current length (negative
# counts from the end, `a..b` runs either way, `..b` / `a..` are open only as the
# first index), new_var_values_by_index pads with empty elements, erased_at_indexes
# drops the indexes in range. The values to store are in __fish_iv; HAD is ${+NAME},
# then come the current elements; the new list is left in __fish_io.
__fish_set_idx() {
  local __m=$1 __s="$2]" __had=$3 __p=1 __n __l __r __k __bad=
  builtin shift 3
  local -a __cur=("$@") __ix=()
  local __len=${#__cur}
  while [[ ${__s[__p]} != ']' ]]; do
    if (( ! ${#__ix} )) && [[ ${__s[__p,__p+1]} == .. ]]; then
      __l=1
    else
      __fish_set_idx_int || { __bad=${__s[__p,-1]}; break; }
      __l=$__n
    fi
    (( __l < 0 )) && (( __l += __len + 1 ))
    if [[ ${__s[__p,__p+1]} == .. ]]; then
      (( __p += 2 ))
      if (( ! ${#__ix} )) && [[ ${__s[__p]} == ']' ]]; then
        __r=$__len
      else
        __fish_set_idx_int || { __bad=${__s[__p,-1]}; break; }
        __r=$__n
        (( __r < 0 )) && (( __r += __len + 1 ))
      fi
      if (( __l < __r )); then
        for (( __k = __l; __k <= __r; __k++ )); do __ix+=($__k); done
      else
        for (( __k = __l; __k >= __r; __k-- )); do __ix+=($__k); done
      fi
    else
      __ix+=($__l)
    fi
  done
  if [[ -n $__bad ]]; then
    __fish_error usage set "Invalid index starting at '$__bad'"$'\n\n'
    [[ $__m == (erase|query) ]] && return 1
    return 2
  fi
  # (`query`, builtins/set.rs:603: one more unset for every index out of range)
  if [[ $__m == query ]]; then
    for __k in $__ix; do (( __k >= 1 && __k <= __len )) || (( ++__fish_nq )); done
    return 0
  fi
  if [[ $__m == erase ]]; then
    (( __had )) || return 1
    for __k in ${(Onu)__ix}; do (( __k >= 1 && __k <= __len )) && __cur[__k]=(); done
    __fish_io=("${__cur[@]}")
    return 0
  fi
  for __k in $__ix; do
    (( __k > 0 )) || { __fish_error usage set 'array index out of bounds'; return 2; }
  done
  [[ $__m == slice ]] && { __fish_error usage set 'Cannot use --append or --prepend when assigning to a slice'; return 2; }
  if (( ${#__ix} != ${#__fish_iv} )); then
    builtin print -u2 -r -- "set: given ${#__ix} indexes but ${#__fish_iv} values"
    return 2
  fi
  for (( __k = 1; __k <= ${#__ix}; __k++ )); do
    __l=${__ix[__k]}
    while (( ${#__cur} < __l )); do __cur+=(''); done
    __cur[__l]=${__fish_iv[__k]}
  done
  __fish_io=("${__cur[@]}")
}
# One integer of an index list at __s[__p] into __n (fish's wcstoi_partial: blanks,
# a sign, digits), then the blanks after it; status 1 when there is none.
__fish_set_idx_int() {
  local __st __d __sg=
  while [[ ${__s[__p]} == [[:space:]] ]]; do (( __p++ )); done
  __st=$__p
  [[ ${__s[__p]} == [-+] ]] && { __sg=${__s[__p]}; (( __p++ )); }
  __d=$__p
  while [[ ${__s[__p]} == [0-9] ]]; do (( __p++ )); done
  (( __p > __d )) || { __p=$__st; return 1; }
  __n=$(( 10#${__s[__d,__p-1]} ))
  [[ $__sg == - ]] && __n=$(( -__n ))
  while [[ ${__s[__p]} == [[:space:]] ]]; do (( __p++ )); done
  return 0
}
__fish_set_dynamic() {
  local exp= erase= query= app= pre= n sep=' ' glob= mapped= g
  local o ch
  while [[ ${1-} == -* ]]; do
    o=$1
    case $o in
      --export) exp=1 ;;
      --erase) erase=1 ;;
      --query) query=1 ;;
      --append) app=1 ;;
      --prepend) pre=1 ;;
      --global|--universal) glob=1 ;;
      --) builtin shift; break ;;
      --local|--function|--names|--unexport|--universal|--show|--long|--path|--unpath|--no-event|--help) ;;
      --*) builtin print -u2 -r -- "set: $o: unknown option"; return 2 ;;
      *) for ch in ${(s::)o#-}; do
           case $ch in x) exp=1 ;; e) erase=1 ;; q) query=1 ;; a) app=1 ;; p) pre=1 ;; g|U) glob=1 ;; esac
         done ;;
    esac
    builtin shift
  done
  # no name, when the name was a variable that expanded to nothing (`set -q $v`): fish
  # answers a query with 255, refuses an erase, and lists otherwise
  if (( ! $# )); then
    [[ -n $query ]] && return 255
    [[ -n $erase ]] && { __fish_error usage set '--erase: option requires an argument'; return 2; }
    [[ -n $app$pre ]] && { __fish_error usage set 'expected >= 1 arguments; got 0'; return 2; }
    __fish_set_list ${glob:+--global}
    return
  fi
  # an erase or a query is of each name, `name[index]` too
  if [[ -n $erase$query ]] && (( $# > 1 )); then
    local rc=0 r
    for o; do
      __fish_set_dynamic ${glob:+-g} ${erase:+-e} ${query:+-q} -- "$o"; r=$?
      if [[ -n $query ]]; then (( rc += (r != 0) )); else (( r )) && rc=$r; fi
    done
    return $rc
  fi
  n=$1; builtin shift
  [[ -n $n ]] || return 1
  if [[ -n $erase$query && $n == ?*\[*\] ]]; then
    local ix=${${n#*\[}%\]} at=${n%%\[*}
    __fish_deref __fish_rv $at
    if [[ -n $query ]]; then __fish_set_idx query "$ix" $(( ${#__fish_rv} > 0 )) "${__fish_rv[@]}"; return; fi
    __fish_set_idx erase "$ix" $(( ${#__fish_rv} > 0 )) "${__fish_rv[@]}" || return
    __fish_set_dynamic ${glob:+-g} -- $at "${__fish_io[@]}"
    return
  fi
  if [[ -z $query && ${n%%\[*} == *[^A-Za-z0-9_]* ]]; then
    __fish_error usage set "$n: invalid variable name. See \`help language#shell-variable-and-function-names\`"; return 2
  fi
  [[ -n $query && $n == *[^A-Za-z0-9_\[\]\ .-]* ]] && return 1
  local fname=$n
  # the variables fish always has, bar `_` and the terminal colour theme
  if [[ -n $query ]]; then
    case $n in
      status|status_generation|fish_killring|fish_bind_mode|history|pipestatus|hostname|fish_pid|COLUMNS|LINES|EUID) return 0 ;;
      _|fish_terminal_color_theme) return 1 ;;
    esac
  fi
  case $n in
    PATH) n=path ;; CDPATH) n=cdpath ;; MANPATH) n=manpath ;; hostname) n=__fish_virt_hostname ;;
    fish_history|fish_private_mode) n=__fish_virt_$n ;;
    [0-9]*) n=_fish_v_$n ;;
    *) n=${__fish_zmap[$n]-$n} ;;
  esac
  # a local in view (`__fish_lm`, emit.rs `dynamic_names`), unless the global is asked for;
  # erasing it leaves a reference to the global, which `$x` then reads
  g=$n
  [[ -n ${parameters[__fx_$fname]} ]] && g=__fx_$fname
  if [[ -z $glob ]] && (( ${+__fish_lm[$fname]} )); then n=${__fish_lm[$fname]}; mapped=1; fi
  if [[ -n $query ]]; then builtin eval "(( \${+$n} ))"; return; fi
  if [[ -n $erase ]]; then
    builtin eval "(( \${+$n} ))" || return 4
    builtin unset "$n"
    [[ -n $mapped ]] && typeset -gn "$n=$g"
    return 0
  fi
  # a path variable's values are split on `:` and exported joined with it
  if __fish_is_pathvar $fname; then
    sep=:
    __fish_colon_split "$@"
    set -- "${__fish_csv[@]}"
  fi
  if [[ -n $exp ]]; then
    local -a __v=("$@")
    [[ ${(Pt)n} == array* ]] && builtin unset "$n"
    typeset -gx "$n=${(pj:$sep:)__v}"
    return 0
  fi
  if [[ -z $mapped ]]; then
    [[ -n ${parameters[$n]} && ${(Pt)n} != array* ]] && builtin unset "$n"
    typeset -ga "$n"
  fi
  if [[ -n $app ]]; then builtin eval "$n+=(\"\$@\")"
  elif [[ -n $pre ]]; then builtin eval "$n=(\"\$@\" \"\${(@)$n}\")"
  else builtin eval "$n=(\"\$@\")"; fi
}
# is $1 a function to fish? a command of its own that the shell defines as one is not
__fish_is_function() {
  if (( ${+functions[$1]} )); then
    __fish_standin_meta $1
    [[ -n ${__fish_fnsrc[$1]+x} ]] || ! __fish_builtin_q $1
    return
  fi
  __fish_autoload_ok $1 2>/dev/null
}
type() {
  local o n f all= short= nofn= what= found r=1 w color=auto
  local -a __fish_go __fish_ga files
  __fish_getopt type hasftpPq help=h all=a short=s no-functions=f type=t path=p force-path=P query=q quiet=q color:=c -- "$@" || return
  while (( $#__fish_go )); do
    o=$__fish_go[1]; builtin shift __fish_go
    case $o in
      h) __fish_print_help type; return 0 ;;
      a) all=1 ;;
      s) short=1 ;;
      f) nofn=1 ;;
      c) color=$__fish_go[1]; builtin shift __fish_go
         if [[ $color != (always|never|auto) ]]; then
           builtin print -u2 -r -- "type: Invalid value for '--color' option: '$color'. Expected 'always', 'never', or 'auto'"
           return 2
         fi ;;
      *) if [[ -n $what && $what != $o ]]; then builtin print -u2 -r -- 'type: invalid option combination'; return 2; fi
         what=$o ;;
    esac
  done
  for n in "$__fish_ga[@]"; do
    found=
    if [[ $what != P && -z $nofn ]] && __fish_is_function $n; then
      found=1 r=0
      case $what in
        q) return 0 ;;
        t) builtin print -r -- function ;;
        p) builtin print -r -- "$(__fish_function_file $n)" ;;
        *) w=$(__fish_defined_in $n)
           if [[ -n $short ]]; then builtin print -r -- "$n is a function ($w)"
           else
             builtin print -r -- "$n is a function with definition"
             __fish_definition $n; w="# $w"$'\n'$__fish_ind
             if [[ $color == always || ( $color == auto && -t 1 ) ]]; then __fish_colorize "$w"; else builtin print -r -- "$w"; fi
           fi ;;
      esac
      [[ -n $all ]] || continue
    fi
    if [[ $what != P ]] && __fish_builtin_q $n; then
      found=1 r=0
      case $what in
        q) return 0 ;;
        t) builtin print -r -- builtin ;;
        *) builtin print -r -- "$n is a builtin" ;;
      esac
      [[ -n $all ]] || continue
    fi
    if [[ $what != P && ( ${~n} == (/*|./*|../*|*/|..) ) && -d ${~n} ]]; then
      found=1 r=0
      case $what in
        q) return 0 ;;
        t) builtin print -r -- implicit-cd ;;
        *) builtin print -r -- "$n is an implicit cd command" ;;
      esac
      [[ -n $all ]] || continue
    fi
    if [[ -n $all ]]; then files=(${(f)"$(builtin whence -pa -- $n 2>/dev/null)"}); else files=(${(f)"$(builtin whence -p -- $n 2>/dev/null)"}); fi
    for f in $files; do
      found=1 r=0
      case $what in
        q) return 0 ;;
        t) builtin print -r -- file; break ;;
        [pP]) builtin print -r -- $f ;;
        *) builtin print -r -- "$n is $f" ;;
      esac
    done
    [[ -n $found || $what == [qp] ]] || builtin print -u2 -r -- "type: Could not find '$n'"
  done
  return $r
}
# fish remembers an erased function: it is not autoloaded again
typeset -gA __fish_erased
# does `(NAME …)` have to run in this shell? only if NAME sets a global; a name nothing
# defines yet is autoloaded first, as fish would
__fish_inproc() {
  if (( ! ${+functions[$1]} && ! ${+commands[$1]} && ! ${+builtins[$1]} )); then __fish_autoload_ok $1 2>/dev/null; fi
  # (a stand-in's first call loads fish's metadata, which a forked stage would lose)
  (( ${+__fish_standin_body[$1]} )) && __fish_standin_meta $1
  __fish_gsets $1
}
# does function $1 set a global, itself or through a function it calls?
typeset -gA __fish_gtrans
__fish_gsets() {
  local n=$1 w
  # (these change the shell's directory, which a forked pipeline stage could not)
  case $n in cd|pushd|popd|prevd|nextd) return 0 ;; esac
  (( ${+__fish_gset[$n]} || ${+__fish_gtrans[$n]} )) && return 0
  (( ${2:-0} > 4 )) && return 1
  for w in ${=${__fish_fnsrc[$n]//[^A-Za-z0-9_]/ }}; do
    [[ $w == $n ]] && continue
    (( ${+functions[$w]} )) && __fish_gsets $w $(( ${2:-0} + 1 )) && { __fish_gtrans[$n]=1; return 0 }
  done
  return 1
}
__fish_autoload_ok() { [[ -z ${__fish_erased[$1]+x} ]] && __fish_autoload "$1" }
# a preamble stand-in for a fish function answers `functions -D`, `type` and the like from the fish
# file it stands for: the file is sourced once for its metadata and the stand-in is put back
typeset -gA __fish_standin_done __fish_standin_body __fish_standin_wrapped
__fish_sms=0
__fish_standin_meta() {
  local n=$1 saved
  # (a stand-in still wrapped by __fish_standin_wrap goes back to its own body)
  if [[ -n ${__fish_standin_body[$n]+x} ]]; then
    [[ ${functions[$n]-} == ${__fish_standin_wrapped[$n]} ]] && functions[$n]=${__fish_standin_body[$n]}
    builtin unset "__fish_standin_body[$n]" "__fish_standin_wrapped[$n]"
  fi
  [[ -n ${__fish_fnsrc[$n]+x} || -n ${__fish_standin_done[$n]+x} ]] && return 0
  (( ${+functions[$n]} )) || return 1
  __fish_standin_done[$n]=1
  __fish_status_file get-file functions/$n.fish >/dev/null 2>&1 || return 1
  saved=$(builtin functions -- $n)
  builtin unfunction -- $n
  __fish_autoload $n 2>/dev/null
  builtin unfunction -- $n 2>/dev/null
  eval "$saved"
}
# fish autoloads one of its functions (`history`, `isatty`, ...) the first time it is
# called, and from then on lists it with its description (`complete -C`): each stand-in
# for one (the names come from the shell, mod.rs) loads that metadata on its first call
__fish_standin_wrap() {
  local n
  for n in ${@:|__fish_own_names}; do
    (( ${+functions[$n]} )) || continue
    __fish_standin_body[$n]=${functions[$n]}
    functions[$n]="__fish_sms=\$?; __fish_standin_meta $n; __fish_ret \$__fish_sms
${functions[$n]}"
    __fish_standin_wrapped[$n]=${functions[$n]}
  done
}
# `set umask VALUE`
__fish_set_umask() {
  local s=$?
  builtin setopt localoptions extendedglob
  if [[ $# != 1 || $1 != [0-7]## ]] || (( 8#$1 > 8#777 )); then
    builtin print -u2 -r -- "set: Tried to modify the special variable 'umask' to an invalid value"; return 3
  fi
  builtin umask $1
  typeset -ga umask=(${(l:4::0:)1})
  return $s
}
# `umask` prints four octal digits
umask() {
  local a op= mode who perm sign n d now=$umask[1]
  local -i v i
  local -a ops=() clauses digits
  for a; do
    case $a in
      -p|--as-command) op=p ;;
      -S|--symbolic) op=S ;;
      -h|--help) __fish_print_help umask; return 0 ;;
      -[!-]*|--?*) builtin print -u2 -r -- "umask: $a: unknown option"; return 2 ;;
      --) ;;
      *) ops+=("$a") ;;
    esac
  done
  if (( $#ops > 1 )); then builtin print -u2 -r -- 'umask: Too many arguments'; return 1; fi
  a=
  if (( ! $#ops )); then
    case $op in
      p) builtin print -r -- "umask $umask" ;;
      S) for who n in u 2 g 3 o 4; do
           v=$now[n] perm=
           (( v & 4 )) || perm+=r
           (( v & 2 )) || perm+=w
           (( v & 1 )) || perm+=x
           a=${a:+$a,}$who=$perm
         done
         builtin print -r -- $a ;;
      *) builtin print -r -- $umask ;;
    esac
    return 0
  fi
  mode=$ops[1]
  if [[ $mode == (0|)[0-7](|[0-7])(|[0-7]) ]]; then
    mode=${(l:4::0:)mode}
  else
    # `WHO`, one of `=+-` and `PERMS`, any of them left out but not the sign alone
    # after a WHO; several between commas
    digits=(${(s::)now[2,4]})
    clauses=("${(@s:,:)mode}")
    for a in "$clauses[@]"; do
      who=${a%%[^ugoa]*} a=${a#${a%%[^ugoa]*}}
      sign=${(M)a#[=+-]} perm=${a#[=+-]}
      if [[ -n ${perm//[rwx]/} || ( -n $who && -z $sign ) ]]; then
        builtin print -u2 -r -- "umask: Invalid mask '$mode'"; return 1
      fi
      v=0
      [[ $perm == *r* ]] && (( v |= 4 ))
      [[ $perm == *w* ]] && (( v |= 2 ))
      [[ $perm == *x* ]] && (( v |= 1 ))
      [[ -z $who || $who == *a* ]] && who=ugo
      for i n in 1 u 2 g 3 o; do
        [[ $who == *$n* ]] || continue
        d=$digits[i]
        case $sign in
          +) digits[i]=$(( d & ~v )) ;;
          -) digits[i]=$(( d | v )) ;;
          *) digits[i]=$(( 7 & ~v )) ;;
        esac
      done
    done
    mode=0${(j::)digits}
  fi
  builtin umask $mode
  typeset -ga umask=($mode)
}
# the event handlers of the defined functions, by kind (all of them when $1 is empty): the
# events are in the header each definition is kept with
__fish_print_handlers() {
  local f k w sep= type
  local -i i
  local -a words found
  for type in signal variable process-exit job-exit caller-exit generic; do
    [[ -z $1 || $1 == $type || ( $1 == exit && $type == *-exit ) ]] || continue
    found=()
    for f in ${(ok)__fish_fnsrc}; do
      [[ ${__fish_fnsrc[$f]%%$'\n'*} == *' --on-'* ]] || continue
      words=(${(z)${__fish_fnsrc[$f]%%$'\n'*}})
      for (( i = 1; i < $#words; i++ )); do
        k= w=${(Q)words[i+1]}
        case $words[i] in
          --on-signal) [[ $type == signal ]] && k=${(l:3::0:)signals[(i)${w#SIG}]} ;;
          --on-variable) [[ $type == variable ]] && k=$w ;;
          --on-event) [[ $type == generic ]] && k=$w ;;
          --on-process-exit) [[ $type == process-exit ]] && k=p$w w= ;;
          --on-job-exit) if [[ $w == caller ]]; then [[ $type == caller-exit ]] && k=$w w=caller-exit; else [[ $type == job-exit ]] && k=j$w w=; fi ;;
        esac
        [[ -n $k ]] && found+=("$k"$'\x1f'"${w:+$w $f}")
      done
    done
    (( $#found )) || continue
    builtin print -r -- "${sep}Event $type"
    sep=$'\n'
    for w in ${(o)found}; do w=${w#*$'\x1f'}; [[ -n $w ]] && builtin print -r -- $w; done
  done
}
functions() {
  local a o e= q= cp= dsc= setdesc= listnames= alln= details= nodetails= verbose= handlers= kind= color=auto first=1
  local -i res=0
  local -a n __fish_go __fish_ga
  __fish_getopt functions Ht:Dacd:ehnqv erase=e description:=d names=n all=a help=h query=q copy=c details=D no-details=N verbose=v handlers=H handlers-type:=t color:=C -- "$@" || return
  n=("$__fish_ga[@]")
  while (( $#__fish_go )); do
    o=$__fish_go[1]; builtin shift __fish_go
    case $o in
      h) __fish_print_help functions; return 0 ;;
      e) e=1 ;;
      q) q=1 ;;
      c) cp=1 ;;
      n) listnames=1 ;;
      a) alln=1 ;;
      D) details=1 ;;
      N) nodetails=1 ;;
      v) verbose=1 ;;
      d) dsc=1 setdesc=$__fish_go[1]; builtin shift __fish_go ;;
      H) handlers=1 ;;
      t) handlers=1 kind=$__fish_go[1]; builtin shift __fish_go ;;
      C) color=$__fish_go[1]; builtin shift __fish_go
         if [[ $color != (always|never|auto) ]]; then
           builtin print -u2 -r -- "functions: Invalid value for '--color' option: '$color'. Expected 'always', 'never', or 'auto'"
           return 2
         fi ;;
    esac
  done
  if (( ${#dsc} + ${#e} + ${#listnames} + ${#q} + ${#cp} > 1 || ${#details} + ${#nodetails} > 1 )); then
    __fish_error usage functions 'invalid option combination'; return 2
  fi
  if [[ -n $dsc ]]; then
    (( ${#n} == 1 )) || { __fish_error usage functions 'Expected exactly one function name'; return 2 }
    __fish_is_function $n[1] || { __fish_error usage functions "Function '$n[1]' does not exist"; return 1 }
    __fish_fndesc[$n[1]]=$setdesc
    if [[ -n ${__fish_fnsrc[$n[1]]+x} ]]; then
      local __h=${__fish_fnsrc[$n[1]]%%$'\n'*} __r=${__fish_fnsrc[$n[1]]#*$'\n'}
      local __re=" --description ('[^']*'|[^ ]+)"
      [[ $__h =~ $__re ]] && __h=${__h/$MATCH/}
      [[ -n $setdesc ]] && __h+=" --description ${(q-)setdesc}"
      __fish_fnsrc[$n[1]]=$__h$'\n'$__r
    fi
    return 0
  fi
  if [[ -n $handlers ]]; then
    if [[ $kind != (|generic|variable|signal|exit|process-exit|job-exit|caller-exit|any) ]]; then
      builtin print -u2 -r -- 'functions: Expected generic | variable | signal | exit | job-id for --handlers-type'; return 2
    fi
    __fish_print_handlers "$kind"; return 0
  fi
  if [[ -n $listnames ]]; then
    if [[ $(builtin whence -w __fish_function_names 2>/dev/null) != *none* && -n $(builtin whence -w __fish_function_names 2>/dev/null) ]]; then __fish_function_names ${alln:+-a}; else builtin print -rl -- ${(ok)functions}; fi
    return
  fi
  # -q: any of the names exists (fish autoloads each, get_props_autoload)
  if [[ -n $q ]]; then
    for a in $n; do __fish_is_function $a && return 0; done
    return 1
  fi
  if [[ -n $cp ]]; then
    (( ${#n} == 2 )) || { __fish_error usage functions 'Expected exactly two names (current function name, and new function name)'; return 2 }
    __fish_is_function $n[1] || { __fish_error usage functions "Function '$n[1]' does not exist"; return 1 }
    if [[ -z $n[2] || $n[2] == (-*|*/*) || $n[2] == ('['|_|and|argparse|begin|break|builtin|case|command|continue|else|end|eval|exec|for|function|if|not|or|read|return|set|status|string|switch|test|time|while) ]]; then
      __fish_error usage functions "Illegal function name '$n[2]'"; return 2
    fi
    __fish_is_function $n[2] && { __fish_error usage functions "Function '$n[2]' already exists. Cannot create copy of '$n[1]'"; return 1 }
    builtin functions -c -- $n[1] $n[2] || return 1
    if [[ -n ${__fish_fnsrc[$n[1]]+x} ]]; then
      __fish_fnsrc[$n[2]]=${__fish_fnsrc[$n[1]]/function $n[1]/function $n[2]}
      __fish_fnlines[$n[2]]=${__fish_fnlines[$n[1]]-}
      # (the copy is defined where it was made)
      __fish_fnline[$n[2]]=${${__fish_at%% *}:-${__fish_fnline[$n[1]]-1}}
      __fish_fnfile[$n[2]]=${__fish_srcfile:-$__fish_file}
    fi
    return 0
  fi
  if [[ -n $e ]]; then for a in $n; do __fish_forget_events $a; builtin unfunction -- $a 2>/dev/null; __fish_erased[$a]=1; builtin unset "__fish_aliases[$a]" "__fish_fndesc[$a]" "__fish_fnshadow[$a]" "__fish_fnsrc[$a]" "__fish_fnlines[$a]" "__fish_fnline[$a]" "__fish_fnfile[$a]" 2>/dev/null; done; return 0; fi
  # no names lists them, as -n does
  if (( ! ${#n} )); then __fish_function_names ${alln:+-a}; return 0; fi
  if [[ -n $details ]]; then
    if (( $#n != 1 )); then builtin print -u2 -r -- "functions: --details: expected 1 arguments; got $#n"; return 2; fi
    a=$n[1]
    if ! __fish_is_function $a; then
      builtin print -r -- n/a
      [[ -n $verbose ]] && builtin print -rl -- n/a 0 n/a n/a
      return 0
    fi
    builtin print -r -- ${$(__fish_function_file $a):-stdin}
    if [[ -n $verbose ]]; then
      builtin print -r -- $'n/a\n'${__fish_fnline[$a]:-0}
      builtin print -r -- ${${__fish_fnshadow[$a]:+no-scope-shadowing}:-scope-shadowing}$'\n'${__fish_fndesc[$a]}
    fi
    return 0
  fi
  for a in $n; do
    if ! __fish_is_function $a; then (( ++res )); first=; continue; fi
    [[ -n $first ]] || builtin print
    first=
    __fish_definition $a; o=$__fish_ind
    [[ -z $nodetails ]] && o="# $(__fish_defined_in $a)"$'\n'$o
    if [[ $color == always || ( $color == auto && -t 1 ) ]]; then __fish_colorize "$o"; else builtin print -r -- "$o"; fi
  done
  return $res
}
funcsave() {
  local a dir=${XDG_CONFIG_HOME:-$HOME/.config}/fish/functions
  (( $# )) || { builtin print -u2 -r -- 'funcsave: Expected exactly one function name'; return 1 }
  for a; do
    [[ -n ${__fish_fnsrc[$a]+x} ]] || { builtin print -u2 -r -- "funcsave: Unknown function '$a'"; return 1 }
    [[ -d $dir ]] || command mkdir -p $dir
    builtin print -r -- ${__fish_fnsrc[$a]} > $dir/$a.fish
    builtin print -r -- "funcsave: wrote $dir/$a.fish"
  done
}
funced() {
  local ed= save= n tmpdir tmp wp= sum new ans which st=0 init
  local -a edw
  while [[ ${1-} == -* ]]; do
    case $1 in
      -e|--editor) ed=$2; builtin shift ;;
      --editor=*) ed=${1#--editor=} ;;
      -s|--save) save=1 ;;
      -i|--interactive) ed=fish ;;
      -h|--help) return 0 ;;
    esac
    builtin shift
  done
  (( $# )) || { builtin print -r -- 'funced: Expected at least 1 args, got only 0'; return 1 }
  (( $# == 1 )) || { builtin print -u2 -r -- 'funced: expected <= 1 arguments; got '$#; return 1 }
  n=$1
  if [[ -z $ed ]]; then
    if [[ -n ${VISUAL+x} ]]; then ed=$VISUAL; which=VISUAL
    elif [[ -n ${EDITOR+x} ]]; then ed=$EDITOR; which=EDITOR
    else ed=fish; fi
  fi
  edw=(${=ed})
  if [[ $ed != fish ]] && ! (( $+commands[$edw[1]] || $+builtins[$edw[1]] )) && ! [[ $edw[1] == */* && -x $edw[1] ]]; then
    builtin print -u2 -r -- "funced: The value for \$${which:-EDITOR} '$ed' could not be used because the command '$edw[1]' could not be found"
    ed=fish
  fi
  if [[ $ed == fish ]]; then
    IFS= read -r ans && eval "$ans"
    [[ -n $save ]] && funcsave $n
    return 0
  fi
  tmpdir=$(command mktemp -d "${TMPDIR:-/tmp}/fish-funced.XXXXXX") || return 1
  tmp=$tmpdir/$n.fish
  init="function $n"$'\n\nend'
  if (( ! $+functions[$n] )); then
    builtin print -r -- $init > $tmp
  elif [[ -f ${__fish_fnfile[$n]-} ]]; then
    wp=${__fish_fnfile[$n]}
    command cat $wp > $tmp
  else
    functions -- $n > $tmp
  fi
  sum=$(command cksum < $tmp)
  while true; do
    if ! $edw $tmp; then
      builtin print -r -- "Editing failed or was cancelled"
    else
      new=$(command cksum < $tmp)
      if [[ $new == $sum ]]; then
        builtin print -r -- "Editor exited but the function was not modified"
        builtin print -r -- "If the editor is still running, check if it waits for completion, maybe a '--wait' option?"
        [[ -n $wp ]] && source $wp
        break
      fi
      if ! source < $tmp; then
        builtin print
        ans=
        read -r ans || ans=n
        if [[ -z $ans || $ans == [Yy]([Ee][Ss]|) ]]; then continue; fi
        builtin print -r -- "Cancelled function editing"
      elif [[ -n $wp ]]; then
        if [[ -z $save ]]; then
          builtin print -r -- "Warning: the file containing this function has not been saved. Changes may be lost when fish is closed."
          ans=
          read -r ans
          [[ -z $ans || $ans == [Yy]([Ee][Ss]|) ]] && save=1
        fi
        if [[ -n $save ]]; then
          if command cp $tmp $wp 2>&1; then
            builtin print -r -- "Function saved to $wp"
            source $wp
          else
            builtin print -r -- "Saving to original location failed; saving to user configuration instead."
            wp=${__fish_config_dir[1]}/functions/${wp:t}
            if command cp $tmp $wp; then
              builtin print -r -- "Function saved to $wp"
              source $wp
            else
              builtin print -r -- "Saving to user configuration failed. Changes may be lost when fish is closed."
            fi
          fi
        fi
      elif [[ -n $save ]]; then
        funcsave $n
      else
        builtin print -r -- "Run funcsave $n to save this function to the configuration directory."
      fi
    fi
    break
  done
  command rm -f $tmp
  command rmdir $tmpdir 2>/dev/null
  return $st
}
# the file function $1 comes from as fish names it: `-` for `source` reading standard input,
# nothing when `-c` or the prompt defined it
__fish_function_file() {
  case ${__fish_fnfile[$1]-} in
    -|embedded:*) builtin print -r -- ${__fish_fnfile[$1]} ;;
    *) [[ -f ${__fish_fnfile[$1]-} ]] && builtin print -r -- ${__fish_fnfile[$1]} ;;
  esac
}
# a function's definition as shown, in __fish_ind: one with no file is indented
__fish_definition() {
  __fish_ind=${__fish_fnsrc[$1]}
  [[ -n $(__fish_function_file $1) ]] || __fish_indent "$__fish_ind"
}
__fish_defined_in() {
  local f=$(__fish_function_file $1)
  case $f in
    '') builtin print -r -- 'Defined interactively' ;;
    -) builtin print -r -- 'Defined via `source`' ;;
    *) builtin print -r -- "Defined in $f @ line ${__fish_fnline[$1]}" ;;
  esac
}
__fish_alias() {
  local -a __fish_al
  __fish_alias_src "$@" || return
  # (errors in the definition are inside fish's function `alias`)
  __fish_frame function alias '' "$@"
  local __fish_bt=$__fish_nf __fish_file=embedded:functions/alias.fish
  case $__fish_al[1] in
    help) __fish_print_help alias ;;
    list) __fish_alias_list ;;
    define)
      local __fish_srcfile=embedded:functions/alias.fish __fish_an=$__fish_al[2]
      __fish_eval "$__fish_al[4]" || return 0
      __fish_aliases[$__fish_an]=$__fish_al[3]
      (( $__fish_al[5] )) && funcsave $__fish_an
      return 0 ;;
  esac
}
__fish_alias_list() {
  local k
  for k in ${(ko)__fish_aliases}; do builtin print -r -- "alias $k $(string escape -- "$__fish_aliases[$k]")"; done
}
__fish_time_begin() {
  zmodload -F zsh/datetime p:EPOCHREALTIME 2>/dev/null
  __fish_t0=$EPOCHREALTIME
  __fish_ru0=($(__fish_rusage))
}
__fish_time_end() {
  local st=$1 t1=$EPOCHREALTIME
  local -a ru=($(__fish_rusage))
  local -F wall=$(( (t1 - __fish_t0) * 1000000 ))
  local -a row
  __fish_dur() {
    local -F v=$1
    if (( v >= 1000000 )); then printf '%8.2f %-6s' $(( v / 1000000 )) secs
    elif (( v >= 1000 )); then printf '%8.2f %-6s' $(( v / 1000 )) millis
    else printf '%8.2f %-6s' $v micros; fi
  }
  local -F fu=$(( ru[1] - __fish_ru0[1] )) fs=$(( ru[2] - __fish_ru0[2] ))
  local -F eu=$(( ru[3] - __fish_ru0[3] )) es=$(( ru[4] - __fish_ru0[4] ))
  {
    builtin print
    builtin print -r -- ${(l:56::_:)}
    builtin print -r -- "Executed in$(__fish_dur $wall)    fish           external"
    builtin print -r -- "   usr time$(__fish_dur $(( fu + eu )))$(__fish_dur $fu)$(__fish_dur $eu)"
    builtin print -r -- "   sys time$(__fish_dur $(( fs + es )))$(__fish_dur $fs)$(__fish_dur $es)"
    builtin print
  } >&2
  builtin unfunction __fish_dur
  return $st
}
# a job was started with `&`: $1 is its last process, $2 its source, the rest the names of its
# commands (jobs.rs keeps it)
__fish_jobreg() {
  local ctl=0
  [[ $__fish_job_control == full || ( $__fish_job_control == interactive && -o interactive ) ]] && ctl=1
  __fish_job_add $1 $ctl "${@[2,-1]}"
}
# `%N` among the arguments becomes the processes of job N (fish `__fish_expand_pid_args`)
__fish_expand_pids() {
  local a
  __fish_ep=()
  for a; do
    if [[ $a == %<-> ]]; then
      a=$(__fish_jobs -p $a) || return 1
      __fish_ep+=(${(f)a})
    else
      __fish_ep+=("$a")
    fi
  done
}
# fish has no kill builtin: it runs the system's
__fish_kill() { __fish_expand_pids "$@" && command kill "${__fish_ep[@]}" }
jobs() {
  [[ $# == 1 && $1 == (-h|--help) ]] && { __fish_print_help jobs; return 0 }
  __fish_jobs "$@"
}
__fish_builtin_bg() { __fish_job_help bg "$@" || __fish_job_bg "$@" }
__fish_builtin_disown() { __fish_job_help disown "$@" || __fish_job_disown "$@" }
__fish_builtin_wait() { __fish_job_help wait "$@" || __fish_job_wait "$@" }
__fish_builtin_fg() {
  __fish_job_help fg "$@" && return
  __fish_job_fg "$@" || return
  # (the engine hands over the terminal; it names the job on stdout, fish on stderr)
  [[ -z $__fish_fg_job ]] || builtin fg %$__fish_fg_job >/dev/null
}
__fish_job_help() {
  [[ $2 == (-h|--help) ]] && __fish_print_help $1
}
bg() { __fish_expand_pids "$@" && __fish_builtin_bg "${__fish_ep[@]}" }
fg() { __fish_expand_pids "$@" && __fish_builtin_fg ${__fish_ep[-1]} }
disown() { __fish_expand_pids "$@" && __fish_builtin_disown "${__fish_ep[@]}" }
wait() { __fish_expand_pids "$@" && __fish_builtin_wait "${__fish_ep[@]}" }
# `trap` is fish's own function, loaded on its first call
trap() {
  local st=$?
  builtin unfunction trap
  __fish_autoload_ok trap
  __fish_ret $st
  trap "$@"
}
fish_add_path() {
  local d new=() p=
  for d; do
    case $d in -p|--prepend) p=1 ;; -*) ;; *) [[ -d $d ]] && (( ! ${path[(Ie)$d]} )) && new+=($d) ;; esac
  done
  [[ -n $p ]] && path=($new $path) || path=($new $path)
  return 0
}
psub() {
  local f
  f=$(command mktemp "${TMPDIR:-/tmp}/.psub.XXXXXX") || return 1
  cat > $f
  builtin print -r -- $f
}
isatty() { local fd=${1-1}; case $fd in stdin) fd=0;; stdout) fd=1;; stderr) fd=2;; esac; [[ -t $fd ]] }
dirprev=()
dirnext=()
# fish's builtin: `cd` without the directory history
__fish_builtin_cd() {
  local o dir deref=
  local -a __fish_go __fish_ga
  __fish_getopt cd hLP help=h no-dereference=L dereference=P -- "$@" || return
  for o in $__fish_go; do
    case $o in
      h) __fish_print_help cd; return 0 ;;
      P) deref=1 ;;
      L) deref= ;;
    esac
  done
  if (( ${#__fish_ga} > 1 )); then builtin print -u2 -r -- "cd: expected 1 arguments; got ${#__fish_ga}"; return 2; fi
  if (( ! ${#__fish_ga} && ! ${#HOME} )); then builtin print -u2 -r -- 'cd: Could not find home directory'; return 1; fi
  dir=${__fish_ga[1]-$HOME}
  # (one that names the current directory is relative to `$PWD`, there or not)
  local to=$dir
  [[ $dir == (.|..|./*|../*) ]] && to=${${:-$PWD/$dir}:a}
  [[ $dir == [+-]* ]] && to=./$dir
  # (zsh gives `-` and `+N` a meaning)
  if [[ -n $dir ]] && builtin cd -q ${deref:+-P} -- $to 2>/dev/null; then
    (( ${#chpwd_functions} )) && for o in $chpwd_functions; do $o; done
    return 0
  fi
  __fish_cd_error "$dir"
}
# (a function of fish's, with its place in that function for an error)
cd() {
  local st=$? from=$PWD
  if [[ $# == 1 && $1 == - ]]; then
    if [[ ${__fish_cd_direction-} == next ]]; then nextd; else prevd; fi
    return
  fi
  __fish_ret $st
  __fish_frame function cd '' "$@"
  local __fish_bt=$__fish_nf __fish_file=embedded:functions/cd.fish __fish_srcfn= __fish_src= __fish_at='26 4 0' __fish_quoted='    builtin cd $argv'
  __fish_builtin_cd "$@" || return
  # a cd that stays where it was leaves no history, nor does one in a substitution
  [[ $from == $PWD ]] && return 0
  [[ $__fish_bt == *subst$'\x1e'* ]] && return 0
  dirprev+=($from)
  (( ${#dirprev} > 25 )) && dirprev[1]=()
  dirnext=()
  typeset -ga __fish_cd_direction; __fish_cd_direction=(prev)
  return 0
}
# fish's pushd with nothing to swap with, and popd with an empty stack, fail
pushd() {
  if (( ! $# && ! ${#dirstack} )); then builtin print -u2 -r -- "pushd: no other directory"; return 1; fi
  # a rotation (`pushd +2`) shows the stack, as fish's does
  if [[ ${1-} == [+-]<-> ]]; then
    (( ${1#[+-]} <= ${#dirstack} )) || { builtin print -u2 -r -- "pushd: $1: directory stack index out of range"; return 1 }
    builtin pushd "$@" >/dev/null && dirs; return
  fi
  case ${1-} in
    -h|--help) __fish_print_help pushd; return 0 ;;
    -?*) builtin print -u2 -r -- "cd: $1: unknown option"; return 2 ;;
  esac
  builtin pushd "$1"
}
popd() {
  [[ ${1-} == (-h|--help) ]] && { __fish_print_help popd; return 0 }
  if (( ! ${#dirstack} )); then builtin print -u2 -r -- "popd: Directory stack is empty…"; return 1; fi
  builtin popd
}
prevd() {
  local n=1 d list=
  [[ ${1-} == -l || ${1-} == --list ]] && { list=1; builtin shift }
  [[ ${1-} == <-> ]] && n=$1
  while (( n-- > 0 )); do
    (( ${#dirprev} )) || { builtin print -u2 -r -- 'prevd: Hit end of history'; return 1 }
    d=$dirprev[-1]
    dirprev[-1]=()
    dirnext+=($PWD)
    builtin cd -- $d
  done
  [[ -n $list ]] && dirh
  return 0
}
nextd() {
  local n=1 d list=
  [[ ${1-} == -l || ${1-} == --list ]] && { list=1; builtin shift }
  [[ ${1-} == <-> ]] && n=$1
  while (( n-- > 0 )); do
    (( ${#dirnext} )) || { builtin print -u2 -r -- 'nextd: Hit end of history'; return 1 }
    d=$dirnext[-1]
    dirnext[-1]=()
    dirprev+=($PWD)
    builtin cd -- $d
  done
  [[ -n $list ]] && dirh
  return 0
}
dirh() {
  local i
  for (( i = 1; i <= ${#dirprev}; i++ )); do
    builtin print -r -- "$(printf '%2d' $(( ${#dirprev} - i + 1 )))) ${dirprev[i]}"
  done
  builtin print -r -- "${PWD}"$'\e[m'
  for (( i = ${#dirnext}; i >= 1; i-- )); do
    builtin print -r -- "$(printf '%2d' $(( ${#dirnext} - i + 1 )))) ${dirnext[i]}"
  done
  builtin print
}
# fish lists its history newest first and, on a terminal, through a pager
# (history.fish:75-99): __fish_anypager's choice of $PAGER when it exists, else
# less, lv, most or more, with less told to act like cat when the list fits
# the lines `builtin history search` prints: syntax-coloured as fish colours them
# (fish/highlight.rs) when --color is `always`, or `auto` and stdout is a terminal
typeset -ga __fish_hist_app
# `history` is fish's own function over the builtin below, loaded on its first call (zsh's
# builtin of that name would be found before it)
history() {
  local st=$?
  builtin unfunction history
  __fish_autoload_ok history
  __fish_ret $st
  history "$@"
}
__fish_history_sub() {
  if [[ -n $sub ]]; then
    builtin print -u2 -r -- "history: $sub $1: options cannot be used together"; return 1
  fi
  sub=$1
}
__fish_builtin_history() {
  local a o sub= mode= flags= max= fmt= color=auto
  local -a args=() __fish_go __fish_ga keep
  # (`-5` is `-n 5`, and `-t`'s argument is always attached)
  while (( $# )); do
    case $1 in
      --) break ;;
      -<->) args+=(--max=${1#-}) ;;
      --show-time=*) args+=(--format=${1#*=}) ;;
      -t?*) args+=(--format=${1#-t}) ;;
      *) args+=("$1") ;;
    esac
    builtin shift
  done
  __fish_getopt +history CRcehmn:ptz prefix=p contains=c help=h show-time=t format:=T exact=e max:=n null=z case-sensitive=C delete=D search=S save=V clear=X merge=M reverse=R color:=k -- "$args[@]" "$@" || return
  while (( $#__fish_go )); do
    o=$__fish_go[1]; builtin shift __fish_go
    case $o in
      h) __fish_print_help history; return 0 ;;
      p) mode=prefix ;;
      c) mode=contains ;;
      e) mode=exact ;;
      [CRz]) flags+=$o ;;
      t) flags+=t fmt='# %c%n' ;;
      T) flags+=t fmt=$__fish_go[1]; builtin shift __fish_go ;;
      n) max=$__fish_go[1]; builtin shift __fish_go
         if [[ $max != (|-|+)<-> ]]; then builtin print -u2 -r -- "history: $max: invalid integer"; return 2; fi ;;
      k) color=$__fish_go[1]; builtin shift __fish_go
         if [[ $color != (always|never|auto) ]]; then
           builtin print -u2 -r -- "history: Invalid value for '--color' option: '$color'. Expected 'always', 'never', or 'auto'"
           return 2
         fi ;;
      D) __fish_history_sub delete || return ;;
      S) __fish_history_sub search || return ;;
      V) __fish_history_sub save || return ;;
      X) __fish_history_sub clear || return ;;
      M) __fish_history_sub merge || return ;;
    esac
  done
  case ${__fish_ga[1]-} in
    search|delete|merge|save|clear|clear-session|append)
      __fish_history_sub $__fish_ga[1] || return 2
      builtin shift __fish_ga ;;
  esac
  case $sub in
    clear|clear-session|merge|save)
      if [[ -n $mode || $flags == *[tz]* ]]; then builtin print -u2 -r -- "history $sub: subcommand takes no options"; return 2; fi
      if (( $#__fish_ga )); then builtin print -u2 -r -- "history $sub: expected 0 arguments; got $#__fish_ga"; return 2; fi ;;
  esac
  case $sub in
    |search)
      [[ $color == always || ( $color == auto && -t 1 ) ]] && flags+=c
      __fish_history_search "${mode:-contains}" "$flags" "$max" "$fmt" "$__fish_ga[@]"
      return ;;
    append)
      for a in "$__fish_ga[@]"; do __fish_hist_app+=("$a"); builtin print -s -r -- "$a" 2>/dev/null; done ;;
    save) builtin fc -W 2>/dev/null ;;
    merge)
      if (( ${+__fish_virt_fish_private_mode} )); then
        builtin print -u2 -r -- "history: can't merge history in private mode"; return 2
      fi
      [[ -o interactive ]] && builtin fc -R 2>/dev/null ;;
    clear)
      __fish_hist_app=()
      __fish_history_delete --all
      builtin fc -p ;;
    delete)
      if [[ ${mode:-exact} != exact ]]; then builtin print -u2 -r -- 'builtin history delete only supports --exact'; return 2; fi
      if [[ $flags != *C* ]]; then builtin print -u2 -r -- 'builtin history delete --exact requires --case-sensitive'; return 2; fi
      (( $#__fish_ga )) || return 0
      for a in ${(kon)history}; do keep+=("${history[$a]}"); done
      for a in "$__fish_ga[@]"; do
        keep=("${(@)keep:#${(b)a}}")
        __fish_hist_app=("${(@)__fish_hist_app:#${(b)a}}")
        __fish_history_delete --exact "$a"
      done
      builtin fc -p
      for a in "$keep[@]"; do builtin print -s -r -- "$a"; done ;;
  esac
  return 0
}
typeset -gA __fish_widgets=(
  forward-char forward-char backward-char backward-char forward-word forward-word
  backward-word backward-word beginning-of-line beginning-of-line end-of-line end-of-line
  kill-line kill-line backward-kill-line backward-kill-line kill-word kill-word
  backward-kill-word backward-kill-word delete-char delete-char
  backward-delete-char backward-delete-char accept-autosuggestion forward-char
  history-search-backward history-search-backward history-search-forward history-search-forward
  up-or-search up-line-or-search down-or-search down-line-or-search complete complete-word
  execute accept-line clear-screen clear-screen yank yank kill-whole-line kill-whole-line
  transpose-chars transpose-chars upcase-word up-case-word downcase-word down-case-word
  undo undo redo redo repaint redisplay cancel __fish_cancel beginning-of-history beginning-of-history
  end-of-history end-of-history
)
integer __fish_nbinds=0
# the bindings, as `bind` lists them: "mode US sets-mode US key US commands US file US preset"
# (the key as fish names it)
# (commands joined by \x02; preset is 1 for one of fish's own; then the key as given), in the order made
typeset -ga __fish_binds
# the widget a key had before a script bound it, by "keymap key"
typeset -gA __fish_key_was
# which of fish's functions the presets are to come from, once something asks for them
typeset -g __fish_presets_from= __fish_binding_presets=
# fish's own table for the key bindings in use, by running its function: only the table is
# filled, since the keys are the editor's already
__fish_load_presets() {
  local n=$__fish_presets_from body
  [[ -n $n ]] || return 0
  __fish_presets_from=
  body=${functions[$n]}
  builtin unfunction -- $n
  if __fish_autoload $n 2>/dev/null; then
    __fish_binding_presets=1
    __fish_binds=("${(@)__fish_binds:#*$'\x1f'1$'\x1f'*}")
    $n >/dev/null 2>&1
    __fish_binding_presets=
  fi
  functions[$n]=$body
}
# fish's preset bindings outside an interactive shell: KEY FUNCTION
for __n __k in "''" self-insert 'enter' execute 'tab' complete 'ctrl-c' cancel-commandline 'ctrl-d' exit 'ctrl-e' bind 'ctrl-s' pager-toggle-search 'ctrl-u' backward-kill-line 'backspace' backward-delete-char 'up' up-line 'down' down-line 'right' forward-char 'left' backward-char 'ctrl-p' up-line 'ctrl-n' down-line 'ctrl-b' backward-char 'ctrl-f' forward-char '\e\[A' up-line '\e\[B' down-line '\e\[C' forward-char '\e\[D' backward-char; do
  __fish_binds+=("default"$'\x1f'"default"$'\x1f'"$__n"$'\x1f'"$__k"$'\x1f'$'\x1f'1$'\x1f')
done
builtin unset __n __k
# `bind --function-names` and `bind --key-names`
__fish_bind_functions="accept-autosuggestion
and
backward-bigword
backward-bigword-end
backward-char
backward-char-passive
backward-delete-char
backward-jump
backward-jump-till
backward-kill-bigword
backward-kill-line
backward-kill-path-component
backward-kill-token
backward-kill-word
backward-path-component
backward-token
backward-word
backward-word-end
begin-selection
begin-undo-group
beginning-of-buffer
beginning-of-history
beginning-of-line
cancel
cancel-commandline
capitalize-word
clear-commandline
clear-screen
complete
complete-and-search
delete-char
delete-or-exit
down-line
downcase-selection
downcase-word
end-of-buffer
end-of-history
end-of-line
end-selection
end-undo-group
execute
exit
expand-abbr
force-repaint
forward-bigword
forward-bigword-end
forward-bigword-vi
forward-char
forward-char-passive
forward-jump
forward-jump-till
forward-path-component
forward-single-char
forward-token
forward-word
forward-word-end
forward-word-vi
get-key
history-delete
history-last-token-search-backward
history-last-token-search-forward
history-pager
history-pager-delete
history-prefix-search-backward
history-prefix-search-forward
history-search-backward
history-search-forward
history-token-search-backward
history-token-search-forward
insert-line-over
insert-line-under
jump-till-matching-bracket
jump-to-matching-bracket
kill-a-bigword
kill-a-word
kill-bigword
kill-bigword-vi
kill-inner-bigword
kill-inner-line
kill-inner-word
kill-line
kill-path-component
kill-selection
kill-token
kill-whole-line
kill-word
kill-word-vi
nextd-or-forward-word
or
pager-toggle-search
prevd-or-backward-word
redo
repaint
repaint-mode
repeat-jump
repeat-jump-reverse
scrollback-push
self-insert
self-insert-notfirst
suppress-autosuggestion
swap-selection-start-stop
togglecase-char
togglecase-selection
transpose-chars
transpose-words
undo
up-line
upcase-selection
upcase-word
yank
yank-pop"
__fish_bind_keynames="backspace
comma
delete
down
end
enter
escape
f1
f10
f11
f12
f2
f3
f4
f5
f6
f7
f8
f9
home
insert
left
menu
minus
pagedown
pageup
printscreen
right
space
tab
up"
# one binding record as `bind` prints it
__fish_bind_fmt() {
  local cmd line
  local -a fs=("${(@ps:\x1f:)1}")
  line=bind
  [[ -n $fs[6] ]] && line+=' --preset'
  [[ $fs[1] != default ]] && line+=" -M $fs[1]"
  [[ $fs[2] != $fs[1] ]] && line+=" -m $fs[2]"
  line+=" $fs[3]"
  # (plain words, nearly all of them, need no escaping)
  for cmd in "${(@ps:\x02:)fs[4]}"; do
    if [[ -z $cmd || $cmd == *[^a-zA-Z0-9_-]* ]]; then line+=" $(string escape -- "$cmd")"; else line+=" $cmd"; fi
  done
  builtin print -r -- $line
}
# the bindings (of mode $2, if $1), fish's own for $3 = 1, each under the file that made it
__fish_bind_list() {
  local rec file=
  local -a fs
  for rec in "${__fish_binds[@]}"; do
    fs=("${(@ps:\x1f:)rec}")
    [[ $fs[6] != "$3" || -n $1 && $fs[1] != $2 ]] && continue
    [[ $fs[5] != $file ]] && { file=$fs[5]; builtin print -r -- "# Defined in $file:"; }
    __fish_bind_fmt $rec
  done
}
# the editor's keymap for a mode, when it has one
__fish_bind_keymap() {
  case $1 in
    default) [[ ${fish_key_bindings-} == fish_vi_key_bindings ]] && builtin print -rn vicmd || builtin print -rn main ;;
    insert) builtin print -rn viins ;;
    visual) builtin print -rn visual ;;
  esac
}
# the key $2 of mode $1 does again what it did before it was bound
__fish_bind_restore() {
  # ($2: what the key sends)
  local w=$(__fish_bind_keymap $1) key=$2 was k
  [[ -n $w && -n $key ]] || return 0
  k=$w$'\x1f'$key
  was=${__fish_key_was[$k]-}
  if [[ -n $was && $was != undefined-key ]]; then builtin bindkey -M $w -- "$key" $was 2>/dev/null
  else builtin bindkey -M $w -r -- "$key" 2>/dev/null; fi
  return 0
}
__fish_bind() {
  builtin setopt localoptions extendedglob
  local erase= key= cmd w body mode=default sets= user= all= rec f k i found modegiven=
  local -a pos
  # (the table of what a script bound, which `bind` shows back)
  local silent= preset= keys= names= help=
  local -a __fish_go __fish_ga __fp
  __fish_getopt +bind aehkKfM:Lm:s all=a erase=e function-names=f help=h key=k key-names=K list-modes=L mode:=M \
    preset=p sets-mode:=m silent=s user=u color:=C -- "$@" || return
  i=1
  while (( i <= ${#__fish_go} )); do
    case ${__fish_go[i]} in
      [Mm])
        k=${__fish_go[i+1]}
        if [[ $k != [A-Za-z0-9_]## ]]; then
          builtin print -u2 -r -- "bind: $k: invalid mode name. See \`help language#shell-variable-and-function-names\`"; return 2
        fi
        if [[ ${__fish_go[i]} == M ]]; then mode=$k modegiven=1; else sets=$k; fi
        (( i++ )) ;;
      C) (( i++ )) ;;
      a) all=1 ;;
      e) erase=1 ;;
      f) names=1 ;;
      K) keys=1 ;;
      h) help=1 ;;
      p) preset=1 ;;
      s) silent=1 ;;
      u) user=1 ;;
      k) builtin print -u2 -r -- "bind: the -k/--key syntax is no longer supported. See \`bind --help\` and \`bind --key-names\`"; return 2 ;;
      L)
        __fish_load_presets
        pos=(default)
        for rec in "${__fish_binds[@]}"; do f=("${(@ps:\x1f:)rec}"); pos+=($f[1] $f[2]); done
        () { local LC_ALL=C; builtin print -rl -- ${(ou)@} } $pos
        return 0 ;;
    esac
    (( i++ ))
  done
  __fp=("${__fish_ga[@]}")
  [[ -n $sets ]] || sets=$mode
  if [[ -n $help ]]; then __fish_print_help bind; return 0; fi
  if [[ -n $names ]]; then builtin print -r -- "$__fish_bind_functions"; return 0; fi
  if [[ -n $keys ]]; then builtin print -r -- "$__fish_bind_keynames"; return 0; fi
  [[ -n $__fish_binding_presets ]] || __fish_load_presets
  if [[ -n $erase ]] && (( ! ${#__fp} )); then
    # `bind -e -a`: all of them, or those of a mode
    [[ -n $all ]] || return 0
    for rec in "${__fish_binds[@]}"; do
      f=("${(@ps:\x1f:)rec}")
      if [[ ( -n $modegiven && $f[1] != $mode ) || ( -n $f[6] && -z $preset ) || ( -z $f[6] && -n $preset && -z $user ) ]]; then
        pos+=("$rec")
      elif [[ -z $__fish_binding_presets ]]; then
        { __fish_key "$f[7]" && __fish_bind_restore $f[1] "$__fish_kb"; }
      fi
    done
    __fish_binds=("${pos[@]}")
    return 0
  fi
  if (( ! ${#__fp} )); then
    [[ -n $preset || -z $user ]] && __fish_bind_list "$modegiven" "$mode" 1
    [[ -n $preset && -z $user ]] || __fish_bind_list "$modegiven" "$mode"
    return 0
  fi
  __fish_key "${__fp[1]}" || return 1
  k=$__fish_kn
  # where the user's binding of the key is, and fish's
  local -i mine=0 theirs=0
  # (the patterns are made here: in a subscript $'\x1f' is not a separator)
  rec=$mode$'\x1f*\x1f'${(b)k}$'\x1f*\x1f*\x1f'
  pos=($rec$'\x1f*' ${rec}1$'\x1f*')
  mine=${__fish_binds[(I)$pos[1]]}
  theirs=${__fish_binds[(I)$pos[2]]}
  if [[ -n $erase ]]; then
    found=
    if [[ -n $preset ]] && (( theirs )); then
      __fish_binds[theirs]=(); found=1
      (( mine > theirs )) && (( mine-- ))
    fi
    if [[ -z $preset || -n $user ]] && (( mine )); then __fish_binds[mine]=(); mine=0 found=1; fi
    [[ -n $found ]] || { builtin print -u2 -r -- "bind: No binding found for key$__fish_ks"; return 1 }
    (( mine )) || __fish_bind_restore $mode "$__fish_kb"
    return 0
  fi
  if (( ${#__fp} == 1 )); then
    [[ -n $preset || -z $user ]] && (( theirs )) && { __fish_bind_fmt $__fish_binds[theirs]; keys=1; }
    [[ -z $preset || -n $user ]] && (( mine )) && { __fish_bind_fmt $__fish_binds[mine]; keys=1; }
    [[ -n $keys ]] && return 0
    [[ -n $silent ]] || builtin print -u2 -r -- "bind: No binding found for key$__fish_ks"
    return 1
  fi
  found=$mine
  [[ -n $preset && -z $user ]] && found=$theirs
  rec="$mode"$'\x1f'"$sets"$'\x1f'"$k"$'\x1f'"${(pj:\x02:)${(@)__fp[2,-1]}}"$'\x1f'"${__fish_srcfile:-$__fish_file}"$'\x1f'"${${preset:+1}:-}"$'\x1f'"${__fp[1]}"
  if (( found )); then __fish_binds[found]=$rec; else __fish_binds+=("$rec"); fi
  # (the user's own binding of the key stays the one in force)
  [[ -n $__fish_binding_presets || -n $preset && $mine != 0 ]] && return 0
  key=$__fish_kb
  [[ -n $key ]] || return 0
  w=$(__fish_bind_keymap $mode)
  [[ -n $w ]] || return 0
  pos=(-M $w)
  k=$w$'\x1f'$key
  (( ${+__fish_key_was[$k]} )) || __fish_key_was[$k]=${"$(builtin bindkey $pos -- "$key" 2>/dev/null)"##* }
  builtin shift __fp
  if (( ${#__fp} == 1 )); then
    cmd=$__fp[1]
  else
    # (each is a function of the editor or a script)
    cmd=
    for k in "${__fp[@]}"; do [[ -n ${__fish_widgets[$k]} ]] && k="commandline -f $k"; cmd+=$k$'\n'; done
  fi
  [[ -n $cmd ]] || return 0
  if [[ -n ${__fish_widgets[$cmd]} ]]; then
    builtin bindkey $pos -- "$key" ${__fish_widgets[$cmd]}
  else
    (( __fish_nbinds++ ))
    w=__fish_bind_$__fish_nbinds
    body=$(builtin print -r -- "$cmd" | '@ZSHRS@' --fish-translate -) || return 1
    builtin eval "$w() { $body
builtin zle reset-prompt }"
    builtin zle -N $w
    builtin bindkey $pos -- "$key" $w
  fi
  return 0
}
__fish_commandline() {
  # (what to do to the line: commandline.rs)
  local t __fish_do=
  __fish_cmdline "${BUFFER-}" "${CURSOR--1}" "${MARK-0}" "${REGION_ACTIVE-0}" "$@" || return
  case $__fish_do in
    function)
      [[ -o zle ]] || return 0
      for t in "${__fish_ga[@]}"; do builtin zle ${__fish_widgets[$t]:-$t} 2>/dev/null; done ;;
    edit)
      if (( ${+CURSOR} )); then
        BUFFER=$__fish_cb CURSOR=$__fish_cc
      else
        # (typed at a prompt: it is the next line)
        builtin print -rz -- "$__fish_cb"
      fi ;;
  esac
  return 0
}
typeset -gA __fish_events __fish_evfn __fish_pathvars __fish_gset
typeset -ga __fish_evq __fish_lblock __fish_sigq __fish_ended __fish_ep
typeset -gi __fish_gblock=0 __fish_bd=0 __fish_sigbusy=0 __fish_exit_handlers=0
typeset -g __fish_uf= __fish_fg_job= __fish_dn= __fish_dh= __fish_dd= __fish_ik=
typeset -ga __fish_de __fish_dw
# fish local name -> zsh parameter, for code that names variables at run time (emit.rs `dynamic_names`)
typeset -gA __fish_lm
# __fish_events: the functions of each event, by `NAME`, `var:NAME`, `sig:NAME`, `process:PID`
# or `job:PID`; __fish_evfn: the events of each function
__fish_on_event() {
  case $1 in
    fish_preexec) __fish_hook preexec __fish_at_preexec ;;
    fish_postexec) __fish_hook preexec __fish_at_preexec; __fish_hook precmd __fish_at_prompt ;;
    fish_prompt) __fish_hook precmd __fish_at_prompt ;;
    fish_exit|process:$$) __fish_hook zshexit __fish_at_exit ;;
  esac
  __fish_events[$1]+="${__fish_events[$1]:+ }$2"
  __fish_evfn[$2]+=" $1"
}
# the engine's hook $1 calls $2 from now on
__fish_hook() {
  local -a f=("${(@P)${:-${1}_functions}}")
  (( ${f[(I)$2]} )) || builtin eval "${1}_functions+=($2)"
}
# the engine's hooks, as fish's events: with the command line, or the status the shell ends with
__fish_at_preexec() { typeset -g __fish_rl=$1; __fish_fire fish_preexec "$1" }
__fish_at_prompt() {
  # (a line that is not complete goes on in the same editor)
  [[ -z ${__fish_pl-} ]] || return 0
  local line=${__fish_rl-}
  if [[ -n ${__fish_rl+x} ]]; then
    builtin unset __fish_rl
    __fish_ret ${__fish_prompt_st:-0}
    __fish_fire fish_postexec "$line"
  fi
  __fish_ret ${__fish_prompt_st:-0}
  __fish_fire fish_prompt
}
__fish_at_exit() {
  # (it comes from no file)
  local __fish_xs=$? __fish_file=
  __fish_lblock=()
  __fish_ret $__fish_xs
  __fish_fire process:$$ PROCESS_EXIT $$ $__fish_xs
  __fish_ret $__fish_xs
  __fish_fire fish_exit $__fish_xs
}
# function $1 is erased or defined anew
__fish_forget_events() {
  [[ -n ${__fish_evfn[$1]+x} ]] || return 0
  local e
  local -a left
  for e in ${=__fish_evfn[$1]}; do
    left=(${=__fish_events[$e]})
    left=(${left:#$1})
    if (( $#left )); then
      __fish_events[$e]="$left"
    else
      builtin unset "__fish_events[$e]"
      # (fish keeps catching a signal it had a handler for, but for those that end it)
      [[ $e == sig:(INT|HUP|TERM) ]] && builtin trap - ${e#sig:}
    fi
  done
  builtin unset "__fish_evfn[$1]"
}
# run the handlers of event $1 with the other arguments, or keep it while events are blocked
__fish_fire() {
  # (the handlers see the status there was)
  local __fish_es=$? __fish_ek=$1 __fish_ef __fish_tn=1
  builtin shift
  # (those held back come first)
  (( $#__fish_evq )) && ! __fish_blocked && __fish_drain
  if __fish_blocked; then __fish_evq+=("${(j: :)${(@q)__fish_ek}} ${(j: :)${(@q)@}}"); return 0; fi
  # (a stack trace ends at the handler, called on line 1 of the file)
  local __fish_bt= __fish_at='1 0 0'
  for __fish_ef in ${=__fish_events[$__fish_ek]}; do __fish_ret $__fish_es; "$__fish_ef" "$@"; done
  return 0
}
# the user function that is running, with its depth
__fish_user_frame() {
  local -a f=(${funcstack:#(__fish_*|block|emit)})
  __fish_uf=$#f:${f[1]-}
}
# run the events that were held back
__fish_drain() {
  local __fish_re
  local -a __fish_rq=("${__fish_evq[@]}")
  __fish_evq=()
  for __fish_re in "${__fish_rq[@]}"; do builtin eval "__fish_fire $__fish_re"; done
}
# are events held back? A `block` ends with the function it was called in; __fish_lblock has
# the frame of each and how many compound commands it is in there
__fish_blocked() {
  (( __fish_gblock )) && return 0
  (( $#__fish_lblock )) || return 1
  __fish_user_frame
  while (( $#__fish_lblock )); do
    [[ $__fish_uf == ${__fish_lblock[-1]% *} || ${__fish_uf%%:*} -gt ${__fish_lblock[-1]%%:*} ]] && return 0
    builtin shift -p __fish_lblock
  done
  return 1
}
block() {
  local o erase= scope=
  local -a __fish_go __fish_ga
  __fish_getopt block eghl erase=e local=l global=g help=h -- "$@" || return
  for o in $__fish_go; do
    case $o in
      h) __fish_print_help block; return 0 ;;
      e) erase=1 ;;
      *) scope=$o ;;
    esac
  done
  if [[ -n $erase ]]; then
    [[ -z $scope ]] || { builtin print -u2 -r -- 'block: Can not specify scope when removing block'; return 2 }
    (( __fish_gblock )) || { builtin print -u2 -r -- 'block: No blocks defined'; return 1 }
    (( --__fish_gblock ))
    return 0
  fi
  __fish_user_frame
  # (outside of everything, `--local` is global, and no option lasts until the end)
  if [[ $scope == g ]] || [[ $scope == l && $__fish_uf == 0:* && $__fish_bd == 0 ]]; then
    (( ++__fish_gblock ))
  else
    __fish_lblock+=("$__fish_uf $__fish_bd")
    [[ $__fish_uf == 0:* ]] && zshexit_functions=(__fish_exit_unblock ${zshexit_functions:#__fish_exit_unblock})
  fi
  return 0
}
# the end of compound command number $1 of this function; with $2, events come now
__fish_unblock() {
  local s=$?
  __fish_user_frame
  while [[ -n ${__fish_lblock[-1]-} && ${__fish_lblock[-1]% *} == $__fish_uf ]] && (( ${__fish_lblock[-1]##* } >= $1 )); do
    builtin shift -p __fish_lblock
  done
  [[ -n ${2-} ]] && (( $#__fish_evq )) && ! __fish_blocked && __fish_drain
  return $s
}
__fish_exit_unblock() {
  __fish_lblock=()
  (( $#__fish_evq )) && __fish_drain
}
# between statements: events that were held back, then what ended
__fish_reap() {
  local __fish_rs=$? __fish_re
  local -a __fish_rps=("${pipestatus[@]}")
  if (( ! ZSH_SUBSHELL )); then
    (( $#__fish_evq )) && ! __fish_blocked && __fish_drain
    if (( __fish_exit_handlers )) && __fish_exits; then
      for __fish_re in "${__fish_ended[@]}"; do __fish_exit_event ${=__fish_re}; done
    fi
  fi
  __fish_ret_pipeline -s $__fish_rs "${__fish_rps[@]}"
}
# `process PID STATUS`, or `job PID…` with every process of the job
__fish_exit_event() {
  local kind=$1 p k
  local -a done=()
  builtin shift
  if [[ $kind == process ]]; then
    for k in $1 0; do [[ -n ${__fish_events[process:$k]+x} ]] && __fish_fire process:$k PROCESS_EXIT $1 $2; done
  else
    for p in "$@" 0; do [[ -n ${__fish_events[job:$p]+x} ]] && __fish_fire job:$p JOB_EXIT $p 0; done
  fi
  return 0
}
# function $1, defined at $2-$5, has an option that $6 says is wrong: it is not defined
__fish_bad_handler() {
  __fish_error at "${(@)@[2,5]}" "function: $6"$'\n'
  builtin unfunction -- $1; builtin unset "__fish_fnsrc[$1]"
  return 2
}
# `function $2 --on-job-exit $1` and `--on-process-exit`; for `caller`, the place of the
# definition follows
__fish_on_job() {
  if [[ $1 == caller ]]; then
    (( ${+__fish_incs} )) && return 0
    __fish_bad_handler $2 "${(@)@[3,6]}" 'calling job for event handler not found'; return
  fi
  __fish_on_exit job $1 $2
}
__fish_on_process() {
  if [[ $1 == $$ ]]; then
    # the shell's own exit
    __fish_on_event process:$$ $2; return
  fi
  __fish_on_exit process $1 $2
}
__fish_on_exit() {
  __fish_watch_exit $2
  __fish_exit_handlers=1
  [[ -o interactive ]] && (( ! ${precmd_functions[(I)__fish_reap]} )) && precmd_functions+=(__fish_reap)
  __fish_on_event $1:$2 $3
}
# `function $2 --on-signal $1`
__fish_on_signal() {
  local sig=${1#SIG}
  __fish_on_event sig:$sig $2
  builtin trap "__fish_signal_event $sig" $sig 2>/dev/null
  return 0
}
# the handlers and wrapped commands of the function `__fish_function_header` just read the
# header of; the place of the definition follows
__fish_function_handlers() {
  local k v
  for k v in "${__fish_de[@]}"; do __fish_on_$k "$v" $__fish_dn "$@" || return; done
  for v in "${__fish_dw[@]}"; do __fish_complete_wrap $__fish_dn "$v"; done
  return 0
}
# a signal that comes while a handler runs waits for it
__fish_signal_event() {
  __fish_sigq+=($1)
  (( __fish_sigbusy )) && return
  __fish_sigbusy=1
  while (( $#__fish_sigq )); do
    set -- $__fish_sigq[1]
    builtin shift __fish_sigq
    __fish_fire sig:$1 SIG$1
  done
  __fish_sigbusy=0
}
emit() {
  local -a __fish_go __fish_ga
  __fish_getopt +emit +h help=h -- "$@" || return
  (( ${#__fish_go} )) && { __fish_print_help emit; return 0; }
  set -- "${__fish_ga[@]}"
  (( $# )) || { builtin print -u2 -r -- 'emit: expected event name'; return 2; }
  __fish_fire "$@"
}
# `--on-variable NAME`: only PWD can be watched (it changes through chpwd)
__fish_on_variable() {
  __fish_on_event var:$1 $2
  [[ $1 == PWD ]] && (( ${chpwd_functions[(I)__fish_pwd_event]} )) || [[ $1 != PWD ]] || chpwd_functions+=(__fish_pwd_event)
}
# ($3: the status, when it is not that of the assignment)
__fish_var_event() { __fish_ret ${3:-${__fish_rc:-0}}; __fish_fire var:$1 VARIABLE $2 $1 }
__fish_pwd_event() { __fish_fire var:PWD VARIABLE SET PWD }
vared() {
  (( $# == 1 )) || { builtin print -u2 -r -- "vared: Expected exactly one argument, got $#."; return 0; }
  builtin vared "$@"
}
fish_vi_key_bindings() { builtin bindkey -v; typeset -g fish_key_bindings=fish_vi_key_bindings __fish_presets_from=fish_vi_key_bindings; return 0 }
fish_default_key_bindings() { builtin bindkey -e; typeset -g fish_key_bindings=fish_default_key_bindings __fish_presets_from=fish_default_key_bindings; return 0 }
fish_hybrid_key_bindings() { builtin bindkey -e; typeset -g fish_key_bindings=fish_hybrid_key_bindings __fish_presets_from=fish_hybrid_key_bindings; return 0 }
[[ -o interactive ]] && __fish_presets_from=fish_default_key_bindings
# fish's own fish_config loads on first use; this stands in when no fish is installed
__fish_status_file get-file functions/fish_config.fish >/dev/null 2>&1 || fish_config() { return 0 }
# `complete` reached indirectly (`set c complete …; $c …`); a literal `complete`
# word is rewritten to __fish_complete by the translator
complete() { __fish_complete "$@" }
command_not_found_handler() {
  # (the status and pipeline statuses the command was called with, before the autoload's own)
  local __fish_hs=$? __fish_hps="${(j: :)pipestatus}"
  # fish autoloads a function from NAME.fish on $fish_function_path (and its own functions)
  # (one there already was passed over: `command NAME`)
  if [[ -z ${functions[$1]+x} ]] && __fish_autoload_ok "$1"; then
    [[ -n $__fish_handover ]] || __fish_handover=$__fish_hps
    __fish_ret $__fish_hs
    "$@"; return
  fi
  __fish_not_found "$@"
}
# the user's `fish_command_not_found`, when there is one, says it instead of the shell: to the
# shell's own standard error, as every message about a command that cannot start
__fish_not_found() {
  local __fish_d
  if [[ -z ${functions[fish_command_not_found]+x} && -z ${__fish_erased[fish_command_not_found]+x} ]]; then
    for __fish_d in "${fish_function_path[@]}"; do
      [[ $__fish_d == $__fish_data_dir/* || ! -r $__fish_d/fish_command_not_found.fish ]] && continue
      __fish_autoload fish_command_not_found; break
    done
  fi
  if [[ -n ${functions[fish_command_not_found]+x} ]]; then
    local __fish_was=$__fish_at
    fish_command_not_found "$@" >&$__fish_sfd 2>&$__fish_sfd
    __fish_at=$__fish_was
    __fish_error unknown-at
  else
    __fish_error unknown "$1"
  fi
  __fish_xerr=127; return 127
}
# `$1`: may a function be loaded for it? (ready.rs, for a command that is not there)
__fish_unready() {
  local __fish_al=$1
  builtin shift
  if [[ -n $__fish_al ]] && __fish_autoload_ok "$1"; then __fish_rd=0; return 0; fi
  __fish_not_found "$@"
  __fish_rd=127
}
__fish_cl_words() { (( $# )) && builtin print -rl -- "$@"; return 0 }
# a command whose name has characters zsh's lookup takes for something else
__fish_odd() {
  if [[ -n ${functions[(e)$1]+x} ]]; then "$@"
  elif [[ -n ${commands[(e)$1]+x} ]]; then command "$@"
  else command_not_found_handler "$@"; fi
}
__fish_is_dir() {
  local d
  [[ -d $1 ]] && return 0
  [[ $1 == (/|./|../)* ]] && return 1
  for d in "${cdpath[@]}"; do [[ -d $d/$1 ]] && return 0; done
  return 1
}
__fish_dot() { local __fish_srccmd=.; source "$@" }
source() {
  local __fish_srcst=$? __fish_srccmd=${__fish_srccmd:-source}
  case ${1-} in
    -h|--help) __fish_print_help source; return ;;
    --) builtin shift ;;
    -?*) __fish_error usage $__fish_srccmd "$1: unknown option"; return 2 ;;
  esac
  __fish_ret $__fish_srcst
  # no file: fish reads the script from stdin (`cmd completion fish | source`)
  local __f=${1:--} __fish_tr
  (( $# )) && builtin shift
  local __fish_srcfile=$__f
  # the block fish's error messages list, and the file the code comes from
  local __fish_bt="source"$'\x1e'"$__fish_file"$'\x1e'"${__fish_at%% *}"$'\x1e'"$__f"${__fish_bt:+$'\x1d'$__fish_bt} __fish_file=$__f __fish_srcfn= __fish_src= __fish_xerr=0 __fish_td=$(( ${__fish_tl:-0} + 2 ))
  __fish_translate source "$__f" || return
  () { builtin eval "$__fish_tr" } "$@"
}
__fish_eval() { __fish_eval_text 0 "$@" }
__fish_eval_in_loop() { __fish_eval_text 1 "$@" }
__fish_eval_text() {
  local __fish_lp=$1
  builtin shift
  # (an error in it is shown in its own text)
  local __fish_tr= __fish_srcfn= __fish_src="$*" __fish_td=$(( ${__fish_tl:-0} + 1 ))
  # (the locals in view, which the code may name: emit.rs `dynamic_names`)
  __fish_translate eval "$*" "${(j: :)${(@kv)__fish_lm}}" $__fish_lp || return
  # (nothing here: the text makes a local, and the caller runs it)
  [[ -z $__fish_tr ]] || builtin eval "$__fish_tr"
}
eval() { __fish_eval "$@" }
# `__fish_run -DECORATION STDIN LINE COL LEN TEXT WORD…`: a command whose name came out of
# a variable or a substitution (emit.rs, parse_execution.rs `expand_command`)
__fish_run() {
  __fish_st __fish_ds
  local __fish_in=$2 __fish_dec=${1#-}
  __fish_at="$3 $4 $5"
  # ($7: how many words the command word gave)
  if [[ $7 == 0 || -z ${8-} ]]; then
    __fish_error at $3 $4 $5 "$6" 'The expanded command was empty.'
    __fish_xerr=123; return 123
  fi
  case $8 in
    !|and|begin|builtin|command|else|exec|if|not|or|time|while)
      __fish_error at $3 $4 $5 "$6" 'The expanded command is a keyword.'
      __fish_xerr=123; return 123 ;;
  esac
  builtin shift 7
  if [[ $__fish_dec == builtin ]] && ! __fish_builtin_q $1; then
    builtin print -r -u2 -- "error: Unknown builtin '$1'"; return 1
  fi
  # (a directory alone is a `cd` to it)
  if [[ $# == 1 && $1 == (..|/*|./*|../*|~*|*/) ]] && __fish_is_dir "$1"; then cd -- "$1"; return; fi
  # (one that is not there: reported here, in the shell itself)
  __fish_ready "$__fish_dec" "$__fish_at" "$@" $'\x1f'
  [[ $__fish_rd == 0 ]] || return $__fish_rd
  case $__fish_dec in
    command) __fish_ret $__fish_ds; command "$@"; return ;;
    exec) __fish_ret $__fish_ds; exec "$@"; return ;;
  esac
  # (names whose fish meaning is in the translation)
  case $1 in
    set|read|echo|printf|test|\[|kill|alias|abbr|argparse|status|bind|commandline|complete|eval)
      if [[ $__fish_dec == builtin ]] || (( ! ${+__fish_fnsrc[$1]} )); then
        local __fish_words=${(j: :)${(@f)"$(string escape -- "$@")"}}
        __fish_ret $__fish_ds; __fish_eval "$__fish_words"; return
      fi ;;
  esac
  if [[ -n $__fish_in && $1 == (string|count|math|path) ]]; then
    __fish_ret $__fish_ds; __fish_stdin=1 "$@"
  else
    # (a builtin of the engine's that fish does not have is no builtin)
    if [[ -n ${builtins[$1]-} && -z ${functions[$1]+x} ]] && ! __fish_builtin_q "$1"; then
      __fish_ret $__fish_ds; command "$@"; return
    fi
    __fish_ret $__fish_ds; "$@"
  fi
}
__fish_uvar_save() {
  # $1 is the zsh parameter; an exported list lives in __fx_NAME
  local n=$1 name=$1 exp=
  local -a v
  case $n in __fx_*) name=${n#__fx_}; exp=--export ;; esac
  [[ ${(Pt)n} == *export* ]] && exp=--export
  v=("${(@P)n}")
  __fish_uvar_write $exp $name "${v[@]}"
  [[ -n ${__fish_uvar_marker-} ]] && : > $__fish_uvar_marker
  return 0
}
__fish_uvar_erase() {
  __fish_uvar_write -e ${1#__fx_}
  [[ -n ${__fish_uvar_marker-} ]] && : > $__fish_uvar_marker
  return 0
}
__fish_uvar_load
# fish applies $fish_features once, at startup (fish.rs:469-473)
__fish_features_apply "${fish_features[@]}"
if [[ -o interactive ]]; then
  __fish_uvar_marker=${TMPDIR:-/tmp}/.fish_uvar.$$
  : > $__fish_uvar_marker
  __fish_uvar_sync() {
    [[ $__fish_uvar_file -nt $__fish_uvar_marker ]] || return 0
    __fish_uvar_load
    : > $__fish_uvar_marker
  }
  __fish_uvar_cleanup() { command rm -f $__fish_uvar_marker }
  precmd_functions+=(__fish_uvar_sync)
  # The terminal title (fish reader.rs:5060-5137): fish_title's output lines run
  # together, or fish's default `echo (status current-command) " " $PWD`, as OSC 0;
  # fish_tab_title's as OSC 1; then SGR 0. Before a command ($1 = the line) a
  # written title is followed by a carriage return.
  __fish_write_title() {
    # (nothing it runs is traced, nor what the prompt runs)
    local t w= __fish_tn=1
    if (( $+functions[fish_title] )) || __fish_autoload_ok fish_title 2>/dev/null; then
      t=${(j::)${(f)"$(fish_title ${1:+"$1"})"}}
    else
      t="$__fish_status_command   $PWD"
    fi
    [[ -n $t ]] && { builtin print -rn -- $'\e]0;'"$t"$'\e\\'; w=1 }
    if (( $+functions[fish_tab_title] )) || __fish_autoload_ok fish_tab_title 2>/dev/null; then
      t=${(j::)${(f)"$(fish_tab_title ${1:+"$1"})"}}
      [[ -n $t ]] && { builtin print -rn -- $'\e]1;'"$t"$'\e\\'; w=1 }
    fi
    builtin print -rn -- $'\e[m'
    [[ -n $1 && -n $w ]] && builtin print -rn -- $'\r'
    return 0
  }
  # Run by the shell after the OSC 133;C mark of an interactive line, before the
  # line runs (fish reader.rs:6398-6407): `status current-command` becomes the
  # line's first word that is not an assignment (tok_command, tokenizer.rs:896 —
  # nothing when a separator or redirection comes first), then the title.
  __fish_command_begin() {
    builtin setopt localoptions extendedglob
    local w first=
    for w in ${(z)1}; do
      [[ $w == [[:alpha:]_][[:alnum:]_]#=* ]] && continue
      [[ $w == (\;|\||\|\||\&|\&\&|\&\||[0-9]#[\<\>]*|$'\n') ]] || first=$w
      break
    done
    if [[ -n $first ]]; then
      __fish_status_command=$first
      __fish_status_commandline=$1
    fi
    __fish_write_title "$1"
  }
  # back to the program name once the line is done, then the prompt's title.
  # First fish's startup queries (once; fish/term.rs) and the line fish
  # abandons before a prompt (screen.rs:695-739): a plain CR the first time;
  # after a command the cursor shown again (reader.rs:894), then the
  # PROMPT_SP mark, a dim ⏎ and spaces to the width, so output that did not
  # end in a newline keeps its line, then CR, ⏎, a space, CR and a clear.
  typeset -g __fish_prompted=0
  __fish_prompt_title() {
    __fish_term_init
    if (( __fish_prompted )); then
      builtin print -rn -- $'\e[?25h'
      (( COLUMNS > 1 )) && printf '\e[2m⏎\e[m%*s' $(( COLUMNS - 1 )) ''
      builtin print -rn -- $'\r⏎ \r\e[K'
    else
      builtin print -rn -- $'\r'
      __fish_prompted=1
    fi
    __fish_status_command=fish
    __fish_status_commandline=
    __fish_write_title
  }
  precmd_functions+=(__fish_prompt_title)
  zshexit_functions+=(__fish_uvar_cleanup)
fi
umask=(${(l:4::0:)$(builtin umask)})
CMD_DURATION=(0)
fish_pid=($$)
fish_kill_signal=(0)
FISH_VERSION=@FISH_VERSION@
version=(@FISH_VERSION@)
# fish's own default prompt (functions/fish_prompt.fish) loads on first use; this
# stands in only when no fish is installed to read it from
__fish_status_file get-file functions/fish_prompt.fish >/dev/null 2>&1 ||
  fish_prompt() { builtin print -rn -- "${USER}@${HOST%%.*} ${PWD/#$HOME/~}> " }
__fish_prompt_render() {
  builtin setopt local_options extended_glob
  local o __fish_tn=1
  # the prompt reads the status and pipeline statuses of the line just run, which zsh's
  # own hooks have replaced by now: __fish_save_status kept them. (PROMPT calls this in
  # the shell, not a subshell, as fish does: the globals the prompt sets, such as
  # __fish_prompt_status_generation, and the functions it autoloads stay.)
  o=${ __fish_handover=$__fish_prompt_ps; __fish_ret $__fish_prompt_st; "$1" }
  o=${o//\%/%%}
  builtin print -rn -- "${o//(#m)$'\e'\[[0-9;:]#m/%{${MATCH}%\}}"
}
if [[ -o interactive ]]; then
  # the first hook before a prompt keeps the line's status and pipeline statuses for the
  # prompt, and counts the line in $status_generation as fish's reader does
  # (reader.rs:875-879: each command line run; an empty one leaves both as they were)
  __fish_save_status() {
    local st=$? ps="${(j: :)pipestatus}"
    (( __fish_ran )) || return 0
    __fish_prompt_st=$st __fish_prompt_ps=$ps __fish_ran=0
    (( __fish_virt_status_generation[1]++ ))
  }
  __fish_mark_ran() { __fish_ran=1 }
  precmd_functions=(__fish_save_status $precmd_functions)
  preexec_functions+=(__fish_mark_ran)
  builtin setopt prompt_subst
  PROMPT='${ __fish_prompt_render fish_prompt }'
  __fish_rprompt() { (( $+functions[fish_right_prompt] )) && __fish_prompt_render fish_right_prompt }
  RPROMPT='${ __fish_rprompt }'
  # fish completes out of the box: compsys, with fish's own definitions first.
  # -u: fish loads completions from every directory on its paths without an
  # ownership audit, so compaudit must not stop the shell at a [y/n] prompt
  # (Homebrew leaves /opt/homebrew/share/zsh group-writable)
  autoload -Uz compinit && compinit -u -d ${ZSHRS_HOME:-$HOME/.zshrs}/fish.zcompdump
  zstyle ':completion:*' completer _fish_complete _complete _ignored
  # fish's pager: the TAB after a list selects in it, and Enter takes the
  # selection without running the line (complist menu selection)
  zmodload zsh/complist
  zstyle ':completion:*' menu select
  # a list taller than the terminal says which of its rows are shown, as
  # fish's pager does (`%r` is `rows A to B of N` in --fish)
  zstyle ':completion:*' select-prompt '%r'
  builtin bindkey -M menuselect '^[[Z' reverse-menu-complete
  builtin bindkey -M menuselect '^[' send-break
  # fish's shift-tab is complete-and-search: the pager with a search field and
  # its first match selected; what is typed while selecting goes into the
  # field and filters the list (reader.rs CompleteAndSearch, pager.rs
  # refilter_completions), and TAB shows a list cut short in full. zsh's menu
  # selection ends at a key it has no use for and leaves the key to be read
  # again: the widget reads it and selects anew. _fish_complete reads the
  # search from __fish_search (and __fish_search_disc, -M once disclosed) and
  # leaves the number of matches in __fish_search_n.
  __fish_search_key() { : }
  builtin zle -N __fish_search_key
  builtin zle -C __fish_menu_select .menu-select _main_complete
  __fish_complete_and_search() {
    local line=$BUFFER cur=$CURSOR key left right k
    # the menu's own TAB, ^A and ^E, which _fish_complete hands to this widget
    # while searching (TAB discloses, ^A/^E move in the search field)
    local -A menukeys
    for k in '^I' '^A' '^E'; do
      menukeys[$k]=${${(z)"$(builtin bindkey -M menuselect $k)"}[2]}
    done
    # the search field is a line of its own: the text left and right of its cursor
    local -i pos=0
    typeset -g __fish_search= __fish_search_disc= __fish_search_n=0
    {
      while :; do
        builtin zle __fish_menu_select
        for k in ${(k)menukeys}; do builtin bindkey -M menuselect $k $menukeys[$k]; done
        # with several matches selecting ends with one taken or the line put
        # back, unless it left a key to read; one or none is not selected in,
        # and the list stays up for the next key
        (( __fish_search_n > 1 && ! KEYS_QUEUED_COUNT )) && break
        (( __fish_search_n > 1 )) || builtin zle -R
        read -k key || break
        left=${__fish_search[1,pos]} right=${__fish_search[pos+1,-1]}
        # fish edits the search field with the line's editing keys (emacs
        # bindings); the rest end the search
        case $key in
          $'\t') __fish_search_disc=-M ;;
          $'\x7f'|$'\b') left=${left%?} ;;
          $'\x01') right=$left$right left= ;;
          $'\x05') left+=$right right= ;;
          # these move the selection, as the arrows do; with one match or none
          # there is nothing to move to
          $'\x02'|$'\x06') ;;
          $'\x0b') right= ;;
          $'\x15') left= ;;
          $'\x04') right=${right[2,-1]} ;;
          # backward-kill-path-component: the separators before the cursor, then the component
          $'\x17')
            while [[ $left == *[/[:space:]] ]]; do left=${left%?}; done
            while [[ -n $left && $left != *[/[:space:]] ]]; do left=${left%?}; done ;;
          # transpose-chars: at the end the last two, else those around the cursor
          $'\x14')
            [[ -z $right && ${#left} -ge 2 ]] && left=${left[1,-3]}${left[-1]}${left[-2]}
            [[ -n $right && -n $left ]] && left=${left%?}${right[1]}${left[-1]} right=${right[2,-1]} ;;
          [[:print:]]) left+=$key ;;
          # the single match is taken; escape puts the line back
          $'\r'|$'\n') (( __fish_search_n )) && break; builtin zle -U -- "$key"; break ;;
          $'\e') (( __fish_search_n > 1 )) || BUFFER=$line CURSOR=$cur; break ;;
          *) builtin zle -U -- "$key"; break ;;
        esac
        __fish_search=$left$right pos=${#left}
        BUFFER=$line CURSOR=$cur
      done
    } always {
      # the list a single match or none left up goes with the pager
      (( __fish_search_n > 1 )) || builtin zle -R -c
      for k in ${(k)menukeys}; do builtin bindkey -M menuselect $k $menukeys[$k]; done
      builtin unset __fish_search __fish_search_disc __fish_search_n
    }
  }
  builtin zle -N __fish_complete_and_search
  builtin bindkey -M emacs '^[[Z' __fish_complete_and_search
  builtin bindkey -M viins '^[[Z' __fish_complete_and_search
  # up from the first match ends the selection with the list still shown
  # (complist sets __fish_deselected); the up or down after that selects
  # again, the last match or the first (fish reader.rs UpLine/DownLine with a
  # pager shown but nothing selected); otherwise they move through history
  __fish_pager_updown() {
    if [[ -n $__fish_deselected && $LASTWIDGET == (complete-word|reverse-menu-complete|__fish_menu_select|__fish_complete_and_search) ]]; then
      __fish_deselected=
      [[ $WIDGET == *up-* ]] && builtin zle -U $'\e[Z'
      builtin zle __fish_menu_select
    else
      builtin zle ${WIDGET#__fish_pager_}
    fi
  }
  # the pager's state between completions (_fish_complete, complist), made
  # here so `set -n` counts them among the shell's own
  typeset -g __fish_pager_rows=0 __fish_pager_cut __fish_deselected
  builtin zle -N __fish_pager_up-line-or-history __fish_pager_updown
  builtin zle -N __fish_pager_down-line-or-history __fish_pager_updown
  for __n in emacs viins; do
    builtin bindkey -M $__n '^[[A' __fish_pager_up-line-or-history
    builtin bindkey -M $__n '^[OA' __fish_pager_up-line-or-history
    builtin bindkey -M $__n '^[[B' __fish_pager_down-line-or-history
    builtin bindkey -M $__n '^[OB' __fish_pager_down-line-or-history
  done
  # fish's escape is `cancel`: it closes the pager and drops the suggestion, and the line stays
  __fish_cancel() { POSTDISPLAY=; builtin zle -R }
  builtin zle -N __fish_cancel
  builtin bindkey -M emacs '^[' __fish_cancel
  # fish's TAB completes; it never expands a variable or a wildcard in place
  builtin bindkey -M emacs '^I' complete-word
  builtin bindkey -M viins '^I' complete-word
  # fish draws the line before a prompt itself (__fish_prompt_title): no zsh CR
  # or PROMPT_SP mark
  unsetopt prompt_cr prompt_sp
  # the keypad in application mode (`\e=`, fish/term.rs) sends SS3 codes, which
  # fish reads as the keys they stand for (input_common.rs parse_ss3)
  for __n __v in p 0 q 1 r 2 s 3 t 4 u 5 v 6 w 7 x 8 y 9 j '*' k + l , m - n . o / X = M '^M'; do
    builtin bindkey -M emacs -s "^[O$__n" "$__v"
    builtin bindkey -M viins -s "^[O$__n" "$__v"
  done
  builtin unset __v
  compdef _precommand and or not begin
fi
# the `__` names above are the shell's own; `set -n` lists none of them
# (`__fish_ds` is first set by __fish_run, after this list is taken)
typeset -g __fish_ds=0
typeset -gA __fish_internal
# These stand for functions of fish's, for when there is no fish to take them from: the first
# call loads fish's own, if it can
__fish_own() {
  local n=$1 body=${functions[$1]}
  builtin unfunction -- $n
  __fish_autoload_ok $n 2>/dev/null && return 0
  functions[$n]=$body
  return 1
}
typeset -ga __fish_own_names=(isatty dirh nextd prevd cdh pushd popd psub fish_add_path funcsave vared bg fg disown setenv)
for __n in $__fish_own_names; do
  functions[$__n]="__fish_sms=\$?
if __fish_own $__n; then __fish_ret \$__fish_sms; $__n \"\$@\"; return; fi
__fish_ret \$__fish_sms
${functions[$__n]-__fish_error unknown $__n}"
done
# (not the ones imported from the environment, such as macOS's __CF_USER_TEXT_ENCODING:
# fish lists those)
for __n in ${(k)parameters[(I)__*]}; do [[ ${parameters[$__n]} == *export* ]] || __fish_internal[$__n]=1; done
builtin unset __n
# fish's share/config.fish: the default theme's colours, for the variables not already set
# (after the snapshot above: `set --names` in fish_config reads it). `-f` is fish's
# --no-config, which skips share/config.fish and so this as well.
if [[ -o rcs && -o interactive ]] && __fish_status_file get-file functions/fish_config.fish >/dev/null 2>&1; then
  __fish_theme_migrate 2>/dev/null
fi
if [[ -o rcs ]] && { [[ -o interactive ]] || (( ${+__fish_force_load_default_theme} )) } && __fish_status_file get-file functions/fish_config.fish >/dev/null 2>&1; then
  fish_config theme choose default --no-override
fi
# share/config.fish also defines the debugger's SIGTRAP handler (line 107),
# which fish lists among its functions (`complete -C 'fish_s'`); what the
# translator makes of it, with where fish says it comes from
if [[ -o rcs ]]; then
  function fish_sigtrap_handler {
    __fish_frame function fish_sigtrap_handler "${(j: :)pipestatus}" "$@"; local __fish_fs=$? __fish_bt=$__fish_nf __fish_file=$__fish_nfile __fish_srcfn=fish_sigtrap_handler __fish_xerr=0
    __fish_ret $__fish_fs
    breakpoint
  }
  __fish_fnsrc[fish_sigtrap_handler]=$'function fish_sigtrap_handler --description \'TRAP handler: debug prompt\' --no-scope-shadowing --on-signal SIGTRAP\n    breakpoint\nend'
  __fish_fnlines[fish_sigtrap_handler]=$'function fish_sigtrap_handler --on-signal TRAP --no-scope-shadowing --description "TRAP handler: debug prompt"\n    breakpoint\nend'
  __fish_fnline[fish_sigtrap_handler]=107
  __fish_fnfile[fish_sigtrap_handler]=embedded:config.fish
  __fish_fndesc[fish_sigtrap_handler]='TRAP handler: debug prompt'
  __fish_fnshadow[fish_sigtrap_handler]=1
  __fish_on_signal TRAP fish_sigtrap_handler
fi
