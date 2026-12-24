# no command of a job starts unless all of them are there
nosuch | cat; echo $status $pipestatus
true | nosuch; echo $status $pipestatus
echo hi | nosuch | cat; echo $status $pipestatus
nosuch | nosuch2; echo $status $pipestatus
echo hi > f1 | nosuch; test -e f1; echo $status
touch f2 | nosuch; test -e f2; echo $status
not nosuch | cat; echo $status $pipestatus
nosuch | cat | cat; echo $pipestatus
begin; echo a; end | nosuch; echo $status $pipestatus
nosuch | begin; echo in; end; echo $status $pipestatus
nosuch | while read x; echo $x; end; echo $status $pipestatus
echo (nosuch | cat) $status
set x (nosuch | cat); echo $status $pipestatus (count $x)
nosuch >f3; test -e f3; echo $status
nosuch 2>f4; test -e f4; echo $status
nosuch 2>/dev/null | cat; echo $status $pipestatus
nosuch &| cat; echo $status $pipestatus
if nosuch | cat; echo yes; else; echo no $status; end
nosuch | cat; or echo or $pipestatus
function f; echo ran >&2; end; f | nosuch; echo $status $pipestatus
function f; nosuch; end; f | cat; echo $status $pipestatus
command nosuch | cat; echo $status $pipestatus
builtin nosuch | cat; echo $status $pipestatus
set c nosuch; $c | cat; echo $status $pipestatus
set c nosuch; echo q | $c; echo $status $pipestatus
echo a | cat | nosuch; echo $status $pipestatus
./nofile | cat; echo $status $pipestatus
echo q | ./nofile; echo $status $pipestatus
/ | cat; echo $status $pipestatus
echo ran >&2 | $empty; echo $status $pipestatus
$empty | cat; echo $status $pipestatus
echo ran >&2 | echo *.nomatch; echo $status $pipestatus
echo *.nomatch | cat; echo $status $pipestatus
eval 'nosuch | cat'; echo $status $pipestatus
switch nosuch; case nosuch; nosuch | cat; end; echo $status $pipestatus
X=1 nosuch | cat; echo $status $pipestatus
X=1 echo hi | nosuch; echo $status $pipestatus
true; nosuch | true; echo $status; false; nosuch | true; echo $status
# the job's own functions and files
function writes; echo written >by_writes; end
writes | nosuch
test -e by_writes; echo $status
functions -e f writes
