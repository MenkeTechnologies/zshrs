# switch expands its subject as an argument: a wildcard is matched, more than one
# value is an error (status 2), a wildcard matching nothing is fish's wildcard error
touch sw_a1 sw_a2 sw_b1
switch sw_b*; case sw_b1; echo one; end; echo $status
switch sw_a*; case '*'; echo many; end; echo $status
switch sw_z*; case '*'; echo none; end; echo $status
set -l c sw_z
switch $c*; case '*'; echo none; end; echo $status
set -l l x y
switch $l; case '*'; echo two; end; echo $status
# a word whose variable is empty is no word, so there is no wildcard to match
set -l e
echo $e$c*; echo $status
switch x$e*; case '*'; echo empty; end; echo $status
false; switch x; case y; end; echo $status
# a backslash in a case pattern: `\*` is a literal star, `\\` two backslashes
for s in 'a\b' 'a\\\\b' 'a\*' 'a*' 'a\\' 'ab' 'a?' 'a|b' 'a(b'
    set -l r
    switch $s; case 'a\*'; set -a r 1; end
    switch $s; case "a\*"; set -a r 2; end
    switch $s; case 'a\\\\*'; set -a r 3; end
    switch $s; case 'a\\'; set -a r 4; end
    switch $s; case 'a\b'; set -a r 5; end
    switch $s; case 'a\?'; set -a r 6; end
    switch $s; case 'a?'; set -a r 7; end
    switch $s; case 'a|b'; set -a r 8; end
    switch $s; case 'a(*'; set -a r 9; end
    switch $s; case a\*; set -a r 10; end
    echo "$s => $r"
end
