#!/usr/bin/env bash
# Los tipos de letra con las medidas de los de Office, y el de las presentaciones nuevas.
# Todos son libres (OFL o Apache); su licencia va con ellos. Salen de los paquetes de Ubuntu.
# Uso: packaging/fonts.sh CARPETA CARPETA_DE_LICENCIAS
set -euo pipefail
for package in fonts-crosextra-carlito fonts-crosextra-caladea fonts-liberation fonts-inter; do
  while read -r font; do
    case $font in *InterDisplay*) continue ;; esac
    install -Dm0644 "$font" "$1/$(basename "$font")"
  done < <(dpkg -L "$package" | grep -E '\.(ttf|otf)$')
  install -Dm0644 "/usr/share/doc/$package/copyright" "$2/$package.txt"
done
