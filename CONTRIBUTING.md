# Contributing to Proofmark

You only need this page to build Proofmark from its source code or to change it. To use it, get it from
[Releases](../../releases).

## Building

You need **Rust 1.100 or later** (`rustup update stable`).

**Windows**: also install the Visual Studio *Build Tools* with “Desktop development with C++” and the Windows SDK.

**Debian and Ubuntu**:

```sh
sudo apt install build-essential pkg-config libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libxcb1-dev libfreetype-dev libfontconfig-dev
```

**macOS** hasn't been tested.

On any system:

```sh
cargo run --release
```

The first build takes a while because it includes all of GPUI. The program ends up in `target/release`.

## Tests

```sh
cargo test                                # quick
cargo test --test compile -- --ignored    # needs LaTeX installed
PROOFMARK_PANDOC=/path/to/pandoc cargo test --test word -- --ignored    # needs LaTeX and Pandoc 3.13
```

## Where things are

```
src/core/   Logic without interface: engine, errors, SyncTeX, autocomplete, templates, PDF
src/ui/     Interface: main window, viewer, start screen, themes
templates/  .tex templates, in Spanish (es) and English (en)
assets/     Icon, dictionaries and editor font
installer/  Windows installer, made with NSIS
tests/      Tests that compile real documents
```

Comments and interface texts are written in Spanish; translations are in `src/core/en.tsv`, and a test fails if one is
missing. The PDF and auxiliary files go to a hidden `.proofmark` folder in each project, which is safe to delete.
