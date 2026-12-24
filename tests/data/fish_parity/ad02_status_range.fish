# statuses outside 0-255, given to return and exit
for n in 0 255 256 300 -1 -255 -256 -257 -300 -1000
    function f; return $argv[1]; end
    f $n; echo "return $n: $status"
end
function f; return 300; end
f; echo $status
function g; return -300; end
g; echo $status
set x 300
exit $x
