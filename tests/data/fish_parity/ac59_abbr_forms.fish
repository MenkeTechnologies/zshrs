abbr -a a1 x; abbr -a a2 y
abbr --rename a1 a2; echo st=$status
abbr --rename a1 a3; echo st=$status; abbr -l
abbr -a bad
abbr -a --position bogus b1 x
abbr -e
echo st=$status
abbr -a -c; echo st=$status
abbr -a --add --erase q r; echo st=$status
abbr -s a2 2>&1; echo st=$status
abbr -a a3 -p command z; abbr -s
abbr -a c1 --set-cursor '%'; abbr -a c2 --set-cursor '%' 'a%b%c'; abbr -s | tail -2
abbr -a e1 'x' 'y z'; abbr -s | tail -1
abbr -a e2 --regex '\w+' foo; abbr -s | tail -1
abbr -a e3 'a\b'; abbr -s | tail -1
abbr -a e4 'a$b'; abbr -s | tail -1
abbr -a e5 '*'; abbr -s | tail -1
abbr -a e6 '~/x'; abbr -s | tail -1
abbr -a e7 'echo "hi"'; abbr -s | tail -1
abbr -a e8 ' lead'; abbr -s | tail -1
abbr -a 'e9' $(printf 'a\tb'); abbr -s | tail -1
abbr -a ea (printf 'ünï'); abbr -s | tail -1
