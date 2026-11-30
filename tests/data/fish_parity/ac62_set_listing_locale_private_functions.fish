# the inherited LC_ALL is listed with its own value (the listing sorts in the C locale)
set -n | string match LC_ALL
set -L | string match 'LC_ALL *'
set -nx | string match LC_ALL
# --no-config is fish's private mode
set -q fish_private_mode; echo $status $fish_private_mode
set -q fish_history; echo $status (count $fish_history)
set -l v fish_private_mode; set -q $v; echo $status
history merge; echo $status
# `functions` with no name lists what -n lists, never the shell's own helpers
test (functions | string join ' ') = (functions -n | string join ' '); echo $status
functions -a | string match -q '*set_list*'; echo $status
