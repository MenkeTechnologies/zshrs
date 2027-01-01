# A second descriptor-holding file, finding itself through $ZERO the way the
# plugin standard says (zconvey does).
0="${${ZERO:-${0:#$ZSH_ARGZERO}}:-${(%):-%N}}"
typeset -g RT_SECOND_FILE="${0:t}"
exec {RT_FD2}</dev/null
