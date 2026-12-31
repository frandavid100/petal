#!/usr/bin/env bash
# Prepara el Flatpak con el ejecutable ya compilado, como hace Leaf.
# Uso: packaging/build-bundle.sh target/release/petal
set -euo pipefail
id=io.github.frandavid100.petal
# Una versión de GNOME con soporte, la misma que en FlatPark.
runtime=51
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
bash packaging/fonts.sh "$share/fonts/petal" "$share/licenses/$id"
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

# El mismo, para probarlo sin quitar la versión publicada: otro identificador, nombre e icono.
devel=$work-devel
cp -a "$work" "$devel"
rm -rf "$devel/export"
python3 packaging/devel.py "$devel/files/share"
sed -i "s/^name=.*/name=$id.Devel/" "$devel/metadata"
flatpak build-finish "$devel"
mkdir -p dist-devel
flatpak build-export flatpak-repo "$devel" devel
flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
  flatpak-repo "dist-devel/Petal-prueba-$version-$(uname -m).flatpak" "$id.Devel" devel
