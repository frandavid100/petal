#!/usr/bin/env python3
"""Prepara la carpeta de Petal para Windows o la aplicación para Mac, con todo lo que necesita.

Uso: packaging/package.py COMUN FFMPEG [SPARKLE]
COMUN tiene los tipos de letra (`fonts`) y sus licencias (`licenses`); FFMPEG es la carpeta de
packaging/ffmpeg.sh, y SPARKLE, solo en Mac, la de Sparkle descomprimido. Lo deja en `dist`. En Windows se usa desde MSYS2 y en Mac con Homebrew.
"""
import json
import os
import pathlib
import plistlib
import re
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
DIST = ROOT / "dist"
ID = "io.github.frandavid100.petal"
MAC = sys.platform == "darwin"
# Se sube si se repite el paquete de una misma versión de Linux.
SEQUENCE = 1
# Lo que hace falta para los formatos que se ven en las presentaciones. Los códecs son de `libav`.
PLUGINS = """coreelements typefindfunctions playback app audioconvert audioresample volume
    videoconvertscale videofilter autodetect pbtypes ogg vorbis opus theora vpx isomp4 avi asf matroska wavparse
    auparse aiff flac mpg123 id3demux apetag audioparsers videoparsersbad mpegpsdemux mpegtsdemux
    alaw mulaw deinterlace libav""".split()
PLUGINS += ["osxaudio"] if MAC else ["wasapi2", "directsound"]


# Quien tenga Petal en Mac busca ahí las versiones nuevas, firmadas con la clave que hace pareja con
# esta. Van dentro de cada versión publicada: cambiarlas la deja sin actualizaciones.
FEED = "https://raw.githubusercontent.com/frandavid100/petal/actualizaciones-mac/appcast.xml"
KEY = "yPbq8Z/1lcfP+GQBulDl+UwSvy8qnQtYLPZCrmrwybg="


def build_number(version, sequence):
    """Sparkle compara este número: crece en cada versión. 0.1.0-beta.2, paquete 1 → 10020201."""
    parts = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)(?:-(alpha|beta|rc)\.(\d+))?", version)
    major, minor, patch, stage, step = parts.groups()
    fields = [minor, patch, {"alpha": 1, "beta": 2, "rc": 3, None: 9}[stage], step or 0, sequence]
    number = major
    for field, width in zip(map(int, fields), (2, 2, 1, 2, 2)):
        if field >= 10**width:
            sys.exit(f"{version}: {field} no cabe en el número de compilación")
        number += f"{field:0{width}}"
    return str(int(number))


def run(*args):
    return subprocess.check_output([str(a) for a in args], text=True, encoding="utf-8")


def tree(source, target):
    shutil.copytree(source, target, dirs_exist_ok=True)


def copy(source, folder):
    folder.mkdir(parents=True, exist_ok=True)
    return pathlib.Path(shutil.copy2(source, folder))


def shared(share, common):
    """Lo mismo en los dos sistemas."""
    tree(ROOT / "data/icons", share / "icons")
    for file in (common / "fonts").iterdir():
        copy(file, share / "fonts")
    dictionaries = ROOT / "data/dictionaries"
    licenses = share / "licenses/petal"
    for file in dictionaries.iterdir():
        words = file.suffix in (".aff", ".dic")
        copy(file, share / "hunspell" if words else licenses / "dictionaries")
    tree(common / "licenses", licenses)
    tree(FFMPEG / "licenses", licenses / "ffmpeg")
    copy(ROOT / "LICENSE", licenses)
    for kind in ("MIT", "APACHE"):
        shutil.copy2(ROOT / f"vendor/craft-pptx/LICENSE-{kind}", licenses / f"craft-pptx-{kind}.txt")
    subprocess.check_call([sys.executable, ROOT / "packaging/licenses.py", licenses / "rust"], cwd=ROOT)


def record(folder, packages):
    source = run("git", "-C", ROOT, "rev-parse", "HEAD").strip()
    about = {"version": VERSION, "source": source, "ffmpeg": (FFMPEG / "VERSION").read_text().strip(),
             "packages": packages.splitlines()}
    (folder / "BUILD.json").write_text(json.dumps(about, indent=1) + "\n", encoding="utf-8")
    origin = "https://github.com/Homebrew/homebrew-core" if MAC else "https://github.com/msys2/MINGW-packages"
    (folder / "README.txt").write_text(
        f"Petal {VERSION}\n\n"
        "This is an experimental package. Only automatic checks have run on it: nobody has\n"
        "tried it by hand. Work on copies of your presentations.\n\n"
        "Problems: https://github.com/frandavid100/petal/issues\n"
        f"Source: https://github.com/frandavid100/petal/tree/{source}\n"
        f"Libraries: BUILD.json has their versions, {origin} their recipes, and\n"
        "https://github.com/FFmpeg/FFmpeg the source of FFmpeg, built with packaging/ffmpeg.sh.\n"
        "License: GPL-3.0-or-later. The other licenses are in share/licenses.\n", encoding="utf-8")


def windows(common):
    prefix = pathlib.Path(run("cygpath", "-m", os.environ["MINGW_PREFIX"]).strip())
    package = DIST / f"Petal-{VERSION}-x86_64"
    binaries, share = package / "bin", package / "share"
    copy(ROOT / "target/release/petal.exe", binaries)
    for name in ("glib-2.0/schemas", "icons/Adwaita", "icons/hicolor", "locale/es"):
        tree(prefix / "share" / name, share / name)
    loaders = "lib/gdk-pixbuf-2.0"
    if (prefix / loaders).is_dir():
        tree(prefix / loaders, package / loaders)
        for cache in (package / loaders).rglob("loaders.cache"):
            text = cache.read_text(encoding="utf-8").replace("\\\\", "/")
            cache.write_text(re.sub(re.escape(f"{prefix}/"), "", text, flags=re.I), encoding="utf-8")
    for name in PLUGINS:
        copy(prefix / f"lib/gstreamer-1.0/libgst{name}.dll", package / "lib/gstreamer-1.0")
    shared(share, common)
    tree(prefix / "share/licenses", share / "licenses/libraries")
    # Las DLL que piden, y las que piden esas. Las de FFmpeg son las nuestras.
    known = {f.name.lower(): f for folder in (prefix / "bin", FFMPEG / "bin") for f in folder.glob("*.dll")}
    system = pathlib.Path(os.environ["SYSTEMROOT"]) / "System32"
    pending = [binaries / "petal.exe", *package.rglob("*.dll")]
    while pending:
        file = pending.pop()
        for name in re.findall(r"DLL Name:\s*(\S+)", run("objdump", "-p", file)):
            if name.lower() in known:
                if not (binaries / name).exists():
                    pending.append(copy(known[name.lower()], binaries))
            elif not name.lower().startswith(("api-ms-win-", "ext-ms-")) and not (system / name).exists():
                sys.exit(f"Falta {name}, que pide {file.name}")
    record(package, run("pacman", "-Q"))
    shutil.make_archive(str(package) + "-portable", "zip", DIST, package.name)


def mac(common):
    prefix = {}

    def brew(name):
        return prefix.setdefault(name, pathlib.Path(run("brew", "--prefix", name).strip()))

    app = DIST / "Petal.app"
    contents = app / "Contents"
    resources, libraries = contents / "Resources", contents / "Frameworks"
    share = resources / "share"
    copy(ROOT / "target/release/petal", contents / "MacOS")
    libraries.mkdir()
    for name in ("gtk4", "libadwaita", "glib"):
        for part in ("glib-2.0/schemas", "locale/es"):
            if (brew(name) / "share" / part).is_dir():
                tree(brew(name) / "share" / part, share / part)
    run("glib-compile-schemas", share / "glib-2.0/schemas")
    tree(brew("adwaita-icon-theme") / "share/icons/Adwaita", share / "icons/Adwaita")
    tree(brew("hicolor-icon-theme") / "share/icons/hicolor", share / "icons/hicolor")
    for name in PLUGINS:
        prefix_of = FFMPEG if name == "libav" else brew("gstreamer")
        copy(prefix_of / f"lib/gstreamer-1.0/libgst{name}.dylib", resources / "lib/gstreamer-1.0")
    shared(share, common)

    # Las bibliotecas que piden, y las que piden esas, con su ruta dentro de la aplicación.
    binaries = [contents / "MacOS/petal", *(resources / "lib/gstreamer-1.0").iterdir()]
    origin = {}
    for binary in binaries:
        binary.chmod(0o755)
        for line in run("otool", "-L", binary).splitlines()[1:]:
            path = line.strip().split(" (")[0]
            name = pathlib.PurePath(path).name
            if path.startswith(("/usr/lib/", "/System/")) or name == binary.name:
                continue
            if name not in origin:
                own = FFMPEG / "lib" / name
                near = origin.get(binary.name, brew("gstreamer") / "lib/x").parent
                places = [own, pathlib.Path(path), near / name, brew("gstreamer") / "lib" / name]
                found = next((p for p in places if p.is_absolute() and p.exists()), None)
                if not found:
                    sys.exit(f"Falta {path}, que pide {binary.name}")
                origin[name] = found.resolve()
                shutil.copy2(origin[name], libraries / name)
                binaries.append(libraries / name)
            run("install_name_tool", "-change", path, f"@executable_path/../Frameworks/{name}", binary)
        if binary != binaries[0]:
            run("install_name_tool", "-id", f"@loader_path/{binary.name}", binary)
    for binary in binaries:
        if re.search(r"/opt/homebrew|/usr/local|@rpath", run("otool", "-L", binary)):
            sys.exit(f"{binary.name} usa una biblioteca de fuera")
    for file in {p.parents[len(p.parts) - 6] for p in origin.values() if "Cellar" in p.parts}:
        for notice in file.iterdir():
            if notice.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE")) and notice.is_file():
                copy(notice, share / "licenses/libraries" / file.parent.name)

    icons = DIST / "Petal.iconset"
    icons.mkdir()
    for size in (16, 32, 128, 256, 512):
        for scale, suffix in ((1, ""), (2, "@2x")):
            run("rsvg-convert", "-w", size * scale, "-h", size * scale, "-o",
                icons / f"icon_{size}x{size}{suffix}.png", ROOT / f"data/icons/hicolor/scalable/apps/{ID}.svg")
    run("iconutil", "-c", "icns", "-o", resources / "Petal.icns", icons)
    shutil.rmtree(icons)
    about = {"CFBundleName": "Petal", "CFBundleDisplayName": "Petal", "CFBundleIdentifier": ID,
             "CFBundleExecutable": "petal", "CFBundleIconFile": "Petal", "CFBundlePackageType": "APPL",
             "CFBundleShortVersionString": BASE, "CFBundleVersion": build_number(BASE, SEQUENCE),
             "SUFeedURL": FEED, "SUPublicEDKey": KEY, "SUEnableAutomaticChecks": True,
             "SUVerifyUpdateBeforeExtraction": True, "SURequireSignedFeed": True,
             "CFBundleDevelopmentRegion": "en", "CFBundleLocalizations": ["en", "es"],
             "CFBundleDocumentTypes": [
                 {"CFBundleTypeName": name, "CFBundleTypeRole": role, "LSHandlerRank": "Alternate",
                  "CFBundleTypeExtensions": extensions, "LSItemContentTypes": types}
                 for name, role, extensions, types in PRESENTATIONS],
             "LSMinimumSystemVersion": "15.0", "NSHighResolutionCapable": True,
             "NSHumanReadableCopyright": "David Prieto. GPL-3.0-or-later"}
    (contents / "Info.plist").write_bytes(plistlib.dumps(about))
    record(resources, run("brew", "list", "--versions"))
    # Sin los servicios que solo necesita una app con sandbox, ni las cabeceras.
    sparkle = libraries / "Sparkle.framework"
    source = pathlib.Path(sys.argv[3])
    shutil.copytree(source / "Sparkle.framework", sparkle, symlinks=True)
    for name in ("XPCServices", "Headers", "PrivateHeaders", "Modules"):
        (sparkle / name).unlink(missing_ok=True)
        shutil.rmtree(sparkle / "Versions/B" / name, ignore_errors=True)
    copy(source / "LICENSE", share / "licenses/libraries/sparkle")
    # Cambiar las rutas, o quitar partes, deja sin valor la firma. Se firma de dentro afuera.
    for binary in [*binaries[1:], sparkle / "Versions/B/Autoupdate", sparkle / "Versions/B/Updater.app", sparkle]:
        subprocess.check_call(["codesign", "--force", "--sign", "-", str(binary)])
    subprocess.check_call(["codesign", "--force", "--sign", "-", str(app)])
    subprocess.check_call(["codesign", "--verify", "--deep", "--strict", str(app)])

    name = DIST / f"Petal-{VERSION}-arm64"
    run("ditto", "-c", "-k", "--sequesterRsrc", "--keepParent", app, f"{name}.zip")
    disk = DIST / "disco"
    disk.mkdir()
    run("ditto", app, disk / app.name)
    (disk / "Applications").symlink_to("/Applications")
    run("hdiutil", "create", "-volname", "Petal", "-srcfolder", disk, "-format", "UDZO", f"{name}.dmg")
    shutil.rmtree(disk)


# Lo que abre Petal (`is_presentation`, en src/files.rs), para que el Finder la ofrezca en «Abrir
# con». Como alternativa: no quita el sitio a la aplicación que ya abra esos archivos.
OPEN, OLD = "org.openxmlformats.presentationml", "com.microsoft.powerpoint"
PRESENTATIONS = [
    ("PowerPoint presentation", "Editor", ["pptx", "potx", "ppsx"],
     [f"{OPEN}.presentation", f"{OPEN}.template", f"{OPEN}.slideshow"]),
    # Petal los abre, pero guarda en pptx.
    ("PowerPoint presentation with macros", "Viewer", ["pptm"], [f"{OPEN}.presentation.macroenabled"]),
    ("Older PowerPoint presentation", "Viewer", ["ppt", "pot", "pps"], [f"{OLD}.ppt", f"{OLD}.pot", f"{OLD}.pps"]),
]
FFMPEG = pathlib.Path(sys.argv[2]).resolve()
BASE = re.search(r'^version = "(.+)"', (ROOT / "Cargo.toml").read_text(encoding="utf-8"), re.M)[1]
VERSION = f"{BASE}-{'macos' if MAC else 'windows'}.{SEQUENCE}"
shutil.rmtree(DIST, ignore_errors=True)
DIST.mkdir()
(mac if MAC else windows)(pathlib.Path(sys.argv[1]).resolve())
(DIST / "VERSION").write_text(VERSION)
print("Hecho:", VERSION)
