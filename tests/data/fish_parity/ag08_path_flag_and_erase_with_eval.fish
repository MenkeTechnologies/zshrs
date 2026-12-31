set -l v 42
set -g --path v a b
set -S v
set -ge v
set -S v
set -l u 1 2
set -g --path u a b
echo "$u"
set -g l one two
eval 'echo $l'
begin
    set -lx l ABC
    set -e l
    echo $status "[$l]"
end
echo "[$l]"
