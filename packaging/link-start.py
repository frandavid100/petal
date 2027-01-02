#!/usr/bin/env python3
"""Enlaza Petal con lo que usa al arrancar y al trabajar todo junto, para que ocupe menos memoria.

El sistema carga el programa por trozos. Con las funciones en el orden de siempre, las que se usan
están repartidas por todo el archivo y se acaba cargando casi entero.

Se usa como enlazador, en Linux x86_64 (con lld, el que usa Rust ahí):
  CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=$PWD/packaging/link-start.py cargo build --release
La lista de funciones se rehace con packaging/record-start.py."""
import os
import subprocess
import sys
import tempfile
from pathlib import Path

LIST = Path(__file__).resolve().parent / "start-functions.txt"


def functions(files):
    """El nombre que usa el enlazador y el que se puede leer, que no cambia de una compilación a otra."""

    def names(*options):
        done = subprocess.run(["nm", "--defined-only", *options, *files], capture_output=True, text=True)
        lines = (line.split(" ", 2) for line in done.stdout.splitlines())
        return [line[1:] for line in lines if len(line) == 3]

    pairs = zip(names(), names("-C"), strict=True)
    return [(real, clear) for (kind, real), (_, clear) in pairs if kind in "tTwW"]


def main(args):
    output = args[args.index("-o") + 1] if "-o" in args else ""
    tests = any(Path(arg).name.startswith("libtest-") for arg in args)
    if tests or Path(output).name.split("-")[0] != "petal":
        os.execvp("cc", ["cc", *args])
    wanted = {name: place for place, name in enumerate(LIST.read_text().splitlines())}
    files = [arg for arg in args if arg.endswith((".o", ".rlib"))]
    chosen = sorted((wanted[clear], real) for real, clear in functions(files) if clear in wanted)
    found = len({place for place, _ in chosen})
    print(f"{found} de las {len(wanted)} funciones de la lista")
    if found * 2 < len(wanted):
        sys.exit("La lista se ha quedado vieja: packaging/record-start.py")
    with tempfile.NamedTemporaryFile("w", suffix=".txt") as order:
        order.write("\n".join(real for _, real in chosen))
        order.flush()
        # La tabla de direcciones por ajustar al arrancar, comprimida: pide glibc 2.36, que GNOME 51 tiene.
        ordered = ["-Wl,-z,pack-relative-relocs", f"-Wl,--symbol-ordering-file={order.name}", "-Wl,--no-warn-symbol-ordering"]
        done = subprocess.run(["cc", *args, *ordered]).returncode
    sys.exit(done)


main(sys.argv[1:])
