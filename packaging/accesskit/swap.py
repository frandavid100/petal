"""Cambia el GTK de una app de Mac ya empaquetada: swap.py APP.app BIBLIOTECA"""
import os, pathlib, shutil, subprocess, sys
app, new = map(pathlib.Path, sys.argv[1:])
old = next(app.rglob("libgtk-4.1.dylib"))
run = lambda *a: subprocess.run(a, check=True, capture_output=True, text=True).stdout
deps = lambda f: [l.split()[0] for l in run("otool", "-L", f).splitlines()[1:]]
there = {os.path.basename(d): d for d in deps(old)}
mine = old.parent / "nueva.dylib"
shutil.copy(new, mine)
mine.chmod(0o755)
for d in deps(mine):
    if d.startswith("/opt/") or d.startswith("@rpath"):
        base = os.path.basename(d)
        if base not in there:
            print("no estaba:", d)
            continue
        run("install_name_tool", "-change", d, there[base], mine)
run("install_name_tool", "-id", run("otool", "-D", old).splitlines()[-1], mine)
mine.replace(old)
subprocess.run(["codesign", "--force", "--deep", "--sign", "-", app], check=True)
