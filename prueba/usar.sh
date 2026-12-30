id=io.github.frandavid100.petal
foto() { import -window root "$1.png"; convert "$1.png" -resize 900x -quality 60 "$1.jpg"; echo "FOTO $1 $(base64 -w0 "$1.jpg")"; }
openbox & sleep 1
abrir() { local f=${1:-prueba}; flatpak run --socket=x11 --nosocket=wayland --filesystem="$HOME/Documentos" --env=LANGUAGE=es --env=GSK_RENDERER=cairo $id "$HOME/Documentos/$f.pptx" > app.log 2>&1 & sleep 14; }
abrir; foto abierta
flatpak ps --columns=application,runtime
xdotool search --class petal getwindowclassname 2>/dev/null | sort -u
if [ -f ../prueba/pasos.sh ]; then . ../prueba/pasos.sh; fi
flatpak kill $id; sleep 2
grep -v -i "dconf\|portal" app.log | head -30
# Los archivos que bloqueaban la alpha.4.
tar -xJf ../prueba/hostile.tar.xz -C ~/Documentos
for f in smartart-bucles smartart-texto dibujos-sobre-graficos; do
  abrir $f; echo "TITULO $(xdotool search --onlyvisible --class petal getwindowname)"; flatpak kill $id; sleep 2
done
