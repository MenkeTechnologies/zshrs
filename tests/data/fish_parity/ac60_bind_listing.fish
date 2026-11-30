bind \cx 'echo hi'; bind \cx
bind ctrl-y 'echo y' 'echo z'; bind ctrl-y
bind alt-x forward-word; bind alt-x; bind \ex
bind -M insert ctrl-q kill-line; bind -M insert ctrl-q
bind -m visual ctrl-v begin-selection; bind ctrl-v
bind --mode default ctrl-w backward-kill-word; bind ctrl-w
bind -e ctrl-y; bind ctrl-y; echo st=$status
bind nonexistent-key-xyz foo; echo st=$status
bind -e nonexist-x; echo st=$status
bind ctrl-nonex; echo st=$status
bind -k up; echo st=$status
bind --user ctrl-x
bind ctrl-x ''; bind ctrl-x
bind \e\[A up-line; bind \e\[A
bind enter execute; bind enter; bind \r
bind ctrl-x 'echo a; echo b'; bind ctrl-x
bind -a | tail -3
bind | tail -2
bind --user | head -3
bind ctrl-x a
bind -M insert ctrl-q kill-line
bind -m visual ctrl-v begin-selection
bind alt-x forward-word
bind --user
echo --
bind -M insert --user
echo --
bind -M insert
