#!/usr/bin/env bash
# Compila FFmpeg solo con sus decodificadores, en lugar del de MSYS2 o Homebrew, que arrastra
# decenas de bibliotecas que Petal no usa. Es la misma versión, para que sirva a GStreamer.
# En Mac deja además el complemento de GStreamer que lo usa.
# Uso: packaging/ffmpeg.sh CARPETA
set -euo pipefail
out=$1
version=$(ffmpeg -version | sed -nE '1s/^ffmpeg version n?([0-9]+(\.[0-9]+)+).*/\1/p')
: "${version:?no se reconoce la versión de FFmpeg}"
options=(--prefix="$out" --enable-shared --disable-static --disable-autodetect --disable-programs
  --disable-doc --disable-debug --disable-network --disable-everything --enable-decoders --enable-parsers)
if [ "$(uname)" = Darwin ]; then
  options+=(--enable-pthreads --extra-ldflags=-Wl,-headerpad_max_install_names)
else
  options+=(--target-os=mingw64 --arch=x86_64 --cc=gcc --enable-w32threads)
fi
source=$(mktemp -d)
git clone -q --depth 1 --branch "n$version" https://github.com/FFmpeg/FFmpeg "$source"
cd "$source"
./configure "${options[@]}" | tail -n 3
make -j"$(getconf _NPROCESSORS_ONLN)" > make.log 2>&1 || { tail -n 40 make.log; exit 1; }
make install > /dev/null
mkdir -p "$out/licenses"
cp COPYING.LGPLv2.1 LICENSE.md "$out/licenses/"
echo "$version" > "$out/VERSION"
[ "$(uname)" = Darwin ] || exit 0
# En Mac cada símbolo se busca en la biblioteca donde estaba al enlazar, y en la de Homebrew no
# están repartidos igual: el complemento de GStreamer se compila con esta.
source=$(mktemp -d)
version=$(pkg-config --modversion gstreamer-1.0)
git clone -q --depth 1 --branch "$version" --filter=blob:none --sparse \
  https://github.com/GStreamer/gstreamer "$source"
cd "$source"
git sparse-checkout set subprojects/gst-libav
export PKG_CONFIG_PATH="$out/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
export LDFLAGS=-Wl,-headerpad_max_install_names
meson setup --prefix="$out" --libdir=lib --buildtype=release -Ddoc=disabled -Dtests=disabled \
  build subprojects/gst-libav
meson install -C build
