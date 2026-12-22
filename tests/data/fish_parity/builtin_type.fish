type type functions status
type -t type functions ls cd nosuch
echo $status
type -q nosuch type; echo $status
type; echo $status
type -s ls; type -s cd
type -p ls cd type; echo $status
type -P ls type; echo $status
type -a -s ls echo
type -as echo
type -f ls; type -f cd; echo $status
type -at ls echo
type -apt ls
type --nosuch
type -Z ls; echo $status
type --color=bad ls; echo $status
type --color; echo $status
function g; echo hi; end
type g; type -s g; type -p g; echo $status; type -t g
alias foo ls
type foo; type -s foo; type -p foo
type nosuch /bin/ls ./ /tmp ..; echo $status
type -t /tmp
type -q; echo $status
function h --on-event x -a b; end
type -s h; type -a h
type begin if [ ; type -a [
type -- ls | head -2
echo 'function k; end' | source; type k; type -s k; type -p k
