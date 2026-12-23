# The README's recording: nothing but a pane five rows high, through the one story of the demo
# build. A calm Mac starts a build, pressure climbs to critical while it swaps, and it calms down
# again. The story is 120 readings, 30 s at this interval, and starts over, so the GIF loops
# almost without a seam. Every Wait checks the screen: a recording that no longer matches lowtide
# fails (docs/demo/render.sh).
Require lowtide
Source settings.tape

Hide
Type "lowtide --interval 0.25 --apps 5"
Enter
Wait+Screen /DEMO/
Wait+Screen /normal/
Show

Wait+Screen /warning/
Wait+Screen /critical/
Wait+Screen /normal/
Sleep 3s
