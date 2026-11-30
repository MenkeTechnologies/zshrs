abbr -a n1 -p anywhere --set-cursor 'x%y'
abbr -a n2 --set-cursor=@ 'a@b'
abbr -a n3 --regex '^x\d$' --function myfn
abbr -a n4 -c git -c hg 'foo bar'
abbr -a n5 --position command --function fn2
abbr -a n6 -f fn3 -p anywhere
abbr -a 'n 7' 'a b' 'c'
abbr -a n8 "it's"
abbr -a --regex 'a.*b' n9 x
abbr -s
echo ---
abbr -l
abbr --rename n1 m1; abbr -l | head -2
abbr -a n1 b; abbr -a n1 c; abbr -s | grep n1
abbr -e n99; echo st=$status
abbr -q n2 nonex; echo st=$status
abbr -q; echo st=$status
abbr -a; echo st=$status
abbr -a onlyname; echo st=$status
abbr -a bad/name x; echo st=$status
abbr -a -- -d y 2>&1; echo st=$status
emit; echo st=$status
