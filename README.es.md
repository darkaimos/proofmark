<div align="center">

<img src="assets/proofmark-128.png" width="112" alt="">

# Proofmark

**Escribe en LaTeX y ve el PDF mientras escribes.**

Un editor de escritorio, libre y gratuito. Sin cuenta, sin límites y sin instalar LaTeX antes.

[![Release](https://img.shields.io/github/v/release/darkaimos/proofmark?label=versión&color=8b7cf6)](https://github.com/darkaimos/proofmark/releases/latest)
[![Sistemas](https://img.shields.io/badge/Sistemas-Windows%20%7C%20Linux-555)](https://github.com/darkaimos/proofmark/releases/latest)
[![Licencia: MIT](https://img.shields.io/badge/Licencia-MIT-555)](LICENSE)

[English](README.md) · **Español**

**[Descargar para Windows](https://github.com/darkaimos/proofmark/releases/latest)** &nbsp;·&nbsp; **[Descargar para Linux](https://github.com/darkaimos/proofmark/releases/latest/download/proofmark-linux-x64.zip)**

</div>

![Proofmark con el código a la izquierda y el PDF a la derecha](docs/es/editor.png)

## Novedades

**En versión previa, llega con la 0.4**
- Un PDF con tus cambios marcados, para enseñárselo a quien te revisa.
- Tus propias plantillas: guarda cualquier proyecto como plantilla, por ejemplo la que pide tu universidad.
- Tus propios fragmentos: escribe una palabra corta y se cambia por el texto o el código que guardaste.
- Un objetivo de palabras para cada documento, con lo que llevas siempre a la vista.

Ya puedes [probar la versión previa](https://github.com/darkaimos/proofmark/releases).

**0.3**
- Abre un documento de Word o LibreOffice como LaTeX, y guarda tu trabajo como documento de Word.

**0.2**
- Las fórmulas se dibujan mientras las escribes.
- Una revisión antes de entregar.
- Cuatro plantillas más: TFG, práctica, examen y póster.
- Busca en todo el proyecto, cambia el nombre de etiquetas y citas en todas partes y déjate notas.

[Todas las versiones y sus cambios](https://github.com/darkaimos/proofmark/releases)

## Lo que conviene saber

| | |
| --- | --- |
| **Precio** | Gratis, sin versión de pago |
| **Sistemas** | Windows y Linux, de 64 bits |
| **Descarga** | Instalador de 15 MB en Windows, ZIP de 27 MB en Linux |
| **LaTeX** | No hace falta: Proofmark descarga un motor pequeño. También funciona con TeX Live y MiKTeX |
| **Internet** | Solo la primera vez que usas un motor o un paquete. Después puedes trabajar sin conexión |
| **Idiomas** | Español e inglés, corrector incluido |
| **Tus archivos** | Archivos `.tex` normales en una carpeta tuya. Los proyectos de Overleaf se abren tal cual |

## Primeros pasos

1. Consigue Proofmark:
   - **Windows**: descarga `proofmark-windows-x64-setup.exe` y ábrelo. No necesita permisos de administrador. Si prefieres
     no instalar nada, usa el ZIP.
   - **Linux**: descarga el ZIP, descomprímelo y abre `proofmark`.
2. Elige una plantilla (TFG, artículo, práctica, examen, póster, diapositivas, currículum…) o importa un ZIP de Overleaf o de otro editor, o un documento de Word.
3. La primera vez, Proofmark ofrece descargar [Tectonic](https://tectonic-typesetting.github.io) (10–21 MB), que
   convierte el LaTeX en PDF. Si ya tienes TeX Live o MiKTeX, puedes usarlo en su lugar.

> [!NOTE]
> El instalador de Windows no está firmado, así que puede salir un aviso azul. Pulsa **Más información** y
> **Ejecutar de todas formas**.

![La pantalla de inicio con sus plantillas](docs/es/start.png)

## Qué puedes hacer

**Escribir sin pelearte con LaTeX**
- El PDF se actualiza solo al dejar de escribir, y el trabajo se guarda sobre la marcha.
- Las fórmulas se ven dibujadas junto al código mientras las escribes.
- Los errores se explican con palabras claras, y muchos se arreglan con un botón.
- Las órdenes, citas, etiquetas y paquetes se completan mientras escribes.
- La ortografía se revisa en español e inglés.

**Añadir cosas sin aprenderte las órdenes**
- Edita las tablas como en una hoja de cálculo, o pega celdas directamente desde Excel.
- Arrastra o pega imágenes, capturas de pantalla incluidas.
- Añade referencias con su DOI, ISBN o número de arXiv.
- Pulsa `Ctrl+K` para buscar cualquier acción, archivo o sección.
- Guarda como fragmento lo que repites y escríbelo con una palabra corta *(versión previa)*.
- Busca y reemplaza en todos los capítulos a la vez.
- Cambia el nombre de una etiqueta o una cita y se cambia en todos los sitios donde se usa.
- Déjate notas. Se ven en una lista junto al esquema y nunca salen en el PDF.

**Entregar sin sorpresas**
- Una revisión antes de entregar encuentra referencias rotas, notas olvidadas, palabras repetidas, imágenes borrosas,
  texto fuera del margen y restos de la plantilla.

**Trabajar con quien usa Word**
- Abre un `.docx` o un `.odt`: sale un LaTeX limpio con sus títulos, tablas, imágenes, ecuaciones y notas al pie. Los
  comentarios pasan a ser notas y las referencias cruzadas siguen funcionando.
- Guarda como `.docx`: las ecuaciones se pueden editar en Word, las citas y los números coinciden con los del PDF, y los
  dibujos de TikZ van como imágenes. El diseño es el de Word, así que no queda idéntico al PDF.

![El mismo documento en PDF y en Word](docs/es/word.png)

**Tener tu trabajo a salvo, y tuyo**
- Tus documentos son archivos normales en tu equipo, que cualquier otro editor puede abrir.
- Se guarda una versión cada pocos minutos: puedes ver qué ha cambiado y volver atrás.
- Saca un PDF que marca lo añadido y lo quitado desde cualquiera de esas versiones *(versión previa)*.
- Con doble clic en el PDF vas a ese punto del código.

| Editor de tablas | Buscador de acciones |
| --- | --- |
| ![Una tabla editada como hoja de cálculo](docs/es/table.png) | ![Buscar una acción escribiendo](docs/es/finder.png) |

## Cuatro temas

Oscuro, claro, *Consola* y *Neón*. La app está en español y en inglés.

| Consola | Neón |
| --- | --- |
| ![Tema Consola](docs/es/console.png) | ![Tema Neón](docs/es/neon.png) |

<details>
<summary><b>Atajos de teclado</b></summary>

| Atajo | Acción |
| --- | --- |
| `Ctrl+Intro` o `F5` | Compilar |
| `Ctrl+K` | Buscar cualquier acción, archivo o sección |
| `Ctrl+J` | Ver la línea actual en el PDF |
| `Ctrl+B`, `Ctrl+I`, `Ctrl+M` | Negrita, cursiva, fórmula |
| `Ctrl+Espacio` | Autocompletar |
| `Tab` o `Intro` | Aceptar una sugerencia |
| `Ctrl+F` | Buscar y reemplazar |
| `Ctrl+Mayús+F` | Buscar y reemplazar en todo el proyecto |
| `Ctrl+Mayús+N` | Nota para ti |
| `F2` | Cambiar el nombre de la etiqueta o cita del cursor |
| `Ctrl+E` | Exportar el PDF |
| `Ctrl+N`, `Ctrl+O` | Documento nuevo, abrir carpeta |
| `Ctrl+W`, `Ctrl+Tab` | Cerrar pestaña, siguiente pestaña |
| `Ctrl+Mayús+A`, `Ctrl+Mayús+P` | Mostrar u ocultar los archivos, el PDF |
| `Ctrl++`, `Ctrl+-` | Tamaño de letra |
| `Ctrl+rueda` sobre el PDF | Zoom |

</details>

## Privacidad y seguridad

Tus documentos no salen de tu equipo. Proofmark solo se conecta para descargar el motor de LaTeX y sus paquetes (y
[Pandoc](https://pandoc.org), la primera vez que usas documentos de Word), para buscar
una referencia cuando se lo pides y para preguntar a GitHub, una vez al día, si hay una versión nueva. Esto último se
puede quitar en el menú.

Compilar un proyecto ajeno no puede ejecutar órdenes en tu equipo.

## Ayuda y colaboración

¿Has encontrado un fallo o tienes una idea? [Cuéntalo aquí](https://github.com/darkaimos/proofmark/issues). Para compilar
Proofmark desde el código, mira [CONTRIBUTING.md](CONTRIBUTING.md) (en inglés).

## Licencia

[MIT](LICENSE). Hecho en Rust con [GPUI](https://crates.io/crates/gpui). Los [diccionarios](assets/diccionarios) son los
de LibreOffice y la [letra del editor](assets/fuentes) es JetBrains Mono, cada uno con su licencia libre. La vista
previa de fórmulas la dibuja [RaTeX](https://github.com/erweixin/RaTeX) con las letras de KaTeX.
