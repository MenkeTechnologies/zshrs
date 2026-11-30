# A wildcard after a variable that matches nothing: no items in a `for` list,
# none for `count` and `set`, an error for a command, and the script goes on;
# inside a completion's argument list as well (fish's __fish_complete_blockdevice
# globs `$cmd*` this way for `mount -`).
set -l c zz_no_such_
for f in $c*
    echo in $f
end
echo after for
count $c*
set -l g $c*
echo (count $g)
echo $c* 2>/dev/null
echo status $status
complete -c ah01cmd -a '(set -l d zz_no_such_; for f in $d*; echo $f; end; echo word)'
complete -C 'ah01cmd ' >/dev/null
echo after complete
complete -C 'ah01cmd '
