# $pipestatus by index, also next to its other forms and in a substitution
false | cat; echo st=$pipestatus[1] $pipestatus[-1..1] $pipestatus
true | false; echo (echo $pipestatus) (echo $pipestatus[1]) (echo $status)
function ps_first; echo $pipestatus; end
false | true; echo (ps_first)
# `builtin NAME` is fish's builtin NAME
builtin set bq 7; echo bq=$bq
builtin type -t echo
builtin echo -s a b
builtin functions -q history; echo fq=$status
# how `set` lists values
set -g la "x y"; set -g lb 1 2; set -g lc "it's"; set -g ld (printf 'l1\nl2'); set -g le "tab\there"; set -g lf ""
set | string match -r '^l[a-f]( .*)?$'
# without the configuration there are no universal variables
set -U uq 1; set -U; echo uq=$uq; set -e -U uq; echo erase=$status
# string escape and control characters
for i in 26 27 28 31; set -l ch (printf "\\\\x%02x" $i | string unescape); string escape -- "a$ch b"; end
# history, coloured as fish colours it
set -g fish_color_command blue --bold; set -g fish_color_param cyan; set -g fish_color_quote green
set -g fish_color_end red; set -g fish_color_redirection brmagenta --italics; set -g fish_color_operator --dim
set -g fish_color_comment brblack; set -g fish_color_error brred; set -g fish_color_option yellow
builtin history append 'echo hi $HOME "q" | grep -v x > /dev/null # c'
builtin history append 'for i in (seq 3); and set -l a {x,y}*; end'
builtin history append 'else if true'
builtin history search --color=always | od -An -c
builtin history search --color=never
