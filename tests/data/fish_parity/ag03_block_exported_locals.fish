begin; set -lx m 1 2; set -S m; sh -c 'echo "[$m]"'; set -q m; echo $status; set -ql m; echo $status; set -qg m; echo $status; end; set -S m; echo "[$m]"; sh -c 'echo "[$m]"'
set -gx t G; begin; set -lx t L; set -S t; echo $t; set -a t M; echo $t; sh -c 'echo "[$t]"'; end; echo $t; sh -c 'echo "[$t]"'
if true; set -lx q 1; echo $q; function sees; echo "s[$q]"; end; sees; end; echo "[$q]"; sees
for i in 1 2; set -lx r $i; sh -c 'echo "[$r]"'; end; echo "[$r]"
begin; set -lx u 1; set -e u; echo "[$u]"; sh -c 'echo "[$u]"'; end
begin; set -lx v 1; begin; set -lx v 2; echo $v; end; echo $v; sh -c 'echo "[$v]"'; end
set -lx w 1; sh -c 'echo "[$w]"'; set -S w
begin; set -lx x 1; set -lu x; set -S x; sh -c 'echo "[$x]"'; end
begin; set -lx PATH $PATH /zz; echo $PATH[-1]; end; echo (test $PATH[-1] = /zz; echo $status)
begin; set -l y 1; set -x y; end; begin; set -l z 1; set -S z; end
