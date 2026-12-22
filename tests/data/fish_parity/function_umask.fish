# umask: octal and symbolic modes, $umask, -S and -p.
umask 027; umask; echo $umask; umask -S; umask -p
for mode in 1234 228 0282 u u+z '+' '=' '' 'u+r,,g=w' 7
    umask 022; umask $mode; echo "$mode => $status $(umask)"
end
for step in '0777 a-r' '0777 u+x' '777 g+rwx,o+x' '0 u-w,o-x' '0 ug-rx' '777 u+r,g+w,o=rw' '777 =r,g+w,o+x,o-r' '0 rx' '22 u=rwx,g=,o=rwx' '22 ug=rw'
    set -l words (string split ' ' -- $step)
    umask $words[1]; umask $words[2]; umask; umask -S
end
umask 1 2; echo $status
umask 077; touch made; test -g made; ls -l made | string sub -l 10
sh -c umask
rm made
