# what the handlers of the shell's own events get
function at_exit --on-process-exit $fish_pid
    echo process $argv[1] $argv[3] $status
end
function last --on-event fish_exit
    echo exit $argv
end
function gone --on-event fish_exit
    echo never
end
functions -e gone
function ran --on-event fish_preexec --on-event fish_postexec --on-event fish_prompt
    echo ran $argv
end
emit fish_preexec 'a line' b
emit fish_postexec c
emit fish_prompt
trap 'echo trap $status' EXIT
function on_x --on-variable x
    echo changed $argv $status
    status stack-trace
end
function outer
    set -g x 1
end
false
outer
false
set x 2
exit 4
