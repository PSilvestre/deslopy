# docs/terminal.gif: `make demo` renders it with VHS (github.com/charmbracelet/vhs). The commands run
# in a sandbox with demo data only (sandbox.sh): a copy of the demo project, docs/demo/project.

Output docs/terminal.gif

Set Shell bash
Set FontFamily "DejaVu Sans Mono"
Set FontSize 13
Set LetterSpacing 0
Set Width 1160
Set Height 930
Set Padding 18
Set Theme "Catppuccin Frappe"
Set WindowBar Colorful
Set Framerate 12
Set TypingSpeed 40ms

Hide
Type "exec env -i TERM=$TERM DESLOPY_DEMO_BIN=target/release/deslopy bash --rcfile docs/demo/sandbox.sh"
Enter
Wait+Screen@15s /orders/
Show

Sleep 600ms
Type "deslopy"
Sleep 400ms Enter Sleep 12s
