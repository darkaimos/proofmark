<img src="assets/proofmark-128.png" width="96" alt="">

# Proofmark

[English](README.en.md)

Editor de LaTeX de escritorio, libre y gratuito. Escribes a la izquierda y ves el PDF a la derecha.
Hecho en Rust con [GPUI](https://crates.io/crates/gpui).

![Proofmark con un artículo abierto](docs/captura.png)

## Descargar

Los programas para Windows, Linux y macOS están en [Releases](../../releases). Las versiones `-rc` son previas:
llevan lo último, pero menos probado.

## Qué hace

- **Compila solo** al dejar de escribir, y guarda los cambios sobre la marcha.
- **Explica los errores con palabras claras**, te lleva a la línea y muchos los arregla con un botón.
- **Une código y PDF**: doble clic en el PDF para ir al código, `Ctrl+J` para ir del código al PDF.
- **Autocompleta** órdenes, entornos, etiquetas, citas, paquetes e imágenes del proyecto.
- **Botones** para títulos, listas, tablas, fórmulas, símbolos, enlaces y notas. Añaden el paquete que haga falta.
- **Imágenes** arrastrándolas o pegándolas, capturas de pantalla incluidas: se copian al proyecto y se colocan.
- **Siete plantillas**: artículo, memoria, currículum, presentación, apuntes, carta y en blanco.
- **Ortografía en español e inglés**, según el idioma del documento. Botón derecho para corregir o añadir la palabra.
- **Referencias** por DOI, ISBN o arXiv, pegando una cita BibTeX o a mano: se guardan en el `.bib` y quedan citadas.
- **Versiones anteriores**: Proofmark guarda una cada pocos minutos, enseña qué ha cambiado y la recupera.
- **PDF con enlaces**: el índice, las citas y las webs se pueden pulsar, y hay un botón para volver.
- **Proyectos de varios archivos** en carpetas normales, compatibles con cualquier otro editor.
- **Español e inglés**, en Menú → Idioma / Language. Por defecto usa el del sistema.
- **Editor de tablas** como una hoja de cálculo. Pega celdas de Excel en el documento y se abre solo; también edita
  las tablas que ya había, con el botón derecho.
- **Importa los ZIP** de Overleaf, Prism y otros editores, aunque traigan varios proyectos.
- **Buscador de acciones** (`Ctrl+K`): insertar, abrir archivos, ir a una sección o cambiar de tema sin soltar el teclado.
- **Sitio para escribir**: los archivos y el PDF se ocultan con un botón.
- **Cuatro temas**: oscuro, claro, *Consola* (paneles en mosaico, inspirado en los escritorios Hyprland como Omarchy)
  y *Neón* (bloques planos y amarillo ácido, inspirado en el diseño gráfico de Marathon).

| Consola | Neón |
| --- | --- |
| ![Tema Consola](docs/consola.png) | ![Tema Neón](docs/neon.png) |

Los documentos con `\usepackage[T1]{fontenc}` se avisan y se arreglan con un botón, porque Tectonic
mostraría mal signos como ¿ « €.

No hace falta instalar LaTeX: la primera vez Proofmark ofrece descargar
[Tectonic](https://tectonic-typesetting.github.io) (10–21 MB). Los paquetes que use cada documento se
descargan al compilar por primera vez. Si ya tienes TeX Live o MiKTeX, puedes elegirlo en
Menú → Motor de LaTeX.

## Compilarlo

Necesitas **Rust 1.100 o posterior** (`rustup update stable`).

**Windows**: instala también las *Build Tools* de Visual Studio con «Desarrollo para el escritorio con
C++» y el SDK de Windows.

**Debian y Ubuntu**:

```sh
sudo apt install build-essential pkg-config libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libxcb1-dev libfreetype-dev libfontconfig-dev
```

Y en cualquier sistema (en Windows basta con hacer doble clic en `probar-en-windows.bat`):

```sh
cargo run --release
```

La primera compilación tarda bastante, porque incluye todo GPUI. El programa queda en `target/release`.

## Publicar una versión

GitHub Actions prueba y compila cada cambio para Windows, Linux y macOS:

- Cada subida a `main` publica una versión previa y el número avanza solo: `v0.1.1-rc.1`, `v0.1.1-rc.2`…
- La definitiva sale con *Actions → Compilar → Run workflow*, o subiendo una etiqueta como `v0.1.1`.

Tras la 0.1.0 se pasa a la 0.1.1. Para saltar a otra, como la 0.2.0, cambia `version` en `Cargo.toml` y ejecuta
`cargo check` para que `Cargo.lock` se actualice.

## Atajos

En macOS, `Cmd` en lugar de `Ctrl`.

| Atajo | Acción |
| --- | --- |
| `Ctrl+Intro` o `F5` | Compilar |
| `Ctrl+K` | Buscar cualquier acción, archivo o sección |
| `Ctrl+J` | Ver la línea actual en el PDF |
| `Ctrl+Mayús+A`, `Ctrl+Mayús+P` | Mostrar u ocultar los archivos, el PDF |
| `Ctrl+B`, `Ctrl+I`, `Ctrl+M` | Negrita, cursiva, fórmula |
| `Ctrl+Espacio` | Autocompletar |
| `Ctrl+F` | Buscar y reemplazar |
| `Ctrl+E` | Exportar el PDF |
| `Ctrl+N`, `Ctrl+O` | Documento nuevo, abrir carpeta |
| `Ctrl+W`, `Ctrl+Tab` | Cerrar pestaña, siguiente pestaña |
| `Ctrl++`, `Ctrl+-` | Tamaño de letra |
| `Ctrl+rueda` sobre el PDF | Zoom |

## Cómo está organizado

```
src/core/   Lógica sin interfaz: motor, errores, SyncTeX, autocompletado, plantillas, PDF
src/ui/     Interfaz: ventana principal, visor, pantalla inicial, temas
templates/  Plantillas .tex, en español (es) y en inglés (en)
assets/     Icono, diccionarios y letra del editor
tests/      Pruebas que compilan documentos de verdad
```

```sh
cargo test                                # rápidas
cargo test --test compile -- --ignored    # con LaTeX instalado
```

El PDF y los archivos auxiliares van a la carpeta oculta `.proofmark` de cada proyecto; se puede borrar.

## Privacidad

Tus documentos no salen del equipo. Proofmark solo se conecta para descargar el motor y los paquetes de LaTeX,
y para consultar doi.org u Open Library cuando pulsas «Buscar» en una referencia.

Las versiones anteriores están en `historial` y las palabras que añades, en `diccionario.txt` (en Windows, dentro de
`%LOCALAPPDATA%\Proofmark` y `%APPDATA%\Proofmark`). Se guardan solo los textos: todas las del último día, una por
hora durante una semana y una al día durante tres meses.

## Seguridad

Compilar un proyecto ajeno no ejecuta órdenes del sistema: `\write18` está desactivado y se ignoran los
`.latexmkrc`. La descarga de Tectonic se comprueba con su huella SHA-256.

Si la app se cierra sola, el motivo queda en `fallos.txt` (en Windows, dentro de `%LOCALAPPDATA%\Proofmark`).

## Ideas para seguir

- Escritura visual, sin ver el código.
- Añadir texto y fórmulas sobre un PDF existente.
- Convertir un PDF en LaTeX.
- Más idiomas. Los textos están en `src/core/en.tsv`; una prueba avisa si falta alguno.

## Licencia

MIT. Tectonic y GPUI tienen sus propias licencias libres. Los diccionarios son los de
LibreOffice, con sus licencias en `assets/diccionarios`. La letra del editor es
JetBrains Mono, con licencia OFL en `assets/fuentes`.
