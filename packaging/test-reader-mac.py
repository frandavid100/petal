"""Lee la ventana de Petal como VoiceOver, con la accesibilidad de macOS, y comprueba que enseña lo
de dentro, el texto de la diapositiva incluido, y que Petal sigue en marcha al usarlo: primero con
unas teclas fijas y después con otras al azar, siempre las mismas para la misma semilla.

Uso: test-reader-mac.py RUTA/Petal.app [TECLAS [SEMILLA]]   (pide python-pptx y pyobjc-framework-ApplicationServices)"""
import faulthandler
import pathlib
import random
import subprocess
import sys
import tempfile
import time

from ApplicationServices import (
    AXUIElementCopyParameterizedAttributeNames, AXUIElementCopyParameterizedAttributeValue,
    AXUIElementCopyAttributeNames, AXUIElementCopyAttributeValue, AXUIElementCreateApplication,
    AXUIElementSetAttributeValue)
from pptx import Presentation

deck = pathlib.Path(tempfile.mkdtemp()) / "lector.pptx"
presentation = Presentation()
presentation.slides.add_slide(presentation.slide_layouts[0]).shapes.title.text = "Prueba"
presentation.save(deck)
REPORTS = pathlib.Path.home() / "Library/Logs/DiagnosticReports"
pid = app = None


def crashes():
    return {str(path) for path in REPORTS.glob("petal*")} if REPORTS.is_dir() else set()


def start():
    global pid, app
    subprocess.run(["open", "-a", sys.argv[1], "--env", "GSK_RENDERER=cairo", deck], check=True)
    time.sleep(20)
    pid = subprocess.run(["pgrep", "-x", "petal"], capture_output=True, text=True).stdout.split()[0]
    app = AXUIElementCreateApplication(int(pid))
    # Como hace VoiceOver al empezar a leer una aplicación.
    AXUIElementSetAttributeValue(app, "AXEnhancedUserInterface", True)
    AXUIElementSetAttributeValue(app, "AXManualAccessibility", True)


def running():
    return subprocess.run(["kill", "-0", pid], capture_output=True).returncode == 0


def read(when):
    """Lo que hay en las ventanas, sin la barra de menús, que la pone macOS."""
    # Si Petal se cuelga, se corta aquí y se dice dónde.
    faulthandler.dump_traceback_later(120, exit=True)
    todo, found, texts = list(AXUIElementCopyAttributeValue(app, "AXWindows", None)[1] or []), [], []
    while todo and len(found) < 1500:
        element = todo.pop()
        names = AXUIElementCopyAttributeNames(element, None)[1] or []
        values = {name: AXUIElementCopyAttributeValue(element, name, None)[1] for name in names}
        label = values.get("AXTitle") or values.get("AXDescription") or values.get("AXValue") or ""
        found.append((str(values.get("AXRole")), str(label)[:60]))
        if values.get("AXRole") in ("AXTextArea", "AXTextField", "AXStaticText"):
            texts.append(str(values.get("AXValue") or ""))
            # Las líneas, que es lo que pide al pasar por un texto.
            asked = AXUIElementCopyParameterizedAttributeNames(element, None)[1] or []
            for name, value in (("AXLineForIndex", 0), ("AXRangeForLine", 0), ("AXRangeForLine", 1)):
                if name in asked:
                    AXUIElementCopyParameterizedAttributeValue(element, name, value, None)
        todo += list(values.get("AXChildren") or [])
    faulthandler.cancel_dump_traceback_later()
    print(f"{when}: {len(found)} elementos; en marcha: {running()}", flush=True)
    return found, texts


def press(key):
    subprocess.run(["osascript", "-e", f'tell application "System Events" to {key}'],
                   capture_output=True)
    time.sleep(.3)


before = crashes()
start()
first, texts = read("Al abrir")
print(first[:60])
print("Textos:", texts)
typed = False
# Letra a letra: de un golpe, macOS da la misma hora a varias y GTK las confunde («hooo»).
for key in ("key code 48", *(f'keystroke "{letter}"' for letter in "hola"), "key code 123 using shift down",
            'keystroke "a" using command down', "key code 51", "key code 53", "key code 53",
            "key code 97", "key code 48", "key code 48", "key code 36", "key code 53",
            'keystroke "f" using command down', "key code 53",
            'keystroke "n" using command down', 'keystroke "w" using command down'):
    press(key)
    _, texts = read(key)
    if key == 'keystroke "a"':
        print("Textos al escribir:", texts)
        typed = any("hola" in text and not text.startswith("Slide") for text in texts)
    if not running():
        sys.exit(f"Se ha cerrado tras {key}: {crashes() - before}")
print("Textos al acabar:", texts)

count = int(sys.argv[2]) if len(sys.argv) > 2 else 150
seed = int(sys.argv[3]) if len(sys.argv) > 3 else 1
dice = random.Random(seed)
KEYS = {
    "Tab": ("key code 48", 6), "Mayús+Tab": ("key code 48 using shift down", 2),
    "Intro": ("key code 36", 3), "Espacio": ("key code 49", 4), "Esc": ("key code 53", 4),
    "Izquierda": ("key code 123", 2), "Derecha": ("key code 124", 3), "Abajo": ("key code 125", 4),
    "Arriba": ("key code 126", 2), "Borrar": ("key code 51", 1), "F6": ("key code 97", 4),
    "F10": ("key code 109", 2), "Mayús+F10": ("key code 109 using shift down", 1),
    "a": ('keystroke "a"', 2), "Cmd+A": ('keystroke "a" using command down', 1),
    "Cmd+B": ('keystroke "b" using command down', 1), "Cmd+F": ('keystroke "f" using command down', 2),
    "Cmd+Z": ('keystroke "z" using command down', 1),
    "Cmd+N y Cmd+W": ('keystroke "n" using command down', 1),
}
starts, last = 1, []
for turn in range(count):
    if turn % 15 == 0:
        subprocess.run(["open", "-a", sys.argv[1]])
        time.sleep(1)
    name = dice.choices(list(KEYS), [weight for _, weight in KEYS.values()])[0]
    press(KEYS[name][0])
    if name.endswith("Cmd+W"):
        read("Pestaña nueva")
        press('keystroke "w" using command down')
    last.append(name)
    read(f"{turn + 1}. {name}")
    if not running():
        time.sleep(5)
        if crashes() - before:
            for path in crashes() - before:
                print(pathlib.Path(path).read_text(errors="replace")[:6000])
            sys.exit(f"Se ha cerrado sola tras {last[-15:]} (semilla {seed})")
        # Se ha cerrado la ventana con alguna de las teclas: no es un fallo.
        print("Petal se ha cerrado como si se lo pidieran; se vuelve a abrir", flush=True)
        starts += 1
        start()
print(f"{count} teclas al azar, semilla {seed}; abierta {starts} veces")
subprocess.run(["kill", pid])
# Sin AccessKit solo salen la ventana y su marco.
named = [label for _, label in first if label]
if len(named) < 15 or not any(label.endswith("1. Prueba") for label in named):
    sys.exit(f"Un lector de pantalla no ve lo que hay en la ventana: {named}")
if not typed:
    sys.exit("Un lector de pantalla no lee el texto de la diapositiva")
print(f"Bien: {len(first)} elementos, {len(named)} con nombre")
