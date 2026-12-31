function p; set -lx s o; begin; set -lx s i j; sh -c 'echo "[$s]"'; end; echo (count $s) $s; sh -c 'echo "[$s]"'; end; p; echo "[$s]"
function rec; test $argv[1] -gt 0; or return; begin; set -lx n $argv[1]; rec (math $argv[1] - 1); sh -c 'echo $n'; return; end; end; set -gx n G; rec 3; echo $n; sh -c 'echo $n'
for i in 1 2 3; set -lx f $i; test $i = 2; and continue; test $i = 3; and break; sh -c 'echo $f'; end; echo "[$f]"
set -g un a b; begin; set -lx un c; sh -c 'echo $un'; end; echo (count $un) $un; sh -c 'echo "[$un]"'
begin; false; and set -lx gd 1; echo "[$gd]"; end; set -g gd g h; begin; false; and set -lx gd 1; echo $gd; sh -c 'echo "[$gd]"'; true; and set -lx gd 2; echo $gd; end; echo $gd
begin; set -l yy 1 2; begin; set -x yy $yy 3; end; sh -c 'echo "[$yy]"'; echo (count $yy); end; echo "[$yy]"; sh -c 'echo "[$yy]"'
begin; set -lx HOME /h; sh -c 'echo $HOME'; echo ~; end; test $HOME = /h; echo $status
function pa; begin; set -lx PATH /q $PATH; echo $PATH[1]; end; test $PATH[1] = /q; echo $status; end; pa
begin; set -lx MY_PATH a b; sh -c 'echo $MY_PATH'; end; echo "[$MY_PATH]"
begin; set -lx st 1; false; end; echo $status; if true; set -lx st 1; false | true; end; echo $status $pipestatus
begin; set -lx ap 1; set -a ap 2; set -p ap 0; echo $ap; set -e ap[1]; echo $ap; set ap[1] z; echo $ap; sh -c 'echo $ap'; set -u ap 5; sh -c 'echo "[$ap]"'; echo $ap; end; echo "[$ap]"
set -gx er G; begin; set -lx er L; set -e er; echo $er; sh -c 'echo $er'; set -e er; echo "[$er]"; end; echo "[$er]"
set -gx t G; begin; set -lx t L; set -g t H; echo $t; end; echo $t
begin; set -lx ev 1; eval 'echo $ev; set -x ev 2'; echo $ev; end; echo "[$ev]"; for z in a b; set -lx z2 $z; end; set -S z2
set -gx rx 1; set -e rx; set -g rx 1 2; set -gx rx 3 4; sh -c 'echo "[$rx]"'; echo (count $rx)
