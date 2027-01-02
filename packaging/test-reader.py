#!/usr/bin/env python3
"""Lee la diapositiva como un lector de pantalla y comprueba que Petal sigue en marcha.

Uso: xvfb-run dbus-run-session -- python3 packaging/test-reader.py PRESENTACIÓN ORDEN...

Crea la presentación si no existe, y la orden abre Petal. Llama a todo lo que ofrece AT-SPI para un texto, también fuera de sus límites:
GTK no comprueba algunas respuestas vacías, y la beta 2 se cerraba al pedir los atributos. Hacen falta
openbox, xdotool, at-spi2-core y python3-gi."""
import os
import subprocess
import sys
import time

from gi.repository import Gio, GLib

ATSPI = "org.a11y.atspi."
deck, command = sys.argv[1], sys.argv[2:]
session = Gio.bus_get_sync(Gio.BusType.SESSION)
address = session.call_sync(
    "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus", "GetAddress", None, None, 0, -1
).unpack()[0]
FLAGS = Gio.DBusConnectionFlags
bus = Gio.DBusConnection.new_for_address_sync(
    address, FLAGS.AUTHENTICATION_CLIENT | FLAGS.MESSAGE_BUS_CONNECTION, None, None
)


def call(node, interface, method, kind=None, *values):
    arguments = GLib.Variant(f"({kind})", values) if kind else None
    return bus.call_sync(*node, ATSPI + interface, method, arguments, None, 0, 10_000).unpack()


def children(node):
    return call(node, "Accessible", "GetChildren")[0]


def name(node):
    get = GLib.Variant("(ss)", (ATSPI + "Accessible", "Name"))
    return bus.call_sync(*node, "org.freedesktop.DBus.Properties", "Get", get, None, 0, -1).unpack()[0]


def slide():
    """El texto de la diapositiva: el único que se llama «Diapositiva N» o «Slide N»."""
    pending = [(ATSPI + "Registry", "/org/a11y/atspi/accessible/root")]
    while pending:
        node = pending.pop(0)
        try:
            if name(node).startswith(("Diapositiva ", "Slide ")):
                if ATSPI + "Text" in call(node, "Accessible", "GetInterfaces")[0]:
                    return node
            pending += children(node)
        except GLib.Error:
            pass  # Algo que ya no está.
    return None


def wait(look, what):
    for _ in range(60):
        if value := look():
            return value
        assert app.poll() is None, f"Petal se ha cerrado: {what}"
        time.sleep(0.5)
    sys.exit(f"No llega: {what}")


def read(what, expected):
    """Lo pide todo, y mira que lo que se lee sea lo que hay."""
    text = expected
    wait(lambda: call(node, "Text", "GetText", "ii", 0, -1)[0] == text, f"el texto {what}")
    editing = str(what != "sin editar").lower()
    for at in sorted({0, len(text) // 2, len(text), len(text) + 5}):
        asks = [
            ("GetText", "ii", at, -1),
            ("GetCharacterAtOffset", "i", at),
            ("GetAttributes", "i", at),
            ("GetAttributeValue", "is", at, "editable"),
            ("GetAttributeRun", "ib", at, True),
            ("GetAttributeRun", "ib", at, False),
            ("GetDefaultAttributes",),
            ("GetDefaultAttributeSet",),
            ("GetCaretOffset",),
            ("GetNSelections",),
            ("GetSelection", "i", 0),
            ("GetCharacterExtents", "iu", at, 1),
            ("GetRangeExtents", "iiu", 0, at, 1),
            ("GetOffsetAtPoint", "iiu", 40, 40, 1),
            ("SetCaretOffset", "i", at),
            *(("GetStringAtOffset", "iu", at, unit) for unit in range(5)),
        ]
        for method, *arguments in asks:
            try:
                answer = call(node, "Text", method, *arguments)
            except GLib.Error as error:
                # Lo que el lienzo no ofrece; cualquier otro error es que Petal no contesta.
                known = ("NotSupported", "UnknownMethod", "Failed", "InvalidArgs")
                answer = Gio.DBusError.get_remote_error(error) or error.message
                time.sleep(0.2)
                if app.poll() is not None or not answer.endswith(known):
                    sys.exit(f"Petal se cierra o no contesta a {method}{arguments}, {what}: {answer}")
            if method == "GetAttributeValue":
                assert answer == (editing,), (what, method, at, answer)
            if method == "GetAttributeRun":
                assert answer == ({"editable": editing}, 0, len(text)), (what, method, at, answer)
    print(f"Leído {what}: {text!r}")


def key(*keys):
    subprocess.run(["xdotool", "key", "--delay", "80", *keys], check=True)
    time.sleep(1)


said = []
bus.signal_subscribe(
    None, ATSPI + "Event.Object", "Announcement", None, None, Gio.DBusSignalFlags.NONE,
    lambda *signal: said.append(signal[5].unpack()[3]),
)


def announced():
    """Lo anunciado desde la última vez."""
    while GLib.MainContext.default().iteration(False):
        pass
    words = said.copy()
    said.clear()
    return words


def hear(keys, *expected):
    """Pulsa un atajo y comprueba lo que se anuncia."""
    announced()
    key(keys)
    words = announced()
    assert words in [[text] for text in expected], (keys, words, expected)
    print(f"Dicho con {keys}: {words[0]!r}")


def write(text):
    subprocess.run(["xdotool", "type", "--delay", "60", text], check=True)
    time.sleep(1)


def states(node):
    low = call(node, "Accessible", "GetState")[0][0]
    return bool(low >> 12 & 1), bool(low >> 23 & 1)  # Con el foco, elegido.


def panel(what, *expected):
    """Las diapositivas del panel, y que la marcada con * sea la elegida y la que tiene el teclado."""
    expected = [text.replace("Diapositiva", "Diapositiva" if spanish else "Slide") for text in expected]
    time.sleep(1)
    rows, pending = [], [(ATSPI + "Registry", "/org/a11y/atspi/accessible/root")]
    while pending:
        item = pending.pop(0)
        try:
            if call(item, "Accessible", "GetRoleName")[0] == "list item":
                if name(item).startswith(("Diapositiva ", "Slide ")):
                    rows.append((name(item), *states(item)))
            pending += children(item)
        except GLib.Error:
            pass  # Algo que ya no está.
    wanted = [(text.strip("*"), text[0] == "*", text[0] == "*") for text in expected]
    assert rows == wanted, (what, rows, wanted)
    print(f"Panel {what}: {expected}")


if not os.path.exists(deck):
    from pptx import Presentation
    from pptx.util import Inches

    sample = Presentation()
    page = sample.slides.add_slide(sample.slide_layouts[5])
    page.shapes.title.text = "Prueba"
    box = page.shapes.add_textbox(Inches(0.6), Inches(3.4), Inches(9), Inches(1))
    box.text_frame.text = "Una frase corriente"
    sample.slides.add_slide(sample.slide_layouts[5]).shapes.title.text = "Segunda"
    sample.save(deck)
subprocess.Popen(["openbox"])
time.sleep(1)
app = subprocess.Popen([*command, deck])
try:
    node = wait(slide, "la diapositiva")
    time.sleep(2)
    spanish = name(node).startswith("Diapositiva")
    read("sin editar", ("Título" if spanish else "Title") + ": Prueba\nUna frase corriente")
    # Tab elige el primer objeto, e Intro escribe en él.
    place = subprocess.run(["xdotool", "getactivewindow"], capture_output=True, text=True).stdout.strip()
    subprocess.run(["xdotool", "mousemove", "--window", place, "600", "200", "click", "1"], check=True)
    key("Escape", "Escape", "Tab", "Return")
    key("ctrl+a")
    write("Hola")
    read("al editar", "Hola")
    key("ctrl+a")
    for keys, spanish_name, english in [
        ("ctrl+b", "Negrita", "Bold"),
        ("ctrl+i", "Cursiva", "Italic"),
        ("ctrl+u", "Subrayado", "Underline"),
    ]:
        hear(keys, f"{spanish_name}: sí", f"{english}: on")
        hear(keys, f"{spanish_name}: no", f"{english}: off")
    # Al final de la palabra, es para lo que se escriba a continuación.
    key("End")
    hear("ctrl+b", "Negrita: sí", "Bold: on")
    write("a")
    hear("ctrl+b", "Negrita: no", "Bold: off")
    key("ctrl+a", "BackSpace")
    read("al editar, vacío", "")
    # Sin nada elegido, es lo que tendrá lo que se escriba.
    hear("ctrl+b", "Negrita: sí", "Bold: on")
    hear("ctrl+b", "Negrita: no", "Bold: off")
    # El panel: la elegida y el teclado van juntos, y no salen de la lista.
    key("Escape", "Escape")
    subprocess.run(["xdotool", "mousemove", "--window", place, "130", "150", "click", "1"], check=True)
    key("End")
    panel("al bajar", "Diapositiva 1", "*Diapositiva 2. Segunda")
    key("ctrl+d")
    panel("al duplicar", "Diapositiva 1", "Diapositiva 2. Segunda", "*Diapositiva 3. Segunda")
    key("Delete")
    panel("al borrar", "Diapositiva 1", "*Diapositiva 2. Segunda")
    key("alt+Down")
    panel("en la última, al bajarla", "Diapositiva 1", "*Diapositiva 2. Segunda")
    key("alt+Up", "alt+Up")
    panel("al subirla", "*Diapositiva 1. Segunda", "Diapositiva 2")
    key("alt+Down")
    panel("al bajarla", "Diapositiva 1", "*Diapositiva 2. Segunda")
    assert app.poll() is None, "Petal se ha cerrado"
finally:
    if command[0] == "flatpak":
        subprocess.run(["flatpak", "kill", command[-1]], stderr=subprocess.DEVNULL)
    else:
        app.kill()
