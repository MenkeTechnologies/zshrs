# a function that calls itself first, and one that never stops
function r; r; echo after; end
r 2>/dev/null; echo $status
function s; set -ga n x; s 1; end
s 2>/dev/null; echo $status; count $n
function a; set -ga m x; b; end
function b; set -ga m y; a; or echo no; end
a 2>/dev/null; echo $status; count $m
function t; command t; end
t 2>/dev/null; echo $status
# recursion through a pipeline keeps each level's output
function u; if test (count $argv) -lt 3; u $argv x | cat; end; echo u(count $argv); end
u
# a program whose file does not open stops the pipeline there; a function or builtin does not
cat <nofile 2>/dev/null | cat | cat; echo $status $pipestatus
cat /etc/hosts >/nodir/x | cat; echo $status $pipestatus
echo a <nofile | cat; echo $status $pipestatus
function g; cat; end
g <nofile | cat; echo $status $pipestatus
not cat <nofile | cat; echo $status $pipestatus
cat <nofile &
echo $status
read x <&-; echo $status
