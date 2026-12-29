#!/usr/bin/env python3
"""Maximiza Petal de varias maneras, cambia de panel, la restaura y mira si conserva el tamaño.

Uso: test-window.py PETAL.EXE (en Windows, con python-pptx)
"""
import ctypes
import os
import subprocess
import sys
import tempfile
import time
from ctypes import wintypes

from pptx import Presentation

user = ctypes.windll.user32
user.SetProcessDPIAware()
MAXIMIZE, RESTORE = 0xF030, 0xF120


def rect(window):
    r = wintypes.RECT()
    user.GetWindowRect(window, ctypes.byref(r))
    return r.left, r.top, r.right - r.left, r.bottom - r.top


def find(pid):
    found = []

    @ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)
    def look(window, _):
        owner = wintypes.DWORD()
        user.GetWindowThreadProcessId(window, ctypes.byref(owner))
        if owner.value == pid and user.IsWindowVisible(window) and rect(window)[2] > 400:
            found.append(window)
        return True

    user.EnumWindows(look, 0)
    return found[0] if found else None


def click(x, y, times=1):
    user.SetCursorPos(int(x), int(y))
    time.sleep(0.3)
    for _ in range(times):
        user.mouse_event(2, 0, 0, 0, 0)
        user.mouse_event(4, 0, 0, 0, 0)
        time.sleep(0.08)


def header(window):
    x, y, w, _ = rect(window)
    click(x + w * 0.38, y + 40, 2)


def panels(window, size):
    """Los dos botones de abajo del panel lateral."""
    good = True
    for name, left in (("Diseños", 190), ("Diapositivas", 70)):
        x, y, _, h = rect(window)
        click(x + left, y + h - 32)
        time.sleep(2)
        print(f"  {name}: {rect(window)}, IsZoomed {user.IsZoomed(window)}")
        good &= rect(window) == size
    return good


def system(command):
    return lambda window: user.PostMessageW(window, 0x112, command, 0)


deck = os.path.join(tempfile.mkdtemp(), "a.pptx")
show = Presentation()
show.slides.add_slide(show.slide_layouts[0])
show.save(deck)
failed = False
ways = {
    "menú de Windows": (system(MAXIMIZE), system(RESTORE)),
    "ShowWindow": (lambda w: user.ShowWindow(w, 3), lambda w: user.ShowWindow(w, 9)),
    "dos clics en la cabecera": (header, header),
}
for name, (maximize, restore) in ways.items():
    env = os.environ | {"LANGUAGE": "es", "GSK_RENDERER": "cairo"}
    app = subprocess.Popen([sys.argv[1], deck], env=env)
    window = None
    for _ in range(60):
        time.sleep(0.5)
        window = window or find(app.pid)
    user.SetForegroundWindow(window)
    time.sleep(1)
    before = rect(window)
    style = user.GetWindowLongW(window, -16) & 0xFFFFFFFF
    maximize(window)
    time.sleep(3)
    big = rect(window)
    print(f"{name}: al abrir {before}, estilo {style:08x}; maximizada {big}")
    good = big[2] > before[2] and panels(window, big)
    user.ShowWindow(window, 6)
    time.sleep(2)
    user.ShowWindow(window, 9)
    time.sleep(2)
    print(f"  minimizada y de vuelta: {rect(window)}")
    good &= rect(window) == big
    restore(window)
    time.sleep(2)
    print(f"  restaurada: {rect(window)}")
    good &= rect(window) == before and panels(window, before)
    print("  bien" if good else "  MAL", flush=True)
    failed |= not good
    app.kill()
    app.wait()
sys.exit(failed)
