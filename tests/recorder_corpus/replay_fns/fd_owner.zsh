exec {RT_FD}>/dev/null
typeset -g RT_FD_PID=$$

# As zsh-unique-id does: outside a function this is a global, which must not
# reach the next file the replay sources.
0="${${ZERO:-${0:#$ZSH_ARGZERO}}:-${(%):-%N}}"
local ZERO="$0"
