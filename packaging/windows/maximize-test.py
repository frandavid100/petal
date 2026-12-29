#!/usr/bin/env python3
"""Maximiza Petal de cuatro maneras en Windows, cambia de panel y mira si sigue maximizada.

Uso: maximize-test.py PETAL.EXE PRESENTACION
"""
import base64
import ctypes
import io
import os
import subprocess
import sys
import time
from ctypes import wintypes

from PIL import ImageGrab

user = ctypes.windll.user32
user.SetProcessDPIAware()
WIN, UP = 0x5B, 0x26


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


def win_up(_):
    for key, flags in ((WIN, 0), (UP, 1), (UP, 3), (WIN, 2)):
        user.keybd_event(key, 0, flags, 0)
        time.sleep(0.05)


def header(window):
    x, y, w, _ = rect(window)
    click(x + w * 0.38, y + 40, 2)


ways = {
    "Win+Arriba": win_up,
    "ShowWindow": lambda w: user.ShowWindow(w, 3),
    "mensaje de maximizar": lambda w: user.PostMessageW(w, 0x112, 0xF030, 0),
    "dos clics en la cabecera": header,
}
screen = user.GetSystemMetrics(0), user.GetSystemMetrics(1)
print("pantalla", screen)
failed = False
for name, maximize in ways.items():
    env = os.environ | {"LANGUAGE": "es", "GSK_RENDERER": "cairo"}
    app = subprocess.Popen([sys.argv[1], sys.argv[2]], env=env)
    window = None
    for _ in range(60):
        time.sleep(0.5)
        window = window or find(app.pid)
    user.SetForegroundWindow(window)
    time.sleep(1)
    before = rect(window)
    maximize(window)
    time.sleep(3)
    big = rect(window)
    print(f"{name}: al abrir {before}; maximizada {big}, IsZoomed {user.IsZoomed(window)}")
    for step in ("Diseños", "Diapositivas"):
        x, y, _, h = rect(window)
        # Los dos botones de abajo del panel lateral.
        click(x + (190 if step == "Diseños" else 70), y + h - 32)
        time.sleep(2)
        now = rect(window)
        print(f"  {step}: {now}, IsZoomed {user.IsZoomed(window)}")
        failed |= now != big
    picture = ImageGrab.grab()
    picture.thumbnail((900, 900))
    data = io.BytesIO()
    picture.convert("RGB").save(data, "JPEG", quality=60)
    data = base64.b64encode(data.getvalue()).decode()
    for i in range(0, len(data), 4000):
        print(f"CAPTURA {name.replace(' ', '_')} {data[i:i + 4000]}")
    app.kill()
    app.wait()
sys.exit(failed)
