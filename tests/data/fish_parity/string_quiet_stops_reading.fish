# A quiet string command that has its answer stops reading: these hang if it reads
# to the end of the input. What it did not need is not handed to a later command.
yes | string match -q y
echo $status
yes | string length -q
echo $status
yes | string replace -q y n
echo $status
yes ' y' | string trim -q
echo $status
printf 'a\nb\nc\n' | begin
    string match -q a
    string upper
end
printf 'a\nb' | string upper
echo
# the colours are listed with their other names
set_color --print-colors
