# A seed gives fish's own sequence; the forms and their errors.
random 5
random; random; random 1 6; random 10 1
random 1 100000000000
random 5 7 100
random choice a b c d e
random choice a b c d e
random -- -9223372036854775807 9223372036854775807
random 42
random
for args in choice 'x' '1 0 3' '1 -1 3' '0x10' '-x' '1 2 3 4'
    random (string split ' ' -- $args)
    echo $args: $status
end
random 3 3
set -l n (random)
test $n -ge 0 -a $n -le 32767; and echo in range
