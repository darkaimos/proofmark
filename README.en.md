<img src="assets/proofmark-128.png" width="96" alt="">

# Proofmark

[Español](README.md)

A free, open source desktop LaTeX editor. Write on the left, see the PDF on the right.
Built in Rust with [GPUI](https://crates.io/crates/gpui).

![Proofmark with an article open](docs/captura.png)

## Download

Builds for Windows, Linux and macOS are in [Releases](../../releases). `-rc` versions are previews: they have the
latest changes, but less testing.

## What it does

- **Compiles by itself** when you stop typing, and saves as you go.
- **Explains errors in plain words**, takes you to the line, and fixes many of them with one button.
- **Links code and PDF**: double-click the PDF to jump to the code, `Ctrl+J` to go from code to PDF.
- **Autocompletes** commands, environments, labels, citations, packages and your project's images.
- **Buttons** for headings, lists, tables, formulas, symbols, links and footnotes. They add any package needed.
- **Images** by dragging or pasting, screenshots included: they are copied into the project and placed.
- **Seven templates**: article, report, résumé, presentation, lecture notes, letter and blank.
- **Spelling in English and Spanish**, following the document's language. Right-click to correct or add a word.
- **References** by DOI, ISBN or arXiv, from a pasted BibTeX citation or by hand: saved to the `.bib` and cited.
- **Previous versions**: Proofmark saves one every few minutes, shows what changed and restores it.
- **PDF links**: the table of contents, citations and web addresses are clickable, with a button to go back.
- **Multi-file projects** in ordinary folders that any other editor can open.
- **English and Spanish**, in Menu → Idioma / Language. It follows your system by default.
- **Table editor** like a spreadsheet. Paste cells from Excel into the document and it opens by itself; it also edits
  existing tables, with a right-click.
- **Imports ZIP files** from Overleaf, Prism and other editors, even with several projects inside.
- **Action finder** (`Ctrl+K`): insert things, open files, jump to a section or change theme from the keyboard.
- **Room to write**: hide the files (`Ctrl+Shift+A`) or the PDF (`Ctrl+Shift+P`).
- **Four themes**: dark, light, *Console* (tiled panels, inspired by Hyprland desktops such as Omarchy) and *Neon*
  (flat blocks and acid yellow, inspired by the graphic design of Marathon).

You don't need to install LaTeX: the first time, Proofmark offers to download
[Tectonic](https://tectonic-typesetting.github.io) (10–21 MB). The packages each document uses are
downloaded the first time it compiles. If you already have TeX Live or MiKTeX, choose it in
Menu → LaTeX engine.

## Building

You need **Rust 1.100 or later** (`rustup update stable`).

**Windows**: also install the Visual Studio *Build Tools* with “Desktop development with C++” and the
Windows SDK. Then run `cargo run --release`, or double-click `probar-en-windows.bat`.

**Debian and Ubuntu**:

```sh
sudo apt install build-essential pkg-config libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libxcb1-dev libfreetype-dev libfontconfig-dev
cargo run --release
```

The first build takes a while because it includes all of GPUI.

`.github/workflows/compilar.yml` builds Windows, Linux and macOS versions on GitHub. A tag such as
`v0.2.0` also publishes them under *Releases*.

## Privacy

Your documents never leave your computer. Proofmark only goes online to download the LaTeX engine and packages,
and to ask doi.org or Open Library when you press “Look up” in a reference.

Previous versions are kept in `historial` and the words you add in `diccionario.txt` (on Windows, in
`%LOCALAPPDATA%\Proofmark` and `%APPDATA%\Proofmark`). Only text files are saved: every version from the last day,
one per hour for a week, and one per day for three months.

## Safety

Compiling someone else's project doesn't run system commands: `\write18` is off and `.latexmkrc` files
are ignored. The Tectonic download is checked against its SHA-256 hash.

If the app closes by itself, the reason is saved in `fallos.txt` (on Windows, in `%LOCALAPPDATA%\Proofmark`).

## License

MIT. Tectonic and GPUI have their own free licenses. The dictionaries are the ones used by
LibreOffice, with their licenses in `assets/diccionarios`. The editor font is
JetBrains Mono, under the OFL license in `assets/fuentes`.
