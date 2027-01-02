#!/usr/bin/env bash
# Crea un vídeo o un sonido corto de cada formato, para probar que se reproducen.
# Uso: packaging/samples.sh CARPETA
set -euo pipefail
mkdir -p "$1"
sound() { ffmpeg -v error -f lavfi -i sine=duration=3 "$1"; }
video() {
  local out=$1
  shift
  ffmpeg -v error -f lavfi -i testsrc=size=320x240:rate=15:duration=3 -f lavfi -i sine=duration=3 \
    -pix_fmt yuv420p "$@" "$out"
}
for format in mp3 m4a wav wma ogg; do sound "$1/sonido.$format"; done
video "$1/h264.mp4" -c:v libx264 -c:a aac
video "$1/h264.mov" -c:v libx264 -c:a aac
# Como lo graba un móvil en vertical: de lado, con el giro apuntado.
ffmpeg -v error -display_rotation 90 -i "$1/h264.mp4" -c copy "$1/girado.mp4"
video "$1/hevc.mp4" -c:v libx265 -x265-params log-level=error -c:a aac
video "$1/video.wmv" -c:v wmv2 -c:a wmav2
video "$1/video.avi" -c:v mpeg4 -c:a mp3
video "$1/video.mpg" -c:v mpeg1video -r 25 -c:a mp2
video "$1/video.webm" -c:v libvpx-vp9 -c:a libopus
# Con fotogramas de varios MB, que se leen de una vez.
ffmpeg -v error -f lavfi -i testsrc=size=1920x1080:rate=5:duration=3,noise=alls=100:allf=t \
  -pix_fmt yuv420p -c:v libx264 -preset ultrafast -qp 2 "$1/grande.mp4"
