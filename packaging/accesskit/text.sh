#!/bin/bash
# El texto que lee VoiceOver en una app: text.sh APP.app "CÓDIGOS DE TECLA PREVIOS"
exe=$(ls "$1"/Contents/MacOS/* | head -1)
"$exe" > /tmp/app.log 2>&1 & pid=$!
sleep 25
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
    repeat with k in (rest of argv)
      key code (k as integer)
      delay 0.8
      set out to out & my show(p, "tecla " & k)
    end repeat
    keystroke "Hello world"
    delay 0.8
    key code 36
    delay 0.8
    keystroke "Second line"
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
perl -e 'alarm 120; exec @ARGV' osascript /tmp/text.scpt $pid $2
kill -0 $pid && echo "SIGUE ABIERTA" || { echo "SE HA CERRADO"; tail -5 /tmp/app.log; }
kill -9 $pid
