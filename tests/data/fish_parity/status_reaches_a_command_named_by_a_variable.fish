# Expanding a command's words leaves the `$status` the command itself sees.
function show; echo "status $status args $argv"; end
set -l name show
set -l list a b c
false; $name
false; $name $list[2]
false; show $list[2..3]
false; show $list
true; show (false)
false; show (true)
