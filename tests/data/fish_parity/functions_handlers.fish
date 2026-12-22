function sig_b --on-signal TERM; end
function sig_a --on-signal INT; end
function on_var --on-variable some_var; end
function on_ev --on-event some_event; end
function on_exit --on-process-exit $fish_pid; end
function plain; end
functions --handlers-type signal | string match -v '*sigtrap*'
functions -t variable | string match '*some_var*'
functions -t generic | string match '*some_event*'
functions --handlers | string match 'Event*'
functions -t exit
functions -t nonsense; echo $status
functions -e sig_b
functions -t signal | string match '*sig_*'
