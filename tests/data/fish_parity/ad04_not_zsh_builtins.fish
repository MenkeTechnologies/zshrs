# zsh's builtins and reserved words are no commands in fish
for c in print whence where setopt unsetopt typeset declare local integer float let shift unset \
        zstyle zmodload zle autoload bindkey emulate limit sched rehash compdef
    $c a 2>/dev/null
    echo $c $status
end
print a 2>/dev/null; echo $status
where ls 2>/dev/null; echo $status
let 1 2>/dev/null; echo $status
setopt 2>/dev/null; echo $status
coproc x 2>/dev/null; echo $status
done 2>/dev/null; echo $status
[[ a = a ]] 2>/dev/null; echo $status
"foo=bar" 2>/dev/null; echo $status
"x*y" 2>/dev/null; echo $status
# and their names are free for functions
function print; echo fn $argv; end
function r; echo r $argv; end
print x y
set c print; $c z
r 1 | cat
r
echo (r 2)
# programs are the system's
mkdir d; touch d/a; ls d; basename a/b; env A=1 printenv A; seq 3 | sort -r | head -1
