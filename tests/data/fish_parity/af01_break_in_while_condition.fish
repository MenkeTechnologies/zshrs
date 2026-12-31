for i in 1 2 3
    echo o$i
    while false; or break; end
    echo after$i $status
end
echo end $status
for i in 1 2 3
    while test $i = 2; and continue; end
    echo c$i
end
while true; and continue; echo never; break; end
echo A $status
while begin; false; or break; end; end
echo B $status
if false; else; while break; end; echo C $status; end
