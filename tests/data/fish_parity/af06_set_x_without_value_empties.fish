set -gx o 1
set -x o
echo (count $o)
set -gx o 1
function g
    set -x o
    echo (count $o)
end
g
