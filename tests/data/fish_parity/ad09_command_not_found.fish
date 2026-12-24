# the user's fish_command_not_found is run in the shell itself, with the command's words
function fish_command_not_found
    set -g seen $argv
    echo "not found: $argv"
    return 3
end
nosuch a 'b c'; echo $status "$seen"
nosuch one | cat; echo $status "$seen"
nosuch two >file; echo $status "$seen"
test -e file; echo $status
./nofile x; echo $status "$seen"
command nosuch y; echo $status "$seen"
set c nosuch
$c z; echo $status "$seen"
not nosuch; echo $status
if nosuch; echo yes; else; echo no $status; end
set out (nosuch sub 2>&1); echo $status "$seen" (count $out)
functions -e fish_command_not_found
mkdir there
echo 'function fish_command_not_found; set -g seen file $argv; end' >there/fish_command_not_found.fish
set -p fish_function_path $PWD/there
nosuch q; echo $status "$seen"
