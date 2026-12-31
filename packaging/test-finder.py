#!/usr/bin/env python3
"""Abre presentaciones con Petal como lo hace el Finder de Mac, con la app cerrada y ya abierta.

Uso: test-finder.py CARPETA/Petal.app (con python-pptx)

`open` entrega el archivo por la misma vía que el Finder. Pedírselo al propio Finder no sirve en
los Macs de GitHub: dice que no tiene permiso con cualquier aplicación, también con TextEdit.
"""
import base64
import os
import pathlib
import subprocess
import sys
import tempfile
import time
import unicodedata
import urllib.parse

from pptx import Presentation

APP = pathlib.Path(unicodedata.normalize("NFC", str(pathlib.Path(sys.argv[1]).resolve())))
RECENT = pathlib.Path.home() / ".local/share/recently-used.xbel"
KINDS = ["pptx", "potx", "ppsx", "pptm", "ppt", "pot", "pps"]
folder = pathlib.Path(tempfile.mkdtemp(prefix="finder ñ ")).resolve()
failed = False


def run(*command):
    done = subprocess.run([str(c) for c in command], capture_output=True, text=True)
    if done.returncode:
        print(f"{command[0]}: {done.stderr.strip()}", flush=True)
    return done.stdout.strip()


def result(what, good, detail=""):
    global failed
    failed |= not good
    print(f"{what}: {'bien' if good else 'MAL'} {detail}", flush=True)


def running():
    """Los procesos de esta copia de Petal, y no de otra."""
    found = run("ps", "-axo", "pid=,comm=").splitlines()
    return [int(line.split(None, 1)[0]) for line in found if line.strip().endswith(f"{APP.name}/Contents/MacOS/petal")]


def deck(name):
    path = folder / name
    show = Presentation()
    show.slides.add_slide(show.slide_layouts[5]).shapes.title.text = name
    show.save(path)
    return path


def opened(path):
    """Espera a que Petal la anote como reciente: así se sabe sin tocar la app, que despertaría."""
    for _ in range(40):
        # El nombre no lleva acentos; la carpeta sí, y macOS puede escribirlos de otra forma.
        if RECENT.exists() and urllib.parse.quote(path.name) in RECENT.read_text(encoding="utf-8"):
            return True
        time.sleep(0.5)
    return False


def hand_over(path):
    # Sin gráfica, como en los Macs de GitHub, preparar el primer dibujo con OpenGL tarda más de 10 s.
    run("open", "-a", APP, "--env", "GSK_RENDERER=cairo", "--env", "LANGUAGE=es", path)


def capture(name):
    if os.environ.get("VER_CAPTURA"):
        time.sleep(4)
        shot = folder / f"{name}.png"
        run("screencapture", "-x", shot)
        run("sips", "-Z", "1200", shot)
        data = base64.b64encode(shot.read_bytes()).decode()
        for i in range(0, len(data), 4000):
            print(f"CAPTURA {name} {data[i:i + 4000]}")


# Lo que el Finder pone en «Abrir con».
run("/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister", "-f", APP)
time.sleep(3)
for kind in KINDS:
    sample = folder / f"muestra.{kind}"
    sample.write_bytes(b"")
    offers = run("osascript", "-l", "JavaScript", "-e", """
        ObjC.import("AppKit");
        function run([path]) {
            const file = $.NSURL.fileURLWithPath(path), type = $();
            file.getResourceValueForKeyError(type, $.NSURLTypeIdentifierKey, null);
            const apps = $.NSWorkspace.sharedWorkspace.URLsForApplicationsToOpenURL(file);
            return [ObjC.unwrap(type), ...apps.js.map(a => ObjC.unwrap(a.path))].join("\\n");
        }""", sample).splitlines()
    result(f"«Abrir con» ofrece Petal para {kind}", str(APP) in [unicodedata.normalize("NFC", o) for o in offers], offers)

if running():
    sys.exit("Petal ya estaba abierta")
try:
    # Varias veces: el archivo llega mientras Petal arranca, y no siempre en el mismo momento.
    for turn in range(1, 6):
        for pid in running():
            os.kill(pid, 9)
        time.sleep(2)
        path = deck(f"cerrada-{turn}.pptx")
        hand_over(path)
        result(f"con Petal cerrada, vez {turn}", opened(path))
    capture("cerrada")
    before = running()
    path = deck("abierta.pptx")
    hand_over(path)
    result("con Petal ya abierta", opened(path))
    capture("abierta")
    result("un solo Petal", len(before) == 1 and running() == before, f"{before} {running()}")
    names = run("osascript", "-e", f'tell application "System Events" to get name of windows of (first process whose unix id is {before[0] if before else 0})')
    result("se ve la última", "abierta" in names, names)
finally:
    for pid in running():
        os.kill(pid, 9)
sys.exit(failed)
