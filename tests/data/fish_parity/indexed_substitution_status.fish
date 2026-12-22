# An index on a substitution keeps the substitution's status, and a substitution is no block.
set -l a (false)[1]; echo $status (count $a)
set -l b (printf 'x\ny\n'; false)[2]; echo $status $b
set -l c (true)[1]; echo $status
function pick; set -l p (path filter -f /no/such/file)[1]; or return 2; echo unreached; end
pick; echo $status
echo (status is-block; echo $status)
begin; echo (status is-block; echo $status); end
