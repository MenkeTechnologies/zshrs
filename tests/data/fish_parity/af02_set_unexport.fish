set -gx v a b; set -gu v; set -S v; count $v; sh -c 'echo "[$v]"'
set -gx v a b; set -u v; set -S v
set -gx v a b; set -u v x y; set -S v
set -gx v a b; set -gu v z; set -S v; sh -c 'echo "[$v]"'
set -gx v a b; set -a -u v z; set -S v
set -g w q; set -u w; set -S w
set -u nw; set -S nw
set -gx v a b; set -x v; set -S v; set -g v; set -S v
function f; set -lx k 1 2; set -lu k; set -S k; set -u k 3 4; set -S k; sh -c 'echo "[$k]"'; end; f
set -gx pp 1:2; set -gu --path pp 3:4; set -S pp
set -gx GP_PATH a b; set -gu GP_PATH; set -S GP_PATH; set -gx GP_PATH c d; echo $GP_PATH
set -gx v a b; set -gu v; set -gx v c; sh -c 'echo "[$v]"'; set -S v
set -gx v a b; set -u v 1; set -x v 2; sh -c 'echo "[$v]"'; set -qx v; echo $status; set -qu v; echo $status
set -u v 5; set -qx v; echo $status; set -qu v; echo $status; set v 6; sh -c 'echo "[$v]"'; echo $v
function f; set -u v 7; sh -c 'echo "[$v]"'; end; set -gx v 1; f; echo $v; sh -c 'echo "[$v]"'
function h; set -lu v 7; echo $v; end; set -gx v 1; h; echo $v; sh -c 'echo "[$v]"'
set -gu HOME /x; sh -c 'echo "[$HOME]"'; echo $HOME
set -gx v (echo 1); set -u v (false); echo $status; set -u v 3; echo $status; set -gu v $v 9; echo $v
