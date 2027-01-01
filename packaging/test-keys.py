#!/usr/bin/env python3
"""Usa Petal solo con el teclado, con las teclas de cada sistema, y mira el archivo guardado.

Uso: test-keys.py EJECUTABLE (con python-pptx; en Linux, además, xdotool y un gestor de ventanas)
"""
import base64
import os
import pathlib
import subprocess
import sys
import tempfile
import time

from pptx import Presentation

MAC, WINDOWS = sys.platform == "darwin", os.name == "nt"
# Las teclas se escriben como en Linux: en Mac, `ctrl` es Cmd salvo donde se diga `control`.
WORD = "option" if MAC else "ctrl"


def script(text):
    done = subprocess.run(["osascript", "-e", f'tell application "System Events" to {text}'], capture_output=True, text=True)
    if done.returncode:
        sys.exit(f"osascript: {done.stderr}")
    return done.stdout.strip()


def press(key, *held):
    if MAC:
        names = {"ctrl": "command", "control": "control", "shift": "shift", "option": "option"}
        codes = {"Tab": 48, "Escape": 53, "Left": 123, "Right": 124, "F2": 120, "2": 19}
        using = " using {" + ", ".join(f"{names[h]} down" for h in held) + "}" if held else ""
        script((f"key code {codes[key]}" if key in codes else f'keystroke "{key}"') + using)
    elif WINDOWS:
        import ctypes

        user = ctypes.windll.user32
        codes = {"Tab": 9, "Escape": 27, "Left": 37, "Right": 39, "F2": 113, "ctrl": 17, "control": 17, "shift": 16, " ": 32}
        code = [codes.get(k) or user.VkKeyScanW(ord(k)) & 0xFF for k in (*held, key)]
        far = {37, 39}
        for k in code:
            user.keybd_event(k, user.MapVirtualKeyW(k, 0), 1 if k in far else 0, 0)
        for k in reversed(code):
            user.keybd_event(k, user.MapVirtualKeyW(k, 0), 3 if k in far else 2, 0)
    else:
        name = {"control": "ctrl", " ": "space"}
        subprocess.run(["xdotool", "key", "+".join(name.get(k, k) for k in (*held, key))], check=True)
    time.sleep(0.5)


def capture(name):
    """La pantalla, en el registro: los artefactos no se pueden bajar desde los hilos."""
    if os.environ.get("VER_CAPTURA"):
        shot = deck.with_name(f"{name}.png")
        subprocess.run(["screencapture", "-x", str(shot)])
        subprocess.run(["sips", "-Z", "1200", str(shot)], capture_output=True)
        data = base64.b64encode(shot.read_bytes()).decode()
        for i in range(0, len(data), 4000):
            print(f"CAPTURA {name} {data[i:i + 4000]}")


def leave():
    """Lo que hacen el Dock y el cierre de sesión en Mac: pedir a la app que salga."""
    ask = f'ObjC.import("AppKit"); $.NSRunningApplication.runningApplicationWithProcessIdentifier({app.pid}).terminate'
    print("pedir que salga:", subprocess.run(["osascript", "-l", "JavaScript", "-e", ask], capture_output=True, text=True).stdout.strip())
    time.sleep(3)


def write(text):
    for letter in text:
        press(letter)


def texts(path):
    slides = Presentation(path).slides
    return [[s.text_frame.text for s in slide.shapes if s.has_text_frame] for slide in slides]


deck = pathlib.Path(tempfile.mkdtemp(prefix="teclas ")) / "a.pptx"
show = Presentation()
show.slides.add_slide(show.slide_layouts[5]).shapes.title.text = "uno dos tres"
show.save(deck)
env = os.environ | {"LANGUAGE": "es", "GSK_RENDERER": "cairo"}
app = subprocess.Popen([sys.argv[1], str(deck)], env=env)
time.sleep(12)
if MAC:
    script(f"set frontmost of (first process whose unix id is {app.pid}) to true")
elif WINDOWS:
    subprocess.run(["powershell", "-c", f"(New-Object -ComObject WScript.Shell).AppActivate({app.pid})"], check=True)
time.sleep(1)
failed = False


def check(what, expected):
    """Guarda con el teclado y compara."""
    global failed
    press("s", "ctrl")
    time.sleep(2.5)
    found = texts(deck)
    good = found == expected and app.poll() is None
    failed |= not good
    print(f"{what}: {'bien' if good else 'MAL'} {found}", flush=True)


press("Tab")
press("F2")
press("Right")
write(" x")
check("escribir y guardar", [["uno dos tres x"]])
press("Left", WORD)
press("Left", WORD)
write("y")
check("mover por palabras", [["uno dos ytres x"]])
press("z", "ctrl")
check("deshacer", [["uno dos tres x"]])
if MAC:
    press("Left", "ctrl")
    write("a")
    check("principio de la línea", [["auno dos tres x"]])
    press("c", "control")
    # Por su código: con la letra, macOS manda un 2 aunque se mantenga Opción.
    press("2", "option")
    check("Control no escribe y Opción sí", [["a™uno dos tres x"]])
    press("z", "ctrl")
    check("deshacer lo escrito", [["uno dos tres x"]])
press("Escape")
press("c", "ctrl")
press("v", "ctrl")
check("copiar y pegar", [["uno dos tres x"] * 2])
press("m", "control")
time.sleep(1)
check("diapositiva nueva", [["uno dos tres x"] * 2, [""]])
if MAC:
    process = f"(first process whose unix id is {app.pid})"
    entry = f"menu item 1 of menu 1 of menu bar item 2 of menu bar 1 of {process}"
    enabled = script(f"get {{name, enabled}} of {entry}")
    script(f"click {entry}")
    time.sleep(2)
    print(f"menú de la aplicación: {enabled}", flush=True)
    failed |= not enabled.endswith("true")
    capture("acerca")
    press("Escape")
    # Salir desde el Dock o al cerrar la sesión, con cambios sin guardar.
    press("m", "control")
    time.sleep(1)
    leave()
    capture("salir")
    asks = app.poll() is None and len(texts(deck)) == 2  # Que se ve la pregunta lo dice lo siguiente: si no, Escape no la cierra.
    print(f"salir pregunta antes: {'bien' if asks else 'MAL'}", flush=True)
    press("Escape")
    check("cancelar la salida y guardar", [["uno dos tres x"] * 2, [""], [""]])
    # Con otra cosa delante, la pregunta tiene que pasar delante y llevarse las teclas.
    decks = [["uno dos tres x"] * 2, [""], [""]]
    for what in ("otra ventana de Petal", "otra aplicación"):
        press("m", "control")
        time.sleep(1)
        if what == "otra aplicación":
            script('set frontmost of process "Finder" to true')
        else:
            press("n", "ctrl", "shift")
        time.sleep(2)
        leave()
        capture(what.replace(" ", "-"))
        press("Escape")
        time.sleep(1)
        decks.append([""])
        check(f"salir con {what} delante", decks)
    leave()
    gone = app.poll() is not None
    print(f"salir sin cambios: {'bien' if gone else 'MAL'}", flush=True)
    failed |= not (asks and gone)
else:
    press("w", "ctrl")
    time.sleep(2)
app.kill()
sys.exit(failed)
