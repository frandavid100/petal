raton() { xdotool mousemove $1 $2; sleep .4; xdotool click ${3:-1}; sleep 1.5; }
raton 233 782; sleep 4; foto revision
raton 119 782
xdotool mousemove 569 451; sleep .4; xdotool click --repeat 2 --delay 120 1; sleep 1.5
xdotool key End; xdotool type --delay 90 ' editada'; sleep 1.5; foto editando
xdotool key Escape; xdotool key ctrl+s; sleep 4; foto guardada
xdotool key F5; sleep 4; foto presentando; xdotool key Right; sleep 2; raton 640 460; sleep 3; foto video1; sleep 3; foto video2; flatpak ps --columns=application; xdotool key Escape; sleep 2
flatpak kill $id; sleep 3
python3 - <<'P'
import os
from pptx import Presentation
p=Presentation(os.path.expanduser('~/Documentos/prueba.pptx'))
print('GUARDADO', [s.text_frame.text for s in p.slides[0].shapes])
P
abrir; foto reabierta
find ~/.var/app/$id -type f | head -20
# La protegida con contraseña.
flatpak kill $id; sleep 3
abrir protegida; foto contrasena
xdotool type --delay 90 secreto; xdotool key Return; sleep 6; foto protegida
xdotool mousemove 569 451; sleep .4; xdotool click --repeat 2 --delay 120 1; sleep 1.5
xdotool key End; xdotool type --delay 90 ' editada'; sleep 1.5
xdotool key Escape; xdotool key ctrl+s; sleep 5; xdotool key F5; sleep 4; foto presentada; xdotool key Escape; sleep 2
python3 - <<'P'
import os, io, msoffcrypto
from pptx import Presentation
f=msoffcrypto.OfficeFile(open(os.path.expanduser('~/Documentos/protegida.pptx'),'rb'))
assert f.is_encrypted(); f.load_key(password='secreto'); b=io.BytesIO(); f.decrypt(b)
print('GUARDADO CON CONTRASEÑA', [s.text_frame.text for s in Presentation(b).slides[0].shapes])
P
