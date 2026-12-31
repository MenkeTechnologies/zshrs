string escape --style=var -- '  a' é a_b _ __ '' '-x' 'a  b' ' ' 'a b' 'é é' 'ab_' '1a' ' 1' 'x é'
string escape --style=regex -- -n a-b 'a$b' '.*+?()[]{}|\^/#&~ ' '"' é 'a
b'
string escape --style=var -- (string escape --style=var 'a é_b') | string unescape --style=var | string unescape --style=var
