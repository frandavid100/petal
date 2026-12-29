#!/usr/bin/env bash
# Prepara el Flatpak con el ejecutable ya compilado, como hace Leaf.
# Uso: packaging/build-bundle.sh target/release/petal
set -euo pipefail
id=io.github.frandavid100.petal
runtime=50
binary=${1:?Uso: build-bundle.sh EJECUTABLE}
work=flatpak-build
share=$work/files/share
flatpak --user remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak --user install -y --noninteractive flathub "org.gnome.Platform//$runtime"
flatpak build-init "$work" "$id" org.gnome.Platform org.gnome.Platform "$runtime"
install -Dm0755 "$binary" "$work/files/bin/petal"
install -Dm0644 "data/$id.desktop" "$share/applications/$id.desktop"
install -Dm0644 "data/$id.metainfo.xml" "$share/metainfo/$id.metainfo.xml"
mkdir -p "$share/icons"
cp -R data/icons/hicolor "$share/icons/"
python3 packaging/licenses.py "$share/licenses/$id/rust"
install -Dm0644 LICENSE "$share/licenses/$id/LICENSE"
# craft-drawingml, también en vendor/, tiene las mismas.
install -Dm0644 vendor/craft-pptx/LICENSE-MIT "$share/licenses/$id/craft-pptx-MIT.txt"
install -Dm0644 vendor/craft-pptx/LICENSE-APACHE "$share/licenses/$id/craft-pptx-APACHE.txt"
# Los tipos de letra con las medidas de los de Office, y el de las presentaciones nuevas.
# Todos son libres (OFL o Apache); su licencia va con ellos.
for package in fonts-crosextra-carlito fonts-crosextra-caladea fonts-liberation fonts-inter; do
  while read -r font; do
    case $font in *InterDisplay*) continue ;; esac
    install -Dm0644 "$font" "$share/fonts/petal/$(basename "$font")"
  done < <(dpkg -L "$package" | grep -E '\.(ttf|otf)$')
  install -Dm0644 "/usr/share/doc/$package/copyright" "$share/licenses/$id/$package.txt"
done
# Los diccionarios de español, los mismos que lleva Leaf.
install -Dm0644 -t "$share/hunspell" data/dictionaries/*.aff data/dictionaries/*.dic
install -Dm0644 -t "$share/licenses/$id/dictionaries" data/dictionaries/*.md data/dictionaries/*.txt data/dictionaries/SHA256SUMS
# Los archivos llegan de uno en uno por el portal: de las carpetas solo lee la de plantillas.
flatpak build-finish --filesystem=xdg-templates:ro --command=petal --share=ipc --socket=wayland --socket=fallback-x11 --socket=pulseaudio --device=dri "$work"
mkdir -p dist
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
name=Petal-$version
# FlatPark extrae este archivo tal cual: bin/ y share/ en la raíz.
tar -C "$work/files" -cJf "dist/$name-flatpark-$(uname -m).tar.xz" .
flatpak build-export flatpak-repo "$work" alpha
flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
  flatpak-repo "dist/$name-$(uname -m).flatpak" "$id" alpha
(cd dist && sha256sum -- * > SHA256SUMS)
