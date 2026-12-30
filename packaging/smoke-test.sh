#!/usr/bin/env bash
# Abre una presentación en el Flatpak instalado, la edita, la guarda, la presenta y mira el
# archivo. Arrancar sin nada no basta: la 0.1.0-alpha.1 se cerraba al abrir un archivo aquí,
# donde no hay servicio de accesibilidad.
# Uso: xvfb-run -s '-screen 0 1280x840x24' dbus-run-session -- packaging/smoke-test.sh
set -euo pipefail
id=io.github.frandavid100.petal
folder=$(mktemp -d "$HOME/petal-XXXX")
deck=$folder/prueba.pptx
python3 - "$deck" <<'FIN'
import sys
from pptx import Presentation
from pptx.util import Inches, Pt
deck = Presentation()
slide = deck.slides.add_slide(deck.slide_layouts[5])
slide.shapes.title.text = "Prueba"
box = slide.shapes.add_textbox(Inches(0.6), Inches(3.4), Inches(9), Inches(1))
run = box.text_frame.paragraphs[0].add_run()
run.text, run.font.size = "Una frase corriente", Pt(40)
deck.save(sys.argv[1])
FIN
# La misma, con contraseña.
locked=$folder/protegida.pptx
crypt() { python3 "$folder/crypt.py" "$@"; }
cat > "$folder/crypt.py" <<'FIN'
import sys
import msoffcrypto
from msoffcrypto.format.ooxml import OOXMLFile
action, source, target = sys.argv[1:]
if action == "cerrar":
    OOXMLFile(open(source, "rb")).encrypt("secreto", open(target, "wb"))
else:
    file = msoffcrypto.OfficeFile(open(source, "rb"))
    assert file.is_encrypted(), "se ha guardado sin contraseña"
    file.load_key(password="secreto")
    file.decrypt(open(target, "wb"))
FIN
crypt cerrar "$deck" "$locked"

alive() { flatpak ps --columns=application | grep -qx "$id" || { echo "Petal se ha cerrado: $1"; exit 1; }; }
start() {
  flatpak run --socket=x11 --nosocket=wayland --filesystem="$folder" --env=LANGUAGE=es \
    --env=GSK_RENDERER=cairo "$id" "$1" &
  sleep 15
  alive "al abrir"
}
use() {
  # El cuadro de texto queda en el centro de la ventana, que se abre siempre igual.
  xdotool mousemove 569 451 sleep 0.4 click --repeat 2 --delay 120 1 sleep 1.5 key End
  xdotool type --delay 90 " editada"
  sleep 1.5
  import -window root "$1"
  xdotool key Escape key ctrl+s sleep 4 key F5 sleep 4 key Escape sleep 2
  alive "al editar, guardar o presentar"
  flatpak kill "$id"
  sleep 2
}
check() {
  python3 - "$1" <<'FIN'
import sys
from pptx import Presentation
text = [s.text_frame.text for s in Presentation(sys.argv[1]).slides[0].shapes]
assert text == ["Prueba", "Una frase corriente editada"], text
print("Guardado:", text)
FIN
}
# Sin gestor de ventanas en marcha, la ventana sale en otro sitio y sin el teclado.
openbox &
timeout 30 sh -c 'until xdotool get_desktop; do sleep 0.2; done' >/dev/null 2>&1
start "$deck"
use dist-captura.png
check "$deck"

start "$locked"
xdotool type --delay 90 "secreto"
xdotool key Return sleep 5
use dist-captura-contrasena.png
crypt abrir "$locked" "$folder/abierta.pptx"
check "$folder/abierta.pptx"
if [ -n "${VER_CAPTURA:-}" ]; then
  # La ventana de atajos, para verla sin bajar el artefacto.
  start "$deck"
  xdotool key ctrl+question sleep 3
  import -window root "$folder/atajos.png"
  base64 -w 4000 "$folder/atajos.png" | sed 's/^/CAPTURA atajos /'
  flatpak kill "$id"
fi

# Archivos hechos a propósito para bloquear la app o agotar la memoria. El nombre sale en el
# título cuando la presentación se ha abierto; la 0.1.0-alpha.4 no llegaba.
tar -xJf "$(dirname "$0")/hostile.tar.xz" -C "$folder"
# Y después tiene que acabar de dibujarla: con la 0.1.0-alpha.5, dos de ellas tardaban minutos.
busy() { ps -C petal -o cputimes= | awk '{ total += $1 } END { print total + 0 }'; }
idle() {
  local before now
  before=$(busy)
  for _ in $(seq 15); do
    sleep 4
    now=$(busy)
    [ $((now - before)) -le 1 ] && return
    before=$now
  done
  return 1
}
for name in smartart-bucles smartart-texto smartart-repetido texto-enorme dibujos-sobre-graficos; do
  start "$folder/$name.pptx"
  timeout 30 sh -c "until xdotool search --onlyvisible --class petal getwindowname 2>/dev/null | grep -q '^$name'; do sleep 1; done" \
    || { echo "Petal no abre $name"; exit 1; }
  idle || { echo "Petal no acaba de dibujar $name"; exit 1; }
  echo "Abierto: $name"
  flatpak kill "$id"
  sleep 2
done
rm -r "$folder"
