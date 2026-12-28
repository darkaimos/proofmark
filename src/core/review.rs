//! Lo que conviene mirar antes de entregar: cosas que compilan bien y quedan mal.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::fixes::Fix;
use super::i18n::{Lang, t, tf};
use super::log::{Issue, Severity};
use super::outline::strip_comment;
use super::pdf::Picture;
use super::{spell, templates};

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
    };
}

re!(LITERAL, r"\\(begin|end)\{(?:verbatim\*?|lstlisting|minted|comment)\}");
// «TODO el mundo» es español corriente: la nota lleva detrás dos puntos, un paréntesis o nada.
re!(NOTE, r"\b(?:FIXME|XXX|TBD)\b|\bTODO\s*(?:[:(\]]|$)|\?\?\?");
re!(NOTE_COMMAND, r"\\(?:todo|missingfigure|fixme)\b");
re!(FILLER, r"(?i)\blorem ipsum\b|\\(?:lipsum|blindtext|Blindtext|kant)\b");
re!(EMPTY, r"\\(?:[a-zA-Z]*ref|[a-zA-Z]*cite[a-zA-Z]*)\*?(?:\[[^\]]*\])*\{\s*\}");
re!(FLOAT, r"\\(begin|end)\{(figure|table)\*?\}");
re!(TAGGED, r"\\label\{([^{}]+)\}");
re!(MENTION, r"\\(?:[a-zA-Z]*ref|hyperlink)\*?\{([^{}]+)\}|\\hyperref\[([^\]]+)\]|\\[cC]refrange\{([^{}]+)\}\{([^{}]+)\}");
re!(HEADING, r"^\s*\\(part|chapter|section|subsection|subsubsection)\*?(?:\[[^\]]*\])?\{");
re!(IMAGE, r"\\includegraphics\*?(?:\[[^\]]*\])?\{([^{}]+)\}");
re!(FOLDERS, r"\\graphicspath\{((?:\s*\{[^{}]*\})+)\s*\}");
re!(TOO_WIDE, r"^Overfull \\hbox \(([\d.]+)pt");
re!(CLASS, r"\\documentclass(?:\[[^\]]*\])?\{([^{}]+)\}");

/// Lo que ya se nota al mirar la página: unos dos milímetros.
const VISIBLE_OVERFLOW: f32 = 5.0;
/// Por debajo, impreso se ve borroso.
const SHARP: f32 = 150.0;
/// Más pequeñas, en puntos, son iconos y logotipos.
const SMALL: f32 = 85.0;

/// Lo que se sabe del último PDF.
#[derive(Default)]
pub struct Printed {
    pub size: Option<(f32, f32)>,
    pub pictures: Vec<Picture>,
}

/// `files`: el principal, que va primero, y los que incluye. `issues`: lo que dijo la compilación.
pub fn review(files: &[(PathBuf, String)], issues: &[Issue], printed: &Printed) -> Vec<Issue> {
    let Some((main, source)) = files.first() else { return Vec::new() };
    let mut out: Vec<Issue> = issues.iter().filter(|i| matters(i)).cloned().collect();
    let slides = CLASS.captures(source).is_some_and(|c| &c[1] == "beamer");
    let mentioned: HashSet<&str> = files.iter().flat_map(|(_, text)| text.lines()).flat_map(|line| mentions(strip_comment(line))).collect();
    let samples = samples();
    for (path, text) in files {
        read_lines(path, text, path == main, &samples, &mut out);
        repeated_words(path, text, &mut out);
        if !slides {
            floats(path, text, &mentioned, &mut out);
            empty_sections(path, text, &mut out);
        }
    }
    pictures(files, printed, &mut out);
    paper(main, source, printed, &mut out);
    for issue in out.iter_mut().filter(|i| i.message.starts_with("Overfull")) {
        issue.severity = Severity::Warning;
    }
    // Dentro de cada gravedad, según se lee el documento.
    let place = |issue: &Issue| files.iter().position(|(path, _)| Some(path) == issue.file.as_ref()).unwrap_or(files.len());
    out.sort_by_key(|i| (i.severity, place(i), i.line));
    out
}

fn finding(severity: Severity, file: &Path, row: usize, message: impl Into<String>, hint: impl Into<String>) -> Issue {
    Issue {
        severity,
        file: Some(file.to_path_buf()),
        line: Some(row as u32 + 1),
        message: message.into(),
        hint: Some(hint.into()),
        fix: None,
    }
}

/// De lo que dice LaTeX sobre la maquetación solo cuenta lo que se ve.
fn matters(issue: &Issue) -> bool {
    issue.severity != Severity::Layout
        || TOO_WIDE.captures(&issue.message).and_then(|c| c[1].parse::<f32>().ok()).is_some_and(|pt| pt >= VISIBLE_OVERFLOW)
}

fn mentions(line: &str) -> Vec<&str> {
    MENTION
        .captures_iter(line)
        .flat_map(|c| (1..=4).filter_map(|n| c.get(n)).collect::<Vec<_>>())
        .flat_map(|m| m.as_str().split(',').map(str::trim))
        .collect()
}

// Los datos de la portada: `\newcommand{\autor}{Tu nombre}`.
re!(DATUM, r"^\\newcommand\{\\\w+\}\{\p{Lu}");
/// Lo que viene en una plantilla y está bien tal cual.
const KEEP: [&str; 3] = ["\\scshape", "Lee cada pregunta", "Read each question"];

/// Los renglones de ejemplo de las plantillas, por si alguno se ha quedado.
fn samples() -> HashSet<&'static str> {
    templates::TEMPLATES
        .iter()
        .flat_map(|template| template.es.iter().chain(template.en))
        .filter(|(name, _)| name.ends_with(".tex"))
        .flat_map(|(_, text)| text.lines())
        .map(|line| strip_comment(line).trim())
        .filter(|line| !KEEP.iter().any(|text| line.contains(text)))
        .filter(|line| {
            if DATUM.is_match(line) {
                return true;
            }
            let named = ["\\title{", "\\author{"].iter().any(|c| line.starts_with(c)) || line.contains("Tu nombre") || line.contains("Your name");
            let heading = HEADING.is_match(line) || line.starts_with("\\begin{");
            !heading && !line.contains("\\newcommand") && spell::words(line).len() >= if named { 1 } else { 4 }
        })
        .collect()
}

fn read_lines(path: &Path, text: &str, is_main: bool, samples: &HashSet<&str>, out: &mut Vec<Issue>) {
    let mut writing = !is_main || !text.contains("\\begin{document}");
    let mut literal = false;
    let mut sample_before = false;
    for (row, raw) in text.lines().enumerate() {
        for c in LITERAL.captures_iter(raw) {
            literal = &c[1] == "begin";
        }
        writing |= raw.contains("\\begin{document}");
        let line = strip_comment(raw);
        let is_sample = !literal && samples.contains(line.trim());
        // Un párrafo de ejemplo son varios renglones: basta con el primero.
        if is_sample && !sample_before {
            out.push(finding(Severity::Warning, path, row, line.trim(), t("Es texto de ejemplo de la plantilla. Cámbialo por el tuyo o quítalo.")));
        }
        sample_before = is_sample;
        if literal || !writing || line.contains("\\newcommand") {
            continue;
        }
        if FILLER.is_match(line) {
            out.push(finding(Severity::Warning, path, row, line.trim(), t("Hay texto de relleno.")));
        }
        if NOTE.is_match(line) || NOTE_COMMAND.is_match(line) {
            out.push(finding(Severity::Warning, path, row, line.trim(), t("Hay una nota pendiente, y sale en el PDF.")));
        } else if NOTE.is_match(&raw[line.len()..]) {
            out.push(finding(Severity::Layout, path, row, raw[line.len()..].trim(), t("Hay una nota pendiente en un comentario. No sale en el PDF.")));
        }
        if let Some(found) = EMPTY.find(line) {
            out.push(finding(Severity::Warning, path, row, found.as_str(), t("Esta cita o referencia está vacía.")));
        }
    }
}

/// «de de»: el ojo se lo salta, sobre todo con un cambio de línea en medio.
fn repeated_words(path: &Path, text: &str, out: &mut Vec<Issue>) {
    // Correctas repetidas: «no, no», «casi casi», «had had».
    const FINE: &[&str] = &["no", "sí", "ni", "ya", "muy", "casi", "bla", "had", "that"];
    let words = spell::words(text);
    for pair in words.windows(2) {
        let (first, second) = (&text[pair[0].clone()], &text[pair[1].clone()]);
        let between = &text[pair[0].end..pair[1].start];
        let together = !between.is_empty() && between.chars().all(char::is_whitespace) && between.matches('\n').count() < 2;
        // Con mayúscula puede ser un nombre: «Duran Duran».
        if together && first.chars().count() > 1 && first.to_lowercase() == second && !FINE.contains(&second) {
            let row = text[..pair[1].start].matches('\n').count();
            out.push(finding(Severity::Warning, path, row, format!("{first} {second}"), tf("La palabra «{}» está repetida.", &[&second])));
        }
    }
}

/// Figuras y tablas sin pie, o de las que el texto no habla.
fn floats(path: &Path, text: &str, mentioned: &HashSet<&str>, out: &mut Vec<Issue>) {
    let mut open: Option<(usize, bool)> = None;
    let (mut caption, mut labels) = (false, Vec::new());
    for (row, raw) in text.lines().enumerate() {
        let line = strip_comment(raw);
        for c in FLOAT.captures_iter(line).filter(|c| &c[1] == "begin") {
            open = Some((row, &c[2] == "figure"));
            (caption, labels) = (false, Vec::new());
        }
        let Some((start, figure)) = open else { continue };
        caption |= line.contains("\\caption");
        labels.extend(TAGGED.captures_iter(line).filter_map(|c| c.get(1)).map(|m| m.as_str()));
        if !FLOAT.captures_iter(line).any(|c| &c[1] == "end") {
            continue;
        }
        open = None;
        let message = if figure { "\\begin{figure}" } else { "\\begin{table}" };
        if !caption {
            let hint = if figure { t("Esta figura no tiene pie. Añádelo con \\caption.") } else { t("Esta tabla no tiene título. Añádelo con \\caption.") };
            out.push(finding(Severity::Warning, path, start, message, hint));
        } else if !labels.iter().any(|label| mentioned.contains(label)) {
            let hint = if figure { t("El texto no menciona esta figura. Suele pedirse que se cite con \\ref.") } else { t("El texto no menciona esta tabla. Suele pedirse que se cite con \\ref.") };
            out.push(finding(Severity::Layout, path, start, labels.first().map_or(message, |l| l), hint));
        }
    }
}

/// Un título y, justo detrás, otro del mismo nivel o el final.
fn empty_sections(path: &Path, text: &str, out: &mut Vec<Issue>) {
    const LEVELS: [&str; 5] = ["part", "chapter", "section", "subsection", "subsubsection"];
    let mut last: Option<(usize, usize, &str)> = None;
    let mut literal = false;
    for (row, raw) in text.lines().enumerate() {
        for c in LITERAL.captures_iter(raw) {
            literal = &c[1] == "begin";
        }
        let line = strip_comment(raw).trim();
        let heading = (!literal).then(|| HEADING.captures(line)).flatten();
        let level = heading.and_then(|c| LEVELS.iter().position(|l| *l == &c[1]));
        if let Some((start, open, title)) = last {
            if level.is_some_and(|level| level <= open) || line.starts_with("\\end{document}") {
                out.push(finding(Severity::Warning, path, start, title, t("Este apartado está vacío.")));
            }
        }
        match level {
            // Con algo detrás en el mismo renglón no está vacío.
            Some(level) => last = line.ends_with('}').then_some((row, level, line)),
            None if line.is_empty() || (line.starts_with("\\label{") && line.ends_with('}')) => {}
            None => last = None,
        }
    }
}

/// Imágenes con pocos puntos para el tamaño al que salen.
fn pictures(files: &[(PathBuf, String)], printed: &Printed, out: &mut Vec<Issue>) {
    let blurry: Vec<&Picture> = printed.pictures.iter().filter(|p| p.density < SHARP && p.width.max(p.height) >= SMALL).collect();
    if blurry.is_empty() {
        return;
    }
    let used = used_images(files);
    let mut seen = HashSet::new();
    for picture in blurry {
        let owner = used.iter().find(|u| u.pixels == picture.pixels);
        if !seen.insert(owner.map_or(format!("{:?}", picture.pixels), |u| u.name.clone())) {
            continue;
        }
        let density = picture.density.round() as u32;
        let hint = tf("Se verá borrosa al imprimir: sale a {} puntos por pulgada y lo recomendable son 300. Usa una imagen más grande o ponla más pequeña.", &[&density]);
        let (width, height) = picture.pixels;
        out.push(match owner {
            Some(u) => finding(Severity::Warning, &u.file, u.row, format!("{} ({width} × {height})", u.name), hint),
            None => Issue {
                severity: Severity::Warning,
                file: None,
                line: None,
                message: tf("Imagen de la página {} ({} × {})", &[&(picture.page + 1), &width, &height]),
                hint: Some(hint),
                fix: None,
            },
        });
    }
}

struct Used {
    file: PathBuf,
    row: usize,
    name: String,
    pixels: (u32, u32),
}

fn used_images(files: &[(PathBuf, String)]) -> Vec<Used> {
    let Some(base) = files.first().and_then(|(main, _)| main.parent()) else { return Vec::new() };
    let mut folders = vec![base.to_path_buf()];
    for (_, text) in files {
        for c in FOLDERS.captures_iter(text) {
            folders.extend(c[1].split(['{', '}']).map(str::trim).filter(|f| !f.is_empty()).map(|f| base.join(f)));
        }
    }
    let mut out = Vec::new();
    for (path, text) in files {
        for (row, raw) in text.lines().enumerate() {
            for c in IMAGE.captures_iter(strip_comment(raw)) {
                let name = c[1].trim().to_string();
                let found = folders.iter().find_map(|folder| {
                    ["", ".png", ".jpg", ".jpeg", ".PNG", ".JPG"].iter().find_map(|ext| pixels(&folder.join(format!("{name}{ext}"))))
                });
                out.extend(found.map(|pixels| Used { file: path.clone(), row, name, pixels }));
            }
        }
    }
    out
}

/// Ancho y alto de un PNG o un JPEG, leyendo solo su cabecera.
fn pixels(path: &Path) -> Option<(u32, u32)> {
    if !path.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(1_000_000).read_to_end(&mut bytes).ok()?;
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let number = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        return Some((number(16)?, number(20)?));
    }
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut at = 2;
    loop {
        let [0xff, kind, high, low] = *bytes.get(at..at + 4)? else { return None };
        // Los bloques SOF llevan el tamaño; C4, C8 y CC son otra cosa.
        if (0xc0..=0xcf).contains(&kind) && ![0xc4, 0xc8, 0xcc].contains(&kind) {
            let side = |n: usize| Some(u16::from_be_bytes([*bytes.get(at + n)?, *bytes.get(at + n + 1)?]) as u32);
            return Some((side(7)?, side(5)?));
        }
        at += 2 + u16::from_be_bytes([high, low]) as usize;
    }
}

/// LaTeX usa por defecto el papel de Estados Unidos.
fn paper(main: &Path, source: &str, printed: &Printed, out: &mut Vec<Issue>) {
    let letter = printed.size.is_some_and(|(w, h)| (w - 612.0).abs() < 2.0 && (h - 792.0).abs() < 2.0);
    if !letter || spell::document_lang(source) != Some(Lang::Es) || source.contains("letterpaper") {
        return;
    }
    let row = source.lines().position(|l| strip_comment(l).contains("\\documentclass")).unwrap_or(0);
    let mut issue = finding(Severity::Warning, main, row, "letterpaper", t("El PDF sale en tamaño carta, el de Estados Unidos, y no en A4."));
    issue.fix = Some(Fix::A4);
    out.push(issue);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(body: &str) -> String {
        format!("\\documentclass[a4paper]{{article}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n")
    }

    /// Líneas del cuerpo, desde 1, y mensajes.
    fn found(body: &str) -> Vec<(u32, String)> {
        let files = [(PathBuf::from("/p/main.tex"), doc(body))];
        review(&files, &[], &Printed::default()).into_iter().map(|i| (i.line.unwrap() - 2, i.message)).collect()
    }

    fn lines(body: &str) -> Vec<u32> {
        found(body).into_iter().map(|(line, _)| line).collect()
    }

    #[test]
    fn notes_and_filler_are_found() {
        assert_eq!(lines("Falta esto TODO: mirar\nTODO el mundo lo sabe\nHola % TODO\n\\todo{x}\nLorem ipsum dolor\nVer \\cite{} y \\ref{a}\n¿Seguro???"), [1, 4, 5, 6, 7, 3]);
        assert!(lines("\\begin{verbatim}\nTODO: x\n\\end{verbatim}\n\\newcommand{\\nota}{\\todo{x}}").is_empty());
    }

    #[test]
    fn repeated_words_are_found() {
        assert_eq!(found("El perro de\nde la casa. Casa grande.\n\nNo, no y casi casi.\n\nuno\n\nuno"), [(2, "de de".into())]);
        assert!(lines("Duran Duran toca $x$ $x$ y \\textbf{uno} uno-uno").is_empty());
    }

    #[test]
    fn figures_need_a_caption_and_a_mention() {
        let figure = |inside: &str| format!("\\begin{{figure}}[h]\n{inside}\n\\end{{figure}}\n");
        assert_eq!(lines(&figure("x")), [1]);
        assert_eq!(lines(&figure("\\caption{a}\\label{fig:a}")), [1]);
        assert!(lines(&(figure("\\caption{a}\\label{fig:a}") + "Ver \\cref{x, fig:a}.")).is_empty());
        assert!(lines(&(figure("\\caption{a}\\label{fig:a}") + "Ver \\hyperref[fig:a]{esta}.")).is_empty());
    }

    #[test]
    fn empty_sections_are_found() {
        assert_eq!(lines("\\section{Uno}\n\\label{s}\n\n\\section{Dos}\n\\subsection{Tres}\nHola\n\\section{Cuatro}"), [1, 7]);
        assert!(lines("\\section{Uno}\n\\input{x}\n\\section{Dos} Hola").is_empty());
    }

    #[test]
    fn leftovers_of_a_template_are_found() {
        for template in templates::TEMPLATES.iter().filter(|template| template.id != "vacio") {
            for set in [template.es, template.en] {
                let tex = set.iter().filter(|(name, _)| name.ends_with(".tex"));
                let files: Vec<_> = tex.map(|(name, text)| (Path::new("/p").join(name), text.to_string())).collect();
                assert!(files[0].1.contains("\\documentclass"));
                let found = review(&files, &[], &Printed::default());
                assert!(found.iter().any(|i| i.hint.as_deref() == Some(t("Es texto de ejemplo de la plantilla. Cámbialo por el tuyo o quítalo."))), "{}", template.id);
                // Aparte de eso, una plantilla no puede venir con fallos.
                let other: Vec<_> = found.iter().filter(|i| i.severity != Severity::Layout && !samples().contains(i.message.as_str())).collect();
                assert!(other.is_empty(), "{}: {other:#?}", template.id);
            }
        }
        let data = "\\newcommand{\\autor}{Tu nombre}";
        assert!(samples().contains(data) && !samples().contains("\\newcommand{\\autor}{Ana}"));
        assert!(!samples().iter().any(|line| line.contains("Trabajo de fin de grado") || line.contains("Lee cada")));
        assert!(lines("\\section{Introducción}\nMi texto.\n\\section{Conclusiones}\nFin.").is_empty());
    }

    #[test]
    fn only_visible_overflows_count() {
        let layout = |message: &str| Issue { severity: Severity::Layout, file: None, line: None, message: message.into(), hint: None, fix: None };
        assert!(matters(&layout("Overfull \\hbox (12.3pt too wide) in paragraph at lines 3--4")));
        assert!(!matters(&layout("Overfull \\hbox (1.3pt too wide) in paragraph at lines 3--4")));
        assert!(!matters(&layout("Underfull \\hbox (badness 10000)")));
    }

    #[test]
    fn blurry_pictures_point_to_their_line() {
        let folder = tempfile::tempdir().unwrap();
        let png = [b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(), &200u32.to_be_bytes(), &100u32.to_be_bytes()].concat();
        std::fs::create_dir(folder.path().join("img")).unwrap();
        std::fs::write(folder.path().join("img/foto.png"), png).unwrap();
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 1, 0xff, 0xc0, 0, 17, 8, 0, 100, 0, 200, 3];
        std::fs::write(folder.path().join("otra.jpg"), jpeg).unwrap();
        assert_eq!(pixels(&folder.path().join("otra.jpg")), Some((200, 100)));
        std::fs::write(folder.path().join("rota.jpg"), &jpeg[..9]).unwrap();
        assert_eq!(pixels(&folder.path().join("rota.jpg")), None);

        let files = [(folder.path().join("main.tex"), doc("\\graphicspath{{img/}}\n\\includegraphics{foto}"))];
        let picture = |density, width| Picture { page: 2, pixels: (200, 100), width, height: 50.0, density };
        let run = |pictures| review(&files, &[], &Printed { size: None, pictures });
        let found = run(vec![picture(48.0, 300.0), picture(48.0, 300.0)]);
        assert_eq!((found.len(), found[0].line, found[0].message.as_str()), (1, Some(4), "foto (200 × 100)"));
        assert!(run(vec![picture(200.0, 300.0), picture(48.0, 40.0)]).is_empty());
    }

    #[test]
    fn letter_paper_is_noticed_in_spanish() {
        let source = "\\documentclass{article}\n\\usepackage[spanish]{babel}\n\\begin{document}\nHola\n\\end{document}\n";
        let run = |source: &str, size| review(&[(PathBuf::from("/p/main.tex"), source.to_string())], &[], &Printed { size: Some(size), pictures: vec![] });
        assert_eq!(run(source, (612.0, 792.0))[0].fix, Some(Fix::A4));
        assert!(run(source, (595.3, 841.9)).is_empty());
        assert!(run(&source.replace("spanish", "english"), (612.0, 792.0)).is_empty());
    }
}
