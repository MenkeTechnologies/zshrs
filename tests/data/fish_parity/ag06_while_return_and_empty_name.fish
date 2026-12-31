function a; set -l i 0; while test $i -lt 2; or return 0; set i (math $i + 1); false; end; end; a; echo $status
function b; set -l i 0; while test $i -lt 2; or return 9; set i (math $i + 1); false; end; end; b; echo $status
function c; while return; end; end; false; c; echo $status
function d; while true; and return (false; echo 0); end; end; d; echo $status
set -l '' 1
echo $status
set '' 1
echo $status
set 'a b' 1
echo $status
set -e ''
echo $status
echo $status
set -g '' a b
set -a '' x
echo $status
set ''
echo $status
set -S ''
echo $status
set -q ''
echo $status
