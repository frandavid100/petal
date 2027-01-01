"""El texto que lee un lector de pantalla de Windows: text.py APP.EXE "TECLAS PREVIAS" [ARCHIVO]
Usa la misma vía que NVDA y el Narrador (UI Automation por COM)."""
import ctypes, faulthandler, os, subprocess, sys, time
sys.coinit_flags = 0  # sin esto, los avisos no llegan
import comtypes, comtypes.client
faulthandler.enable()
sys.stdout.reconfigure(encoding="utf-8", line_buffering=True)
comtypes.client.GetModule("UIAutomationCore.dll")
from comtypes.gen import UIAutomationClient as U
uia = comtypes.client.CreateObject("{ff48dba4-60ef-4201-aa87-54103eef594e}", interface=U.IUIAutomation)
user32 = ctypes.windll.user32
said = []
class Live(comtypes.COMObject):
    _com_interfaces_ = [U.IUIAutomationEventHandler]
    def HandleAutomationEvent(self, sender, event):
        try: said.append(sender.CurrentName)
        except Exception as e: said.append(f"error {e}")
KEYS = {"HOME": 0x24, "END": 0x23, "LEFT": 0x25, "RIGHT": 0x27, "UP": 0x26, "DOWN": 0x28, "ENTER": 13, "TAB": 9, "F2": 0x71, "ESC": 27, "NEXT": 0x22, "PRIOR": 0x21}
def key(vk, up=False):
    ext = 1 if vk in range(0x21, 0x29) else 0
    user32.keybd_event(vk, user32.MapVirtualKeyW(vk, 0), ext | (2 if up else 0), 0)
def press(name, wait=.6):
    mods = {"^": 0x11, "+": 0x10}
    held = []
    while name[0] in mods and len(name) > 1: held.append(mods[name[0]]); name = name[1:]
    vk = KEYS.get(name) or ord(name.upper())
    for m in held: key(m)
    key(vk); key(vk, True)
    for m in reversed(held): key(m, True)
    time.sleep(wait)
def typed(text):
    for c in text: press("+" + c if c.isupper() else c, .12)
def pattern():
    f = uia.GetFocusedElement()
    p = f.GetCurrentPattern(U.UIA_TextPatternId)
    return f, (p.QueryInterface(U.IUIAutomationTextPattern) if p else None)
def show(what):
    out = []
    try:
        f, p = pattern(); name = f.CurrentName
        if p:
            sel = p.GetSelection()
            if sel.Length:
                r = sel.GetElement(0); out.append(f"elegido «{r.GetText(40)}»")
                for u, n in ((0, "letra"), (2, "palabra"), (3, "línea")):
                    c = r.Clone(); c.ExpandToEnclosingUnit(u); out.append(f"{n} {c.GetText(70)!r}")
            else: out.append("sin selección")
        else: out.append("SIN TEXTO")
    except Exception as e: name = "?"; out.append(f"error {e}")
    heard = said[:]; said.clear()
    print(f"  {what} -> «{name}» {', '.join(out)}. Avisos: {heard}")
class Mem(ctypes.Structure):
    _fields_ = [("cb", ctypes.c_uint32), ("f", ctypes.c_uint32)] + [(n, ctypes.c_size_t) for n in "abcdefghi"]
def cpu(h):
    t = [ctypes.c_uint64() for _ in range(4)]
    ctypes.windll.kernel32.GetProcessTimes(ctypes.c_void_p(h), *map(ctypes.byref, t))
    return (t[2].value + t[3].value) / 1e4
exe, before, *doc = sys.argv[1:]
app = subprocess.Popen([exe, *doc]); h = int(app._handle)
hwnd = 0
def find(w, _):
    global hwnd
    pid = ctypes.c_uint32(); user32.GetWindowThreadProcessId(w, ctypes.byref(pid))
    if pid.value == app.pid and user32.IsWindowVisible(w): hwnd = w
    return True
find = ctypes.WINFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p)(find)
for _ in range(60):
    time.sleep(1); user32.EnumWindows(find, 0)
    if hwnd or app.poll() is not None: break
time.sleep(8 if not doc else 25)
def measure(what):
    a = cpu(h)
    for _ in range(15): press("x", .5)
    time.sleep(1); b = cpu(h)
    for _ in range(15): press("LEFT", .5)
    time.sleep(1); c = cpu(h)
    print(f"  TIEMPO {what}: por letra {(b-a)/15:.0f} ms, por flecha {(c-b)/15:.0f} ms")
user32.SetForegroundWindow(hwnd); time.sleep(1); press("ESC", 2)
for k in before.split(): press(k, 1)
if not doc: typed("Hello world"); press("ENTER"); typed("Second line"); press("^HOME")
measure("sin lector")
window = uia.ElementFromHandle(hwnd)
print("  elementos:", window.FindAll(U.TreeScope_Descendants, uia.CreateTrueCondition()).Length); time.sleep(2)
live = Live()
uia.AddAutomationEventHandler(U.UIA_LiveRegionChangedEventId, window, U.TreeScope_Subtree, None, live)
user32.SetForegroundWindow(hwnd); time.sleep(1)
show("al abrir")
if not doc:
    try: print("  TODO:", repr(pattern()[1].DocumentRange.GetText(-1)))
    except Exception as e: print("  TODO: error", e)
for k in "^HOME RIGHT ^RIGHT DOWN HOME +RIGHT +END RIGHT ^B ^B ESC ESC NEXT PRIOR".split(): press(k); show(k)
measure("con lector")
m = Mem(); m.cb = ctypes.sizeof(m); ctypes.windll.psapi.GetProcessMemoryInfo(ctypes.c_void_p(h), ctypes.byref(m), m.cb)
print(f"  MEMORIA {m.i/2**20:.0f} MB. CERRADA SOLA: {app.poll()}")
app.kill(); time.sleep(2)
