# events: signals, variables, process and job exits, user events, block
function on_sig --on-signal USR1; echo got $argv; end
kill -USR1 $fish_pid; sleep 0.1
function on_var --on-variable watched; echo $argv; end
set -g watched 1; set -e watched
function on_ev --on-event my_event; echo event $argv; end
emit my_event a b
begin
    block -l
    emit my_event blocked
    echo in block
end
emit my_event after
# what a block holds back comes after the next job, and it ends with what it is in
if true; block; emit my_event if; echo in if; end
echo after if
for i in 1 2; block -l; emit my_event for$i; echo turn $i; end
echo after for
function f; while true; if true; block; emit my_event deep; return 4; end; end; end
f; echo $status
emit my_event last
block -g; emit my_event global; echo held; block -e; echo released
functions -e on_ev; emit my_event none
sh -c 'exit 3' &
set -l p $last_pid
function on_proc --on-process-exit $p; echo process $argv[1] $argv[3]; end
wait $p; echo waited $status
set n dyn
function made_$n; echo computed name; end
made_dyn
function on_end --on-event fish_exit; echo bye; end
sleep 0.2 &
jobs -q; echo $status
disown; jobs -q; echo $status
trap 'echo trapped' USR2; kill -USR2 $fish_pid; sleep 0.1
exit 4
