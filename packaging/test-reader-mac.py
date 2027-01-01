"""Lee la ventana de Petal como VoiceOver, con la accesibilidad de macOS, y comprueba que enseña lo
de dentro y que Petal sigue en marcha al escribir.

Uso: test-reader-mac.py RUTA/Petal.app   (pide python-pptx y pyobjc-framework-ApplicationServices)"""
import pathlib
import subprocess
import sys
import tempfile
import time

from ApplicationServices import (
    AXUIElementCopyAttributeNames, AXUIElementCopyAttributeValue, AXUIElementCreateApplication,
    AXUIElementSetAttributeValue)
from pptx import Presentation

deck = pathlib.Path(tempfile.mkdtemp()) / "lector.pptx"
presentation = Presentation()
presentation.slides.add_slide(presentation.slide_layouts[0]).shapes.title.text = "Prueba"
presentation.save(deck)
subprocess.run(["open", "-a", sys.argv[1], "--env", "GSK_RENDERER=cairo", deck], check=True)
time.sleep(20)
pid = subprocess.run(["pgrep", "-x", "petal"], capture_output=True, text=True).stdout.split()[0]
print("Memoria sin lector, en KB:", subprocess.check_output(["ps", "-o", "rss=", "-p", pid], text=True).strip())
footprint = subprocess.run(["footprint", pid], capture_output=True, text=True).stdout
print("\n".join(line for line in footprint.splitlines() if "ootprint:" in line))
app = AXUIElementCreateApplication(int(pid))
# Como hace VoiceOver al empezar a leer una aplicación.
AXUIElementSetAttributeValue(app, "AXEnhancedUserInterface", True)
AXUIElementSetAttributeValue(app, "AXManualAccessibility", True)


def running():
    return subprocess.run(["kill", "-0", pid], capture_output=True).returncode == 0


def read(when):
    """Lo que hay en las ventanas, sin la barra de menús, que la pone macOS."""
    todo, found = list(AXUIElementCopyAttributeValue(app, "AXWindows", None)[1] or []), []
    while todo and len(found) < 1500:
        element = todo.pop()
        names = AXUIElementCopyAttributeNames(element, None)[1] or []
        values = {name: AXUIElementCopyAttributeValue(element, name, None)[1] for name in names}
        label = values.get("AXTitle") or values.get("AXDescription") or values.get("AXValue") or ""
        found.append((str(values.get("AXRole")), str(label)[:60]))
        todo += list(values.get("AXChildren") or [])
    print(f"{when}: {len(found)} elementos; en marcha: {running()}", flush=True)
    return found


first = read("Al abrir")
print(first[:60])
for key in ("key code 97", "key code 48", "key code 48", "key code 36", 'keystroke "hola"',
            "key code 123 using shift down", 'keystroke "a" using command down', "key code 51",
            "key code 53", "key code 53", "key code 48"):
    subprocess.run(["osascript", "-e", f'tell application "System Events" to {key}'])
    time.sleep(.5)
    read(key)
    if not running():
        sys.exit(f"Se ha cerrado tras {key}")
subprocess.run(["kill", pid])
buttons = sum(role == "AXButton" and bool(label) for role, label in first)
print(len(first), "elementos,", buttons, "botones con nombre")
if len(first) < 30 or buttons < 5:
    sys.exit("Un lector de pantalla no ve lo que hay en la ventana")
