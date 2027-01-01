import subprocess, sys, time
from ApplicationServices import *
exe, deck = sys.argv[1:]
subprocess.run(["open", "-a", exe, "--env", "GSK_RENDERER=cairo", deck], check=True); time.sleep(20)
pid = int(subprocess.run(["pgrep", "-x", "petal"], capture_output=True, text=True).stdout.split()[0])
print("permiso:", AXIsProcessTrusted())
app = AXUIElementCreateApplication(pid)
AXUIElementSetAttributeValue(app, "AXEnhancedUserInterface", True); AXUIElementSetAttributeValue(app, "AXManualAccessibility", True)
def alive(): return subprocess.run(["kill", "-0", str(pid)], capture_output=True).returncode == 0
def read(when):
    todo, n, texts = [app], 0, []
    while todo and n < 1500:
        e = todo.pop(); n += 1
        err, names = AXUIElementCopyAttributeNames(e, None)
        got = {a: AXUIElementCopyAttributeValue(e, a, None)[1] for a in (names or [])}
        err, names = AXUIElementCopyParameterizedAttributeNames(e, None)
        for a in names or []:
            for v in (0, 3, 500, AXValueCreate(kAXValueCFRangeType, (0, 3)), AXValueCreate(kAXValueCFRangeType, (0, 500))):
                AXUIElementCopyParameterizedAttributeValue(e, a, v, None)
        if got.get("AXRole") in ("AXTextArea", "AXTextField", "AXStaticText", "AXGroup", "AXImage"): texts.append((str(got["AXRole"]), str(got.get("AXTitle") or got.get("AXDescription") or got.get("AXValue"))[:60]))
        todo += list(got.get("AXChildren") or [])
    print(when, n, "elementos; sigue:", alive(), texts[:25] if when == "al abrir" else "", flush=True)
def key(what): subprocess.run(["osascript", "-e", f'tell application "System Events" to {what}']); time.sleep(.5)
read("al abrir")
for turn in (1, 2):
    for k in ("key code 97", "key code 48", "key code 48", "key code 36", 'keystroke "hola"', "key code 123 using shift down", 'keystroke "a" using command down', "key code 51", "key code 53", "key code 53", "key code 48"):
        key(k)
        if not alive(): sys.exit("CERRADA tras " + k)
        read(k)
    
subprocess.run(["screencapture", "-x", "mac.png"]); subprocess.run(["sips", "-Z", "1100", "mac.png"], capture_output=True)
import base64
d = base64.b64encode(open("mac.png", "rb").read()).decode()
for i in range(0, len(d), 4000): print("CAPTURA mac", d[i:i+4000])
print("SIGUE EN MARCHA" if alive() else "CERRADA"); sys.exit(not alive())
