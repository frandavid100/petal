#!/usr/bin/env python3
"""Arranca Petal desde su paquete, sin nada de lo instalado para compilarlo, y lo comprueba.

Uso: packaging/test-package.py EJECUTABLE MUESTRAS
"""
import base64
import os
import pathlib
import subprocess
import sys
import tempfile

program, samples = (pathlib.Path(a).resolve() for a in sys.argv[1:3])
clips = sorted(samples.iterdir())
clips.insert(0, samples / "h264.mp4")
# Presentaciones hechas a propósito para bloquear la app al abrirlas.
clips += sorted(samples.with_name("hostile").glob("*.pptx"))
keep = ("SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "TEMP", "TMP", "USERPROFILE", "USERNAME", "HOME", "USER", "TMPDIR")
clean = {k: v for k, v in os.environ.items() if k.upper() in keep}
if os.name == "nt":
    clean["PATH"] = os.path.join(os.environ["SYSTEMROOT"], "System32")
else:
    clean |= {"PATH": "/usr/bin:/bin", "DYLD_PRINT_LIBRARIES": "1"}
failed = False
for language, word in (("es", "En blanco"), ("en", "Blank")):
    folder = pathlib.Path(tempfile.mkdtemp(prefix=f"petal ñ {language} "))
    env = clean | {"LANGUAGE": language, "GSK_RENDERER": "cairo"}
    if os.name == "nt":
        env |= {"APPDATA": str(folder / "a"), "LOCALAPPDATA": str(folder / "l")}
    command = [str(program), "--check-package", str(folder), *map(str, clips)]
    try:
        done = subprocess.run(command, env=env, capture_output=True, timeout=400)
        text, code = (done.stdout + done.stderr).decode("utf-8", "replace"), done.returncode
    except subprocess.TimeoutExpired as late:
        text, code = ((late.stdout or b"") + (late.stderr or b"")).decode("utf-8", "replace"), "tiempo agotado"
    lines = text.splitlines()
    outside = [line for line in lines if "/opt/homebrew" in line or "/usr/local/" in line]
    print(f"--- {language}: {code}")
    print("\n".join([line for line in lines if not line.startswith("dyld[")] + outside), flush=True)
    good = code == 0 and "PETAL_PACKAGE_OK" in text and word in text and not outside
    failed |= not good
    for name in ("ventana", "atajos"):
        picture = folder / f"{name}.png"
        if picture.exists() and os.environ.get("VER_CAPTURA"):
            # Los artefactos no se pueden bajar desde los hilos del proyecto; el registro, sí.
            data = base64.b64encode(picture.read_bytes()).decode()
            for i in range(0, len(data), 4000):
                print(f"CAPTURA {name}-{language} {data[i:i + 4000]}")
sys.exit(failed)
