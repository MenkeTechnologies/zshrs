math --base=binary 10; echo $status; math -b 2 10; echo $status; math -b 16 255; math -b 8 8; math --base=hex -s2 1.5; echo $status; math -b hex -1
math -s max 1/3; math -s 20 1/3; echo $status; math -s -1 1/3; math -s abc 1/3; echo $status; math -s 15 1/3; math --scale=0 7/2; math -s0 -b hex 255
echo ~+; echo ~-; echo ~+/x; echo a~-
set a 1 2 3
echo $a[x]; echo "st=$status"
echo $a[1,2]; echo "st=$status"
echo $a[1..2]; echo $a[2..1]; echo $a[-1]
