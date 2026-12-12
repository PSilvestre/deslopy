# VHS captures the shop demo in a sandbox. The Makefile sets the frame delays.
Set Shell bash
Set FontFamily "DejaVu Sans Mono"
Set FontSize 26
Set LetterSpacing 0
Set Width 2464
Set Height 1920
Set Padding 36
Set Theme "Catppuccin Frappe"
Set WindowBar Colorful
Set WindowBarSize 76
Set Framerate 12
Set TypingSpeed 40ms

Hide
Type "exec env -i TERM=$TERM DESLOPY_DEMO_BIN=target/release/deslopy bash --rcfile docs/demo/sandbox.sh"
Enter
Wait+Screen@15s /orders/
Show
Sleep 150ms
Screenshot target/vhs/0.png
Type "d" Screenshot target/vhs/1.png
Type "e" Screenshot target/vhs/2.png
Type "s" Screenshot target/vhs/3.png
Type "l" Screenshot target/vhs/4.png
Type "o" Screenshot target/vhs/5.png
Type "p" Screenshot target/vhs/6.png
Type "y" Screenshot target/vhs/7.png
Enter
Wait+Screen@15s /deslopy:/
Screenshot target/vhs/8.png
