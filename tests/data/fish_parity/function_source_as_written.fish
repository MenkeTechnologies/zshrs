# `functions NAME` shows the text between the header's end and `end` untouched.
if true
    function ab
      echo x
    end
end
function one; echo a
end
function two; echo a; end
function empty
end
function noted # a comment; with a semicolon
    # first line
    echo b
end
function opts -a x y --description 'some words'; echo $x; end
functions ab one two empty noted opts
type ab
