function one; echo 1; end
functions -c one; echo $status
functions -c one two three; echo $status
functions -c nosuch two; echo $status
functions -c one 'bad/name'; echo $status
functions -c one if; echo $status
functions -c one two; two; echo $status
functions -c one two; echo $status
functions -d text; echo $status
functions -d text nosuch; echo $status
functions -D one two; echo $status
functions -eq one; echo $status
functions -D --no-details one; echo $status
functions --no-details one
functions nosuch one also_nosuch; echo $status
functions one two; echo $status
functions --bad; echo $status
functions --color=x; echo $status
functions -q; echo $status
functions -q nosuch one; echo $status
functions -q type; echo $status
functions -Dv type; echo $status
functions -d 'some words' one; functions -Dv one | tail -n 1
