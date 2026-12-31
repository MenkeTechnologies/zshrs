function a; not return 6; end; a; echo A $status
function b; not return 0; end; b; echo B $status
function c; not begin; return 3; end; end; c; echo C $status
function d; false; not return; end; d; echo D $status
function e; if not return 4; end; end; e; echo E $status
function f; not return (count a b); end; f; echo F $status
set -gx t G; begin; set -lx t L; set -g t H; set -S t; begin; set -lx t M; set -gx t I J; echo $t; end; echo $t; set -gu t K; end; echo $t; sh -c 'echo "[$t]"'
begin; set -lx nt L; set -g nt H 2; end; echo (count $nt) $nt; sh -c 'echo "[$nt]"'; begin; set -lx nu L; set -gx nu H; end; echo $nu; sh -c 'echo "[$nu]"'
begin; set -lx PATH $PATH; set -gx PATH $PATH /zq; end; echo $PATH[-1]
begin; set -lx qa 1; set -qg qa; echo $status; set -g qa 1; set -qg qa; echo $status; set -ql qa; echo $status; end
