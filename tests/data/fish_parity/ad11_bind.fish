# bindings of the user and presets are kept apart, and keys have one name
bind | wc -l; bind --preset | wc -l; bind --user | wc -l; bind -M insert | wc -l
bind ctrl-g foo; bind ctrl-g; bind --preset ctrl-g bar; bind ctrl-g; bind --preset ctrl-g; bind --user ctrl-g
bind -e ctrl-g; bind ctrl-g; bind -e --preset ctrl-g; bind ctrl-g; echo $status
bind -M insert x y; bind -M insert; bind -L; bind -L --preset; bind -e -a; bind | wc -l; bind --preset -e -a; bind; echo $status
bind --preset a b c; bind --preset; bind
for k in jj nope a,b ctrl-a,x "" up,down ctrl-xx é ctrl-é f1 f13 F1 f12 f0 ctrl-F1 alt-ctrl-x ctrl-alt-x "\ex" \cx,y \ejk ab,c ctrl- ctrl-a-b , "a," ,a -a - x-y comma minus ctrl-comma ctrl-minus ctrl-shift-A shift-a shift-A A space ctrl-space del delete PageUp pageup é,x \e \e\e \e\[A \eOA \e\[1\;5C \e\[\; \cA \c@ \b \r \n \t \ca\cb ctrl-I ctrl-i ctrl-m ctrl-\[ ctrl-j ctrl-h super-a meta-a a-b alt-- alt-, alt-- "a b" " " "  " ctrl-c,ctrl-d ctrl-c\cd xyz, \# a\# ctrl-shift-up shift-up alt-enter return esc tab,tab ctrl- shift-é alt-É ctrl-A "\\" % _ \~ a_b 1 12 ctrl-1 ctrl-ctrl-a hyper-a up\cx ctrl-up,x menu minus,minus printscreen home end insert backspace \e, \x1c \x1f \0
    bind -- $k q
    and begin; bind -- $k; bind -e -- $k; end
    or echo "FAIL $status"
end 2>&1
for keys in fish_default_key_bindings fish_vi_key_bindings
    $keys
    bind -L
    # (the name fish gives a space inside an escape sequence is its own code for the key)
    bind | string match -v '*ep fish_clipboard_paste'
end
