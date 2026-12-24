# an empty or erased IFS keeps a substitution's output whole
set IFS ""; count (printf "a\nb\n\n"); echo "["(printf "a\nb\n\n")"]"; count (true); count (echo)
set -e IFS; set -q IFS; echo $status; count (printf "a\nb")
begin; set -l IFS x; count (printf "axb\nc"); end
function h; count (printf "a\nb"); end; h
set umask 077; umask; echo $umask; umask 022; echo $umask
set -g umask zz; echo $status $umask; set umask 0777 1; echo $status
set -l umask 1; echo $status; set -e umask; echo $status
set -l SHLVL 3; echo $status; set -g status 3; echo $status; set -e PWD; echo $status; set -ql status; echo $status
set v a-b; set $v 1; echo $status; set -q $v; echo $status; set -e $v; echo $status
set v --zz; set $v 1; echo $status
function f -a x -S y; end; echo $status
function f -a x -- y; echo $y; end; f 1 2
function f x; end; echo $status
. /nofile; echo $status; . --zz; echo $status; echo 'echo in $argv' >z.fish; . z.fish a b; source z.fish 1
alias --zz; echo $status; pushd --zz; echo $status; export --zz; echo $status
