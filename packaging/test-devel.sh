#!/usr/bin/env bash
# La versión publicada y la de prueba están abiertas a la vez, y la de prueba no abre los archivos.
# Uso: xvfb-run -s '-screen 0 1280x840x24' dbus-run-session -- packaging/test-devel.sh
set -euo pipefail
id=io.github.frandavid100.petal
kind=application/vnd.openxmlformats-officedocument.presentationml.presentation
export XDG_DATA_DIRS=$HOME/.local/share/flatpak/exports/share:/var/lib/flatpak/exports/share:/usr/local/share:/usr/share
apps=$(gio mime "$kind")
echo "$apps"
grep -q "$id.desktop" <<< "$apps"
if grep -q Devel <<< "$apps"; then echo "La de prueba se ofrece para abrir presentaciones"; exit 1; fi
openbox &
for app in "$id" "$id.Devel"; do
  flatpak run --socket=x11 --nosocket=wayland --env=LANGUAGE=es --env=GSK_RENDERER=cairo "$app" &
  sleep 12
done
flatpak ps --columns=application
for app in "$id" "$id.Devel"; do
  flatpak ps --columns=application | grep -qx "$app" || { echo "No está abierta: $app"; exit 1; }
  gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
    --method org.freedesktop.DBus.NameHasOwner "$app" | grep -q true || { echo "Sin nombre: $app"; exit 1; }
  test -d "$HOME/.var/app/$app/config"
done
# Los recientes y sus miniaturas son de cada una. La publicada ya ha abierto archivos antes.
ls "$HOME/.var/app/$id/cache/petal/recent/"
if ls "$HOME/.var/app/$id.Devel/cache/petal/recent/" 2>/dev/null; then echo "Comparten los recientes"; exit 1; fi
[ "$(xdotool search --onlyvisible --class petal | wc -l)" -ge 2 ]
if [ -n "${VER_CAPTURA:-}" ]; then
  import -window root /tmp/prueba.png
  base64 -w 4000 /tmp/prueba.png | sed 's/^/CAPTURA prueba /'
fi
flatpak kill "$id"
flatpak kill "$id.Devel"
