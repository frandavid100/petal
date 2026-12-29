# Petal

Presentaciones para GNOME. Abre y edita archivos de PowerPoint con una interfaz sencilla, hermana de [Leaf](https://github.com/frandavid100/leaf).

Es una versión de prueba. Al abrir un archivo, Petal lo compara con lo que escribiría en su lugar. Si guardar encima perdería algo, lo avisa y ofrece guardar una copia.

## Compilar

```
sudo apt install libgtk-4-dev libadwaita-1-dev libasound2-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev
cargo run
```

Hacen falta GTK 4.14, libadwaita 1.5 y Rust 1.95 o posteriores. `packaging/build-bundle.sh` prepara un Flatpak con el ejecutable compilado.

El motor es [DeckCraft](https://github.com/storytold/deckcraft) (MIT o Apache 2.0), anclado a una revisión. Petal se distribuye con la GPL 3.0 o posterior.
