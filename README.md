<div align="center">

<img src="assets/proofmark-128.png" width="112" alt="">

# Proofmark

**Write LaTeX and see the PDF as you type.**

A free, open source desktop editor. No account, no limits, no LaTeX to install first.

[![Release](https://img.shields.io/github/v/release/darkaimos/proofmark?label=version&color=8b7cf6)](https://github.com/darkaimos/proofmark/releases/latest)
[![Systems](https://img.shields.io/badge/Systems-Windows%20%7C%20Linux-555)](https://github.com/darkaimos/proofmark/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-555)](LICENSE)

**English** · [Español](README.es.md)

**[Download for Windows](https://github.com/darkaimos/proofmark/releases/latest)** &nbsp;·&nbsp; **[Download for Linux](https://github.com/darkaimos/proofmark/releases/latest/download/proofmark-linux-x64.zip)**

</div>

![Proofmark with the code on the left and the PDF on the right](docs/en/editor.png)

## What's new

**In preview, coming in 0.4**
- A PDF with your changes marked, to show whoever reviews your work.
- Your own templates: save any project as a template, such as the one your university asks for.
- Your own snippets: type a short word and it turns into the text or code you saved for it.
- A word goal for each document, with your progress always in sight.

You can already [try the preview](https://github.com/darkaimos/proofmark/releases).

**0.3**
- Open a Word or LibreOffice document as LaTeX, and save your work as a Word document.

**0.2**
- Formulas drawn while you type them.
- A check before you submit.
- Four more templates: thesis, lab report, exam and poster.
- Search across the whole project, rename labels and citations everywhere, and leave notes to yourself.

[Every version and its changes](https://github.com/darkaimos/proofmark/releases)

## Good to know

| | |
| --- | --- |
| **Price** | Free, with no paid version |
| **Systems** | Windows and Linux, 64-bit |
| **Download** | 15 MB installer on Windows, 27 MB ZIP on Linux |
| **LaTeX** | Not needed: Proofmark downloads a small engine. TeX Live and MiKTeX work too |
| **Internet** | Only the first time you use an engine or a package. After that you can work offline |
| **Languages** | English and Spanish, spell checker included |
| **Your files** | Ordinary `.tex` files in a folder of yours. Projects from Overleaf open as they are |

## Getting started

1. Get Proofmark:
   - **Windows**: download `proofmark-windows-x64-setup.exe` and open it. It doesn't need administrator rights. If you'd
     rather not install anything, use the ZIP instead.
   - **Linux**: download the ZIP, unzip it and open `proofmark`.
2. Pick a template (thesis, article, lab report, exam, poster, slides, CV…), or import a ZIP from Overleaf or another editor, or a Word document.
3. The first time, Proofmark offers to download [Tectonic](https://tectonic-typesetting.github.io) (10–21 MB), which
   turns LaTeX into PDF. If you already have TeX Live or MiKTeX, you can use that instead.

> [!NOTE]
> The Windows installer isn't signed, so a blue warning may appear. Choose **More info**, then **Run anyway**.

![The start screen with its templates](docs/en/start.png)

## What you can do

**Write without fighting LaTeX**
- The PDF updates by itself when you stop typing, and your work is saved as you go.
- Formulas are drawn next to the code while you write them.
- Errors are explained in plain words, and many are fixed with one button.
- Commands, citations, labels and packages complete as you type.
- Spelling is checked in English and Spanish.

**Add things without memorising commands**
- Edit tables like a spreadsheet, or paste cells straight from Excel.
- Drop or paste images, screenshots included.
- Add references by DOI, ISBN or arXiv number.
- Press `Ctrl+K` to find any action, file or section.
- Save the text you repeat as a snippet, and write it with a short word *(preview)*.
- Search and replace across every chapter at once.
- Rename a label or a citation, and it changes everywhere it's used.
- Leave notes to yourself. They're listed next to the outline and never show in the PDF.

**Hand it in without surprises**
- One check before submitting finds broken references, forgotten notes, repeated words, blurry images, text outside the
  margin and leftovers from the template.

**Work with people who use Word**
- Open a `.docx` or `.odt`: you get clean LaTeX with its headings, tables, pictures, equations and footnotes. Comments
  become notes and cross-references keep working.
- Save as `.docx`: equations can be edited in Word, citations and numbers match the PDF, and TikZ drawings go in as
  pictures. The layout is Word's own, so it won't be identical to the PDF.

![The same document as PDF and as a Word document](docs/en/word.png)

**Keep your work safe and yours**
- Your documents are ordinary files on your computer, which any other editor can open.
- Earlier versions are saved every few minutes, so you can see what changed and go back.
- Make a PDF that marks what you've added and removed since any of those versions *(preview)*.
- Double-click the PDF to jump to that point in the code.

| Table editor | Action finder |
| --- | --- |
| ![Editing a table as a spreadsheet](docs/en/table.png) | ![Finding an action by typing](docs/en/finder.png) |

## Four themes

Dark, light, *Console* and *Neon*. The app itself is in English and Spanish.

| Console | Neon |
| --- | --- |
| ![Console theme](docs/en/console.png) | ![Neon theme](docs/en/neon.png) |

<details>
<summary><b>Keyboard shortcuts</b></summary>

| Shortcut | Action |
| --- | --- |
| `Ctrl+Enter` or `F5` | Compile |
| `Ctrl+K` | Find any action, file or section |
| `Ctrl+J` | Show the current line in the PDF |
| `Ctrl+B`, `Ctrl+I`, `Ctrl+M` | Bold, italic, formula |
| `Ctrl+Space` | Autocomplete |
| `Tab` or `Enter` | Accept a suggestion |
| `Ctrl+F` | Find and replace |
| `Ctrl+Shift+F` | Find and replace in the whole project |
| `Ctrl+Shift+N` | Note to self |
| `F2` | Rename the label or citation at the cursor |
| `Ctrl+E` | Export the PDF |
| `Ctrl+N`, `Ctrl+O` | New document, open folder |
| `Ctrl+W`, `Ctrl+Tab` | Close tab, next tab |
| `Ctrl+Shift+A`, `Ctrl+Shift+P` | Show or hide the files, the PDF |
| `Ctrl++`, `Ctrl+-` | Font size |
| `Ctrl+wheel` over the PDF | Zoom |

</details>

## Privacy and safety

Your documents never leave your computer. Proofmark only goes online to download the LaTeX engine and its packages
(and [Pandoc](https://pandoc.org), the first time you use Word documents), to look up a reference when you ask it to, and to ask GitHub once a day if there is a new version. You can turn that
last one off in the menu.

Compiling someone else's project can't run commands on your computer.

## Help and contributing

Found a problem or have an idea? [Open an issue](https://github.com/darkaimos/proofmark/issues). To build Proofmark from
its source code, see [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE). Built in Rust with [GPUI](https://crates.io/crates/gpui). The
[dictionaries](assets/diccionarios) come from LibreOffice and the [editor font](assets/fuentes) is JetBrains Mono, each
under its own free license. Formula previews are drawn by [RaTeX](https://github.com/erweixin/RaTeX) with the KaTeX
fonts.
