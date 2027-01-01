"""Que no se cierre ni se cuelgue: dura.py APP.EXE SEMILLA PASOS "TECLAS PREVIAS" [--sin]
Dos hebras preguntan por UI Automation todo lo que pregunta un lector mientras se teclean cosas difíciles."""
import ctypes, faulthandler, random, subprocess, sys, threading, time
sys.coinit_flags = 0
import comtypes, comtypes.client
faulthandler.enable()
sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)
comtypes.client.GetModule("UIAutomationCore.dll")
from comtypes.gen import UIAutomationClient as U
user32 = ctypes.windll.user32
exe, seed, steps, before = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
reader = "--sin" not in sys.argv
R = random.Random(seed)
asked = {}; hwnd = 0; stop = False
def note(k): asked[k] = asked.get(k, 0) + 1
def ask(n):
    comtypes.CoInitializeEx(0)
    uia = comtypes.client.CreateObject("{ff48dba4-60ef-4201-aa87-54103eef594e}", interface=U.IUIAutomation)
    rnd = random.Random(seed * 10 + n); every = None
    while not every:
        try: every = uia.CreateTrueCondition()
        except Exception: time.sleep(.2)
    def q(what, f, *a):
        try: r = f(*a); note(what); return r
        except Exception as e: note(f"{what}: {str(e)[:60]}")
    while not stop:
        w = q("ventana", uia.ElementFromHandle, hwnd)
        if not w: time.sleep(.3); continue
        found = q("elementos", w.FindAll, U.TreeScope_Descendants, every)
        els = [found.GetElement(rnd.randrange(found.Length)) for _ in range(6)] if found and found.Length else []
        for el in [q("foco", uia.GetFocusedElement)] * 4 + els:
            if not el: continue
            q("nombre", lambda: (el.CurrentName, el.CurrentControlType, el.CurrentBoundingRectangle.left))
            p = q("patrón", el.GetCurrentPattern, U.UIA_TextPatternId)
            if not p: continue
            p = p.QueryInterface(U.IUIAutomationTextPattern)
            d = q("documento", lambda: p.DocumentRange); s = q("selección", p.GetSelection)
            if not d: continue
            size = len(q("todo", d.GetText, -1) or "")
            rs = [d] + ([s.GetElement(0)] if s and s.Length else [])
            for r in rs:
                for unit in range(7):
                    c = q("copia", r.Clone)
                    if not c: continue
                    q("mover", c.Move, rnd.randrange(3), rnd.randint(-size - 2, size + 2)); q("ampliar", c.ExpandToEnclosingUnit, unit)
                    q("texto", c.GetText, rnd.choice((-1, 0, 5))); q("recuadros", c.GetBoundingRectangles)
                    q("atributo", c.GetAttributeValue, rnd.choice((U.UIA_FontNameAttributeId, U.UIA_IsReadOnlyAttributeId, U.UIA_CultureAttributeId)))
                    q("extremo", c.MoveEndpointByUnit, rnd.randrange(2), rnd.randrange(7), rnd.randint(-9, 9)); q("comparar", c.CompareEndpoints, 0, d, 1)
                    if rnd.random() < .03: q("elegir", c.Select)
                    if rnd.random() < .1: q("buscar", c.FindText, "a", 0, 1)
KEYS = {"HOME": 0x24, "END": 0x23, "LEFT": 0x25, "RIGHT": 0x27, "UP": 0x26, "DOWN": 0x28, "ENTER": 13, "TAB": 9, "F2": 0x71, "F6": 0x75, "F10": 0x79, "ESC": 27, "BACK": 8, "DEL": 0x2E, "SPACE": 32}
def key(vk, up=False): user32.keybd_event(vk, user32.MapVirtualKeyW(vk, 0), (1 if vk in range(0x21, 0x2f) else 0) | (2 if up else 0), 0)
def press(name, wait=.04):
    held = []
    while name[0] in "^+" and len(name) > 1: held.append({"^": 0x11, "+": 0x10}[name[0]]); name = name[1:]
    vk = KEYS.get(name) or ord(name.upper())
    for m in held: key(m)
    key(vk); key(vk, True)
    for m in reversed(held): key(m, True)
    time.sleep(wait)
class KI(ctypes.Structure): _fields_ = [("vk", ctypes.c_ushort), ("scan", ctypes.c_ushort), ("flags", ctypes.c_ulong), ("time", ctypes.c_ulong), ("extra", ctypes.c_void_p)]
class IN(ctypes.Structure): _fields_ = [("type", ctypes.c_ulong), ("ki", KI), ("pad", ctypes.c_ubyte * 8)]
def typed(text):
    units = memoryview(text.encode("utf-16-le")).cast("H")
    for u in units:
        for flag in (4, 6):
            i = IN(1, KI(0, u, flag, 0, None)); user32.SendInput(1, ctypes.byref(i), ctypes.sizeof(IN))
        time.sleep(.01)
T = ["😀", "👩‍👩‍👧‍👦", "🇪🇸🇫🇷", "e\u0301\u0302\u0323", "漢字かな", "שלום", "مرحبا", "a" * 40, "\u200d\u200b", "𝔘𝔫𝔦", "hola que tal ", "ñandú", "\u00a0", "z" + "\u0301" * 12]
K = "ENTER BACK DEL LEFT RIGHT UP DOWN HOME END ^HOME ^END +LEFT +RIGHT +UP +DOWN ^+HOME ^+END ^LEFT ^RIGHT ^a ^b ^z ^+z ^x ^v ^c".split()
M = "TAB +TAB F6 F10 ESC ESC SPACE DOWN UP TAB".split()
def launch():
    global hwnd
    app = subprocess.Popen([exe], stdout=open('salida.txt', 'a'), stderr=subprocess.STDOUT, env={**__import__('os').environ, 'RUST_BACKTRACE': 'full'}); hwnd = 0
    def find(w, _):
        global hwnd
        pid = ctypes.c_uint32(); user32.GetWindowThreadProcessId(w, ctypes.byref(pid))
        if pid.value == app.pid and user32.IsWindowVisible(w): hwnd = w
        return True
    cb = ctypes.WINFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p)(find)
    for _ in range(60):
        time.sleep(1); user32.EnumWindows(cb, 0)
        if hwnd or app.poll() is not None: break
    time.sleep(6); user32.SetForegroundWindow(hwnd); time.sleep(1); press("ESC", 1)
    for k in before.split(): press(k, 1)
    return app
app = launch(); reopened = 0; log = []; worst = 0; focus_was = None; open("salida.txt", "w").close()
if reader:
    for n in range(2): threading.Thread(target=ask, args=(n,), daemon=True).start()
result = "AGUANTA"
for i in range(steps):
    r = R.random()
    if r < .35: t = R.choice(T); log.append(t); typed(t)
    elif r < .40: log.append("vaciar"); press("^a"); press("DEL")
    elif r < .46: log.append("pestaña"); press("^n", .6); typed("x😀"); press("^w", .6); press("TAB", .2); press("ENTER" if R.random() < .5 else "ESC", .2)
    elif r < .55: k = [R.choice(M) for _ in range(R.randint(1, 5))]; log.append(k); [press(x) for x in k]; press("ESC"); press("ESC")
    else: k = [R.choice(K) for _ in range(R.randint(1, 4))]; log.append(k); [press(x) for x in k]
    focus_was = dict(list(asked.items())[-3:])
    a = time.time(); ok = user32.SendMessageTimeoutW(ctypes.c_void_p(hwnd), 0, 0, 0, 2, 20000, None); worst = max(worst, time.time() - a)
    if app.poll() is not None:
        if app.returncode == 0 and reopened < 5: reopened += 1; log.append("reabrir"); app = launch(); continue
        result = f"CERRADA con {app.returncode:#x} en {i}: {log[-10:]}"; break
    if not ok: result = f"COLGADA en {i}: {log[-10:]}"; break
stop = True; time.sleep(1)
print(f"  {'con' if reader else 'sin'} lector, semilla {seed}: {result}. Abierta otra vez {reopened}; espera más larga {worst:.1f} s")
if reader:
    good = {k: v for k, v in asked.items() if ":" not in k}; bad = sorted(((v, k) for k, v in asked.items() if ":" in k), reverse=True)
    print("   preguntas", good); print("   errores", bad[:6])
app.kill(); time.sleep(2)
if not result.startswith("AGUANTA"):
    print("   FOCO ", focus_was); print(open("salida.txt", encoding="utf-8", errors="replace").read()[-9000:])
