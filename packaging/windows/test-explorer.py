#!/usr/bin/env python3
"""Mira si el Explorador ofrece Petal en «Abrir con» y abre con ella una presentación de cada tipo.

Uso: test-explorer.py PETAL.EXE, con la app instalada (en Windows, con python-pptx)
     test-explorer.py, tras desinstalarla: no debe quedar nada en el registro
"""
import ctypes
import os
import subprocess
import sys
import tempfile
import time
import winreg
from ctypes import wintypes

CLASS = "io.github.frandavid100.petal"
KINDS = ["pptx", "potx", "ppsx", "pptm", "ppt", "pot", "pps"]
user, shell, ole = ctypes.windll.user32, ctypes.windll.shell32, ctypes.windll.ole32
failed = False


def result(what, good, detail=""):
    global failed
    failed |= not good
    print(f"{what}: {'bien' if good else 'MAL'} {detail}", flush=True)


def method(thing, index, *kinds):
    """Un método de un objeto COM, por su sitio en la tabla."""
    table = ctypes.cast(thing, ctypes.POINTER(ctypes.POINTER(ctypes.c_void_p)))[0]
    call = ctypes.WINFUNCTYPE(ctypes.c_long, ctypes.c_void_p, *kinds)(table[index])
    return lambda *values: call(thing, *values)


def text(handler, index):
    out = ctypes.c_void_p()
    if method(handler, index, ctypes.POINTER(ctypes.c_void_p))(ctypes.byref(out)) or not out:
        return ""
    found = ctypes.wstring_at(out.value)
    ole.CoTaskMemFree(out)
    return found


def offered(kind):
    """Lo que enseña «Abrir con»: el programa y su nombre (SHAssocEnumHandlers)."""
    every = ctypes.c_void_p()
    if shell.SHAssocEnumHandlers(f".{kind}", 0, ctypes.byref(every)):
        return []
    found = []
    while True:
        handler, got = ctypes.c_void_p(), wintypes.ULONG()
        step = method(every, 3, wintypes.ULONG, ctypes.POINTER(ctypes.c_void_p), ctypes.POINTER(wintypes.ULONG))
        if step(1, ctypes.byref(handler), ctypes.byref(got)) or not got.value:
            return found
        found.append((text(handler, 3), text(handler, 4)))


def titles():
    found = []

    @ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)
    def look(window, _):
        name = ctypes.create_unicode_buffer(300)
        user.GetWindowTextW(window, name, 300)
        if user.IsWindowVisible(window):
            found.append(name.value)
        return True

    user.EnumWindows(look, 0)
    return found


class Execute(ctypes.Structure):
    _fields_ = [
        ("cbSize", wintypes.DWORD), ("fMask", wintypes.ULONG), ("hwnd", wintypes.HWND),
        ("lpVerb", wintypes.LPCWSTR), ("lpFile", wintypes.LPCWSTR), ("lpParameters", wintypes.LPCWSTR),
        ("lpDirectory", wintypes.LPCWSTR), ("nShow", ctypes.c_int), ("hInstApp", wintypes.HINSTANCE),
        ("lpIDList", ctypes.c_void_p), ("lpClass", wintypes.LPCWSTR), ("hkeyClass", wintypes.HKEY),
        ("dwHotKey", wintypes.DWORD), ("hIcon", wintypes.HANDLE), ("hProcess", wintypes.HANDLE),
    ]


def launch(path):
    """Como el doble clic cuando Petal es la aplicación elegida para ese tipo."""
    order = Execute(fMask=0x1 | 0x400, lpVerb="open", lpFile=path, nShow=1, lpClass=CLASS)
    order.cbSize = ctypes.sizeof(order)
    return bool(shell.ShellExecuteExW(ctypes.byref(order)))


def left():
    """Lo que Petal tiene en el registro."""
    found = []
    keys = [rf"Software\Classes\{CLASS}", r"Software\Petal"]
    values = [(rf"Software\Classes\.{kind}\OpenWithProgids", CLASS) for kind in KINDS]
    for key, value in [(key, None) for key in keys] + values + [(r"Software\RegisteredApplications", "Petal")]:
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as opened:
                if value:
                    winreg.QueryValueEx(opened, value)
            found.append(key)
        except FileNotFoundError:
            pass
    return found


ole.CoInitialize(None)
if len(sys.argv) == 1:
    result("Registro limpio", not left(), str(left() or ""))
    sys.exit(failed)

from pptx import Presentation  # noqa: E402: tras desinstalar no hace falta

program = os.path.realpath(sys.argv[1])
folder = tempfile.mkdtemp(prefix="explorador ñ ")
os.environ |= {"LANGUAGE": "es", "GSK_RENDERER": "cairo"}
for kind in KINDS:
    handlers = offered(kind)
    mine = [name for path, name in handlers if os.path.realpath(path).lower() == program.lower()]
    result(f"«Abrir con» de .{kind}", mine == ["Petal"], str(handlers))
# Los demás tipos llevan la misma orden; un .ppt de verdad no se puede hacer aquí.
for kind in ["pptx", "ppsx"]:
    name = f"presentación de {kind}"
    path = os.path.join(folder, f"{name}.{kind}")
    show = Presentation()
    show.slides.add_slide(show.slide_layouts[5]).shapes.title.text = name
    show.save(path)
    started = launch(path)
    for _ in range(60):
        time.sleep(0.5)
        seen = [title for title in titles() if name in title]
        if seen:
            break
    result(f"Abrir un .{kind}", started and bool(seen), str(seen or titles()))
subprocess.run(["taskkill", "/F", "/IM", "petal.exe"], capture_output=True)
sys.exit(failed)
