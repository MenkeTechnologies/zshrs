abbr -a zz 1; abbr -a aa 2; abbr -a mm 3
abbr -l; abbr -s; echo ---
abbr -a -p anywhere pa 'x'; abbr -a -p command pc x; abbr -a -c git gg x; abbr -a --regex 'a|b' rr x
abbr -s
abbr -l
abbr -e zz; abbr -e aa mm; abbr -l
abbr -a cc "a  b"; abbr -s | grep cc
abbr -a dd 'a
b'; abbr -s | grep -A1 dd
abbr -a ee ''; echo st=$status; abbr -s | grep ee
abbr -q aa; echo st=$status; abbr -q pa; echo st=$status
abbr -e nonex; echo st=$status
abbr --erase pa pc nonex2; echo st=$status
abbr --rename nonex x; echo st=$status
abbr --rename pa; echo st=$status
abbr --rename gg rr; echo st=$status
abbr -a --function f1 ff1; abbr -a --function f1 ff1 extra; echo st=$status
abbr -a --position bogus b1 x; echo st=$status
abbr -a -s x y 2>&1 | head -2; echo st=$status
abbr -a --set-cursor=ab c1 'x'; echo st=$status
abbr -a --set-cursor c2 'noplaceholder'; echo st=$status; abbr -s | grep c2
