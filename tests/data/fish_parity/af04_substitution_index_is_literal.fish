echo pre; echo (seq 5)[$i]; echo post
echo pre
echo (seq 5)[(echo 2)]
echo post
echo pre
set i 2; echo "$(seq 5)[$i]" x
echo post $status
echo pre
if false; echo (seq 5)[$i]; end
echo post
set x (seq 5)[$i]
echo $status post
echo (seq 5)[1$i]
echo a
echo pre; true; and echo (touch /dev/null; echo ran >&2; seq 5)["2"] [(seq 5)[2 $i]]
 echo post
