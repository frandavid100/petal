#!/usr/bin/env python3
"""Convierte los archivos de Petal en los de la versión de prueba, que se instala junto a la publicada.
Uso: packaging/devel.py CARPETA_SHARE. Cambia el identificador, el nombre y el icono, y no toca nada más."""
import re
import sys
from pathlib import Path

ID = "io.github.frandavid100.petal"
DEVEL = ID + ".Devel"
# Las franjas con las que GNOME marca las versiones de desarrollo, en la diapositiva de delante. Van
# dentro del grupo que agranda el dibujo.
STRIPES = "".join(f'<path d="M{x} 118l22-22h9l-22 22z"/>' for x in range(-4, 112, 18))
BAND = f"""  <clipPath id="devel"><path d="M18 98h92v10a8 8 0 0 1-8 8H26a8 8 0 0 1-8-8z"/></clipPath>
  <g clip-path="url(#devel)"><path fill="#f8e45c" d="M18 98h92v18H18z"/><g fill="#3d3846">{STRIPES}</g></g>
"""


def change(path, edits):
    text = path.read_text(encoding="utf-8")
    for old, new in edits:
        text, count = re.subn(old, new, text, flags=re.M)
        assert count, f"{path}: falta {old}"
    path.with_name(path.name.replace(ID, DEVEL)).write_text(text, encoding="utf-8")
    path.unlink()


share = Path(sys.argv[1])
change(share / f"applications/{ID}.desktop", [
    (r"^Name=Petal$", "Name=Petal Test\nName[es]=Petal Prueba"),
    (f"^Icon={re.escape(ID)}$", f"Icon={DEVEL}"),
    # Sin tipos de archivo no puede acabar siendo la que abre las presentaciones.
    (r"^MimeType=.*\n", ""),
])
change(share / f"metainfo/{ID}.metainfo.xml", [
    (f"<id>{re.escape(ID)}</id>", f"<id>{DEVEL}</id>"),
    (r"<name>Petal</name>", '<name>Petal Test</name>\n  <name xml:lang="es">Petal Prueba</name>'),
    (f">{re.escape(ID)}.desktop<", f">{DEVEL}.desktop<"),
])
icons = share / "icons/hicolor"
change(icons / f"scalable/apps/{ID}.svg", [(r"(?=^  </g>\n<metadata>)", BAND)])
change(icons / f"symbolic/apps/{ID}-symbolic.svg", [(r"<title>Petal</title>", "<title>Petal Test</title>")])
