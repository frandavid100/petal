#!/usr/bin/env python3
"""Jornadas largas de trabajo con Petal y presentaciones de verdad, para cada beta y cada candidata.

    tools/workday.py CARPETA_O_LISTA... --minutes 120 [--workers 3] [--seed 1] [--out /tmp/jornada]

Cada puesto tiene su pantalla (Xvfb y openbox) y maneja la app con el teclado y el ratón (xdotool): lo que
hace está en src/workday.rs. De vez en cuando la corta a la fuerza, a veces mientras guarda, y la vuelve a
abrir para ver qué se recupera. Al final resume los fallos, los cierres, las paradas y la memoria.

Hacen falta xvfb, openbox, xdotool, dbus y, para la traza de un cierre, gdb. Trabaja con copias: los
originales no se tocan. Conviene usar el GTK del paquete: un contenedor de Ubuntu 26.10 con libgtk-4-1,
libadwaita-1-0 y lo anterior, `cargo test --no-run` fuera y --program con el ejecutable dentro.

Con --haste 25 abre y cierra muy deprisa mientras el ratón se mueve al azar: encuentra cierres raros."""
import argparse, collections, json, os, pathlib, random, re, resource, signal, subprocess, sys, threading, time

ROOT = pathlib.Path(__file__).resolve().parent.parent
NOISE = re.compile(r"CRITICAL|WARNING|panicked|BLOQUEO|^petal: ", re.I)
STARTED = []


def build():
    """Compila las pruebas y dice dónde queda el ejecutable."""
    made = subprocess.run(["cargo", "test", "--no-run", "--message-format=json"], cwd=ROOT, stdout=subprocess.PIPE, check=True)
    for line in made.stdout.splitlines():
        found = json.loads(line)
        if found.get("executable") and found["target"]["name"] == "petal":
            return found["executable"]
    sys.exit("no se ha encontrado el ejecutable de las pruebas")


def decks(places):
    found = []
    for place in map(pathlib.Path, places):
        if place.is_dir():
            found += sorted(p for p in place.rglob("*") if p.suffix.lower() in (".pptx", ".ppt"))
        elif place.suffix.lower() in (".pptx", ".ppt"):
            found.append(place)
        else:
            found += [pathlib.Path(line) for line in place.read_text().splitlines() if line]
    return found


def events(path, start):
    try:
        with open(path, errors="replace") as log:
            log.seek(start)
            text = log.read()
    except FileNotFoundError:
        return [], start
    text = text[: text.rfind("\n") + 1]
    return [event for event in map(read_line, text.splitlines()) if event], start + len(text.encode())


def read_line(line):
    """Lo que dice una línea. Un cierre forzado puede dejar una a medias, pegada a la siguiente."""
    try:
        return json.loads(line)
    except json.JSONDecodeError:
        return None


def cores():
    resource.setrlimit(resource.RLIMIT_CORE, (resource.getrlimit(resource.RLIMIT_CORE)[1],) * 2)


def stop(*_):
    """Si se corta antes de tiempo, no deja nada abierto: otra tanda usaría las mismas pantallas."""
    for process in STARTED:
        try:
            os.killpg(process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
    os._exit(1)


def worker(number, program, options):
    dice = random.Random(options.seed * 1000 + number)
    folder = options.out / str(number)
    for name in ("files", "config", "data", "cache"):
        (folder / name).mkdir(parents=True)
    display = f":{options.display + number}"
    env = dict(
        os.environ, DISPLAY=display, LANGUAGE="en", LANG="C.UTF-8", GSETTINGS_BACKEND="memory", NO_AT_BRIDGE="1", GTK_A11Y="none",
        GDK_BACKEND="x11", RUST_BACKTRACE="1", XDG_CONFIG_HOME=str(folder / "config"), XDG_DATA_HOME=str(folder / "data"),
        XDG_CACHE_HOME=str(folder / "cache"), PETAL_DAY_FILES=str(options.out / "files.txt"), PETAL_DAY_FOLDER=str(folder / "files"),
        DECKCRAFT_DICTIONARIES=str(ROOT / "data/dictionaries"),
    )
    env.pop("WAYLAND_DISPLAY", None)
    quiet = dict(stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    screen = [subprocess.Popen(["Xvfb", display, "-screen", "0", "1280x840x24"], start_new_session=True, **quiet)]
    time.sleep(1)
    screen.append(subprocess.Popen(["openbox"], env=env, start_new_session=True, **quiet))
    STARTED.extend(screen)
    time.sleep(1)
    if options.haste:
        # El primer aviso de GLib corta ahí mismo, para que la traza diga quién ha sido.
        env.update(PETAL_DAY_HASTE="1", G_DEBUG="fatal-criticals")
    log, seen, end, run = folder / "files/log.jsonl", 0, time.time() + options.minutes * 60, 0
    notes = open(folder / "runs.jsonl", "w")
    done = threading.Event()
    if options.haste:
        threading.Thread(target=jostle, args=(env.copy(), random.Random(number), done)).start()
    while time.time() < end - 20:
        run += 1
        left = min(end - time.time(), options.haste or 1e9)
        env.update(PETAL_DAY_SEED=str(options.seed * 1_000_000 + number * 1000 + run), PETAL_DAY_SECONDS=str(int(left)))
        # Cuándo se corta; la última vez se deja acabar.
        cut = time.time() + dice.uniform(60, 60 * options.cut)
        cut = cut if cut < end - 60 and not options.haste else None
        saving = dice.random() < 0.5
        errors = open(folder / f"{run}.txt", "wb")
        app = subprocess.Popen(
            ["dbus-run-session", "--", program, "workday::a_day_of_work", "--exact", "--ignored", "--nocapture"],
            env=env, stdout=errors, stderr=errors, start_new_session=True, cwd=folder, preexec_fn=cores,
        )
        STARTED.append(app)
        killed, top = False, 0
        while app.poll() is None:
            time.sleep(0.02 if cut and time.time() > cut else 0.5)
            new, seen = events(log, seen)
            top = max(top, memory(app.pid))
            # La mitad de las veces, justo mientras guarda.
            due = cut and time.time() > cut
            if due and (not saving or any("saving" in e for e in new) or time.time() > cut + 90):
                time.sleep(dice.uniform(0, 0.15) if saving else 0)
                killed = True
                os.killpg(app.pid, signal.SIGKILL)
                app.wait()
            elif time.time() > end + 300:
                os.killpg(app.pid, signal.SIGKILL)
                app.wait()
        errors.close()
        # El corte puede pillar una tecla a medio pulsar, y seguiría escribiendo en la próxima.
        subprocess.run(["xdotool", "keyup", *map(str, range(9, 136)), "mouseup", "1"], env=env, **quiet)
        if app.returncode and not killed:
            dump(folder, run, program)
        text = (folder / f"{run}.txt").read_text(errors="replace")
        told = collections.Counter(re.sub(r"\d{3,}|0x[0-9a-f]+", "N", l)[:220] for l in text.splitlines() if NOISE.search(l))
        notes.write(json.dumps(dict(run=run, code=app.returncode, killed=killed, top=top, told=told), ensure_ascii=False) + "\n")
        notes.flush()
    done.set()
    for process in reversed(screen):
        process.terminate()


def jostle(env, dice, done):
    """Mueve el ratón sin parar, sobre todo por las pestañas: pulsa, arrastra, cierra con el botón del medio."""
    while not done.is_set():
        over = dice.random() < 0.7
        action = dice.choice([["mousedown", "1"]] + [["mouseup", "1"]] * 2 + [["click", "2"], ["click", "4"]] + [[]] * 6)
        place = [str(dice.randrange(1280)), str(dice.randrange(45, 90) if over else dice.randrange(840))]
        subprocess.run(["xdotool", "mousemove", *place, *action], env=env, stderr=subprocess.DEVNULL)
        time.sleep(dice.uniform(0, 0.08))


def dump(folder, run, program):
    """Guarda el volcado de un cierre y su traza: RUN.core y RUN.trace.txt."""
    cores = sorted(folder.glob("core*"), key=lambda p: p.stat().st_mtime)
    if not cores:
        return
    core = cores[-1].rename(folder / f"{run}.core")
    with open(folder / f"{run}.trace.txt", "w") as trace:
        command = ["gdb", "-q", "-batch", "-ex", "bt", "-ex", "info threads", "-ex", "thread apply all bt 25", program, str(core)]
        try:
            subprocess.run(command, stdout=trace, stderr=subprocess.STDOUT, timeout=600)
        except (OSError, subprocess.TimeoutExpired) as error:
            print(f"sin traza de {core}: {error}", file=sys.stderr)


def memory(group):
    """Lo que ocupa la app, en MiB."""
    best = 0
    for pid in subprocess.run(["pgrep", "-g", str(group)], capture_output=True, text=True).stdout.split():
        try:
            best = max(best, int(open(f"/proc/{pid}/statm").read().split()[1]) // 256)
        except (OSError, IndexError):
            pass
    return best


def report(out):
    wrong, stalls, runs, told = collections.defaultdict(list), [], [], collections.Counter()
    steps = files = saved = recovered = 0
    for folder in sorted(p for p in out.iterdir() if p.is_dir()):
        here = []
        for event in events(folder / "files/log.jsonl", 0)[0]:
            if "mal" in event:
                wrong[event["mal"]].append(event)
            if "stall" in event:
                stalls.append(event)
            if "memory" in event:
                here.append(f"{event['used']}/{event['memory']}")
            if event.get("start") and here:
                here.append("|")
            steps += event.get("steps", 0) if event.get("end") else 0
            files, saved, recovered = files + ("open" in event and "from" in event), saved + ("saved" in event), recovered + ("recovered" in event)
        print(f"puesto {folder.name}: memoria con todo cerrado (pedida/ocupada, en MiB):", *here)
        for line in open(folder / "runs.jsonl"):
            run = json.loads(line)
            runs.append((folder.name, run))
            told.update(run["told"])
    cut = sum(r["killed"] for _, r in runs)
    print(f"{files} presentaciones abiertas, {saved} guardados, {cut} cortes, {recovered} copias recuperadas")
    print("máximo de memoria:", max((r["top"] for _, r in runs), default=0), "MiB")
    crashed = [(n, r["run"], r["code"]) for n, r in runs if not r["killed"] and r["code"]]
    print("CIERRES:", crashed or "ninguno")
    print("paradas de más de un segundo:", len(stalls), *(f"\n  {s['stall']} ms, {s['file']}, tras {s['after']}" for s in sorted(stalls, key=lambda s: -s["stall"])[:8]))
    for what, all_ in sorted(wrong.items(), key=lambda w: -len(w[1])):
        print(f"MAL {len(all_):4} {what}")
        for event in all_[:3]:
            print("      ", event["file"], event["more"][:300].replace("\n", " / "))
    for line, count in told.most_common(15):
        print(f"{count:6} {line}")
    return not wrong and not crashed


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("places", nargs="*")
    parser.add_argument("--minutes", type=float, default=60)
    parser.add_argument("--workers", type=int, default=3)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--cut", type=float, default=12, help="como mucho, minutos entre dos cierres forzados")
    parser.add_argument("--haste", type=float, help="abre y cierra muy deprisa, arrancando de nuevo cada tantos segundos")
    parser.add_argument("--display", type=int, default=80)
    parser.add_argument("--out", type=pathlib.Path, default=pathlib.Path("/tmp/jornada"))
    parser.add_argument("--program", help="el ejecutable de las pruebas, si ya está compilado")
    parser.add_argument("--report", action="store_true", help="solo resume lo que ya hay")
    options = parser.parse_args()
    if not options.report:
        if options.out.exists():
            sys.exit(f"{options.out} ya existe")
        found = decks(options.places)
        if not found:
            sys.exit("no hay presentaciones")
        program = options.program or build()
        options.out.mkdir(parents=True)
        (options.out / "files.txt").write_text("\n".join(map(str, found)))
        signal.signal(signal.SIGTERM, stop)
        signal.signal(signal.SIGINT, stop)
        threads = [threading.Thread(target=worker, args=(n, program, options)) for n in range(options.workers)]
        [t.start() for t in threads]
        [t.join() for t in threads]
    sys.exit(0 if report(options.out) else 1)


if __name__ == "__main__":
    main()
