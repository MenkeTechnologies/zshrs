# test's grammar by argument count, its numbers and what a malformed one returns.
for v in 0x10 1e3 1e400 -0x1p3 0x inf nan 5x ' 5x' 99999999999999999999 '' ' ' ' 5 ' 5. .5 1e +3 -+3 1,2 9223372036854775807 -9223372036854775808 5\n '+ 5'
    test $v -eq 5
    echo -n $status
    test $v -gt 4.5
    echo $status
end
for expr in 'a = b' 'a == a' '-a' '-n' '-z' 'a -a' '! ' '! a' '( a )' 'a -o b c' '-f -a -f' '! ! a = b' '( -n a -a -n b ) -o x' '( a = a' '( a = a )' 'x -eq 1 -a 1 -eq 1' '-n a -a' '9007199254740993 -eq 9007199254740992' 'nope1 -ef nope2' 'nope -nt /' '/ -nt nope' '-t x' '1 -eq 1 -a -o 1' 'a b c'
    set -l words (string split ' ' -- $expr)
    test $words
    echo "$expr => $status"
    [ $words ]
    echo "[ $expr ] => $status"
end
[ a = a
echo $status
