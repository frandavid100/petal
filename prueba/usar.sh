id=io.github.frandavid100.petal
foto() { import -window root "$1.png"; convert "$1.png" -resize 900x -quality 60 "$1.jpg"; echo "FOTO $1 $(base64 -w0 "$1.jpg")"; }
openbox & sleep 1
abrir() { flatpak run --socket=x11 --nosocket=wayland --filesystem="$HOME/Documentos" --env=LANGUAGE=es --env=GSK_RENDERER=cairo $id "$HOME/Documentos/prueba.pptx" > app.log 2>&1 & sleep 14; }
# De dónde viene el cierre: sin archivo, sin vídeo y con vídeo, en GNOME 51 y con el instalable en 50
probar() { echo "== $1"; shift; timeout 20 "$@" > uno.log 2>&1; echo "código $?"; grep -v -i mesa uno.log | tail -15; }
R="flatpak run --socket=x11 --nosocket=wayland --filesystem=$HOME/Documentos --env=GSK_RENDERER=cairo"
F=$HOME/Documentos/sin.pptx
probar 'sin accesibilidad' $R --env=GTK_A11Y=none $id $F
echo '== pila'
timeout 200 $R --devel --env=GTK_A11Y=atspi --command=gdb $id -batch -ex run -ex 'bt 45' --args ${BINARIO:-/app/bin/petal} $F 2>&1 | grep -vE '^\[(New|Thread)|warning|debuginfod' | tail -60 | cut -c1-260
if [ -n "$SOLO" ]; then exit; fi
abrir; foto abierta
flatpak ps --columns=application,runtime
xdotool search --class petal getwindowclassname 2>/dev/null | sort -u
if [ -f ../prueba/pasos.sh ]; then . ../prueba/pasos.sh; fi
flatpak kill $id; sleep 2
grep -v -i "dconf\|portal" app.log | head -30
