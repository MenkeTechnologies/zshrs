# a program that is there and cannot start: fish's status for each reason
function program
    printf $argv[2] >$argv[1]
    chmod +x $argv[1]
end
program badsb '#!/no/such\n'
program crsb '#!/no/such\r\n'
program binary '\1\2\0\0junk'
program empty ''
program bare '#!\necho from sh\n'
program plain 'echo plain $1\n'
program script.fish 'echo hi\n'
program relsb '#!./rel\n'
for f in badsb crsb binary empty bare plain script.fish relsb
    ./$f arg
    echo $f $status
end
echo (./badsb) $status
not ./badsb
echo $status

# a function is looked up again when the path to it changes
mkdir one two
echo 'function where_from; echo one; end' >one/where_from.fish
echo 'function where_from; echo two; end' >two/where_from.fish
echo 'function only_one; echo only; end' >one/only_one.fish
set fish_function_path $PWD/one
where_from
only_one
set fish_function_path $PWD/two
where_from
only_one
functions -D where_from | path basename
