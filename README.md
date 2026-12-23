<img src="assets/proofmark-128.png" width="96" alt="">

# Proofmark

[English](README.en.md)

Editor de LaTeX de escritorio, libre y gratuito. Escribes a la izquierda y ves el PDF a la derecha.
Hecho en Rust con [GPUI](https://crates.io/crates/gpui).

![Proofmark con un artículo abierto](docs/captura.png)

## Qué hace

- **Compila solo** al dejar de escribir, y guarda los cambios sobre la marcha.
- **Explica los errores con palabras claras**, te lleva a la línea y muchos los arregla con un botón.
- **Une código y PDF**: doble clic en el PDF para ir al código, `Ctrl+J` para ir del código al PDF.
- **Autocompleta** órdenes, entornos, etiquetas, citas, paquetes e imágenes del proyecto.
- **Botones** para títulos, listas, tablas, fórmulas, símbolos, enlaces y notas. Añaden el paquete que haga falta.
- **Imágenes** arrastrándolas o pegándolas, capturas de pantalla incluidas: se copian al proyecto y se colocan.
- **Siete plantillas**: artículo, memoria, currículum, presentación, apuntes, carta y en blanco.
- **Proyectos de varios archivos** en carpetas normales, compatibles con cualquier otro editor.
- **Español e inglés**, en Menú → Idioma / Language. Por defecto usa el del sistema.
- Tema claro y oscuro.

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

Si subes el proyecto a GitHub, `.github/workflows/compilar.yml` lo compila para Windows, Linux y macOS.
Una etiqueta como `v0.1.0` publica además los ejecutables en *Releases*.

## Atajos

En macOS, `Cmd` en lugar de `Ctrl`.

| Atajo | Acción |
| --- | --- |
| `Ctrl+Intro` o `F5` | Compilar |
| `Ctrl+J` | Ver la línea actual en el PDF |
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
assets/     Icono
tests/      Pruebas que compilan documentos de verdad
```

```sh
cargo test                                # rápidas
cargo test --test compile -- --ignored    # con LaTeX instalado
```

El PDF y los archivos auxiliares van a la carpeta oculta `.proofmark` de cada proyecto; se puede borrar.

## Seguridad

Compilar un proyecto ajeno no ejecuta órdenes del sistema: `\write18` está desactivado y se ignoran los
`.latexmkrc`. La descarga de Tectonic se comprueba con su huella SHA-256.

Si la app se cierra sola, el motivo queda en `fallos.txt` (en Windows, dentro de `%LOCALAPPDATA%\Proofmark`).

## Ideas para seguir

- Escritura visual, sin ver el código.
- Añadir texto y fórmulas sobre un PDF existente.
- Convertir un PDF en LaTeX.
- Corrector ortográfico y más idiomas. Los textos están en `src/core/en.tsv`; una prueba avisa si falta alguno.

## Licencia

MIT. Tectonic y GPUI tienen sus propias licencias libres.
