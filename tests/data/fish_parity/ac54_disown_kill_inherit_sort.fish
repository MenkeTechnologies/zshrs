disown; echo st=$status
disown 99999; echo st=$status
disown abc; echo st=$status
sleep 0.5 & sleep 0.5 & disown; jobs
disown $last_pid; echo st=$status; jobs; echo st=$status
disown 1 2; echo st=$status
sleep 3 & set -l a $last_pid; sleep 3 & set -l b $last_pid; disown $a $b; echo st=$status; jobs; echo st=$status
kill $a $b
function f7 --inherit-variable zz; echo "[$zz]"; end; set zz 9; f7
set zz 4
function f8 --inherit-variable zz; echo "[$zz]"; end; set zz 5; f8
kill -l 9; kill -l TERM; kill; echo st=$status
set -g zz10 1; set -g zz2 1; set -g ZZ3 1; set -g zz_a 1; set -g zzA 1; set -n | string match -r "^(zz|ZZ).*"
