use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, LazyLock};
use std::sync::atomic::AtomicBool;

use anyhow::{Result, bail};
use regex::Regex;

use super::super::engine::{self, Engine};
use super::super::i18n::{Lang, t};
use super::super::pdf::Document;
use super::super::project;
use super::numbers::{self, Prepared, find_image, references_title, say};
use super::run;

const FILTER: &str = include_str!("../../../assets/word/exportar.lua");
const STYLE: &str = include_str!("../../../assets/word/numerico.csl");
const LOOK: &[u8] = include_bytes!("../../../assets/word/estilo.docx");
/// Puntos por pulgada de los dibujos y los PDF que se pasan a imagen.
const SHARP: f32 = 220.0;

pub struct Exported {
    /// Dibujos o imágenes que no han pasado. En su sitio queda un aviso.
    pub missing: usize,
    /// Órdenes con texto dentro que no se han entendido, y que por tanto falta.
    pub unknown: Vec<String>,
}

/// Guarda el documento como `.docx`. `main` tiene que estar guardado en el disco.
pub fn export(pandoc: &Path, engine: Option<&Engine>, main: &Path, target: &Path) -> Result<Exported> {
    let root = main.parent().unwrap_or(Path::new("."));
    let source = numbers::flatten(main);
    if !source.contains("\\documentclass") {
        bail!(t("Ningún archivo .tex del proyecto tiene \\documentclass."));
    }
    let lang = numbers::language(&source);
    let mut doc = numbers::prepare(&source, &today(lang));
    // Sin punto inicial: LaTeX no lee imágenes de carpetas ocultas.
    let temp = tempfile::Builder::new().prefix("proofmark").tempdir()?;
    let write = |name: &str, text: &[u8]| -> Result<PathBuf> {
        let path = temp.path().join(name);
        std::fs::write(&path, text)?;
        Ok(path)
    };

    let mut missing = 0;
    let mut images = Vec::new();
    let drawn = drawings(&doc, engine, root, temp.path());
    for ix in 0..doc.drawings.len() {
        match drawn.get(ix).cloned().flatten() {
            Some((path, inches)) => images.push((format!("pmk-dibujo-{ix}"), path, Some(inches))),
            None => missing += 1,
        }
    }
    doc.images.sort();
    doc.images.dedup();
    for name in &doc.images {
        let ready = find_image(name, root, &source).and_then(|path| usable(&path, temp.path(), images.len()));
        match ready {
            Some((path, inches)) => images.push((name.clone(), path, inches)),
            None => missing += 1,
        }
    }

    let bib: Vec<PathBuf> = doc
        .bibliographies
        .iter()
        .map(|name| root.join(if name.ends_with(".bib") { name.clone() } else { format!("{name}.bib") }))
        .filter(|path| path.is_file())
        .collect();
    let quote = |text: &str| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " "));
    let mut filter = String::from("local images = {\n");
    for (name, path, inches) in &images {
        let _ = writeln!(filter, "  [{}] = {{ {}, {} }},", quote(name), quote(&path.to_string_lossy()), inches.map_or("nil".into(), |i| format!("{i:.2}")));
    }
    let _ = write!(
        filter,
        "}}\nlocal missing_image = {}\nlocal toc_title = {}\nlocal toc_note = {}\nlocal references_title = {}\nlocal chapters = {}\nlocal titled = {}\nlocal spanish = {}\n",
        quote(say("Falta la imagen", Some(lang))),
        quote(say("Índice", Some(lang))),
        quote(say("Para que salgan las páginas, pulsa aquí con el botón derecho y elige «Actualizar campos».", Some(lang))),
        quote(doc.references_title.as_deref().unwrap_or(references_title(lang, doc.chapters))),
        doc.chapters,
        doc.titled || doc.class == "beamer",
        lang == Lang::Es,
    );
    filter.push_str(FILTER);

    let text = format!("{}\\begin{{document}}{}\\end{{document}}\n", doc.preamble, doc.body);
    let mut command = Command::new(pandoc);
    // En la carpeta del proyecto, para que encuentre los paquetes propios.
    command.current_dir(root).args(["-f", "latex", "-t", "docx", "--verbose"]);
    command.arg(write("documento.tex", text.as_bytes())?);
    command.arg("--reference-doc").arg(write("estilo.docx", LOOK)?);
    command.arg("-M").arg(if lang == Lang::Es { "lang=es-ES" } else { "lang=en-US" });
    command.arg("--lua-filter").arg(write("filtro.lua", filter.as_bytes())?);
    if !bib.is_empty() {
        command.arg("--citeproc");
        for file in &bib {
            command.arg("--bibliography").arg(std::path::absolute(file)?);
        }
        if let Some(sorted) = numeric(&doc) {
            let style = STYLE.replace("<!--orden-->", if sorted { "<sort><key macro=\"autor\"/><key variable=\"issued\"/></sort>" } else { "" });
            command.arg("--csl").arg(write("citas.csl", style.as_bytes())?);
        }
    }
    let out = temp.path().join("salida.docx");
    command.arg("-o").arg(&out);
    let said = run(&mut command)?;
    std::fs::copy(&out, target)?;
    Ok(Exported { missing, unknown: unknown(&said, doc.preamble.lines().count()) })
}

/// Lo que Pandoc dice haberse saltado, sin lo que solo es formato.
fn unknown(said: &str, preamble: usize) -> Vec<String> {
    static SKIPPED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)Skipped '(\\[A-Za-z]+)([^\n]*?)' at [^\n]*?line (\d+)").unwrap());
    static WORDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{[^{}\\]*\p{L}{2}").unwrap());
    const FORMAT: &str = " begin end vspace hspace setlength addtolength setcounter addtocounter stepcounter refstepcounter label pagestyle thispagestyle pagenumbering color \
        definecolor colorlet hypersetup lstset sisetup tcbset captionsetup setlist geometry newgeometry selectlanguage foreignlanguage markboth markright markright \
        addcontentsline addtocontents phantomsection index usepackage bibliographystyle renewcommand fontsize fontfamily fontseries usefont linespread rule usetheme \
        setbeamertemplate setbeamercolor setbeamerfont rowcolor cellcolor columncolor arrayrulecolor pagecolor hyphenation graphicspath nocite inserttitle includepdf ";
    let mut out: Vec<String> = SKIPPED
        .captures_iter(said)
        .filter(|c| c[3].parse::<usize>().is_ok_and(|line| line > preamble) && WORDS.is_match(&c[2]))
        .map(|c| c[1].to_string())
        .filter(|name| !FORMAT.split_whitespace().any(|known| known == &name[1..]))
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lost_text_is_reported() {
        let said = "[INFO] Skipped '\\foo{hola mundo}' at x.tex line 9 column 1\n[INFO] Skipped '\\vspace{2cm}' at x.tex line 9 column 1\n\
            [INFO] Skipped '\\bar{3}' at x.tex line 9 column 1\n[INFO] Skipped '\\pre{texto}' at x.tex line 2 column 1\n[INFO] Skipped '\\foo{otra vez}' at x.tex line 10 column 1";
        assert_eq!(unknown(said, 5), ["\\foo"]);
    }
}

/// Citas con número, y si la lista va por orden alfabético. `None`: con autor y año.
fn numeric(doc: &Prepared) -> Option<bool> {
    let style = doc.style.to_lowercase();
    let named = ["apalike", "plainnat", "abbrvnat", "agsm", "dcu", "chicago", "apacite", "authoryear", "harvard"];
    if named.iter().any(|name| style.contains(name)) && !doc.preamble.contains("numbers") {
        return None;
    }
    if doc.preamble.contains("style=authoryear") || doc.preamble.contains("style=apa") {
        return None;
    }
    Some(!["unsrt", "ieeetr", "ieeetran"].iter().any(|name| style.contains(name)) && !doc.preamble.contains("sorting=none"))
}

/// Compila los dibujos de TikZ, uno por página, y los pasa a imagen.
fn drawings(doc: &Prepared, engine: Option<&Engine>, root: &Path, temp: &Path) -> Vec<Option<(PathBuf, f32)>> {
    let Some(engine) = engine.filter(|_| !doc.drawings.is_empty()) else { return Vec::new() };
    let work = temp.join("dibujos");
    // Una copia: así no se ensucia el proyecto, y los datos y paquetes propios siguen a mano.
    let mut left = 60_000_000u64;
    for entry in project::scan(root) {
        let Ok(inside) = entry.path.strip_prefix(root) else { continue };
        let size = std::fs::metadata(&entry.path).map_or(0, |m| m.len());
        if entry.is_dir {
            let _ = std::fs::create_dir_all(work.join(inside));
        } else if size < 5_000_000 && size <= left {
            left -= size;
            let to = work.join(inside);
            let _ = to.parent().map(std::fs::create_dir_all);
            let _ = std::fs::copy(&entry.path, to);
        }
    }
    let _ = std::fs::create_dir_all(&work);
    // La bibliografía no pinta nada aquí, y obligaría a llamar a otros programas.
    static REFERENCES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\\usepackage\s*(?:\[[^\]]*\])?\s*\{(?:biblatex|natbib|cleveref)\}|\\(?:addbibresource|bibliographystyle)\s*\{[^{}]*\}").unwrap());
    let mut text = REFERENCES.replace_all(&doc.preamble, "").into_owned();
    text.push_str("\n\\usepackage[active,tightpage]{preview}\n\\setlength{\\PreviewBorder}{2pt}\n\\begin{document}\n");
    for line in &doc.settings {
        let _ = writeln!(text, "{line}");
    }
    for drawing in &doc.drawings {
        let _ = write!(text, "\\begin{{preview}}\n{drawing}\n\\end{{preview}}\n\n");
    }
    text.push_str("\\end{document}\n");
    let main = work.join("pmk-dibujos.tex");
    if std::fs::write(&main, text).is_err() {
        return Vec::new();
    }
    let pdf = engine::compile(engine, &main, &Arc::new(AtomicBool::new(false)), &Arc::default()).ok().and_then(|out| out.pdf);
    let Some(document) = pdf.and_then(|bytes| Document::open(bytes).ok()) else { return Vec::new() };
    // Con un error a mitad, las páginas ya no corresponden a los dibujos.
    if document.sizes.len() != doc.drawings.len() {
        return Vec::new();
    }
    (0..doc.drawings.len()).map(|ix| picture(&document, ix, &temp.join(format!("dibujo-{ix}.png")))).collect()
}

/// Una imagen que Word admita, y su ancho natural en pulgadas si era un PDF.
fn usable(path: &Path, temp: &Path, ix: usize) -> Option<(PathBuf, Option<f32>)> {
    let extension = path.extension()?.to_string_lossy().to_lowercase();
    if extension != "pdf" {
        return ["png", "jpg", "jpeg", "gif", "bmp"].contains(&extension.as_str()).then(|| std::path::absolute(path).ok()).flatten().map(|p| (p, None));
    }
    let document = Document::open(std::fs::read(path).ok()?).ok()?;
    let (path, inches) = picture(&document, 0, &temp.join(format!("imagen-{ix}.png")))?;
    Some((path, Some(inches)))
}

fn picture(document: &Document, page: usize, to: &Path) -> Option<(PathBuf, f32)> {
    let (width, _) = *document.sizes.get(page)?;
    let bitmap = document.render(page, SHARP / 72.0)?;
    let mut pixels = bitmap.bgra;
    for p in pixels.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    image::RgbaImage::from_raw(bitmap.width, bitmap.height, pixels)?.save(to).ok()?;
    Some((to.to_path_buf(), width / 72.0))
}

fn today(lang: Lang) -> String {
    const ES: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
    const EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let now = jiff::Zoned::now();
    let month = now.month() as usize - 1;
    match lang {
        Lang::Es => format!("{} de {} de {}", now.day(), ES[month], now.year()),
        Lang::En => format!("{} {}, {}", EN[month], now.day(), now.year()),
    }
}
