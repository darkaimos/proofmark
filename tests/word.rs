//! Ida y vuelta con Word. Necesitan Pandoc y un motor de LaTeX:
//!   PROOFMARK_PANDOC=/ruta/pandoc cargo test --test word -- --ignored
//! Con PROOFMARK_SALIDA=carpeta se quedan ahí los documentos, para mirarlos.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use proofmark::core::engine::{self, Engine, EngineChoice};
use proofmark::core::i18n::Lang;
use proofmark::core::log::Severity;
use proofmark::core::templates::TEMPLATES;
use proofmark::core::word;

fn engine() -> Engine {
    match std::env::var_os("PROOFMARK_TECTONIC") {
        Some(path) => Engine::Tectonic(path.into()),
        None => Engine::detect(EngineChoice::System).expect("hace falta un motor de LaTeX"),
    }
}

fn folder(name: &str) -> (Option<tempfile::TempDir>, PathBuf) {
    match std::env::var_os("PROOFMARK_SALIDA") {
        Some(out) => {
            let path = Path::new(&out).join(name);
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            (None, path)
        }
        None => {
            // Sin punto inicial: LaTeX no lee imágenes de carpetas ocultas.
            let dir = tempfile::Builder::new().prefix("proofmark").tempdir().unwrap();
            let path = dir.path().to_path_buf();
            (Some(dir), path)
        }
    }
}

/// El texto de un `.docx`, sin el formato.
fn text_of(docx: &Path) -> String {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(docx).unwrap()).unwrap();
    let mut xml = String::new();
    zip.by_name("word/document.xml").unwrap().read_to_string(&mut xml).unwrap();
    let xml = xml.replace("</w:p>", "\n").replace("</m:oMath>", " ");
    regex::Regex::new("<[^>]*>").unwrap().replace_all(&xml, "").replace("&amp;", "&")
}

fn compiles(folder: &Path) {
    let out = engine::compile(&engine(), &folder.join("main.tex"), &Arc::default(), &Arc::default()).unwrap();
    let errors: Vec<_> = out.issues.iter().filter(|i| i.severity == Severity::Error).collect();
    assert!(out.ok && errors.is_empty(), "{}: {errors:#?}", folder.display());
}

const DOC: &str = r"\documentclass{report}
\usepackage[spanish,es-tabla]{babel}
\usepackage{amsmath,tikz,graphicx,booktabs}
\newtheorem{teo}{Teorema}
\newcommand{\marca}[1]{\textbf{#1!}}
\title{Prueba}\author{Ana Ruiz \and Luis Gil}\date{\today}
\begin{document}
\maketitle
\tableofcontents
\chapter{Uno}\label{cap:uno}
% un comentario
Texto \marca{propio} con \emph{cursiva}, 50\,\% y una nota\footnote{Al pie.}. {\small 1 a} | \quad 600 000 \qquad 700 $x\quad 3$. \noindent 44 \medskip 55. Ver \autoref{fig:dibujo}, la \cref{tab:datos},
\eqref{eq:suma}, el punto~\ref{it:dos} y el apéndice~\ref{ap:mas}; teorema~\ref{teo:x}.
\begin{equation}\label{eq:suma}
  \sum_{i=1}^n i = \frac{n(n+1)}{2}
\end{equation}
\begin{align}
  a &= \begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix} \nonumber \\
  b &= \sqrt{c} \label{eq:b}
\end{align}
\include{cap/dos}
\begin{teo}\label{teo:x} Todo sube. \end{teo}
\begin{verbatim}
\section{no} % no
\end{verbatim}
\begin{thebibliography}{9}
\bibitem{uno} Primer libro.
\bibitem{dos} Segundo libro.
\end{thebibliography}
\appendix
\chapter{Más}\label{ap:mas}
\section{Detalle} Fin, según \cite{dos}. Mira \ref{eq:b} y \ref{sec:aqui}.
\end{document}
";

const DOS: &str = r"\chapter{Dos}
\section{Aquí}\label{sec:aqui}
\begin{figure}[htbp]
  \centering
  \begin{tikzpicture}\draw[thick,->] (0,0) -- (3,1) node[above] {ñ}; \fill[red] (1,1) circle (5mm);\end{tikzpicture}
  \caption{Un dibujo}\label{fig:dibujo}
\end{figure}
\begin{figure}
  \centering
  \includegraphics[width=0.5\textwidth]{foto}
  \caption{Una foto}
\end{figure}
\begin{table}
  \centering
  \caption{Datos}\label{tab:datos}
  \begin{tabular}{lr} \toprule Uno & Dos \\ \midrule a & 1 \\ \bottomrule \end{tabular}
\end{table}
\begin{enumerate} \item Nada. \item\label{it:dos} Algo. \end{enumerate}
\includegraphics{noexiste}
";

#[test]
#[ignore]
fn a_whole_document_goes_to_word() {
    let (_keep, dir) = folder("completo");
    std::fs::create_dir_all(dir.join("cap")).unwrap();
    std::fs::write(dir.join("main.tex"), DOC).unwrap();
    std::fs::write(dir.join("cap/dos.tex"), DOS).unwrap();
    image::RgbImage::from_pixel(80, 50, image::Rgb([30, 90, 200])).save(dir.join("foto.png")).unwrap();
    let target = dir.join("salida.docx");
    let done = word::export(&word::pandoc().unwrap(), Some(&engine()), &dir.join("main.tex"), &target, &Arc::default()).unwrap();
    let text = text_of(&target);
    println!("{text}");
    assert_eq!(done.missing, 1);
    for want in [
        "propio!", "1 a", "600 000", "700", "44", "55.", "Figura 2.1: Un dibujo", "Figura 2.2: Una foto", "Tabla 2.1: Datos", "Ver Figura\u{a0}2.1, la tabla\u{a0}2.1", "(1.1)", "(1.2)",
        "el punto\u{a0}2", "apéndice\u{a0}A", "[2]", "\\section{no} % no", "Falta la imagen: noexiste", "2.1", "Mira 1.2 y 2.1", "Bibliografía",
    ] {
        assert!(text.contains(want), "falta «{want}»");
    }
    assert!(!text.contains("PMK") && !text.contains("un comentario") && !text.contains('\u{E000}'));
}

#[test]
#[ignore]
fn every_template_goes_to_word_and_back() {
    let pandoc = word::pandoc().unwrap();
    for template in TEMPLATES {
        for lang in [Lang::Es, Lang::En] {
            let (_keep, dir) = folder(&format!("{}-{lang:?}", template.id));
            let dir = dir.join("doc");
            template.create(&dir, lang).unwrap();
            let target = dir.join("salida.docx");
            let done = word::export(&pandoc, Some(&engine()), &dir.join("main.tex"), &target, &Arc::default()).unwrap();
            assert_eq!(done.missing, 0, "{}", template.id);
            let text = text_of(&target);
            assert!(!text.contains("PMK") && !text.trim().is_empty(), "{}: {text}", template.id);
            assert!(!text.contains("[?]") && !text.contains("(?)"), "{}: {text}", template.id);
            let back = word::import(&pandoc, &target, &dir.join("vuelta")).unwrap();
            assert_eq!(back.missing, 0, "{}", template.id);
            compiles(&back.folder);
        }
    }
}

#[test]
#[ignore]
fn a_word_document_becomes_tidy_latex() {
    let (_keep, dir) = folder("importado");
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos/trabajo.docx");
    let done = word::import(&word::pandoc().unwrap(), &file, &dir).unwrap();
    assert_eq!((done.missing, done.folder.file_name().unwrap().to_str().unwrap()), (0, "trabajo"));
    let text = std::fs::read_to_string(done.folder.join("main.tex")).unwrap();
    println!("{text}");
    for want in [
        "[spanish,es-tabla,es-noshorthands]{babel}", "\\title{Trabajo de Redes}", "\\section{Introducción}\n", "\\textbf{negrita}", "\\uline{subrayado}",
        "\\sout{tachado}", "50\\% \\& \\$5", "\\item uno\n", "\\includegraphics[width=0.48\\linewidth]{imagenes/imagen1.png}", "\\caption{Una foto}",
        "Figura~\\ref{fig:otra-mas}, y en [véase] también", "\\label{fig:otra-mas}", "$\\leq$", "% TODO: Revisar este dato\n", "\\caption{Precios}",
        "Lápiz & 0,40 € \\\\", "\\frac{a}{b}", "\\multicolumn{2}",
    ] {
        assert!(text.contains(want), "falta «{want}»");
    }
    compiles(&done.folder);
    let old = dir.join("viejo.doc");
    std::fs::write(&old, "x").unwrap();
    assert!(word::import(&word::pandoc().unwrap(), &old, &dir).is_err());
    let broken = dir.join("roto.docx");
    std::fs::write(&broken, "x").unwrap();
    assert!(word::import(&word::pandoc().unwrap(), &broken, &dir).is_err());
    let names: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
    assert!(!names.iter().any(|n| n.to_string_lossy().starts_with('.')), "{names:?}");
}
