#!/bin/bash
# Lo que ve VoiceOver en una app: look.sh APP.app [ARCHIVO]
exe=$(ls "$1"/Contents/MacOS/* | head -1)
"$exe" ${2:+"$2"} > /tmp/app.log 2>&1 &
pid=$!
sleep 30
cat > /tmp/look.scpt <<'S'
on run argv
  set out to ""
  tell application "System Events"
    set p to first process whose unix id is (item 1 of argv as integer)
    set frontmost of p to true
    delay 1
    set w to window 1 of p
    try
      set x to entire contents of w
    end try
    delay 3
    set x to entire contents of w
    set out to "ELEMENTOS: " & (count of x) & linefeed
    set n to 0
    repeat with e in x
      set n to n + 1
      if n > 60 then exit repeat
      try
        set out to out & "  " & (role of e) & " «" & (description of e) & "» «" & (title of e) & "»" & linefeed
      end try
    end repeat
    repeat with k in {97, 48, 48, 97, 125, 124}
      key code k
      delay 0.7
      try
        set f to value of attribute "AXFocusedUIElement" of p
        set out to out & "  tecla " & k & " -> " & (role of f) & " «" & (description of f) & "» «" & (title of f) & "»" & linefeed
      end try
    end repeat
  end tell
  return out
end run
S
perl -e 'alarm 180; exec @ARGV' osascript /tmp/look.scpt $pid
echo "MEMORIA: $(($(ps -o rss= -p $pid) / 1024)) MB"
kill -0 $pid && echo "SIGUE ABIERTA" || echo "SE HA CERRADO"
tail -5 /tmp/app.log
kill -9 $pid
