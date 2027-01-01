# Petal

<img src="data/icons/hicolor/scalable/apps/io.github.frandavid100.petal.svg" width="96" height="96" alt="Petal’s icon">

**Presentations for GNOME.** Petal opens and edits PowerPoint files with a simple, native interface. See [what it looks like](https://frandavid100.github.io/posy/petal.html). It is the sister app of [Leaf](https://github.com/frandavid100/leaf), a word processor. [En español](#en-español).

![Petal editing the title slide of a presentation about a garden for bees, with the slide thumbnails on the left](docs/slides.png)

- Slides with text, pictures, shapes, tables and charts, from their layouts or your own templates.
- Transitions, animations and a presenter view with your notes on a second screen.
- Videos and sounds play during the presentation, as set in the file.
- Comments, spelling, accessibility checks and comparison between two versions.
- PDF export, printing, passwords, and recovery of unsaved work.
- English and Spanish interface.

![A bar chart selected on a slide, with its handles and the formatting bar below](docs/chart.png)

![Writing in a table cell with Petal in dark style](docs/table-dark.png)

![A drawing selected on a slide with three pictures](docs/pictures.png)

## Install

[![Get it on FlatPark](https://flatpark.org/badges/get-it-on-flatpark.svg)](https://flatpark.org/apps/io.github.frandavid100.petal/)

Install Petal from [FlatPark](https://flatpark.org/) to get updates through your software manager. It is for x86_64 and ARM, and needs [Flathub](https://flathub.org/setup) for the GNOME runtime.

You can also download the `.flatpak`, for x86_64 or for ARM (aarch64), from [Releases](https://github.com/frandavid100/petal/releases) and open it with your software manager. To update that one, install the newer file.

There are also occasional, experimental versions for Windows and for Macs with an Apple chip, on the same page. Only automatic checks have run on them: nobody has tried them by hand.

## Your files

Petal is in beta. Keep copies of important presentations. It has opened, saved and reopened thousands of real presentations without crashing, but it does not keep everything PowerPoint can store: macros, for example. See [what Petal keeps and what it can’t edit yet](docs/COMPATIBILITY.md).

When you open a file, Petal compares it with what it would write in its place. If anything would be lost, it tells you before saving and offers to save a copy.

These checks are automatic. Nobody has checked the results in Microsoft PowerPoint yet, so reports are welcome: [tell us about a problem](https://github.com/frandavid100/petal/issues/new/choose).

## Build

```
sudo apt install libgtk-4-dev libadwaita-1-dev libasound2-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev
cargo run --release
```

It needs GTK 4.14, libadwaita 1.5 and Rust 1.95 or later. `packaging/build-bundle.sh` prepares a Flatpak from the built program. [AGENTS.md](AGENTS.md) has the code map and the working rules, in Spanish.

## Credits

[DeckCraft](https://github.com/storytold/deckcraft) (MIT or Apache 2.0) reads, writes and draws the presentations. Petal pins one revision, with the [fixes listed here](patches/README.md), which are also proposed to its authors. The shared interface comes from [posy-ui](https://github.com/frandavid100/posy-ui).

David Prieto directs and designs Petal and tests it. AI agents, mostly Claude, write most of the code, tests and packaging.

Petal is an independent project, not an official GNOME application. Free software under [GPL-3.0-or-later](LICENSE).

## En español

Petal abre y edita presentaciones de PowerPoint con una interfaz sencilla e integrada en GNOME. Está en fase beta, así que conserva copias de las presentaciones importantes. Antes de guardar sobre un archivo, avisa si perdería algo y ofrece guardar una copia: esto es [lo que conserva y lo que no se puede editar todavía](docs/COMPATIBILITY.md#qué-conserva-petal-y-qué-no-se-puede-editar-todavía). Instálala desde [FlatPark](https://flatpark.org/apps/io.github.frandavid100.petal/) para recibir las actualizaciones, o descarga el `.flatpak` de [las versiones publicadas](https://github.com/frandavid100/petal/releases) y ábrelo con tu gestor de software. Puedes [informar de un fallo](https://github.com/frandavid100/petal/issues/new/choose) en español.
