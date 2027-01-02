"""Lee la ventana de Petal como el Narrador y NVDA, con UI Automation, y comprueba que enseña lo de
dentro, el texto de la diapositiva incluido, y que Petal sigue en marcha al usarlo: primero con unas
teclas fijas y después con otras al azar, siempre las mismas para la misma semilla.

Uso: test-reader.py RUTA/petal.exe [TECLAS [SEMILLA]]   (pide python-pptx y comtypes)

Con COM, que es lo que usan esos lectores: la versión de .NET se cierra ella sola al pedir un texto."""
import ctypes
import faulthandler
import os
import pathlib
import random
import subprocess
import sys
import tempfile
import time

import comtypes
import comtypes.client
from pptx import Presentation

comtypes.client.GetModule("UIAutomationCore.dll")
from comtypes.gen import UIAutomationClient as UIA  # noqa: E402  Lo crea la línea anterior.

KEYS = {"F6": 0x75, "TAB": 9, "ENTER": 13, "LEFT": 0x25, "BACKSPACE": 8, "ESC": 27, "SPACE": 32,
        "RIGHT": 0x27, "UP": 0x26, "DOWN": 0x28, "F10": 0x79}
ARROWS = {"LEFT", "RIGHT", "UP", "DOWN"}
HELD = {"ctrl": 0x11, "shift": 0x10}
user32 = ctypes.windll.user32
automation = comtypes.client.CreateObject(UIA.CUIAutomation, interface=UIA.IUIAutomation)

deck = pathlib.Path(tempfile.mkdtemp()) / "lector.pptx"
presentation = Presentation()
presentation.slides.add_slide(presentation.slide_layouts[0]).shapes.title.text = "Prueba"
presentation.save(deck)
app = None


def start():
    global app
    app = subprocess.Popen([sys.argv[1], str(deck)])
    time.sleep(15)


start()
narrator = pathlib.Path(os.environ["SystemRoot"], "System32", "Narrator.exe")
subprocess.run(["cmd", "/c", "start", "", str(narrator)], check=False)
time.sleep(8)


def windows():
    own = automation.CreatePropertyCondition(UIA.UIA_ProcessIdPropertyId, app.pid)
    found = automation.GetRootElement().FindAll(UIA.TreeScope_Children, own)
    return [found.GetElement(i) for i in range(found.Length)]


def read(when):
    """Los elementos con su nombre. De los textos, lo que pregunta un lector."""
    # Si Petal se cuelga, se corta aquí y se dice dónde.
    faulthandler.dump_traceback_later(120, exit=True)
    names, texts = [], []
    for window in windows():
        found = window.FindAll(UIA.TreeScope_Subtree, automation.CreateTrueCondition())
        for element in (found.GetElement(i) for i in range(found.Length)):
            try:
                names.append((element.CurrentControlType, element.CurrentName or ""))
                pattern = element.GetCurrentPattern(UIA.UIA_TextPatternId)
                if pattern:
                    text = pattern.QueryInterface(UIA.IUIAutomationTextPattern)
                    texts.append(text.DocumentRange.GetText(200))
                    # El primer párrafo y el siguiente, que es como se va por un texto.
                    place = text.DocumentRange.Clone()
                    place.ExpandToEnclosingUnit(UIA.TextUnit_Paragraph)
                    place.GetText(200)
                    place.Move(UIA.TextUnit_Paragraph, 1)
                    place.GetText(200)
                    chosen = text.GetSelection()
                    for i in range(chosen.Length):
                        chosen.GetElement(i).GetText(-1)
            except (comtypes.COMError, ValueError):
                pass  # Ya no está, o no lo ofrece.
    faulthandler.cancel_dump_traceback_later()
    print(f"{when}: {len(names)} elementos; en marcha: {app.poll() is None}", flush=True)
    return names, texts


def front():
    for window in windows():
        user32.SetForegroundWindow(window.CurrentNativeWindowHandle)


def press(keys):
    *held, key = keys.split("+")
    code = KEYS.get(key) or ord(key.upper())
    for name in held:
        user32.keybd_event(HELD[name], 0, 0, 0)
    for up in (0, 2):
        user32.keybd_event(code, 0, up | (1 if key in ARROWS else 0), 0)
    for name in held:
        user32.keybd_event(HELD[name], 0, 2, 0)
    time.sleep(.4)


count = int(sys.argv[2]) if len(sys.argv) > 2 else 150
seed = int(sys.argv[3]) if len(sys.argv) > 3 else 1
# Cada tecla y cuántas veces más sale que las otras.
RANDOM = {"TAB": 6, "shift+TAB": 2, "ENTER": 3, "SPACE": 4, "ESC": 4, "LEFT": 2, "RIGHT": 3, "DOWN": 4,
          "UP": 2, "BACKSPACE": 1, "F6": 4, "F10": 2, "shift+F10": 1, "a": 2, "ctrl+a": 1, "ctrl+b": 1,
          "ctrl+f": 2, "ctrl+z": 1, "ctrl+n": 1}
try:
    first, texts = read("Al abrir")
    print([name for name in first if name[1]])
    print("Textos:", texts)
    front()
    typed = False
    for keys in ("TAB", *"hola", "shift+LEFT", "ctrl+a", "BACKSPACE", "ESC", "ESC", "F6", "TAB", "TAB",
                 "ENTER", "ESC", "ctrl+f", "ESC", "ctrl+n", "ctrl+w"):
        press(keys)
        _, texts = read(f"Tras {keys}")
        typed |= any(text.strip() == "hola" for text in texts)
        if app.poll() is not None:
            sys.exit(f"Se ha cerrado tras {keys}: {app.returncode}")
    print("Textos al acabar:", texts)
    dice, starts, last = random.Random(seed), 1, []
    for turn in range(count):
        if turn % 15 == 0:
            front()
        keys = dice.choices(list(RANDOM), list(RANDOM.values()))[0]
        press(keys)
        if keys == "ctrl+n":
            read("Pestaña nueva")
            press("ctrl+w")
        last.append(keys)
        read(f"{turn + 1}. {keys}")
        if app.poll():
            sys.exit(f"Se ha cerrado sola ({app.returncode:#x}) tras {last[-15:]} (semilla {seed})")
        if app.poll() == 0:
            # Se ha cerrado la ventana con alguna de las teclas: no es un fallo.
            print("Petal se ha cerrado como si se lo pidieran; se vuelve a abrir", flush=True)
            starts += 1
            start()
            front()
    print(f"{count} teclas al azar, semilla {seed}; abierta {starts} veces")
finally:
    subprocess.run(["taskkill", "/f", "/im", "Narrator.exe"], capture_output=True)
    app.kill()
# Sin AccessKit solo salen la ventana y su marco.
named = [name for _, name in first if name]
if len(named) < 15 or not any(name.endswith("1. Prueba") for name in named):
    sys.exit(f"Un lector de pantalla no ve lo que hay en la ventana: {named}")
if not typed:
    sys.exit("Un lector de pantalla no lee el texto de la diapositiva")
print(f"Bien: {len(first)} elementos, {len(named)} con nombre")
