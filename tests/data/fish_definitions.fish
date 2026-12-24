# run as a `-c` string: a function with no file is shown indented by its blocks
function f
if true
echo a
else if false; echo q
else
echo b \
c
end
switch x
case a
echo 1
# note
case b c
echo 2
end

echo "multi
line"
echo (echo in
echo two)
echo p |
cat
true &&
echo z
not begin
echo deep
end
for i in 1
while false
echo w
end
end
function g
echo inner
end
{
echo br
}
set -l x a \
b \
c
# last
end
functions f
function f

echo a
if true

echo b

# c1

else
# c2
end

switch x
# c3

case a

case b
# c4

# c5
end

echo (if true
echo x

end
# c6
)
echo "a(echo b
echo c)d
e" z \
(echo q
)
echo a; \
echo b
if true; \
echo c
end
if test a &&
test b
echo d
end
echo a |
begin
echo z
end | \
cat
for x in a \
b
echo $x
end
echo x # tail

end
functions f
function f;

echo a
	  echo tab

end
functions f
function f; # x
# y
end; functions f
function f

end; functions f; function g; begin; end


end; functions g; function h --description \
x
echo a
end; functions h; function i; echo a & 
echo b; end; functions i; function j; begin
end; end; functions j;function k
echo {a,
b}
not \
true
and echo x
echo a\
b
end; functions k
function f
echo a | begin
echo z
end
switch x
case a
# cc
case b
if a
end
end
if test a
and test b
else if test c || \
test d
echo e
end
while test a \
b
and test c |
cat
echo
end
switch a # z
case b \
c
echo d; case e; echo f
echo g
end
echo a && begin
echo b
end &&
echo c
begin; echo; begin
echo x; end
end
function q --description \
"a b"
echo z
end
time echo a |
cat
{ echo a
echo b; }
echo (
echo a |
cat
)x(echo
)
echo "$(echo a
echo b)"
for i in (echo a
echo b)
echo $i
end
if true # c
# d
end # e
echo end if \
else
end
functions f; type f; functions --no-details f
eval "function f
echo a
end"; functions f; function g; if true
end
end; functions g
function f
echo "$(echo a
if b
echo c
end
)" "x$(echo q
)y
z"
switch (echo a
echo b)
case (echo c
echo d)
echo e
end
end; functions f
