# a function starts with its caller's $status and $pipestatus
function ps_seen; echo "ps=$pipestatus st=$status"; end
false | true | false; ps_seen
true | false; ps_seen
false; ps_seen
# the first statement sees them even after argument handling
function ps_args -a x; set -l p $pipestatus; echo "p=$p x=$x"; end
true | false; ps_args 1
# a function named by a variable autoloads in the shell: the globals it sets stay
set f fish_prompt
$f >/dev/null
set -q __fish_prompt_status_generation; and echo generation-kept
# set_color writes fish's single SGR
set_color red --bold | od -An -c
set_color -b blue -u | od -An -c
set_color --reset | od -An -c
set_color normal | od -An -c
set_color 5f87af | od -An -c
set_color nosuchcolour; echo st=$status
set -l none; set_color $none; echo st=$status
# -V keeps the value from definition time
set -g snap before
function show_snap -V snap; echo snap=$snap; end
set snap after
show_snap
# read -t splits as fish's tokenizer does
echo 'one "two three" four' | read -t a b; echo "a=$a b=$b"
echo 'one "two three" four' | read -ta l; count $l; echo $l[2]
# $status inside set is the status before it
false; set s $status; echo s=$s
# not of an unknown command is still 127
begin; not nosuchcommand_zz; end 2>/dev/null; echo not=$status
