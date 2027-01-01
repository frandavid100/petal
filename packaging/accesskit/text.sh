#!/bin/bash
# El texto que lee VoiceOver en una app: text.sh APP.app "CÓDIGOS DE TECLA PREVIOS"
exe=$(ls "$1"/Contents/MacOS/* | head -1)
LANG=en_US.UTF-8 "$exe" ${3:+"$3"} > /tmp/app.log 2>&1 & pid=$!
sleep 30
t() { ps -o cputime= -p $pid | awk -F'[:.]' '{print ($1*60+$2)*1000+$3*10}'; }
measure() {
  local a b c
  a=$(t); osascript -e 'tell application "System Events" to repeat 15 times' -e 'keystroke "x"' -e 'delay 0.5' -e 'end repeat'; b=$(t)
  osascript -e 'tell application "System Events" to repeat 15 times' -e 'key code 123' -e 'delay 0.5' -e 'end repeat'; c=$(t)
  echo "TIEMPO $1: por letra $(( (b-a)/15 )) ms, por flecha $(( (c-b)/15 )) ms"
}
osascript -e "tell application \"System Events\" to set frontmost of (first process whose unix id is $pid) to true" -e 'delay 2' -e 'tell application "System Events" to key code 53'
sleep 2
for k in $2; do osascript -e "tell application \"System Events\" to key code $k"; sleep 1; done
measure "sin lector"
cat > /tmp/text.scpt <<'S'
on show(p, k)
  tell application "System Events"
    set out to "  " & k & " -> "
    try
      set f to value of attribute "AXFocusedUIElement" of p
      set out to out & (role of f) & " «" & (description of f) & "»"
      repeat with a in {"AXValue", "AXSelectedText", "AXSelectedTextRange", "AXInsertionPointLineNumber", "AXNumberOfCharacters"}
        try
          set v to value of attribute a of f
          if class of v is list then set v to ((item 1 of v) as text) & "," & ((item 2 of v) as text)
          set out to out & " " & a & "=«" & (v as text) & "»"
        end try
      end repeat
    on error m
      set out to out & "error " & m
    end try
    return out & linefeed
  end tell
end show
on run argv
  set out to ""
  tell application "System Events"
    set p to first process whose unix id is (item 1 of argv as integer)
    set frontmost of p to true
    delay 1
    try
      set x to entire contents of window 1 of p
    end try
    delay 3
    set out to out & my show(p, "al abrir")
    repeat with k in (rest of argv)
      key code (k as integer)
      delay 0.8
      set out to out & my show(p, "tecla " & k)
    end repeat
    repeat with c in characters of "Hello world"
      keystroke c
      delay 0.15
    end repeat
    delay 0.8
    key code 36
    delay 0.8
    repeat with c in characters of "Second line"
      keystroke c
      delay 0.15
    end repeat
    delay 1.2
    set out to out & my show(p, "escribir")
    repeat with k in {126, 123, 124, 125}
      key code k
      delay 0.8
      set out to out & my show(p, "tecla " & k)
    end repeat
    key code 123 using shift down
    delay 0.8
    set out to out & my show(p, "mayús+izquierda")
  end tell
  return out
end run
S
perl -e 'alarm 240; exec @ARGV' osascript /tmp/text.scpt $pid
measure "con lector"
kill -0 $pid && echo "SIGUE ABIERTA" || { echo "SE HA CERRADO"; tail -5 /tmp/app.log; }
kill -9 $pid
