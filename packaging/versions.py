#!/usr/bin/env python3
"""Las versiones de Petal: 0.1.0-beta.N, 0.1.0-rc.N (las candidatas), 0.1.0 y sus correcciones, 0.1.N.

Uso: packaging/versions.py               comprueba la ficha y el orden en todos los sistemas
     packaging/versions.py store PAQUETE  da el número para la Microsoft Store
"""
import pathlib
import re
import subprocess
import sys
import xml.etree.ElementTree as ET

ROOT = pathlib.Path(__file__).resolve().parents[1]
METAINFO = ROOT / "data/io.github.frandavid100.petal.metainfo.xml"
STAGES = {"alpha": 1, "beta": 2, "rc": 3, None: 9}


def split(version):
    parts = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)(?:-(alpha|beta|rc)\.([1-9]\d*))?", version)
    if not parts:
        sys.exit(f"{version}: no es una versión de Petal")
    major, minor, patch, stage, step = parts.groups()
    return int(major), int(minor), int(patch), STAGES[stage], int(step or 0)


def build_number(version, sequence):
    """Sparkle compara este número: crece en cada versión. 0.1.0-beta.2, paquete 1 → 10020201."""
    major, *fields = *split(version), sequence
    number = str(major)
    for field, width in zip(fields, (2, 2, 1, 2, 2)):
        if field >= 10**width:
            sys.exit(f"{version}: {field} no cabe en el número de compilación")
        number += f"{field:0{width}}"
    return str(int(number))


def store_number(package):
    """La tienda pide cuatro números que siempre suban, el primero distinto de 0 y el último 0.
    Como en Leaf: alpha.3-windows.1 es 1.0.31.0; beta.1, 1.0.10011.0; rc.1, 1.0.20011.0; 0.1.0,
    1.0.30001.0, y 0.1.1, 1.0.30011.0."""
    parts = re.fullmatch(r"0\.1\.(?:0-(alpha|beta|rc)\.)?(\d{1,3})-windows\.([1-9])", package)
    if not parts:
        sys.exit(f"Falta decidir la versión de tienda de {package}")
    start = {"alpha": 0, "beta": 10000, "rc": 20000, None: 30000}[parts[1]]
    return f"1.0.{start + int(parts[2]) * 10 + int(parts[3])}.0"


def appstream(versions):
    """Cómo van en la ficha, de la más nueva a la más vieja. AppStream toma 0.1.0-rc.1 por más nueva
    que 0.1.0, y 0.1.0~rc.1, por más vieja. Solo se cambia cuando sale la final: la que se publica va
    siempre igual que su etiqueta, porque así la buscan las notas de GitHub, Mac y FlatPark."""
    finals = {v for v in versions if "-" not in v}
    return [v.replace("-", "~") if v.split("-")[0] in finals else v for v in versions]


def check_metainfo():
    version = re.search(r'^version = "(.+)"', (ROOT / "Cargo.toml").read_text(encoding="utf-8"), re.M)[1]
    releases = list(ET.parse(METAINFO).iter("release"))
    written = [release.get("version") for release in releases]
    versions = [name.replace("~", "-") for name in written]
    if versions[0] != version:
        sys.exit(f"La ficha empieza por {versions[0]} y la versión es {version}")
    if versions != sorted(set(versions), key=split, reverse=True):
        sys.exit("La ficha no va de la versión más nueva a la más vieja")
    for release, name, right in zip(releases, written, appstream(versions)):
        if name != right:
            sys.exit(f"En la ficha, {name} tiene que ser {right}. Para cambiarlas todas:\n"
                     rf"sed -i -E 's/(<release version=\"{right.split('~')[0]})-/\1~/' {METAINFO.relative_to(ROOT)}")
        kind = "development" if re.search("[-~]", name) else "stable"
        if release.get("type") != kind:
            sys.exit(f'En la ficha, {name} tiene que llevar type="{kind}"')
    if "-" not in version:
        for name in (METAINFO, ROOT / "README.md", ROOT / "docs/MICROSOFT_STORE.md"):
            if re.search(r"\bis in beta\b|\bfase beta\b", name.read_text(encoding="utf-8")):
                sys.exit(f"{name.name} todavía dice que Petal es una beta")
    return versions


def check_order(published):
    """Lo que hay publicado y lo que vendrá, comparado como lo hace cada sistema."""
    base = published[-1].split("-")[0]
    coming = [f"{base}-beta.9", f"{base}-beta.10", f"{base}-rc.1", f"{base}-rc.2", base, "0.1.1", "0.1.2"]
    versions = sorted({*published, *coming}, key=split)
    for older, newer in zip(versions, versions[1:]):
        # El paquete repetido de una versión va antes que el primero de la siguiente.
        if not int(build_number(older, 1)) < int(build_number(older, 2)) < int(build_number(newer, 1)):
            sys.exit(f"Mac no actualizaría de {older} a {newer}")
        store = [[int(part) for part in store_number(f"{v}-windows.{n}").split(".")]
                 for v, n in ((older, 1), (older, 2), (newer, 1))]
        if not store[0] < store[1] < store[2] or store[2][2] > 65535:
            sys.exit(f"La tienda no actualizaría de {older} a {newer}")
    # La ficha tal como quedará al publicar cada una.
    for count in range(len(published), len(versions) + 1):
        listed = appstream(versions[:count])
        for older, newer in zip(listed, listed[1:]):
            if subprocess.run(["appstreamcli", "compare-versions", older, "lt", newer], stdout=subprocess.DEVNULL).returncode:
                sys.exit(f"AppStream toma {older} por más nueva que {newer}")
    return versions


if __name__ == "__main__":
    if sys.argv[1:2] == ["store"]:
        print(store_number(sys.argv[2]))
    else:
        print("En orden:", ", ".join(check_order(check_metainfo())))
