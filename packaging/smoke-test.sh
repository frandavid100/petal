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
alive() { flatpak ps --columns=application | grep -qx "$id" || { echo "Petal se ha cerrado: $1"; exit 1; }; }
openbox &
flatpak run --socket=x11 --nosocket=wayland --filesystem="$folder" --env=LANGUAGE=es \
  --env=GSK_RENDERER=cairo "$id" "$deck" &
sleep 15
alive "al abrir"
# El cuadro de texto queda en el centro de la ventana, que se abre siempre igual.
xdotool mousemove 569 451 sleep 0.4 click --repeat 2 --delay 120 1 sleep 1.5 key End
xdotool type --delay 90 " editada"
sleep 1.5
import -window root dist-captura.png
xdotool key Escape key ctrl+s sleep 4 key F5 sleep 4 key Escape sleep 2
alive "al editar, guardar o presentar"
flatpak kill "$id"
python3 - "$deck" <<'FIN'
import sys
from pptx import Presentation
text = [s.text_frame.text for s in Presentation(sys.argv[1]).slides[0].shapes]
assert text == ["Prueba", "Una frase corriente editada"], text
print("Guardado:", text)
FIN
