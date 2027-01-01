"""Lee la ventana de Petal como el Narrador y NVDA, con UI Automation, y comprueba que enseña lo de
dentro y que Petal sigue en marcha al escribir.

Uso: test-reader.py RUTA/petal.exe   (pide python-pptx y comtypes)

Con COM, que es lo que usan esos lectores: la versión de .NET se cierra ella sola al pedir un texto."""
import ctypes
import os
import pathlib
import subprocess
import sys
import tempfile
import time

import comtypes
import comtypes.client
from pptx import Presentation

comtypes.client.GetModule("UIAutomationCore.dll")
from comtypes.gen import UIAutomationClient as UIA  # noqa: E402  Lo crea la línea anterior.

KEYS = {"F6": 0x75, "TAB": 9, "ENTER": 13, "LEFT": 0x25, "BACKSPACE": 8, "ESC": 27}
HELD = {"ctrl": 0x11, "shift": 0x10}
user32 = ctypes.windll.user32
automation = comtypes.client.CreateObject(UIA.CUIAutomation, interface=UIA.IUIAutomation)

deck = pathlib.Path(tempfile.mkdtemp()) / "lector.pptx"
presentation = Presentation()
presentation.slides.add_slide(presentation.slide_layouts[0]).shapes.title.text = "Prueba"
presentation.save(deck)
app = subprocess.Popen([sys.argv[1], str(deck)])
time.sleep(15)
narrator = pathlib.Path(os.environ["SystemRoot"], "System32", "Narrator.exe")
subprocess.run(["cmd", "/c", "start", "", str(narrator)], check=False)
time.sleep(8)


def windows():
    own = automation.CreatePropertyCondition(UIA.UIA_ProcessIdPropertyId, app.pid)
    found = automation.GetRootElement().FindAll(UIA.TreeScope_Children, own)
    return [found.GetElement(i) for i in range(found.Length)]


def read(when):
    """Los elementos con su nombre. De los textos, lo que pregunta un lector."""
    names = []
    for window in windows():
        found = window.FindAll(UIA.TreeScope_Subtree, automation.CreateTrueCondition())
        for element in (found.GetElement(i) for i in range(found.Length)):
            try:
                names.append((element.CurrentControlType, element.CurrentName or ""))
                pattern = element.GetCurrentPattern(UIA.UIA_TextPatternId)
                if pattern:
                    text = pattern.QueryInterface(UIA.IUIAutomationTextPattern)
                    text.DocumentRange.GetText(200)
                    chosen = text.GetSelection()
                    for i in range(chosen.Length):
                        chosen.GetElement(i).GetText(-1)
            except (comtypes.COMError, ValueError):
                pass  # Ya no está, o no lo ofrece.
    print(f"{when}: {len(names)} elementos; en marcha: {app.poll() is None}", flush=True)
    return names


def press(keys):
    *held, key = keys.split("+")
    code = KEYS.get(key) or ord(key.upper())
    for name in held:
        user32.keybd_event(HELD[name], 0, 0, 0)
    for up in (0, 2):
        user32.keybd_event(code, 0, up | (1 if key == "LEFT" else 0), 0)
    for name in held:
        user32.keybd_event(HELD[name], 0, 2, 0)
    time.sleep(.4)


try:
    first = read("Al abrir")
    print([name for name in first if name[1]])
    for window in windows():
        user32.SetForegroundWindow(window.CurrentNativeWindowHandle)
    for keys in ("F6", "TAB", "TAB", "ENTER", *"hola", "shift+LEFT", "ctrl+a", "BACKSPACE", "ESC", "ESC", "TAB"):
        press(keys)
        read(f"Tras {keys}")
        if app.poll() is not None:
            sys.exit(f"Se ha cerrado tras {keys}: {app.returncode}")
finally:
    subprocess.run(["taskkill", "/f", "/im", "Narrator.exe"], capture_output=True)
    app.kill()
# Sin AccessKit solo salen la ventana y su marco.
named = [name for _, name in first if name]
if len(named) < 15 or not any(name.endswith("1. Prueba") for name in named):
    sys.exit(f"Un lector de pantalla no ve lo que hay en la ventana: {named}")
print(f"Bien: {len(first)} elementos, {len(named)} con nombre")
