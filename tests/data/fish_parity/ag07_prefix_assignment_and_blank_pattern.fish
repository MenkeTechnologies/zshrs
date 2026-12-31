switch 'a '; case x 'a '; echo one; end
switch '  p  '; case '*b' '  p  '; echo two; end
X=a echo hi; echo "after:$X"
set -x FIGNORE 1 2; sh -c 'echo "[$FIGNORE]"'
begin; set -lx FIGNORE q; sh -c 'echo "[$FIGNORE]"'; end; sh -c 'echo "[$FIGNORE]"'
begin; X=b sh -c 'echo $X'; set -lx X c; X=d sh -c 'echo $X'; sh -c 'echo $X'; end; echo "[$X]"
function g; echo $X; set -lx X e; sh -c 'echo $X'; end; X=f g; echo "[$X]"
function seen; echo "seen [$FIGNORE]"; end
set -g FIGNORE k k2; begin; set -lx FIGNORE o; seen; end; seen
begin; set -lx MATCH o; set -g MATCH a b; end; echo (count $MATCH) $MATCH
