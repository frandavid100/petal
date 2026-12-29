#!/usr/bin/env python3
"""Reúne las licencias de las bibliotecas de Rust que lleva el ejecutable.

Uso: packaging/licenses.py CARPETA
"""
import json
import pathlib
import shutil
import subprocess
import sys

out = pathlib.Path(sys.argv[1])
command = ["cargo", "metadata", "--locked", "--format-version=1"]
rustc = subprocess.check_output(["rustc", "-vV"], text=True)
host = next(line.split()[1] for line in rustc.splitlines() if line.startswith("host:"))
command.append(f"--filter-platform={host}")
data = json.loads(subprocess.check_output(command))
used = {node["id"] for node in data["resolve"]["nodes"]}
summary = []
for package in sorted(data["packages"], key=lambda p: (p["name"], p["version"])):
    if package["id"] not in used or package["name"] == "petal":
        continue
    name = f"{package['name']}-{package['version']}"
    summary.append(f"{name}: {package['license'] or 'ver su licencia'} {package['repository'] or ''}")
    # En los repositorios con varias bibliotecas, la licencia está en la raíz.
    folder = pathlib.Path(package["manifest_path"]).parent
    for place in [folder, *folder.parents][:4]:
        files = [f for f in place.iterdir() if f.is_file()]
        kinds = ("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")
        files = [f for f in files if f.name.upper().startswith(kinds)]
        if files:
            (out / name).mkdir(parents=True, exist_ok=True)
            for file in files:
                shutil.copyfile(file, out / name / file.name)
            break
        if (place / ".git").exists() or package["source"] and "registry" in package["source"]:
            break
(out / "LIBRARIES.txt").write_text("\n".join(summary) + "\n", encoding="utf-8")
print(f"{len(summary)} bibliotecas, {sum(p.is_dir() for p in out.iterdir())} con su licencia")
