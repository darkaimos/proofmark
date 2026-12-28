//! Arreglos con un clic para los problemas más habituales.

use std::ops::Range;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::diagnose::plain_positions;
use super::engine;
use super::i18n::{t, tf};
use super::log::{ENCODING, Issue};
use super::outline::strip_comment;
use super::project::package_insertion;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Cambia la línea de T1 por una válida para todos los motores.
    Encoding,
    /// Añade las fuentes modernas equivalentes a las que faltan.
    Fonts,
    AddPackage(&'static str),
    Rename { from: String, to: &'static str },
    Remove(String),
    /// Poner la barra delante de un carácter especial suelto: `&`, `#`, `_`, `%`.
    Escape(char),
    EndDocument,
    /// Papel A4 en vez de carta.
    A4,
}

impl Fix {
    pub fn label(&self) -> String {
        match self {
            Fix::Encoding | Fix::Fonts => t("Arreglar").to_string(),
            Fix::AddPackage(name) => tf("Añadir {}", &[name]),
            Fix::Rename { to, .. } => tf("Cambiar a \\{}", &[to]),
            Fix::Remove(_) => t("Quitar").to_string(),
            Fix::Escape(c) => tf("Cambiar a \\{}", &[c]),
            Fix::A4 => t("Pasar a A4").to_string(),
            Fix::EndDocument => tf("Añadir {}", &[&"\\end{document}"]),
        }
    }

    /// Los paquetes y las fuentes se tocan en el documento principal, no en el capítulo.
    pub fn in_main(&self) -> bool {
        matches!(self, Fix::Encoding | Fix::Fonts | Fix::AddPackage(_) | Fix::EndDocument | Fix::A4)
    }

    /// Qué sustituir y por qué. `line` empieza en 1.
    pub fn edit(&self, text: &str, line: Option<u32>) -> Option<(Range<usize>, String)> {
        match self {
            Fix::Encoding => engine::encoding_fix(text),
            Fix::Fonts => engine::fonts_fix(text),
            Fix::AddPackage(name) => package_insertion(text, name).map(|(at, new)| (at..at, new)),
            Fix::Rename { from, to } => {
                let range = find_command(text, line?, from)?;
                Some((range, format!("\\{to}")))
            }
            Fix::Escape(c) => {
                let start: usize = text.split_inclusive('\n').take(line?.checked_sub(1)? as usize).map(str::len).sum();
                let row = text.get(start..)?.lines().next()?;
                let mut places = plain_positions(row, *c);
                if *c == '%' {
                    // Solo el del porcentaje: detrás puede haber un comentario de verdad.
                    places.truncate(1);
                }
                let mut new = row.to_string();
                places.iter().rev().for_each(|at| new.insert(*at, '\\'));
                (!places.is_empty()).then(|| (start..start + row.len(), new))
            }
            Fix::A4 => {
                static CLASS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^[^%\n]*?\\documentclass(\[)?").unwrap());
                let found = CLASS.captures(text)?;
                let at = found.get(0)?.end();
                Some((at..at, if found.get(1).is_some() { "a4paper, " } else { "[a4paper]" }.into()))
            }
            Fix::EndDocument => {
                let before = if text.ends_with('\n') { "" } else { "\n" };
                Some((text.len()..text.len(), format!("{before}\\end{{document}}\n")))
            }
            Fix::Remove(command) => Some((find_command(text, line?, command)?, String::new())),
        }
    }
}

/// Completa cada problema con su arreglo. `read` da el texto de un archivo del proyecto.
pub fn assign(issues: &mut Vec<Issue>, main: &str, read: impl Fn(&Path) -> Option<String>) {
    let mut fonts_seen = false;
    let encoding = issues.iter().any(|i| i.message == ENCODING);
    issues.retain(|issue| {
        // Al corregir la codificación aparecen también los caracteres que faltaban.
        if encoding && issue.message.starts_with("could not represent character") {
            return false;
        }
        // Un aviso por cada tamaño y grosor de la misma letra no aporta nada.
        let font = issue.message.starts_with("Font shape");
        !font || !std::mem::replace(&mut fonts_seen, true)
    });
    for issue in issues {
        let special = [("Misplaced alignment tab", '&'), ("macro parameter character #", '#'), ("Missing $ inserted", '_')];
        if let Some((_, c)) = special.iter().find(|(m, _)| issue.message.contains(m)) {
            let row = issue.file.as_deref().and_then(&read).zip(issue.line).and_then(|(text, n)| {
                // En una tabla o una fórmula ese carácter está bien puesto: el fallo es otro.
                (*c == '#' || in_prose(&text, n)).then(|| text.lines().nth(n as usize - 1).map(String::from))?
            });
            if row.is_some_and(|row| !plain_positions(&row, *c).is_empty()) {
                issue.fix = Some(Fix::Escape(*c));
                if *c == '_' {
                    issue.hint = Some(t("El guion bajo solo se usa en fórmulas. Para escribirlo tal cual usa \\_.").into());
                }
            }
            continue;
        }
        if issue.message == ENCODING {
            issue.fix = Some(Fix::Encoding);
        } else if issue.message.starts_with("Font shape") && engine::fonts_fix(main).is_some() {
            issue.fix = Some(Fix::Fonts);
        } else if let Some(command) = issue.message.strip_prefix("Undefined control sequence: \\") {
            let command = command.to_string();
            if let Some(package) = package_for(COMMAND_PACKAGES, &command) {
                issue.hint = Some(tf("\\{} necesita el paquete {}.", &[&command, &package]));
                issue.fix = Some(Fix::AddPackage(package));
                continue;
            }
            let (Some(file), Some(line)) = (&issue.file, issue.line) else { continue };
            let Some(text) = read(file) else { continue };
            let Some(range) = find_command(&text, line, &command) else { continue };
            let takes_text = text[range.end..].trim_start_matches(' ').starts_with(['{', '*', '[']);
            let similar = (command != "chapter").then(|| closest(&command)).flatten();
            if command == "chapter" {
                issue.hint = Some(t("Este tipo de documento no tiene capítulos: usa \\section, o cambia la clase a report o book.").into());
                issue.fix = Some(Fix::Rename { from: command, to: "section" });
            } else if let Some(to) = similar.filter(|_| takes_text) {
                issue.hint = Some(tf("LaTeX no conoce \\{}. ¿Querías escribir \\{}?", &[&command, &to]));
                issue.fix = Some(Fix::Rename { from: command, to });
            } else if !takes_text {
                issue.fix = Some(Fix::Remove(command));
            }
        } else if issue.message.contains("Environment") && issue.message.contains("undefined") {
            let name = issue.message.split("Environment ").nth(1).and_then(|r| r.split(' ').next()).unwrap_or("");
            if let Some(package) = package_for(ENVIRONMENT_PACKAGES, name.trim_end_matches('*')) {
                issue.hint = Some(tf("El entorno «{}» necesita el paquete {}.", &[&name, &package]));
                issue.fix = Some(Fix::AddPackage(package));
            }
        }
    }
}

/// `\negr` no debe encontrarse dentro de `\negrita`.
/// ¿Está esa línea en texto corriente, y no dentro de una tabla, una fórmula o un entorno desconocido?
fn in_prose(text: &str, line: u32) -> bool {
    const PROSE: &[&str] = &[
        "document", "itemize", "enumerate", "description", "center", "quote", "quotation", "abstract", "flushleft",
        "flushright", "figure", "table", "minipage", "frame", "block", "columns", "column", "multicols", "titlepage",
    ];
    let mut open: Vec<String> = Vec::new();
    for row in text.lines().take(line as usize).map(strip_comment) {
        for part in row.split('\\').skip(1) {
            let name = |p: &str| p.split('}').next().unwrap_or("").to_string();
            if let Some(rest) = part.strip_prefix("begin{") {
                open.push(name(rest));
            } else if let Some(rest) = part.strip_prefix("end{") {
                let closed = name(rest);
                if let Some(at) = open.iter().rposition(|o| *o == closed) {
                    open.truncate(at);
                }
            }
        }
    }
    open.iter().all(|name| PROSE.contains(&name.as_str()))
}

fn find_command(text: &str, line: u32, command: &str) -> Option<Range<usize>> {
    let start: usize = text.split_inclusive('\n').take(line.checked_sub(1)? as usize).map(str::len).sum();
    let row = strip_comment(text.get(start..)?.lines().next()?);
    let needle = format!("\\{command}");
    row.match_indices(&needle)
        .map(|(at, _)| start + at..start + at + needle.len())
        .find(|r| !text[r.end..].starts_with(|c: char| c.is_ascii_alphabetic()))
}

fn package_for(table: &[(&'static str, &[&str])], name: &str) -> Option<&'static str> {
    table.iter().find(|(_, names)| names.contains(&name)).map(|(package, _)| *package)
}

const COMMAND_PACKAGES: &[(&str, &[&str])] = &[
    ("graphicx", &["includegraphics", "rotatebox", "scalebox", "resizebox", "graphicspath"]),
    ("amsmath", &["text", "eqref", "dfrac", "tfrac", "binom", "operatorname", "DeclareMathOperator", "intertext", "boldsymbol"]),
    ("amssymb", &["mathbb", "mathfrak", "nexists", "varnothing", "therefore", "because", "leqslant", "geqslant", "square", "blacksquare"]),
    ("booktabs", &["toprule", "midrule", "bottomrule", "cmidrule", "addlinespace"]),
    ("hyperref", &["href", "url", "autoref", "hypersetup", "nameref"]),
    ("xcolor", &["color", "textcolor", "definecolor", "colorbox", "fcolorbox", "pagecolor", "rowcolor"]),
    ("siunitx", &["SI", "si", "qty", "unit", "num", "ang"]),
    ("listings", &["lstinputlisting", "lstset", "lstinline"]),
    ("multirow", &["multirow"]),
    ("subcaption", &["subcaption", "subcaptionbox"]),
    ("caption", &["captionof", "captionsetup"]),
    ("tikz", &["tikz", "usetikzlibrary", "tikzset"]),
    ("fancyhdr", &["fancyhead", "fancyfoot", "fancyhf", "lhead", "rhead", "chead", "lfoot", "rfoot", "cfoot"]),
    ("titlesec", &["titleformat", "titlespacing"]),
    ("enumitem", &["setlist"]),
    ("setspace", &["onehalfspacing", "doublespacing", "setstretch"]),
    ("geometry", &["geometry", "newgeometry"]),
    ("csquotes", &["enquote"]),
    ("cleveref", &["cref", "Cref"]),
    ("natbib", &["citep", "citet"]),
    ("pdfpages", &["includepdf"]),
    ("amsthm", &["theoremstyle", "qedhere"]),
    ("ulem", &["sout", "uline"]),
    ("lipsum", &["lipsum"]),
];

const ENVIRONMENT_PACKAGES: &[(&str, &[&str])] = &[
    ("amsmath", &["align", "gather", "multline", "cases", "pmatrix", "bmatrix", "vmatrix", "matrix", "split", "aligned", "equation*"]),
    ("tikz", &["tikzpicture"]),
    ("pgfplots", &["axis"]),
    ("listings", &["lstlisting"]),
    ("multicol", &["multicols"]),
    ("tabularx", &["tabularx"]),
    ("longtable", &["longtable"]),
    ("subcaption", &["subfigure", "subtable"]),
    ("wrapfig", &["wrapfigure"]),
    ("tcolorbox", &["tcolorbox"]),
    ("amsthm", &["proof"]),
    ("comment", &["comment"]),
];

/// Lo que se escribe por error o en español → la orden real.
const KNOWN: &[(&str, &str)] = &[
    ("textbf", "textbf"),
    ("negrita", "textbf"),
    ("bold", "textbf"),
    ("textit", "textit"),
    ("cursiva", "textit"),
    ("italic", "textit"),
    ("underline", "underline"),
    ("subrayado", "underline"),
    ("texttt", "texttt"),
    ("textsc", "textsc"),
    ("emph", "emph"),
    ("section", "section"),
    ("seccion", "section"),
    ("subsection", "subsection"),
    ("subseccion", "subsection"),
    ("subsubsection", "subsubsection"),
    ("paragraph", "paragraph"),
    ("footnote", "footnote"),
    ("caption", "caption"),
    ("label", "label"),
    ("cite", "cite"),
    ("title", "title"),
    ("titulo", "title"),
    ("author", "author"),
    ("autor", "author"),
    ("begin", "begin"),
    ("input", "input"),
    ("include", "include"),
    ("usepackage", "usepackage"),
    ("bibliography", "bibliography"),
    ("bibliographystyle", "bibliographystyle"),
    ("frac", "frac"),
    ("sqrt", "sqrt"),
    ("mathrm", "mathrm"),
    ("mathbf", "mathbf"),
    ("multicolumn", "multicolumn"),
    ("vspace", "vspace"),
    ("hspace", "hspace"),
];

fn closest(command: &str) -> Option<&'static str> {
    let lower = command.to_lowercase();
    let allowed = if lower.len() <= 4 { 1 } else { 2 };
    KNOWN
        .iter()
        .map(|(name, real)| (distance(&lower, name), *real))
        .filter(|(d, real)| *d <= allowed && *real != command)
        .min_by_key(|(d, _)| *d)
        .map(|(_, real)| real)
}

/// Letras que hay que cambiar para pasar de una palabra a otra; intercambiar dos cuenta como una.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=b.len() {
        d[0][j] = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::log;

    fn fixed(text: &str, log: &str) -> (Issue, String) {
        let root = Path::new("/p");
        let mut issues = log::parse(log, root);
        assign(&mut issues, text, |_| Some(text.to_string()));
        let issue = issues.remove(0);
        let mut out = text.to_string();
        if let Some((range, new)) = issue.fix.as_ref().and_then(|f| f.edit(text, issue.line)) {
            out.replace_range(range, &new);
        }
        (issue, out)
    }

    #[test]
    fn typos_are_renamed_only_when_they_have_text() {
        let (_, out) = fixed("a\n\\negrta{hola} \\negrtas\n", "m.tex:2: Undefined control sequence.\nl.2 \\negrta\n");
        assert_eq!(out, "a\n\\textbf{hola} \\negrtas\n");
        let (issue, out) = fixed("a\nx \\negrta y\n", "m.tex:2: Undefined control sequence.\nl.2 x \\negrta\n");
        assert_eq!((issue.fix, out.as_str()), (Some(Fix::Remove("negrta".into())), "a\nx  y\n"));
        let (issue, _) = fixed("\\zzzzz{a}\n", "m.tex:1: Undefined control sequence.\nl.1 \\zzzzz\n");
        assert_eq!(issue.fix, None);
    }

    #[test]
    fn special_characters_are_escaped_only_in_prose() {
        let error = "m.tex:2: Misplaced alignment tab character &.\n";
        let (_, out) = fixed("\\begin{document}\nPérez & Hijos\n", error);
        assert_eq!(out, "\\begin{document}\nPérez \\& Hijos\n");
        let (issue, _) = fixed("\\begin{align}\na &= b\n\\end{align}\n", error);
        assert_eq!(issue.fix, None);
    }

    #[test]
    fn missing_packages_are_added() {
        let doc = "\\documentclass{article}\n\\begin{document}\n$\\mathbb{R}$\n\\end{document}\n";
        let (_, out) = fixed(doc, "m.tex:3: Undefined control sequence.\nl.3 $\\mathbb\n");
        assert!(out.contains("\\documentclass{article}\n\\usepackage{amssymb}\n"), "{out}");
        let (issue, _) = fixed(doc, "m.tex:3: LaTeX Error: Environment align undefined.\n");
        assert_eq!(issue.fix, Some(Fix::AddPackage("amsmath")));
    }

    #[test]
    fn a_half_repaired_document_gets_its_fonts_back() {
        let doc = "\\documentclass{article}\n\\usepackage{iftex}\n\\ifpdftex\n  \\usepackage[T1]{fontenc}\n\\else\n  \\usepackage{fontspec}\n\\fi\n\\usepackage[scaled=0.95]{helvet}\n\\begin{document}\n\\end{document}\n";
        let warnings = "LaTeX Font Warning: Font shape `TU/phv/m/n' undefined on input line 9.\nLaTeX Font Warning: Font shape `TU/phv/b/n' undefined on input line 9.\n";
        let (issue, out) = fixed(doc, warnings);
        assert_eq!(issue.fix, Some(Fix::Fonts));
        assert!(out.contains("\\usepackage{fontspec}\n  \\AddToHook"), "{out}");
        assert!(out.contains("texgyreheros"));
        assert!(engine::fonts_fix(&out).is_none(), "no debe ofrecerse dos veces");
    }
}
