# The still of a pane three rows high, as under other work in tmux, with the Mac short of memory.
Require lowtide
Source settings.tape
Set Rows 3

Hide
Type "lowtide --interval 0.25"
Enter
Wait+Screen /DEMO/
Show

Wait+Screen /critical/
Sleep 2s
Screenshot small.png
Sleep 500ms
