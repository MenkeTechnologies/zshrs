echo \xe2\x9c\x93 | od -c
set x \xe2\x9c\x93; echo $x | od -c; echo (string length $x)
echo a\xc3\xa9b | od -c
printf '\xe2\x9c\x93\n' | od -c
echo "\xe2\x9c\x93" | od -c
echo \x41\x42 \x7e
