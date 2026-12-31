begin; echo out; echo err >&2; end 2>&1 | string upper
begin; echo out; echo err >&2; echo o2; end 2>&1 | string match '*'
function g; echo out; echo err >&2; end
g 2>&1 | string upper
begin; echo out; sh -c 'echo ext'; echo err >&2; end 2>&1 | string upper
begin; echo out; echo err >&2; end 2>&1 | cat
begin; echo out; echo err >&2; end 2>&1 | read -z a; echo $a
begin; echo out; echo err >&2; end 2>&1 | while read l; echo "<$l>"; end
begin; echo out; echo err >&2; end 2>&1 | sort -r
set x (begin; echo out; echo err >&2; end 2>&1); echo $x
begin; echo out; echo err >&2; end 2>&1 | count
begin; echo out; echo err >&2; end &| string upper
function g; echo out; echo err >&2; return 3; end
g 2>&1 | string upper; echo $pipestatus
g &| string upper; echo $pipestatus
g 2>&1 | cat | string upper
g 2>&1 | string upper | cat
g 2>&1 | string lower | string upper
begin; echo a; echo b >&2; false; end 2>&1 | string upper; echo $pipestatus $status
for i in 1 2; echo o$i; echo e$i >&2; end 2>&1 | string upper
if true; printf 'no newline'; echo e >&2; end 2>&1 | string collect
begin; printf 'a\n\n\n'; echo e >&2; end 2>&1 | string upper
begin; echo a; echo b >&2; end 2>/dev/null | string upper
sh -c 'echo x; echo y >&2' 2>&1 | string upper
begin; begin; echo in; echo ie >&2; end 2>&1 | string upper; echo oe >&2; end 2>&1 | string lower
function k; echo K; cat; end
g 2>&1 | k
echo q | begin; cat; echo z >&2; end 2>&1 | string upper
function r; begin; echo r1; echo r2 >&2; return 4; end; end; r 2>&1 | string upper; echo $pipestatus
