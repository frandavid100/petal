#!/usr/bin/env python3
"""Rehace packaging/start-functions.txt, la lista de lo que Petal usa al arrancar y al trabajar.

Abre cada presentación con valgrind en una pantalla virtual, la recorre, escribe, guarda y presenta.
Hay que rehacerla antes de cada versión, con el programa compilado como para publicar y sus nombres:
  CARGO_PROFILE_RELEASE_STRIP=none cargo build --release --locked --bin petal
  packaging/record-start.py target/release/petal PRESENTACIÓN…
Necesita valgrind, Xvfb, openbox, xdotool y nm. Deja las capturas al lado de cada copia, en /tmp/petal-start:
si en ellas no se ve la presentación, la lista no vale."""
import os
import re
import shutil
import signal
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

LIST = Path(__file__).resolve().parent / "start-functions.txt"
STEPS = [
    (100, None),
    (1, "abierta"),
    (5, "mousemove 490 305 click 1"),  # Una miniatura.
    *[(6, "key Down")] * 4,
    (5, "mousemove 1000 450 click 1"),
    (20, "type --delay 2000 hola"),
    (1, "escrita"),
    (5, "key Escape"),
    (20, "key ctrl+s"),
    (40, "key F5"),
    (25, "key Right"),
    (1, "presentada"),
    (10, "key Escape"),
]


def use(binary, document, folder, display):
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    copy = shutil.copy(document, folder / "documento.pptx")
    env = {k: v for k, v in os.environ.items() if k != "GSK_RENDERER"}
    env.update(DISPLAY=display, HOME=str(folder), XDG_CONFIG_HOME=str(folder / "config"), XDG_DATA_HOME=str(folder / "data"))
    env.update(GTK_A11Y="none", GDK_BACKEND="x11")
    calls = folder / "calls"
    quiet = dict(env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    screen = subprocess.Popen(["Xvfb", display, "-screen", "0", "1920x1080x24"], **quiet)
    time.sleep(1)
    windows = subprocess.Popen(["openbox"], **quiet)
    options = ["--tool=callgrind", "--demangle=no", "--compress-strings=no", f"--callgrind-out-file={calls}"]
    app = subprocess.Popen(["valgrind", *options, binary, copy], **quiet)
    for wait, step in STEPS:
        if step and " " not in step:
            subprocess.run(["import", "-window", "root", folder / f"{step}.png"], **quiet)
        elif step:
            subprocess.run(["xdotool", *step.split()], **quiet)
        time.sleep(wait)
    app.send_signal(signal.SIGTERM)  # valgrind escribe entonces lo que ha visto.
    app.wait(120)
    windows.terminate()
    screen.terminate()
    return re.findall(r"^c?fn=(.*)$", calls.read_text(), re.M)


def names(binary, *options):
    done = subprocess.run(["nm", "--defined-only", *options, binary], capture_output=True, text=True, check=True)
    return [line.split(" ", 2)[1:] for line in done.stdout.splitlines()]


def main(binary, *documents):
    binary = Path(binary).resolve()
    pairs = zip(names(binary), names(binary, "-C"), strict=True)
    clear = {real: name for (kind, real), (_, name) in pairs if kind in "tTwW"}
    places = ((document, Path(f"/tmp/petal-start/{i}"), f":{90 + i}") for i, document in enumerate(documents))
    with ThreadPoolExecutor() as at_once:
        seen = list(at_once.map(lambda place: use(binary, *place), places))
    used = (re.sub(r"'\d+$", "", name) for names in seen for name in names)
    found = dict.fromkeys(clear[name] for name in used if name in clear)
    LIST.write_text("\n".join(found) + "\n")
    print(f"{len(found)} funciones")


main(*sys.argv[1:])
