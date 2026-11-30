setopt bsd_echo no_banghist no_multios no_equals interactive_comments no_shwordsplit no_ksharrays
__fish_echo() {
  local nl=1 sep=' ' esc= a i c out
  while (( $# )); do
    a=$1
    if [[ $a == -- ]]; then shift; break; fi
    [[ $a =~ '^-[nseE]+$' ]] || break
    for (( i = 2; i <= ${#a}; i++ )); do
      c=${a[i]}
      case $c in n) nl= ;; s) sep= ;; e) esc=1 ;; E) esc= ;; esac
    done
    shift
  done
  out=${(pj.$sep.)@}
  # fish reads `\0` and up to three octal digits; zsh reads `\0` with up to three digits differently
  if [[ -n $esc ]]; then
    setopt localoptions extendedglob
    # `\c` ends the output, newline included; an escape fish does not know is kept as written
    if [[ $out == *'\c'* ]]; then out=${out%%\\c*}; nl=; fi
    out=${out//(#b)\\([^abefnrtvxXuUc0-7\\])/\\\\$match[1]}
    while [[ $out == (#b)(*)\\0([0-7](#c1,3))(*) ]]; do
      out=$match[1]\\x${(l:2::0:)${$(( [##16] 8#$match[2] ))#16#}}$match[3]
    done
  fi
  if [[ -n $esc ]]; then print -n -- "$out"; else print -rn -- "$out"; fi
  [[ -n $nl ]] && print
  return 0
}
# where the running code is, for fish's error messages (fish/report.rs): the blocks it is
# in, its file (the script's, a sourced file's, a function's own), the command being
# run, the source a function or substitution came from, and the last expansion error
typeset -g __fish_file=${ZSH_SCRIPT-} __fish_at= __fish_srcfn= __fish_src= __fish_xe=0 __fish_xerr=0 __fish_xa= __fish_xt= __fish_nf= __fish_nfile= __fish_handover= __fish_prompt_st=0 __fish_prompt_ps=0 __fish_ran=0
typeset -ga __fish_npa=()
typeset -g __fish_bt=
# `CMD || __fish_st VAR`: the status of CMD into VAR (where the text cannot say `$?`)
__fish_st() { local __s=$?; typeset -g $1=$__s; return $__s }
# `__fish_lm[NAME]=PARAM` that keeps the status (emit.rs `register`)
__fish_reg() { local __s=$?; __fish_lm[$1]=$2; return $__s }
_() { print -r -- "$*" }
__fish_builtin_q() { local n; for n; do [[ -n ${(M)${(f)"$(__fish_builtin_names)"}:#$n} ]] || return 1; done }
__fish_command_query() {
  local quiet= all= n r=0 a ch
  local -a hits
  while [[ ${1-} == -* && ${1-} != -- ]]; do
    a=$1; shift
    for ch in ${(s::)a#-}; do case $ch in q) quiet=1 ;; a) all=1 ;; esac; done
  done
  [[ ${1-} == -- ]] && shift
  for n; do
    hits=(${(f)"$(whence -p ${all:+-a} -- $n 2>/dev/null)"})
    (( ${#hits} )) || { r=127; continue }
    [[ -n $quiet ]] && continue
    if [[ -n $all ]]; then print -rl -- $hits; else print -r -- $hits[1]; fi
  done
  return $r
}
# `$name[tokens]`: the elements fish's parse_slice (expand.rs) selects, stored in the
# array DEST. Usage: __fish_index DEST NAME 'TOKENS', or __fish_index DEST - 'TOKENS'
# VALUE… for a list that is not a named parameter ($argv). Negative indices count from
# the end; an index outside the list selects nothing; `a..b` runs in either direction,
# forced backwards when only `a` is negative and forwards when only `b` is, otherwise
# clamped to the last element (a range wholly past the end is skipped); an empty `a` is
# 1 for the first index, an empty `b` is -1.
__fish_index() {
  # (the list is read before any command runs: `$pipestatus` is the caller's only until then)
  local __dest=$1 __name=$2 __s=$3 __t __a __b __n __i __j __d __set=${(P)+2} __src=("${(@P)2}")
  local -a __toks __idx __out
  # fish lets whitespace stand on either side of `..` (`[2 ..3]`, `[1.. ]`)
  while [[ $__s == *" .."* ]]; do __s=${__s// ../..}; done
  while [[ $__s == *".. "* ]]; do __s=${__s//.. /..}; done
  __toks=(${=__s})
  if [[ $__name == - ]]; then
    __src=("${@:4}")
  elif (( ! __set )); then
    __src=()
  fi
  __n=$#__src
  for __t in $__toks; do
    if [[ $__t == *..* ]]; then
      __a=${__t%%..*} __b=${__t#*..}
      [[ -z $__a && $#__idx == 0 ]] && __a=1
      [[ -z $__b ]] && __b=-1
      [[ $__a =~ '^[-+]?[0-9]+$' && $__b =~ '^[-+]?[0-9]+$' ]] || continue
      (( __i = __a < 0 ? __n + __a + 1 : __a, __j = __b < 0 ? __n + __b + 1 : __b ))
      (( __i > __n && __j > __n )) && continue
      if (( (__a < 0) != (__b < 0) )); then
        (( __d = __b < 0 ? 1 : -1 ))
      else
        (( __d = __j < __i ? -1 : 1, __i = __i > __n ? __n : __i, __j = __j > __n ? __n : __j ))
      fi
      for (( ; __i * __d <= __j * __d; __i += __d )); do __idx+=($__i); done
    elif [[ $__t =~ '^[-+]?[0-9]+$' ]]; then
      (( __i = __t < 0 ? __n + __t + 1 : __t ))
      __idx+=($__i)
    fi
  done
  for __i in $__idx; do
    (( __i >= 1 && __i <= __n )) && __out+=("${__src[__i]}")
  done
  typeset -ga $__dest
  builtin eval "$__dest=(\"\${(@)__out}\")"
}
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
  setopt localoptions extendedglob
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
}
# `status current-command` / `current-commandline`: the program name and nothing,
# except while an interactive line runs (fish reader.rs:6398-6402, 6428-6438)
__fish_status_command=fish
__fish_status_commandline=
status() {
  case ${1-} in
    is-interactive|-i|--is-interactive) [[ -o interactive ]] ;;
    is-login|-l|--is-login) [[ -o login ]] ;;
    is-command-substitution|-c) (( ZSH_SUBSHELL || ${+__fish_incs} )) ;;
    is-block|is-breakpoint|is-event|-b) return 1 ;;
    job-control|-j) (( $# > 1 )) && return 0; return 1 ;;
    features) __fish_features ;;
    get-file|list-files) __fish_status_file "$@" ;;
    test-feature) [[ -n ${__fish_feature_flags[$2]-} ]] || return 2; [[ ${__fish_feature_flags[$2]} == on ]] ;;
    filename|-f|--current-filename) print -r -- ${ZSH_ARGZERO:-Standard input} ;;
    current-command) print -r -- $__fish_status_command ;;
    current-commandline) print -r -- $__fish_status_commandline ;;
    current-function|function) print -r -- ${funcstack[2]:-Not a function} ;;
    fish-path) print -r -- '@ZSHRS@' ;;
    current-line-number|line-number|-n) print -r -- $LINENO ;;
    basename) print -r -- ${ZSH_ARGZERO:t} ;;
    dirname) print -r -- ${ZSH_ARGZERO:A:h} ;;
    stack-trace|print-stack-trace) __fish_error trace ;;
    buildinfo|terminal-os) return 0 ;;
    '') [[ -o interactive ]] && print -r -- 'This is an interactive session' || print -r -- 'This is a non-interactive session' ;;
    *) print -u2 -r -- "status $1: invalid subcommand"; return 2 ;;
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
  __fish_cpsort "${(@k)parameters}"
  for __n in "${__srt[@]}"; do
    __k=$__n
    case $__n in
      _fl_top_*) __k=${__n#_fl_top_}; [[ $__sc == g ]] && continue; [[ -n $__hasin ]] && continue ;;
      _fl<->_*) __k=${__n#_fl<->_}; [[ $__sc == g ]] && continue; [[ -n $__hasin && -z ${__in[(r)$__n]} ]] && continue ;;
      __fx_*) continue ;;
      # this function's own locals and the shell's scratch variables
      __sc|__nm|__ex|__lg|__n|__k|__line|__v|__t|__vals|__out|__in|__srt|__hasin|__virtual|__fn|__fv) continue ;;
      __fx_*|__fc<->|__fa<->|__fi<->_<->|__fish_(cs|ps|rc|nrc|nq|av|nav|srcfile|argv|argv_opts|argflags|ipf|ipf<->|ips|rrc|ipp|iph|hist_app|rz|rzn|rzw|rzs|io|iv|tw|en|erc|ix|w|qe|qc|csv|rv|lm|ss|bs|fs|fl|es|nr|incs|hs|rt|hps|ev|pss|pst|sws|swv)) continue ;;
      # every other `__` name is a user's (fish's own scripts set many), bar what this file made
      __fish_uvar_*|__fish_inh_*|__fish_(bin|cache|config|data|help|man|sysconf|user_data)_dir) continue ;;
      __*) (( ${+__fish_internal[$__n]} )) && continue; [[ $__sc == l ]] && continue ;;
      _fish_x|_fl*|_fish_v_*|.*) continue ;;
      # zsh's own parameters, which fish does not have (unless they came from the
      # environment, as anything exported does)
      CPUTYPE|HOST|INFOPATH|KEYTIMEOUT|LISTMAX|LOGNAME|MACHTYPE|MAILCHECK|OSTYPE|TIMEFMT|TMPPREFIX|TTY|VENDOR|ZSH_*|signals)
        [[ $__sc != l && ${parameters[$__n]} == *export* ]] || continue ;;
      chpwd_functions|precmd_functions|preexec_functions|zshexit_functions|periodic_functions|*_functions) continue ;;
      dirprev|dirnext) (( ${#${(P)__n}} )) || continue ;;
      PWD) [[ -n $__ex ]] || continue ;;
      # fish has these only when they came from the environment (zsh sets OLDPWD
      # itself, unexported)
      SHLVL|OLDPWD) [[ $__sc != l && ${parameters[$__n]} == *export* ]] || continue ;;
      path) __k=PATH; [[ $__sc == l ]] && continue ;;
      cdpath) __k=CDPATH; [[ $__sc == l ]] && continue ;;
      manpath) __k=MANPATH; [[ $__sc == l ]] && continue ;;
      *) [[ $__sc == l ]] && continue ;;
    esac
    __t=${(Pt)__n}
    [[ $__t == *association* || ( $__t == *special* && $__t != *export* ) ]] && continue
    [[ -n $__ex && $__t != *export* ]] && continue
    if [[ -n $__nm ]]; then __out+=($__k); continue; fi
    # the path variables are lists in fish: their elements, from the tied arrays
    if [[ $__n == (PATH|CDPATH|MANPATH|FPATH) ]]; then __vals=("${(@P)${(L)__n}}")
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
      fish_terminal_color_theme '' history '' hostname ${HOST%%.*}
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
  (( ${#__out} )) && print -rl -- "${(@)__out}"
  return 0
}
# read -z with several variables or -a: split the NUL-terminated record on whitespace as
# fish does; the last variable keeps the rest of the record as it is, newline included
__fish_readz() {
  setopt localoptions extendedglob
  local __fish_rzm=$1 __fish_rzs __fish_rzn __fish_rzw; shift
  IFS= builtin read -r -d '' __fish_rzs; local __fish_rzr=$?
  [[ $__fish_rzr == 1 && -n $__fish_rzs ]] && __fish_rzr=0
  if [[ $__fish_rzm == a ]]; then
    __fish_rzw=(${=__fish_rzs}); set -A "$1" "${__fish_rzw[@]}"
    return $__fish_rzr
  fi
  while (( $# > 1 )); do
    __fish_rzs=${__fish_rzs##[[:space:]]#}
    __fish_rzn=${__fish_rzs%%[[:space:]]*}
    : ${(P)1::=$__fish_rzn}
    __fish_rzs=${__fish_rzs#$__fish_rzn}
    shift
  done
  __fish_rzs=${__fish_rzs##[[:space:]]#}
  : ${(P)1::=$__fish_rzs}
  return $__fish_rzr
}

__fish_set_show() {
  local z=$1 n=$2 t kind=global exp=unexported cnt
  local -a vals
  [[ ${+parameters[$z]} == 1 ]] || return 0
  t=${(Pt)z}
  [[ $z == _fl* ]] && kind=local
  [[ $t == *export* || $z == __fx_* ]] && exp=exported
  if [[ $t == array* ]]; then vals=("${(@P)z}")
  elif [[ $exp == exported ]]; then
    # an exported list is one joined string in the environment
    if __fish_is_pathvar $n; then vals=("${(@s.:.)${(P)z}}"); else vals=(${=${(P)z}}); fi
  else vals=("${(P)z}"); fi
  local what="with ${#vals} elements" orig
  case $n in
    PATH|CDPATH|MANPATH)
      [[ ${(Pt)n} == *export* || ${(t)PATH} == *export* ]] && exp=exported
      what="a path variable with ${#vals} elements" ;;
    *) __fish_is_pathvar $n && what="a path variable with ${#vals} elements" ;;
  esac
  print -r -- "\$${n}: set in $kind scope, $exp, $what"
  local i
  for (( i = 1; i <= ${#vals}; i++ )); do print -r -- "\$${n}[$i]: |${vals[i]}|"; done
  [[ $exp == exported ]] && orig=$(__fish_inherited $n) && print -r -- "\$${n}: originally inherited as |$orig|"
  return 0
}
typeset -gA __fish_abbrs __fish_fnsrc __fish_fnlines __fish_fnline __fish_fnfile __fish_aliases __fish_fndesc __fish_fnshadow
# fish variable name -> zsh parameter, for names only known at run time (`$$name`)
typeset -gA __fish_zmap=(PATH path CDPATH cdpath MANPATH manpath hostname HOST)
for __n in path cdpath fpath manpath mailpath module_path signals options commands functions aliases parameters history widgets keymaps modules nameddirs userdirs galiases saliases funcstack jobtexts builtins reswords status prompt psvar watch; do
  [[ -n ${__fish_zmap[$__n]+x} ]] || __fish_zmap[$__n]=_fish_v_$__n
done
unset __n
# variables fish always has that no zsh parameter stands for: readable through `$$name`
typeset -ga __fish_virt_status_generation=(0) __fish_virt_fish_killring=() __fish_virt_history=() __fish_virt_fish_bind_mode=(default) __fish_virt_IFS=($'\n \t')
# `--no-config` (`-f`) is also fish's private mode: fish_private_mode is 1 and
# fish_history empty; otherwise neither is set
[[ -o rcs ]] || typeset -ga __fish_virt_fish_private_mode=(1) __fish_virt_fish_history=('')
__fish_zmap+=(fish_history __fish_virt_fish_history IFS __fish_virt_IFS status '?' status_generation __fish_virt_status_generation fish_killring __fish_virt_fish_killring history __fish_virt_history fish_bind_mode __fish_virt_fish_bind_mode fish_private_mode __fish_virt_fish_private_mode)
(( COLUMNS )) || COLUMNS=80
(( LINES )) || LINES=24
typeset -ga __fish_abbr_order
# fish's abbr (builtins/abbr.rs). A record is "position US expansion US regex US function US
# cursor-marker US commands" (US = \x1f, the commands joined by \x02), kept in the order added.
# Only a plain one (no regex, function or command restriction) is also a zsh alias, which is
# what expands it at the prompt.
__fish_abbr() {
  local pos=command a name exp regex= func= cursor= op= rec old new i line
  local -a args=() cmds=() ops=() f
  local us=$'\x1f'
  while (( $# )); do
    a=$1; shift
    case $a in
      -a|--add) ops+=(add) ;; -e|--erase) ops+=(erase) ;; -l|--list) ops+=(list) ;;
      -s|--show) ops+=(show) ;; -q|--query) ops+=(query) ;; --rename) ops+=(rename) ;;
      -p|--position|-r|--regex|-f|--function|-c|--command)
        (( $# )) || { print -u2 -r -- "abbr: $a: option requires an argument"; return 2 }
        case $a in
          -p|--position) pos=$1 ;; -r|--regex) regex=$1 ;; -f|--function) func=$1 ;; *) cmds+=($1) ;;
        esac
        shift ;;
      --position=*) pos=${a#*=} ;; --regex=*) regex=${a#*=} ;;
      --function=*) func=${a#*=} ;; --command=*) cmds+=(${a#*=}) ;;
      --set-cursor) cursor=% ;; --set-cursor=*) cursor=${a#*=} ;;
      -h|--help) return 0 ;;
      --) args+=("$@"); break ;;
      -*) print -u2 -r -- "abbr: $a: unknown option"; return 2 ;;
      *) args+=("$a") ;;
    esac
  done
  if (( ${#ops} > 1 )); then print -u2 -r -- "abbr: Cannot combine options ${ops[1]}, ${ops[2]}"; return 2; fi
  op=${ops[1]:-}
  [[ -z $op ]] && { (( ${#args} )) && op=add || op=show }
  if [[ $pos != (command|anywhere) ]]; then
    print -u2 -r -- "abbr: Invalid position '$pos'"$'\n'"Position must be one of: command, anywhere"; return 2
  fi
  case $op in
    add)
      if [[ -n $func ]]; then
        (( ${#args} )) || { print -u2 -r -- 'abbr --add: Requires at least two arguments'; return 2 }
        (( ${#args} == 1 )) || { print -u2 -r -- 'abbr: too many arguments'; return 2 }
      else
        (( ${#args} >= 2 )) || { print -u2 -r -- 'abbr --add: Requires at least two arguments'; return 2 }
      fi
      name=$args[1]; exp="${(j: :)args[2,-1]}"
      if [[ $name == *[[:space:]]* ]]; then
        print -u2 -r -- "abbr --add: Abbreviation '$name' cannot have spaces in the word"; return 2
      fi
      (( ${#cmds} )) && pos=anywhere
      __fish_abbr_order=("${(@)__fish_abbr_order:#$name}" $name)
      __fish_abbrs[$name]="$pos$us$exp$us$regex$us$func$us$cursor$us${(pj:\x02:)cmds}"
      unalias -- "$name" 2>/dev/null
      if [[ -z $regex && -z $func && ${#cmds} == 0 ]]; then
        if [[ $pos == anywhere ]]; then alias -g -- "$name=$exp"; else alias -- "$name=$exp"; fi
      fi ;;
    show)
      for name in "${__fish_abbr_order[@]}"; do
        f=("${(@ps:\x1f:)__fish_abbrs[$name]}")
        line="abbr -a"
        [[ $f[1] == anywhere ]] && line+=" --position anywhere"
        [[ -n $f[3] ]] && line+=" --regex $(string escape -- "$f[3]")"
        for i in ${(ps:\x02:)f[6]}; do line+=" --command $(string escape -- $i)"; done
        [[ -n $f[5] ]] && line+=" --set-cursor=$(string escape -- "$f[5]")"
        [[ -n $f[4] ]] && line+=" --function $(string escape -- $f[4])"
        line+=" -- $(string escape -- $name)"
        [[ -z $f[4] || -n $f[2] ]] && line+=" $(string escape -- "$f[2]")"
        print -r -- $line
      done ;;
    list) (( ${#__fish_abbr_order} )) && print -rl -- "${__fish_abbr_order[@]}" ;;
    query)
      for name in "${args[@]}"; do [[ -n ${__fish_abbrs[$name]+x} ]] && return 0; done
      return 1 ;;
    erase)
      (( ${#args} )) || return 1
      i=0
      for name in "${args[@]}"; do
        [[ -n ${__fish_abbrs[$name]+x} ]] || { i=4; continue }
        unset "__fish_abbrs[$name]"
        __fish_abbr_order=("${(@)__fish_abbr_order:#$name}")
        unalias -- "$name" 2>/dev/null
      done
      return $i ;;
    rename)
      (( ${#args} == 2 )) || { print -u2 -r -- 'abbr --rename: Requires exactly two arguments'; return 2 }
      old=$args[1] new=$args[2]
      [[ $new == *[[:space:]]* ]] && { print -u2 -r -- "abbr --rename: Abbreviation '$new' cannot have spaces in the word"; return 2 }
      [[ -n ${__fish_abbrs[$old]+x} ]] || { print -u2 -r -- "abbr --rename: No abbreviation named $old with the specified command restrictions"; return 1 }
      rec=$__fish_abbrs[$old]
      f=("${(@ps:\x1f:)rec}")
      if [[ -n $f[6] ]] && (( ! ${#cmds} )); then
        print -u2 -r -- "abbr --rename: No abbreviation named $old with the specified command restrictions"; return 1
      fi
      [[ -n ${__fish_abbrs[$new]+x} ]] && { print -u2 -r -- "abbr --rename: Abbreviation $new already exists, cannot rename $old"; return 2 }
      unset "__fish_abbrs[$old]"; unalias -- "$old" 2>/dev/null
      __fish_abbrs[$new]=$rec
      __fish_abbr_order[${__fish_abbr_order[(ie)$old]}]=$new
      if [[ -z $f[3] && -z $f[4] && -z $f[6] ]]; then
        if [[ $f[1] == anywhere ]]; then alias -g -- "$new=$f[2]"; else alias -- "$new=$f[2]"; fi
      fi ;;
  esac
  return 0
}
# Is the fish variable NAME a path variable? `set --path` / `--unpath` record it (`:` /
# ` `); otherwise the name decides (variable_should_auto_pathvar,
# env/impl/environment.rs:46).
__fish_is_pathvar() {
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
  shift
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
  shift 3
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
    print -u2 -r -- "set: Invalid index starting at '$__bad'"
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
    (( __k > 0 )) || { print -u2 -r -- 'set: array index out of bounds'; return 2; }
  done
  [[ $__m == slice ]] && { print -u2 -r -- 'set: Cannot use --append or --prepend when assigning to a slice'; return 2; }
  if (( ${#__ix} != ${#__fish_iv} )); then
    print -u2 -r -- "set: given ${#__ix} indexes but ${#__fish_iv} values"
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
      --) shift; break ;;
      --*) ;;
      *) for ch in ${(s::)o#-}; do
           case $ch in x) exp=1 ;; e) erase=1 ;; q) query=1 ;; a) app=1 ;; p) pre=1 ;; g|U) glob=1 ;; esac
         done ;;
    esac
    shift
  done
  # no name, when the name was a variable that expanded to nothing (`set -q $v`): fish
  # answers a query with 255, refuses an erase, and lists otherwise
  if (( ! $# )); then
    [[ -n $query ]] && return 255
    [[ -n $erase ]] && { print -u2 -r -- "set: --erase: option requires an argument"; return 2; }
    __fish_set_list ${glob:+--global}
    return
  fi
  n=$1; shift
  [[ -n $n ]] || return 1
  local fname=$n
  # the variables fish always has, bar `_` and the terminal colour theme
  if [[ -n $query ]]; then
    case $n in
      status|status_generation|fish_killring|fish_bind_mode|history|pipestatus|hostname|fish_pid|COLUMNS|LINES|EUID|IFS) return 0 ;;
      _|fish_terminal_color_theme) return 1 ;;
    esac
  fi
  case $n in
    PATH) n=path ;; CDPATH) n=cdpath ;; MANPATH) n=manpath ;; hostname) n=HOST ;;
    fish_history|fish_private_mode) n=__fish_virt_$n ;;
    path|cdpath|fpath|manpath|mailpath|module_path|signals|options|commands|functions|aliases|parameters|history|widgets|keymaps|modules|nameddirs|userdirs|galiases|saliases|funcstack|jobtexts|builtins|reswords|status|prompt|psvar|watch) n=_fish_v_$n ;;
  esac
  # a local in view (`__fish_lm`, emit.rs `dynamic_names`), unless the global is asked for;
  # erasing it leaves a reference to the global, which `$x` then reads
  g=$n
  [[ -n ${parameters[__fx_$fname]} ]] && g=__fx_$fname
  if [[ -z $glob ]] && (( ${+__fish_lm[$fname]} )); then n=${__fish_lm[$fname]}; mapped=1; fi
  if [[ -n $query ]]; then builtin eval "(( \${+$n} ))"; return; fi
  if [[ -n $erase ]]; then
    builtin eval "(( \${+$n} ))" || return 4
    unset "$n"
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
    [[ ${(Pt)n} == array* ]] && unset "$n"
    typeset -gx "$n=${(pj:$sep:)__v}"
    return 0
  fi
  if [[ -z $mapped ]]; then
    [[ -n ${parameters[$n]} && ${(Pt)n} != array* ]] && unset "$n"
    typeset -ga "$n"
  fi
  if [[ -n $app ]]; then builtin eval "$n+=(\"\$@\")"
  elif [[ -n $pre ]]; then builtin eval "$n=(\"\$@\" \"\${(@)$n}\")"
  else builtin eval "$n=(\"\$@\")"; fi
}
type() {
  local q= t= a n k r=0 pth= all= f fp= c o
  local -a ops=()
  # short flags may be combined (`-ap`); long ones map onto the same letters
  for a; do
    case $a in
      --all) ops+=(-a) ;;
      --quiet) ops+=(-q) ;;
      --type) ops+=(-t) ;;
      --path) ops+=(-p) ;;
      --force-path) ops+=(-P) ;;
      --) ;;
      --*) ;;
      -?*) for c in ${(s::)a[2,-1]}; do ops+=(-$c); done ;;
      *) ops+=("n:$a") ;;
    esac
  done
  for o in $ops; do
    case $o in
      -a) all=1 ;;
      -q) q=1 ;;
      -t) t=1 ;;
      -p) fp=1 ;;
      -P) pth=1 ;;
    esac
  done
  if (( ${#q} + ${#t} + ${#fp} + ${#pth} > 1 )); then
    print -u2 -r -- "type: invalid option combination"; return 2
  fi
  for o in $ops; do
    case $o in
      n:*)
         n=${o#n:}
         if [[ -n $pth ]]; then
           k=$(whence -p${all:+a} -- $n 2>/dev/null)
           [[ -n $k ]] && { [[ -n $q ]] || print -r -- $k } || r=1
           continue
         fi
         k=$(whence -w -- $n 2>/dev/null); k=${k##*: }
         [[ $k == reserved || $n == "begin" ]] && k=builtin
         # a function fish autoloads (its own `ls`, ...) comes before a file of the same name
         [[ $k == command || $k == none ]] && __fish_autoload_ok $n 2>/dev/null && k=function
         [[ -n $k && $k != none ]] || { r=1; [[ -n $q ]] || print -u2 -r -- "type: Could not find '$n'"; continue }
         [[ $k == function ]] && __fish_standin_meta $n
         [[ -n $q ]] && continue
         case $k in
           function)
             if [[ -n $t ]]; then print -r -- function
             elif [[ -n $fp ]]; then
               if [[ -n ${__fish_fnfile[$n]-} && ( -f ${__fish_fnfile[$n]} || ${__fish_fnfile[$n]} == embedded:* ) ]]; then print -r -- ${__fish_fnfile[$n]}
               elif [[ -n ${__fish_fnline[$n]-} ]]; then print -r -- -
               else print -r -- stdin; fi
             elif [[ -n ${__fish_fnsrc[$n]+x} ]]; then
               print -r -- "$n is a function with definition"
               __fish_defined_in $n
               print -r -- ${__fish_fnsrc[$n]}
             else print -r -- "$n is a function"; fi ;;
           builtin) [[ -n $t ]] && print -r -- builtin || print -r -- "$n is a builtin" ;;
           command) if [[ -n $t ]]; then print -r -- file; elif [[ -n $fp ]]; then print -r -- ${$(whence -p -- $n)}; else print -r -- "$n is ${$(whence -p -- $n)}"; fi ;;
           *) [[ -n $t ]] && print -r -- $k || print -r -- "$n is a $k" ;;
         esac
         # -a: the files of that name as well (the `command` case above listed the first)
         if [[ -n $all ]]; then
           for f in ${(f)"$(whence -pa -- $n 2>/dev/null)"}; do
             [[ $k == command && $f == $(whence -p -- $n) ]] && continue
             if [[ -n $t ]]; then print -r -- file; elif [[ -n $fp ]]; then print -r -- $f; else print -r -- "$n is $f"; fi
           done
         fi ;;
    esac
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
    unset "__fish_standin_body[$n]" "__fish_standin_wrapped[$n]"
  fi
  [[ -n ${__fish_fnsrc[$n]+x} || -n ${__fish_standin_done[$n]+x} ]] && return 0
  (( ${+functions[$n]} )) || return 1
  __fish_standin_done[$n]=1
  __fish_status_file get-file functions/$n.fish >/dev/null 2>&1 || return 1
  saved=$(builtin functions -- $n)
  unfunction -- $n
  __fish_autoload $n 2>/dev/null
  unfunction -- $n 2>/dev/null
  eval "$saved"
}
# fish autoloads one of its functions (`history`, `isatty`, ...) the first time it is
# called, and from then on lists it with its description (`complete -C`): each stand-in
# for one (the names come from the shell, mod.rs) loads that metadata on its first call
__fish_standin_wrap() {
  local n
  for n; do
    (( ${+functions[$n]} )) || continue
    __fish_standin_body[$n]=${functions[$n]}
    functions[$n]="__fish_sms=\$?; __fish_standin_meta $n; __fish_ret \$__fish_sms
${functions[$n]}"
    __fish_standin_wrapped[$n]=${functions[$n]}
  done
}
# fish's `which` finds files only; `umask` prints four octal digits
which() {
  local n p r=0
  for n; do
    p=$(whence -p -- $n 2>/dev/null) && print -r -- $p || r=1
  done
  return $r
}
umask() {
  local m
  case ${1-} in
    "") builtin umask | { read -r m; print -r -- ${(l:4::0:)m} } ;;
    -p|--as-command) print -r -- "umask ${(l:4::0:)$(builtin umask)}" ;;
    -S|--symbolic) builtin umask -S ;;
    -*) builtin umask "$@" ;;
    *) [[ $1 == <-> || $1 == [ugoa]*=* || $1 == [-+ugorwxa,=]# ]] || { print -u2 -r -- "umask: Invalid mask '$1'"; return 1 }
       builtin umask -- "$@" ;;
  esac
}
functions() {
  local a n=() q= e= listnames= alln= details= verbose= miss=0 args=() i cp= dsc= setdesc=
  # fish's getopt takes short flags together (`functions -na`)
  for a; do
    if [[ $a == -[^-]?* ]]; then
      for (( i = 2; i <= $#a; i++ )); do args+=(-$a[i]); done
    else
      args+=($a)
    fi
  done
  local nx=
  for a in $args; do
    if [[ -n $nx ]]; then setdesc=$a; nx=; continue; fi
    case $a in
      -d|--description) dsc=1; nx=1 ;;
      -q|--query) q=1 ;;
      -e|--erase) e=1 ;;
      -c|--copy) cp=1 ;;
      -D|--details) details=1 ;;
      -v|--verbose) verbose=1 ;;
      --description=*) dsc=1; setdesc=${a#--description=} ;;
      -n|--names) listnames=1 ;;
      -a|--all) alln=1 ;;
      -*) ;;
      *) n+=($a) ;;
    esac
  done
  if [[ -n $dsc ]]; then
    (( ${#n} == 1 )) || { print -u2 -r -- 'functions: Expected exactly one function name'; return 2 }
    (( $+functions[$n[1]] )) || __fish_autoload_ok $n[1] || { print -u2 -r -- "functions: Function '$n[1]' does not exist"; return 1 }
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
  if [[ -n $listnames ]]; then
    if [[ $(whence -w __fish_function_names 2>/dev/null) != *none* && -n $(whence -w __fish_function_names 2>/dev/null) ]]; then __fish_function_names ${alln:+-a}; else print -rl -- ${(ok)functions}; fi
    return
  fi
  # fish autoloads each name (get_props_autoload); -q returns how many are missing
  if [[ -n $q ]]; then
    (( ${#n} )) || return 1
    for a in $n; do (( $+functions[$a] )) || __fish_autoload_ok $a || (( ++miss )); done
    return miss
  fi
  if [[ -n $cp ]]; then
    (( ${#n} == 2 )) || { print -u2 -r -- "functions: Expected exactly two names (current function name, and new function name)"; return 1 }
    (( $+functions[$n[1]] )) || __fish_autoload_ok $n[1] || { print -u2 -r -- "functions: Function '$n[1]' does not exist"; return 1 }
    (( $+functions[$n[2]] )) && { print -u2 -r -- "functions: Function '$n[2]' already exists. Cannot create copy '$n[1]'"; return 1 }
    builtin functions -c -- $n[1] $n[2] || return 1
    if [[ -n ${__fish_fnsrc[$n[1]]+x} ]]; then
      __fish_fnsrc[$n[2]]=${__fish_fnsrc[$n[1]]/function $n[1]/function $n[2]}
      __fish_fnlines[$n[2]]=${__fish_fnlines[$n[1]]-}
      __fish_fnline[$n[2]]=${__fish_fnline[$n[1]]-1}
      __fish_fnfile[$n[2]]=${__fish_fnfile[$n[1]]-}
    fi
    return 0
  fi
  if [[ -n $e ]]; then for a in $n; do unfunction -- $a 2>/dev/null; __fish_erased[$a]=1; unset "__fish_aliases[$a]" "__fish_fndesc[$a]" "__fish_fnshadow[$a]" "__fish_fnsrc[$a]" "__fish_fnlines[$a]" "__fish_fnline[$a]" "__fish_fnfile[$a]" 2>/dev/null; done; return 0; fi
  # no names lists them, as -n does
  if (( ! ${#n} )); then __fish_function_names ${alln:+-a}; return 0; fi
  for a in $n; do
    if [[ -n $details ]] && ! { (( $+functions[$a] )) || __fish_autoload_ok $a }; then
      if [[ -n $verbose ]]; then print -rl -- n/a n/a 0 n/a n/a; else print -r -- n/a; fi
      continue
    fi
    (( $+functions[$a] )) || __fish_autoload_ok $a || { print -u2 -r -- "functions: Unknown function '$a'"; return 1 }
    __fish_standin_meta $a
    if [[ -n ${__fish_fnsrc[$a]+x} ]]; then
      if [[ -n $details ]]; then
        if [[ -n $verbose ]]; then
          print -r -- ${__fish_fnfile[$a]:-stdin}$'\n'$(__fish_autoloaded $a)$'\n'${__fish_fnline[$a]:-0}
          print -r -- ${${__fish_fnshadow[$a]:+no-scope-shadowing}:-scope-shadowing}$'\n'${__fish_fndesc[$a]}
        else print -r -- ${__fish_fnfile[$a]:-stdin}; fi
        continue
      fi
      __fish_defined_in $a
      print -r -- ${__fish_fnsrc[$a]}
    else
      builtin functions -- $a
    fi
  done
}
funcsave() {
  local a dir=${XDG_CONFIG_HOME:-$HOME/.config}/fish/functions
  (( $# )) || { print -u2 -r -- 'funcsave: Expected exactly one function name'; return 1 }
  for a; do
    [[ -n ${__fish_fnsrc[$a]+x} ]] || { print -u2 -r -- "funcsave: Unknown function '$a'"; return 1 }
    [[ -d $dir ]] || mkdir -p $dir
    print -r -- ${__fish_fnsrc[$a]} > $dir/$a.fish
    print -r -- "funcsave: wrote $dir/$a.fish"
  done
}
funced() {
  local ed= save= n tmpdir tmp wp= sum new ans which st=0 init
  local -a edw
  while [[ ${1-} == -* ]]; do
    case $1 in
      -e|--editor) ed=$2; shift ;;
      --editor=*) ed=${1#--editor=} ;;
      -s|--save) save=1 ;;
      -i|--interactive) ed=fish ;;
      -h|--help) return 0 ;;
    esac
    shift
  done
  (( $# )) || { print -r -- 'funced: Expected at least 1 args, got only 0'; return 1 }
  (( $# == 1 )) || { print -u2 -r -- 'funced: expected <= 1 arguments; got '$#; return 1 }
  n=$1
  if [[ -z $ed ]]; then
    if [[ -n ${VISUAL+x} ]]; then ed=$VISUAL; which=VISUAL
    elif [[ -n ${EDITOR+x} ]]; then ed=$EDITOR; which=EDITOR
    else ed=fish; fi
  fi
  edw=(${=ed})
  if [[ $ed != fish ]] && ! (( $+commands[$edw[1]] || $+builtins[$edw[1]] )) && ! [[ $edw[1] == */* && -x $edw[1] ]]; then
    print -u2 -r -- "funced: The value for \$${which:-EDITOR} '$ed' could not be used because the command '$edw[1]' could not be found"
    ed=fish
  fi
  if [[ $ed == fish ]]; then
    IFS= read -r ans && eval "$ans"
    [[ -n $save ]] && funcsave $n
    return 0
  fi
  tmpdir=$(mktemp -d "${TMPDIR:-/tmp}/fish-funced.XXXXXX") || return 1
  tmp=$tmpdir/$n.fish
  init="function $n"$'\n\nend'
  if (( ! $+functions[$n] )); then
    print -r -- $init > $tmp
  elif [[ -f ${__fish_fnfile[$n]-} ]]; then
    wp=${__fish_fnfile[$n]}
    command cat $wp > $tmp
  else
    functions -- $n > $tmp
  fi
  sum=$(command cksum < $tmp)
  while true; do
    if ! $edw $tmp; then
      print -r -- "Editing failed or was cancelled"
    else
      new=$(command cksum < $tmp)
      if [[ $new == $sum ]]; then
        print -r -- "Editor exited but the function was not modified"
        print -r -- "If the editor is still running, check if it waits for completion, maybe a '--wait' option?"
        [[ -n $wp ]] && source $wp
        break
      fi
      if ! source < $tmp; then
        print
        ans=
        read -r ans || ans=n
        if [[ -z $ans || $ans == [Yy]([Ee][Ss]|) ]]; then continue; fi
        print -r -- "Cancelled function editing"
      elif [[ -n $wp ]]; then
        if [[ -z $save ]]; then
          print -r -- "Warning: the file containing this function has not been saved. Changes may be lost when fish is closed."
          ans=
          read -r ans
          [[ -z $ans || $ans == [Yy]([Ee][Ss]|) ]] && save=1
        fi
        if [[ -n $save ]]; then
          if command cp $tmp $wp 2>&1; then
            print -r -- "Function saved to $wp"
            source $wp
          else
            print -r -- "Saving to original location failed; saving to user configuration instead."
            wp=${__fish_config_dir[1]}/functions/${wp:t}
            if command cp $tmp $wp; then
              print -r -- "Function saved to $wp"
              source $wp
            else
              print -r -- "Saving to user configuration failed. Changes may be lost when fish is closed."
            fi
          fi
        fi
      elif [[ -n $save ]]; then
        funcsave $n
      else
        print -r -- "Run funcsave $n to save this function to the configuration directory."
      fi
    fi
    break
  done
  command rm -f $tmp
  command rmdir $tmpdir 2>/dev/null
  return $st
}
__fish_defined_in() {
  if [[ -n ${__fish_fnline[$1]-} && ! -f ${__fish_fnfile[$1]-} && ${__fish_fnfile[$1]-} != embedded:* ]]; then
    # defined by `-c` or at the prompt: no file to name
    print -r -- '# Defined interactively'
  elif [[ -n ${__fish_fnline[$1]-} ]]; then
    print -r -- "# Defined in ${__fish_fnfile[$1]} @ line ${__fish_fnline[$1]}"
  else
    print -r -- '# Defined via `source`'
  fi
}
# `functions -Dv` line 2: a function whose file is NAME.fish in a function dir was autoloaded
__fish_autoloaded() {
  local f=${__fish_fnfile[$1]-}
  if [[ $f:t == $1.fish && ( $f == embedded:* || ${f:h} == ${(~j:|:)fish_function_path} ) ]]; then print -r -- autoloaded; else print -r -- not-autoloaded; fi
}
__fish_alias_list() {
  local k
  for k in ${(ko)__fish_aliases}; do print -r -- "alias $k ${(q-)__fish_aliases[$k]}"; done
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
    print
    print -r -- ${(l:56::_:)}
    print -r -- "Executed in$(__fish_dur $wall)    fish           external"
    print -r -- "   usr time$(__fish_dur $(( fu + eu )))$(__fish_dur $fu)$(__fish_dur $eu)"
    print -r -- "   sys time$(__fish_dur $(( fs + es )))$(__fish_dur $fs)$(__fish_dur $es)"
    print
  } >&2
  unfunction __fish_dur
  return $st
}
# background jobs by pid -> "number<TAB>command", recorded when the job starts
typeset -gA __fish_jobtab
__fish_jobreg() {
  local n=1 p
  for p in ${(k)__fish_jobtab}; do
    kill -0 $p 2>/dev/null || { unset "__fish_jobtab[$p]"; continue }
    (( ${__fish_jobtab[$p]%%$'\t'*} >= n )) && n=$(( ${__fish_jobtab[$p]%%$'\t'*} + 1 ))
  done
  __fish_jobtab[$1]=$n$'\t'$2
}
# fish's `jobs`: newest first, `Job Group State Command` columns without a header,
# and a status of 1 when nothing is listed
# fish has no kill builtin: it runs the system's, after expanding `%N` to the process id of job N
__fish_kill() {
  local a p e
  local -a out=()
  for a in "$@"; do
    if [[ $a == %<-> ]]; then
      p=
      for p e in ${(kv)__fish_jobtab}; do
        [[ ${e%%$'\t'*} == ${a#%} ]] && { out+=($p); continue 2 }
      done
    fi
    out+=("$a")
  done
  command kill "${out[@]}"
}
# fish's disown takes process ids (the last job when none is given) and forgets the job
disown() {
  local p e a best= bid=-1 rc=0
  if (( ! $# )); then
    for p e in ${(kv)__fish_jobtab}; do
      kill -0 $p 2>/dev/null && (( ${e%%$'\t'*} > bid )) && { bid=${e%%$'\t'*}; best=$p; }
    done
    [[ -n $best ]] || { print -u2 -r -- "disown: There are no suitable jobs"; return 1 }
    unset "__fish_jobtab[$best]"
    return 0
  fi
  for a in "$@"; do
    [[ $a == <-> ]] || { print -u2 -r -- "disown: '$a' is not a valid process ID"; return 2 }
  done
  for a in "$@"; do
    if (( ${+__fish_jobtab[$a]} )) && kill -0 $a 2>/dev/null; then unset "__fish_jobtab[$a]"
    else print -u2 -r -- "disown: Could not find job '$a'"; fi
  done
  return 0
}
jobs() {
  local mode= q= p e last= a f
  local -a rows=() want=() c
  while [[ ${1-} == -* ]]; do
    case $1 in
      --) shift; break ;;
      -p|--pid) mode=p ;;
      -g|--group) mode=g ;;
      -c|--command) mode=c ;;
      -l|--last) last=1 ;;
      -q|--query) q=1 ;;
      -h|--help) return 0 ;;
    esac
    shift
  done
  for p e in ${(kv)__fish_jobtab}; do
    kill -0 $p 2>/dev/null && rows+=("${e%%$'\t'*}"$'\t'$p$'\t'"${e#*$'\t'}")
  done
  rows=(${(On)rows})
  for a in "$@"; do
    f=(${(M)rows:#*$'\t'$a$'\t'*})
    (( ${#f} )) || { [[ -n $q ]] || print -u2 -r -- "jobs: No suitable job: $a"; return 1 }
    want+=($f)
  done
  (( $# )) && rows=($want)
  (( ${#rows} )) || { [[ -n $q || $# -gt 0 ]] || (( ZSH_SUBSHELL )) || print -r -- "jobs: There are no jobs"; return 1 }
  [[ -n $q ]] && return 0
  [[ -n $last ]] && rows=($rows[1])
  [[ $mode == c ]] && ! (( ZSH_SUBSHELL )) && print -r -- Command
  [[ -z $mode ]] && ! (( ZSH_SUBSHELL )) && print -r -- $'Job\tGroup\tState\tCommand'
  for e in $rows; do
    c=("${(@ps:\t:)e}")
    case $mode in
      p) print -r -- $c[2] ;;
      g) print -r -- - ;;
      c) print -r -- ${c[3]%% *} ;;
      *) print -r -- "$c[1]"$'\t'"-"$'\t'"running"$'\t'"$c[3] &" ;;
    esac
  done
  return 0
}
fish_add_path() {
  local d new=() p=
  for d; do
    case $d in -p|--prepend) p=1 ;; -*) ;; *) [[ -d $d ]] && (( ! ${path[(Ie)$d]} )) && new+=($d) ;; esac
  done
  [[ -n $p ]] && path=($new $path) || path=($new $path)
  return 0
}
random() {
  case ${1-} in
    choice) shift; (( $# )) || return 1; print -r -- ${@[RANDOM % $# + 1]} ;;
    '') print -r -- $RANDOM ;;
    *) local lo=$1 hi=${2-}; [[ -n $hi ]] || { hi=$lo; lo=0 }; print -r -- $(( lo + RANDOM % (hi - lo + 1) )) ;;
  esac
}
psub() {
  local f
  f=$(mktemp "${TMPDIR:-/tmp}/.psub.XXXXXX") || return 1
  cat > $f
  print -r -- $f
}
isatty() { local fd=${1-1}; case $fd in stdin) fd=0;; stdout) fd=1;; stderr) fd=2;; esac; [[ -t $fd ]] }
dirprev=()
dirnext=()
__fish_chpwd() {
  [[ -n ${__fish_nav-} ]] && return
  # a cd that stays where it was leaves no history
  [[ $OLDPWD == $PWD ]] && return
  dirprev+=($OLDPWD)
  dirnext=()
  (( ${#dirprev} > 25 )) && dirprev[1]=()
}
chpwd_functions+=(__fish_chpwd)
# `cd -` walks back through the directory history, as `prevd` does
cd() {
  local -a ops=("$@")
  while [[ ${ops[1]-} == -[LP] || ${ops[1]-} == -- ]]; do shift ops; done
  if (( ${#ops} > 1 )); then print -u2 -r -- "cd: expected 1 arguments; got ${#ops}"; return 2; fi
  if [[ ${ops[1]-x} == '' ]]; then print -u2 -r -- "cd: Empty directory '' does not exist"; return 1; fi
  if [[ ${ops[1]-} == - ]]; then prevd; else builtin cd "$@"; fi
}
# fish's pushd with nothing to swap with, and popd with an empty stack, fail
pushd() {
  if (( ! $# && ! ${#dirstack} )); then print -u2 -r -- "pushd: no other directory"; return 1; fi
  # a rotation (`pushd +2`) shows the stack, as fish's does
  if [[ ${1-} == [+-]<-> ]]; then builtin pushd "$@" >/dev/null && dirs; return; fi
  builtin pushd "$@"
}
popd() {
  if (( ! ${#dirstack} )); then print -u2 -r -- "popd: Directory stack is empty…"; return 1; fi
  builtin popd "$@"
}
prevd() {
  local n=1 d list=
  [[ ${1-} == -l || ${1-} == --list ]] && { list=1; shift }
  [[ ${1-} == <-> ]] && n=$1
  while (( n-- > 0 )); do
    (( ${#dirprev} )) || { print -u2 -r -- 'prevd: Hit end of history'; return 1 }
    d=$dirprev[-1]
    dirprev[-1]=()
    dirnext+=($PWD)
    __fish_nav=1
    builtin cd -- $d
    __fish_nav=
  done
  [[ -n $list ]] && dirh
  return 0
}
nextd() {
  local n=1 d list=
  [[ ${1-} == -l || ${1-} == --list ]] && { list=1; shift }
  [[ ${1-} == <-> ]] && n=$1
  while (( n-- > 0 )); do
    (( ${#dirnext} )) || { print -u2 -r -- 'nextd: Hit end of history'; return 1 }
    d=$dirnext[-1]
    dirnext[-1]=()
    dirprev+=($PWD)
    __fish_nav=1
    builtin cd -- $d
    __fish_nav=
  done
  [[ -n $list ]] && dirh
  return 0
}
dirh() {
  local i
  for (( i = 1; i <= ${#dirprev}; i++ )); do
    print -r -- "$(printf '%2d' $(( ${#dirprev} - i + 1 )))) ${dirprev[i]}"
  done
  print -r -- "${PWD}"$'\e[m'
  for (( i = ${#dirnext}; i >= 1; i-- )); do
    print -r -- "$(printf '%2d' $(( ${#dirnext} - i + 1 )))) ${dirnext[i]}"
  done
  print
}
# fish lists its history newest first and, on a terminal, through a pager
# (history.fish:75-99): __fish_anypager's choice of $PAGER when it exists, else
# less, lv, most or more, with less told to act like cat when the list fits
# the lines `builtin history search` prints: syntax-coloured as fish colours them
# (fish/highlight.rs) when --color is `always`, or `auto` and stdout is a terminal
__fish_history_print() {
  local color=$1; shift
  (( $# )) || return 0
  if [[ $color == always || ( $color == auto && -t 1 ) ]]; then __fish_colorize "$@"
  else print -rl -- "$@"; fi
}
typeset -ga __fish_hist_app
# fish's `history` function (functions/history.fish): a search, the default, shown
# through a pager in colour when stdout is a terminal; `builtin history` otherwise
history() {
  local sub=search color=
  case ${1-} in
    search|delete|merge|save|clear|clear-session|append) sub=$1; shift ;;
  esac
  [[ $sub != search ]] && { __fish_builtin_history $sub "$@"; return }
  if [[ ! -t 1 ]]; then __fish_builtin_history search "$@"; return; fi
  local -a pager=(${(z)PAGER-})
  local p a
  if [[ -z ${pager[1]-} ]] || (( ! $+commands[${pager[1]}] )); then
    pager=(cat)
    for p in less lv most more; do (( $+commands[$p] )) && { pager=($p); break }; done
  fi
  [[ ${(t)LESS} == *export* ]] || local -x LESS="--quit-if-one-screen --RAW-CONTROL-CHARS"
  [[ ${(t)LV} == *export* ]] || local -x LV=-c
  for a; do [[ $a == --color(=*|) ]] && color=1; done
  __fish_builtin_history search ${color:---color=always} "$@" | $pager
}
# fish's `builtin history`
__fish_builtin_history() {
  local sub=${1-} term limit= mode=contains color=auto a k
  local -a newest=()
  for k in ${(kOn)history}; do newest+=("${history[$k]}"); done
  # `history append` in a shell with no history list of its own (a script); fish's
  # history holds a command once, at its newest place
  newest=("${(Oa@)__fish_hist_app}" "${(@)newest}")
  newest=("${(@u)newest}")
  case $sub in
    search) shift
      while [[ ${1-} == -* ]]; do
        case $1 in
          -e|--exact) mode=exact ;; -p|--prefix) mode=prefix ;; -c|--contains) mode=contains ;;
          -n|--max) limit=$2; shift ;;
          --color=*) color=${1#--color=} ;;
          --color) color=$2; shift ;;
          --) shift; break ;;
        esac
        shift
      done
      term=${1-}
      local -a hits
      case $mode in
        exact) hits=(${(M)newest:#${(b)term}}) ;;
        prefix) hits=(${(M)newest:#${(b)term}*}) ;;
        *) hits=(${(M)newest:#*${(b)term}*}) ;;
      esac
      [[ -n $limit ]] && hits=(${hits[1,limit]})
      __fish_history_print $color "${hits[@]}" ;;
    append) shift; __fish_hist_app+=("$*"); print -s -r -- "$*" 2>/dev/null; return 0 ;;
    save) builtin fc -W 2>/dev/null; return 0 ;;
    merge) (( ${+__fish_virt_fish_private_mode} )) && { print -u2 -r -- "history: can't merge history in private mode"; return 2; }
      [[ -o interactive ]] || return 0
      builtin fc -R 2>/dev/null; return 0 ;;
    clear)
      __fish_history_delete --all
      builtin fc -p
      return 0 ;;
    delete) shift
      local dmode=exact dterm cs=
      local -a all=() keep=()
      while [[ ${1-} == -* ]]; do
        case $1 in
          -e|--exact) dmode=exact ;; -p|--prefix) dmode=prefix ;; -c|--contains) dmode=contains ;;
          -C|--case-sensitive) cs=1 ;;
        esac
        shift
      done
      dterm=${1-}
      [[ -n $dterm ]] || return 1
      [[ $dmode == exact && -z $cs ]] && { print -u2 -r -- "builtin history delete --exact requires --case-sensitive"; return 0; }
      for k in ${(kon)history}; do all+=("${history[$k]}"); done
      case $dmode in
        exact) keep=("${(@)all:#${(b)dterm}}") ;;
        prefix) keep=("${(@)all:#${(b)dterm}*}") ;;
        *) keep=("${(@)all:#*${(b)dterm}*}") ;;
      esac
      __fish_hist_app=("${(@)__fish_hist_app:#${(b)dterm}}")
      __fish_history_delete --$dmode "$dterm"
      builtin fc -p
      for k in "${keep[@]}"; do print -s -r -- "$k"; done
      return 0 ;;
    '') __fish_history_print $color "${newest[@]}" ;;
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
__fish_keyname() {
  case $1 in
    ctrl-?) print -rn -- "^${(U)1[6]}" ;;
    alt-?) print -rn -- $'\e'"${1[5]}" ;;
    up) print -rn -- $'\e[A' ;; down) print -rn -- $'\e[B' ;;
    right) print -rn -- $'\e[C' ;; left) print -rn -- $'\e[D' ;;
    home) print -rn -- $'\e[H' ;; end) print -rn -- $'\e[F' ;;
    delete) print -rn -- $'\e[3~' ;; ppage) print -rn -- $'\e[5~' ;; npage) print -rn -- $'\e[6~' ;;
    backspace) print -rn -- $'\x7f' ;; tab) print -rn -- $'\t' ;;
    enter) print -rn -- $'\r' ;; escape) print -rn -- $'\e' ;;
    *) print -rn -- $1 ;;
  esac
}
integer __fish_nbinds=0
# the bindings a script made, as `bind` lists them: "mode US sets-mode US key US commands US file"
# (commands joined by \x02), in the order made
typeset -ga __fish_binds
# fish's name for a key given as the characters it sends (`\cx`, `\ex`) or as a name
__fish_bind_canon() {
  local k=$1 c
  if (( ${#k} == 1 )); then
    c=$(( #k ))
    case $c in
      9) print -rn -- tab; return ;; 13) print -rn -- enter; return ;; 27) print -rn -- escape; return ;;
      32) print -rn -- space; return ;; 127) print -rn -- backspace; return ;; 0) print -rn -- ctrl-space; return ;;
    esac
    (( c >= 1 && c <= 26 )) && { print -rn -- "ctrl-${(#)$(( c + 96 ))}"; return }
  elif [[ ${k[1]} == $'\e' && ${#k} == 2 ]]; then print -rn -- "alt-${k[2]}"; return
  fi
  print -rn -- "$k"
}
# fish's preset bindings, which every listing begins with
__fish_bind_presets="bind --preset '' self-insert
bind --preset enter execute
bind --preset tab complete
bind --preset ctrl-c cancel-commandline
bind --preset ctrl-d exit
bind --preset ctrl-e bind
bind --preset ctrl-s pager-toggle-search
bind --preset ctrl-u backward-kill-line
bind --preset backspace backward-delete-char
bind --preset up up-line
bind --preset down down-line
bind --preset right forward-char
bind --preset left backward-char
bind --preset ctrl-p up-line
bind --preset ctrl-n down-line
bind --preset ctrl-b backward-char
bind --preset ctrl-f forward-char
bind --preset \\e\\[A up-line
bind --preset \\e\\[B down-line
bind --preset \\e\\[C forward-char
bind --preset \\e\\[D backward-char"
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
  [[ $fs[1] != default ]] && line+=" -M $fs[1]"
  [[ $fs[2] != $fs[1] ]] && line+=" -m $fs[2]"
  line+=" $(string escape -- "$fs[3]")"
  for cmd in "${(@ps:\x02:)fs[4]}"; do line+=" $(string escape -- "$cmd")"; done
  print -r -- $line
}
# every binding, grouped under the file that made it (the full listing)
__fish_bind_list() {
  local rec file=
  local -a fs
  for rec in "${__fish_binds[@]}"; do
    fs=("${(@ps:\x1f:)rec}")
    [[ -n $1 && $fs[1] != $2 ]] && continue
    [[ $fs[5] != $file ]] && { file=$fs[5]; print -r -- "# Defined in $file:"; }
    __fish_bind_fmt $rec
  done
}
__fish_bind() {
  setopt localoptions extendedglob
  local erase= key= cmd w body mode=default sets= user= all= rec f k i found modegiven=
  local -a pos
  # (the table of what a script bound, which `bind` shows back)
  local -a __fa=("$@") __fp=()
  i=1
  while (( i <= ${#__fa} )); do
    case ${__fa[i]} in
      -M|--mode) mode=${__fa[i+1]}; modegiven=1; (( i += 2 )); continue ;;
      -m|--sets-mode) sets=${__fa[i+1]}; (( i += 2 )); continue ;;
      -e|--erase) erase=1 ;;
      --user) user=1 ;;
      -a|--all) all=1 ;;
      -L|--list-modes|-K|--key-names|-f|--function-names|-h|--help|--preset|-s|--silent|--silent=*) ;;
      -k|--key) print -u2 -r -- "bind: the -k/--key syntax is no longer supported. See \`bind --help\` and \`bind --key-names\`"; return 2 ;;
      --) __fp+=("${(@)__fa[i+1,-1]}"); break ;;
      -*) ;;
      *) __fp+=("${__fa[i]}") ;;
    esac
    (( i++ ))
  done
  [[ -n $sets ]] || sets=$mode
  for k in "${__fa[@]}"; do
    case $k in
      -f|--function-names) print -r -- "$__fish_bind_functions"; return 0 ;;
      -K|--key-names) print -r -- "$__fish_bind_keynames"; return 0 ;;
      -L|--list-modes)
        print -r -- default
        for rec in "${__fish_binds[@]}"; do f=("${(@ps:\x1f:)rec}"); print -r -- $f[1] $f[2]; done | tr ' ' '\n' | awk '!s[$0]++ && $0 != "default"'
        return 0 ;;
    esac
  done
  if (( ! ${#__fp} )) && [[ -z $erase ]] && (( ! ${#${(M)__fa:#(-L|--list-modes|-K|--key-names|-f|--function-names|-h|--help)}} )); then
    [[ -z $user && -z $modegiven ]] && print -r -- "$__fish_bind_presets"
    __fish_bind_list "$modegiven" "$mode"
    return 0
  fi
  if (( ${#__fp} )); then
    k=$(__fish_bind_canon "${__fp[1]}")
    if [[ $k == [a-z]##-* ]] && [[ ${k%%-*} != (ctrl|alt|shift|super|hyper|meta) ]]; then
      print -u2 -r -- "bind: unknown modifier '${k%%-*}' in '$k'"; return 1
    fi
    found=0
    for i in {1..${#__fish_binds}}; do
      f=("${(@ps:\x1f:)__fish_binds[i]}")
      [[ $f[1] == $mode && $f[3] == $k ]] && { found=$i; break }
    done
    if [[ -n $erase ]]; then
      (( found )) && __fish_binds[found]=()
      (( found )) || { print -u2 -r -- "bind: No binding found for key '$k'"; return 1 }
    elif (( ${#__fp} == 1 )); then
      if [[ $mode == default ]]; then
        for rec in "${(f)__fish_bind_presets}"; do
          [[ ${${(z)rec}[3]} == $(string escape -- "$k") ]] && print -r -- $rec
        done
      fi
      (( found )) && { __fish_bind_fmt $__fish_binds[found]; return 0 }
      [[ $mode == default ]] && [[ -n ${(M)${(f)__fish_bind_presets}:#bind --preset $(string escape -- "$k") *} ]] && return 0
      print -u2 -r -- "bind: No binding found for key '$k'"; return 1
    else
      rec="$mode"$'\x1f'"$sets"$'\x1f'"$k"$'\x1f'"${(pj:\x02:)${(@)__fp[2,-1]}}"$'\x1f'"${__fish_srcfile:-$__fish_file}"
      if (( found )); then __fish_binds[found]=$rec; else __fish_binds+=("$rec"); fi
    fi
  fi
  local -a pos
  while (( $# )); do
    case $1 in
      -M|--mode|-m|--sets-mode) shift 2 ;;
      -L|--list-modes) print -r -- default; return 0 ;;
      -e|--erase) erase=1; shift ;;
      -k|--key) pos+=("$(__fish_keyname $2)"); shift 2 ;;
      --) shift; break ;;
      -*) shift ;;
      *) break ;;
    esac
  done
  if (( ${#pos} )); then key=$pos[1]; else key=$(__fish_keyname "${1-}"); (( $# )) && shift; fi
  [[ -n $key ]] || return 0
  if [[ -n $erase ]]; then bindkey -r -- "$key" 2>/dev/null; return 0; fi
  cmd="$*"
  [[ -n $cmd ]] || return 0
  if [[ -n ${__fish_widgets[$cmd]} ]]; then
    bindkey -- "$key" ${__fish_widgets[$cmd]}
  else
    (( __fish_nbinds++ ))
    w=__fish_bind_$__fish_nbinds
    body=$(print -r -- "$cmd" | '@ZSHRS@' --fish-translate -) || return 1
    builtin eval "$w() { $body
zle reset-prompt }"
    zle -N $w
    bindkey -- "$key" $w
  fi
  return 0
}
__fish_commandline() {
  # editing operations act on the zle buffer; reading is done by
  # __fish_cmdline_read, which answers from the line being completed while a
  # completion runs (fish's transient commandline)
  local a t
  local -a reads
  while (( $# )); do
    a=$1; shift
    case $a in
      -f|--function) t=${__fish_widgets[$1]:-$1}; shift; zle $t 2>/dev/null; return 0 ;;
      -r|--replace) [[ -o zle ]] || return 1; BUFFER=${1-}; CURSOR=${#BUFFER}; return 0 ;;
      -i|--insert) [[ -o zle ]] || return 1; LBUFFER+=${1-}; return 0 ;;
      -a|--append) [[ -o zle ]] || return 1; RBUFFER+=${1-}; return 0 ;;
      -C|--cursor) if (( $# )) && [[ $1 == <-> ]]; then [[ -o zle ]] || return 1; CURSOR=$1; return 0; fi; reads+=($a) ;;
      *) reads+=($a) ;;
    esac
  done
  __fish_cmdline_read "${BUFFER-}" "${CURSOR--1}" "${(@)reads}"
}
typeset -gA __fish_events __fish_pathvars __fish_gset
# fish local name -> zsh parameter, for code that names variables at run time (emit.rs `dynamic_names`)
typeset -gA __fish_lm
__fish_on_event() {
  case $1 in
    fish_preexec) preexec_functions+=($2) ;;
    fish_postexec|fish_prompt) precmd_functions+=($2) ;;
    fish_exit) zshexit_functions+=($2) ;;
    *) __fish_events[$1]+="${__fish_events[$1]:+ }$2" ;;
  esac
}
emit() {
  (( $# )) || { print -u2 -r -- 'emit: expected event name'; return 2; }
  local ev=$1 f
  shift
  for f in ${=__fish_events[$ev]}; do $f "$@"; done
  return 0
}
# `--on-variable NAME`: only PWD can be watched (it changes through chpwd)
__fish_on_variable() {
  __fish_events[var:$1]+="${__fish_events[var:$1]:+ }$2"
  [[ $1 == PWD ]] && (( ${chpwd_functions[(I)__fish_pwd_event]} )) || [[ $1 != PWD ]] || chpwd_functions+=(__fish_pwd_event)
}
__fish_var_event() {
  local f
  for f in ${=__fish_events[var:$1]}; do $f VARIABLE $2 $1; done
}
__fish_pwd_event() {
  local f
  for f in ${=__fish_events[var:PWD]}; do $f VARIABLE SET PWD; done
}
__fish_argparse() {
  local name=${${funcstack[2,-1]:#(argparse|__fish_argparse)}[1]:-argparse} ign= stop= mu= amp= consumed= skipshort= spec s sfx short long id a o val k i c us=$'\x1f'
  local -a vals opts=() excl=()
  typeset -ga __fish_argflags
  __fish_argflags=(argv_opts)
  local sep=0 intid= intidname= minargs= maxargs= nov=$'\x02' xs xa xb present p
  local -A kind=() alias=() acc=() noopt=() valid=()
  local -a specs=() rest=() ids=()
  while (( $# )); do
    # options come before the specs; a dash word after the first spec is a spec with an invalid short flag
    if (( ${#specs} )) && [[ $1 == -* && $1 != -- ]]; then
      print -u2 -r -- "$name: Short flag '-' invalid, must be alphanum or '#'"; return 1
    fi
    case $1 in
      -n|--name) name=$2; shift 2 ;;
      -x|--exclusive) excl+=($2); shift 2 ;;
      -N|--min-args) minargs=$2; shift 2 ;;
      -X|--max-args) maxargs=$2; shift 2 ;;
      --name=*) name=${1#*=}; shift ;;
      --exclusive=*) excl+=(${1#*=}); shift ;;
      --min-args=*) minargs=${1#*=}; shift ;;
      --max-args=*) maxargs=${1#*=}; shift ;;
      -i|--ignore-unknown) ign=1; shift ;;
      -u|--move-unknown) mu=1; shift ;;
      -s|--stop-nonopt) stop=1; shift ;;
      -h|--help) shift ;;
      --) shift; sep=1; break ;;
      -*) print -u2 -r -- "$name: $1: unknown option"; return 2 ;;
      *) specs+=("$1"); shift ;;
    esac
  done
  # the specs end at `--`; without it there is nothing to parse
  (( sep )) || { print -u2 -r -- "$name: Missing -- separator"; return 2; }
  for spec in "${(@)specs}"; do
    [[ -z $spec ]] && { print -u2 -r -- "$name: An option spec must have at least a short or a long flag"; return 1; }
    s=${spec%%!*} sfx= short= long= amp= intid=
    [[ $s == *'&' ]] && { amp=1; s=${s%&}; }
    case $s in
      *'=?') sfx=o; s=${s%=?} ;;
      *'=+') sfx=m; s=${s%=+} ;;
      *=) sfx=r; s=${s%=} ;;
    esac
    # `m#max`: any `-NUM` sets the flag (the value form, as with `=`)
    if [[ $s == *'#'* ]]; then s=${s/\#//}; sfx=r; intid=1; fi
    if [[ $s == *[^[:alnum:]_/-]* ]]; then
      c=${s#${s%%[^[:alnum:]_/-]*}}
      print -u2 -r -- "$name: Invalid option spec '$spec' at char '${c[1]}'"
      return 1
    fi
    skipshort=
    if [[ $s == */* ]]; then short=${s%%/*}; long=${s#*/}
    elif [[ ${s[2]-} == - && ${#s} > 2 ]]; then short=${s[1]}; long=${s[3,-1]}; skipshort=1   # `m-min`: --min, variable also _flag_m
    elif (( ${#s} > 1 )); then long=$s
    else short=$s; fi
    id=${long:-$short}
    ids+=($id)
    [[ -n $intid ]] && intidname=$id
    [[ -n $amp ]] && noopt[$id]=1
    [[ $spec == *'!'* ]] && valid[$id]=${spec#*!}
    kind[$id]=$sfx
    [[ -n $short && -z $skipshort ]] && alias[-$short]=$id
    [[ -n $long ]] && alias[--$long]=$id
    [[ -z $long && -n $short ]] && alias[--$short]=$id   # fish also takes a short-only flag as `--a`
    alias[ids:$id]="$short $long"
    for a in $short $long; do unset "_flag_${a//-/_}"; done
  done
  while (( $# )); do
    a=$1; shift
    if [[ $a == -- ]]; then rest+=("$@"); break; fi
    if [[ -n $intidname && $a == -<-> ]]; then acc[$intidname]=${a#-}; opts+=($a); continue; fi
    if [[ $a == --?* ]]; then
      o=${a%%=*} val=
      [[ $a == *=* ]] && val=${a#*=}
      k=$alias[$o] consumed=
      if [[ -z $k ]]; then
        [[ -n $mu ]] && { opts+=($a); continue }
        [[ -n $ign ]] && { rest+=($a); continue }
        print -u2 -r -- "$name: $o: unknown option"; return 2
      fi
      if [[ -n $kind[$k] ]]; then
        if [[ $a != *=* ]]; then
          if [[ $kind[$k] == o ]]; then val=$nov
          elif (( $# )); then val=$1; consumed=1; shift
          else print -u2 -r -- "$name: $o: option requires an argument"; return 2; fi
        fi
        if [[ -n $valid[$k] ]]; then
          _flag_name=${o#--} _flag_value=$val _argparse_cmd=$name
          builtin eval "$valid[$k]" || return 1
        fi
        acc[$k]+="${acc[$k]+$us}$val"
      else
        acc[$k]+="${acc[$k]+$us}$o"
      fi
      if [[ -z $noopt[$k] ]]; then opts+=($a); [[ -n $consumed ]] && opts+=($val); fi
    elif [[ $a == -?* ]]; then
      i=2
      while (( i <= ${#a} )); do
        c=${a[i]}
        k=$alias[-$c]
        if [[ -z $k ]]; then
          [[ -n $mu ]] && { opts+=($a); break }
          [[ -n $ign ]] && { rest+=($a); break }
          print -u2 -r -- "$name: -$c: unknown option"; return 2
        fi
        if [[ -n $kind[$k] ]]; then
          val=${a[i+1,-1]} consumed=
          if [[ -z $val ]]; then
            if [[ $kind[$k] == o ]]; then val=$nov
            elif (( $# )); then val=$1; consumed=1; shift
            else print -u2 -r -- "$name: -$c: option requires an argument"; return 2; fi
          fi
          if [[ -n $valid[$k] ]]; then
            _flag_name=$c _flag_value=$val _argparse_cmd=$name
            builtin eval "$valid[$k]" || return 1
          fi
          acc[$k]+="${acc[$k]+$us}$val"
          if [[ -z $noopt[$k] ]]; then opts+=(-$c); [[ -n $consumed ]] && opts+=($val); fi
          break
        fi
        acc[$k]+="${acc[$k]+$us}-$c"
        [[ -z $noopt[$k] ]] && opts+=(-$c)
        (( i++ ))
      done
    else
      if [[ -n $stop ]]; then rest+=($a "$@"); break; fi
      rest+=($a)
    fi
  done
  for xs in $excl; do
    present=()
    for p in ${(s:,:)xs}; do
      k=$alias[-$p]; [[ -n $k ]] || k=$alias[--$p]; [[ -n $k ]] || k=$p
      [[ -n ${acc[$k]+x} ]] && present+=($k)
    done
    present=(${(ou)present})
    if (( ${#present} > 1 )); then
      for xa in $present; do xb+="${xb:+ }${(j:/:)${=alias[ids:$xa]}}"; done
      print -u2 -r -- "$name: $xb: options cannot be used together"; return 2
    fi
  done
  if [[ -n $minargs ]] && (( ${#rest} < minargs )); then
    print -u2 -r -- "$name: expected >= $minargs arguments; got ${#rest}"; return 1
  fi
  if [[ -n $maxargs ]] && (( ${#rest} > maxargs )); then
    print -u2 -r -- "$name: expected <= $maxargs arguments; got ${#rest}"; return 1
  fi
  for k in $ids; do
    [[ -n ${acc[$k]+x} ]] || continue
    vals=("${(@ps:\x1f:)acc[$k]}")
    vals=("${(@)vals:#$nov}")   # an optional value that was not given leaves the list empty
    for a in ${=alias[ids:$k]}; do
      a=${a//-/_}
      typeset -ga _flag_$a
      __fish_argflags+=(_flag_$a)
      builtin eval "_flag_$a=(\"\${(@)vals}\")"
    done
  done
  typeset -ga __fish_argv __fish_argv_opts
  __fish_argv=("${(@)rest}")
  __fish_argv_opts=("${(@)opts}")
  return 0
}
# fish's own answers when there is nothing to act on
fg() {
  [[ -o interactive ]] && (( $# || ${#jobstates} )) || { print -u2 -r -- 'fg: There are no suitable jobs'; return 2; }
  builtin fg "$@"
}
vared() {
  (( $# == 1 )) || { print -u2 -r -- "vared: Expected exactly one argument, got $#."; return 0; }
  builtin vared "$@"
}
fish_vi_key_bindings() { bindkey -v; typeset -g fish_key_bindings=fish_vi_key_bindings; return 0 }
fish_default_key_bindings() { bindkey -e; typeset -g fish_key_bindings=fish_default_key_bindings; return 0 }
fish_hybrid_key_bindings() { bindkey -e; typeset -g fish_key_bindings=fish_hybrid_key_bindings; return 0 }
# fish's own fish_config loads on first use; this stands in when no fish is installed
__fish_status_file get-file functions/fish_config.fish >/dev/null 2>&1 || fish_config() { return 0 }
# `complete` reached indirectly (`set c complete …; $c …`); a literal `complete`
# word is rewritten to __fish_complete by the translator
complete() { __fish_complete "$@" }
command_not_found_handler() {
  # (the status and pipeline statuses the command was called with, before the autoload's own)
  local __fish_hs=$? __fish_hps="${(j: :)pipestatus}"
  # fish autoloads a function from NAME.fish on $fish_function_path (and its own functions)
  if __fish_autoload_ok "$1"; then
    [[ -n $__fish_handover ]] || __fish_handover=$__fish_hps
    __fish_ret $__fish_hs
    "$@"; return
  fi
  __fish_error unknown "$1"; __fish_xerr=127; return 127
}
__fish_cl_words() { (( $# )) && print -rl -- "$@"; return 0 }
source() {
  # no file: fish reads the script from stdin (`cmd completion fish | source`)
  local __f=${1:--} __t
  (( $# )) && shift
  local __fish_srcfile=$__f
  __t=$('@ZSHRS@' --fish-translate --source -- "$__f") || return
  # the block fish's error messages list, and the file the code comes from
  local __fish_bt="source"$'\x1e'"$__fish_file"$'\x1e'"${__fish_at%% *}"$'\x1e'"$__f"${__fish_bt:+$'\x1d'$__fish_bt} __fish_file=$__f __fish_srcfn= __fish_src= __fish_xerr=0
  () { builtin eval "$__t" } "$@"
}
__fish_eval() {
  # (an error in it is shown in its own text)
  local __t __fish_srcfn= __fish_src="$*"
  # (the locals in view, which the code may name: emit.rs `dynamic_names`)
  __t=$(print -r -- "$*" | ZSHRS_FISH_LOCALS="${(kv)__fish_lm}" '@ZSHRS@' --fish-translate -) || return
  builtin eval "$__t"
}
eval() { __fish_eval "$@" }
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
    local t w=
    if (( $+functions[fish_title] )) || __fish_autoload_ok fish_title 2>/dev/null; then
      t=${(j::)${(f)"$(fish_title ${1:+"$1"})"}}
    else
      t="$__fish_status_command   $PWD"
    fi
    [[ -n $t ]] && { print -rn -- $'\e]0;'"$t"$'\e\\'; w=1 }
    if (( $+functions[fish_tab_title] )) || __fish_autoload_ok fish_tab_title 2>/dev/null; then
      t=${(j::)${(f)"$(fish_tab_title ${1:+"$1"})"}}
      [[ -n $t ]] && { print -rn -- $'\e]1;'"$t"$'\e\\'; w=1 }
    fi
    print -rn -- $'\e[m'
    [[ -n $1 && -n $w ]] && print -rn -- $'\r'
    return 0
  }
  # Run by the shell after the OSC 133;C mark of an interactive line, before the
  # line runs (fish reader.rs:6398-6407): `status current-command` becomes the
  # line's first word that is not an assignment (tok_command, tokenizer.rs:896 —
  # nothing when a separator or redirection comes first), then the title.
  __fish_command_begin() {
    setopt localoptions extendedglob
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
      print -rn -- $'\e[?25h'
      (( COLUMNS > 1 )) && printf '\e[2m⏎\e[m%*s' $(( COLUMNS - 1 )) ''
      print -rn -- $'\r⏎ \r\e[K'
    else
      print -rn -- $'\r'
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
FISH_VERSION=4.9.3
version=(4.9.3)
# fish's own default prompt (functions/fish_prompt.fish) loads on first use; this
# stands in only when no fish is installed to read it from
__fish_status_file get-file functions/fish_prompt.fish >/dev/null 2>&1 ||
  fish_prompt() { print -rn -- "${USER}@${HOST%%.*} ${PWD/#$HOME/~}> " }
__fish_prompt_render() {
  setopt local_options extended_glob
  local o
  # the prompt reads the status and pipeline statuses of the line just run, which zsh's
  # own hooks have replaced by now: __fish_save_status kept them. (PROMPT calls this in
  # the shell, not a subshell, as fish does: the globals the prompt sets, such as
  # __fish_prompt_status_generation, and the functions it autoloads stay.)
  o=${ __fish_handover=$__fish_prompt_ps; __fish_ret $__fish_prompt_st; "$1" }
  o=${o//\%/%%}
  print -rn -- "${o//(#m)$'\e'\[[0-9;:]#m/%{${MATCH}%\}}"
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
  setopt prompt_subst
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
  bindkey -M menuselect '^[[Z' reverse-menu-complete
  bindkey -M menuselect '^[' send-break
  # fish's shift-tab is complete-and-search: the pager with a search field and
  # its first match selected; what is typed while selecting goes into the
  # field and filters the list (reader.rs CompleteAndSearch, pager.rs
  # refilter_completions), and TAB shows a list cut short in full. zsh's menu
  # selection ends at a key it has no use for and leaves the key to be read
  # again: the widget reads it and selects anew. _fish_complete reads the
  # search from __fish_search (and __fish_search_disc, -M once disclosed) and
  # leaves the number of matches in __fish_search_n.
  __fish_search_key() { : }
  zle -N __fish_search_key
  zle -C __fish_menu_select .menu-select _main_complete
  __fish_complete_and_search() {
    local line=$BUFFER cur=$CURSOR key left right k
    # the menu's own TAB, ^A and ^E, which _fish_complete hands to this widget
    # while searching (TAB discloses, ^A/^E move in the search field)
    local -A menukeys
    for k in '^I' '^A' '^E'; do
      menukeys[$k]=${${(z)"$(bindkey -M menuselect $k)"}[2]}
    done
    # the search field is a line of its own: the text left and right of its cursor
    local -i pos=0
    typeset -g __fish_search= __fish_search_disc= __fish_search_n=0
    {
      while :; do
        zle __fish_menu_select
        for k in ${(k)menukeys}; do bindkey -M menuselect $k $menukeys[$k]; done
        # with several matches selecting ends with one taken or the line put
        # back, unless it left a key to read; one or none is not selected in,
        # and the list stays up for the next key
        (( __fish_search_n > 1 && ! KEYS_QUEUED_COUNT )) && break
        (( __fish_search_n > 1 )) || zle -R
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
          $'\r'|$'\n') (( __fish_search_n )) && break; zle -U -- "$key"; break ;;
          $'\e') (( __fish_search_n > 1 )) || BUFFER=$line CURSOR=$cur; break ;;
          *) zle -U -- "$key"; break ;;
        esac
        __fish_search=$left$right pos=${#left}
        BUFFER=$line CURSOR=$cur
      done
    } always {
      # the list a single match or none left up goes with the pager
      (( __fish_search_n > 1 )) || zle -R -c
      for k in ${(k)menukeys}; do bindkey -M menuselect $k $menukeys[$k]; done
      unset __fish_search __fish_search_disc __fish_search_n
    }
  }
  zle -N __fish_complete_and_search
  bindkey -M emacs '^[[Z' __fish_complete_and_search
  bindkey -M viins '^[[Z' __fish_complete_and_search
  # up from the first match ends the selection with the list still shown
  # (complist sets __fish_deselected); the up or down after that selects
  # again, the last match or the first (fish reader.rs UpLine/DownLine with a
  # pager shown but nothing selected); otherwise they move through history
  __fish_pager_updown() {
    if [[ -n $__fish_deselected && $LASTWIDGET == (complete-word|reverse-menu-complete|__fish_menu_select|__fish_complete_and_search) ]]; then
      __fish_deselected=
      [[ $WIDGET == *up-* ]] && zle -U $'\e[Z'
      zle __fish_menu_select
    else
      zle ${WIDGET#__fish_pager_}
    fi
  }
  # the pager's state between completions (_fish_complete, complist), made
  # here so `set -n` counts them among the shell's own
  typeset -g __fish_pager_rows=0 __fish_pager_cut __fish_deselected
  zle -N __fish_pager_up-line-or-history __fish_pager_updown
  zle -N __fish_pager_down-line-or-history __fish_pager_updown
  for __n in emacs viins; do
    bindkey -M $__n '^[[A' __fish_pager_up-line-or-history
    bindkey -M $__n '^[OA' __fish_pager_up-line-or-history
    bindkey -M $__n '^[[B' __fish_pager_down-line-or-history
    bindkey -M $__n '^[OB' __fish_pager_down-line-or-history
  done
  # fish's escape is `cancel`: it closes the pager and drops the suggestion, and the line stays
  __fish_cancel() { POSTDISPLAY=; zle -R }
  zle -N __fish_cancel
  bindkey -M emacs '^[' __fish_cancel
  # fish's TAB completes; it never expands a variable or a wildcard in place
  bindkey -M emacs '^I' complete-word
  bindkey -M viins '^I' complete-word
  # fish draws the line before a prompt itself (__fish_prompt_title): no zsh CR
  # or PROMPT_SP mark
  unsetopt prompt_cr prompt_sp
  # the keypad in application mode (`\e=`, fish/term.rs) sends SS3 codes, which
  # fish reads as the keys they stand for (input_common.rs parse_ss3)
  for __n __v in p 0 q 1 r 2 s 3 t 4 u 5 v 6 w 7 x 8 y 9 j '*' k + l , m - n . o / X = M '^M'; do
    bindkey -M emacs -s "^[O$__n" "$__v"
    bindkey -M viins -s "^[O$__n" "$__v"
  done
  unset __v
  compdef _precommand and or not begin
fi
# the `__` names above are the shell's own; `set -n` lists none of them
typeset -gA __fish_internal
# (not the ones imported from the environment, such as macOS's __CF_USER_TEXT_ENCODING:
# fish lists those)
for __n in ${(k)parameters[(I)__*]}; do [[ ${parameters[$__n]} == *export* ]] || __fish_internal[$__n]=1; done
unset __n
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
  trap fish_sigtrap_handler TRAP
fi
