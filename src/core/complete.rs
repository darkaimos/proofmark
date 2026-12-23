//! Autocompletado: órdenes, entornos, etiquetas, citas, paquetes y archivos.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::i18n::t;

use super::outline::strip_comment;
use super::project::{Entry, FileKind, kind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub label: String,
    pub detail: String,
    pub insert: String,
    /// Bytes que hay que retroceder el cursor desde el final de lo insertado.
    pub caret_back: usize,
}

/// Lo que se sabe del proyecto, para sugerirlo mientras se escribe.
#[derive(Clone, Debug, Default)]
pub struct Index {
    pub labels: BTreeMap<String, String>,
    pub citations: BTreeMap<String, String>,
    pub commands: BTreeMap<String, usize>,
    pub images: Vec<String>,
    pub sources: Vec<String>,
    pub bibliographies: Vec<String>,
}

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
    };
}

re!(LABEL, r"\\label\{([^}]+)\}");
re!(BIB_ENTRY, r"(?m)^\s*@(\w+)\s*\{\s*([^,\s}]+)\s*,");
re!(BIB_TITLE, r#"(?im)^\s*title\s*=\s*[{"]+([^}"\n]+)"#);
re!(BIB_ITEM, r"\\bibitem(?:\[[^\]]*\])?\{([^}]+)\}");
re!(NEW_COMMAND, r"\\(?:re)?newcommand\*?\{?\\([A-Za-z]+)\}?(?:\[(\d)\])?");

re!(IN_REF, r"\\(?:ref|eqref|pageref|autoref|nameref|[cC]ref|vref)\{(?:[^{}]*,\s*)?([^{},]*)$");
re!(IN_CITE, r"\\(?:[a-zA-Z]*cite[a-zA-Z]*)\*?(?:\[[^\]]*\])*\{(?:[^{}]*,\s*)?([^{},]*)$");
re!(IN_BEGIN, r"\\begin\{([A-Za-z*]*)$");
re!(IN_END, r"\\end\{([A-Za-z*]*)$");
re!(IN_PACKAGE, r"\\(?:usepackage|RequirePackage)(?:\[[^\]]*\])?\{(?:[^{}]*,\s*)?([A-Za-z0-9-]*)$");
re!(IN_CLASS, r"\\documentclass(?:\[[^\]]*\])?\{([A-Za-z0-9-]*)$");
re!(IN_IMAGE, r"\\includegraphics\*?(?:\[[^\]]*\])?\{([^{}]*)$");
re!(IN_INPUT, r"\\(?:input|include|subfile)\{([^{}]*)$");
re!(IN_BIB, r"\\(?:bibliography|addbibresource)\{([^{}]*)$");
re!(IN_COMMAND, r"\\([A-Za-z]*)$");
re!(BEGIN_END, r"\\(begin|end)\{([^}]+)\}");

impl Index {
    pub fn add_tex(&mut self, text: &str, file: &str) {
        for line in text.lines() {
            let line = strip_comment(line);
            for c in LABEL.captures_iter(line) {
                self.labels.insert(c[1].to_string(), file.to_string());
            }
            for c in BIB_ITEM.captures_iter(line) {
                self.citations.insert(c[1].to_string(), file.to_string());
            }
            for c in NEW_COMMAND.captures_iter(line) {
                let args = c.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
                self.commands.insert(c[1].to_string(), args);
            }
        }
    }

    pub fn add_bib(&mut self, text: &str) {
        let starts: Vec<_> = BIB_ENTRY.captures_iter(text).collect();
        for (i, c) in starts.iter().enumerate() {
            if ["comment", "string", "preamble"].contains(&c[1].to_lowercase().as_str()) {
                continue;
            }
            let from = c.get(0).unwrap().end();
            let to = starts.get(i + 1).map_or(text.len(), |n| n.get(0).unwrap().start());
            let title = BIB_TITLE.captures(&text[from..to]).map(|t| t[1].trim().to_string());
            self.citations.insert(c[2].to_string(), title.unwrap_or_default());
        }
    }

    pub fn build(root: &Path, entries: &[Entry]) -> Self {
        let mut index = Self::default();
        for entry in entries.iter().filter(|e| !e.is_dir) {
            let relative = entry
                .path
                .strip_prefix(root)
                .unwrap_or(&entry.path)
                .to_string_lossy()
                .replace('\\', "/");
            let read = || std::fs::read_to_string(&entry.path).unwrap_or_default();
            match kind(&entry.path) {
                FileKind::Tex => {
                    index.add_tex(&read(), &relative);
                    index.sources.push(relative.trim_end_matches(".tex").to_string());
                }
                FileKind::Bib => {
                    index.add_bib(&read());
                    index.bibliographies.push(relative.trim_end_matches(".bib").to_string());
                }
                FileKind::Image | FileKind::Pdf => index.images.push(relative),
                _ => {}
            }
        }
        index
    }
}

/// Sugerencias para el cursor en `offset`, con el byte donde empieza lo que sustituyen.
pub fn suggest(text: &str, offset: usize, index: &Index) -> Option<(usize, Vec<Suggestion>)> {
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[line_start..offset];
    if strip_comment(before).len() != before.len() {
        return None;
    }
    let indent: String = before.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let after = &text[offset..];
    let closed = after.starts_with('}');
    let at = |c: &regex::Captures| (line_start + c.get(1).unwrap().start(), c[1].to_string());
    // Si la llave ya está puesta no hay que repetirla.
    let close = if closed { "" } else { "}" };
    let named = |name: &str, detail: &str| Suggestion {
        label: name.to_string(),
        detail: detail.to_string(),
        insert: format!("{name}{close}"),
        caret_back: 0,
    };

    if let Some(c) = IN_REF.captures(before) {
        let (start, query) = at(&c);
        let mut live = index.clone();
        live.add_tex(text, t("este archivo"));
        return finish(start, &query, live.labels.iter().map(|(k, v)| named(k, v)).collect());
    }
    if let Some(c) = IN_CITE.captures(before) {
        let (start, query) = at(&c);
        return finish(start, &query, index.citations.iter().map(|(k, v)| named(k, v)).collect());
    }
    if let Some(c) = IN_BEGIN.captures(before) {
        let (start, query) = at(&c);
        let items = ENVIRONMENTS
            .iter()
            .map(|(name, args, body, detail)| environment(name, args, body, t(detail), &indent, closed))
            .collect();
        return finish(start, &query, items);
    }
    if let Some(c) = IN_END.captures(before) {
        let (start, query) = at(&c);
        let mut open: Vec<String> = Vec::new();
        for m in BEGIN_END.captures_iter(&text[..offset]) {
            if &m[1] == "begin" {
                open.push(m[2].to_string());
            } else if open.last().is_some_and(|o| *o == m[2]) {
                open.pop();
            }
        }
        return finish(start, &query, open.iter().rev().take(1).map(|e| named(e, t("cierra el entorno"))).collect());
    }
    if let Some(c) = IN_PACKAGE.captures(before) {
        let (start, query) = at(&c);
        return finish(start, &query, PACKAGES.iter().map(|(n, d)| named(n, t(d))).collect());
    }
    if let Some(c) = IN_CLASS.captures(before) {
        let (start, query) = at(&c);
        return finish(start, &query, CLASSES.iter().map(|(n, d)| named(n, t(d))).collect());
    }
    for (regex, files, detail) in [
        (&IN_IMAGE, &index.images, t("imagen")),
        (&IN_INPUT, &index.sources, t("archivo")),
        (&IN_BIB, &index.bibliographies, t("bibliografía")),
    ] {
        if let Some(c) = regex.captures(before) {
            let (start, query) = at(&c);
            return finish(start, &query, files.iter().map(|f| named(f, detail)).collect());
        }
    }
    if let Some(c) = IN_COMMAND.captures(before) {
        // `\\` es un salto de línea, no el comienzo de una orden.
        let slashes = before[..c.get(0).unwrap().start() + 1].chars().rev().take_while(|c| *c == '\\').count();
        if slashes % 2 == 0 {
            return None;
        }
        let start = line_start + c.get(0).unwrap().start();
        let mut items: Vec<Suggestion> = COMMANDS.iter().map(|(text, d)| command(text, t(d))).collect();
        let mut own = index.clone();
        own.add_tex(text, "");
        items.extend(own.commands.iter().map(|(name, args)| {
            command(&format!("\\{name}{}", "{}".repeat((*args).min(9))), t("definida en el proyecto"))
        }));
        return finish(start, &format!("\\{}", &c[1]), items);
    }
    None
}

/// `|` marca dónde queda el cursor; sin marca, dentro de las primeras llaves vacías.
fn command(template: &str, detail: &str) -> Suggestion {
    let (insert, caret) = match template.find('|') {
        Some(at) => (template.replacen('|', "", 1), at),
        None => (template.to_string(), template.find("{}").map_or(template.len(), |i| i + 1)),
    };
    let label = insert.split(['{', '[', ' ']).next().unwrap_or("").to_string();
    // «\left( \right)» y similares se reconocen por el texto completo.
    let label = if label == "\\left" { insert.clone() } else { label };
    Suggestion { label, detail: detail.to_string(), caret_back: insert.len() - caret, insert }
}

fn environment(name: &str, args: &str, body: &str, detail: &str, indent: &str, closed: bool) -> Suggestion {
    let body = body.replace('\n', &format!("\n{indent}  "));
    let (body, caret) = match body.find('|') {
        Some(at) => (body.replacen('|', "", 1), at),
        None => (body.clone(), body.len()),
    };
    let head = format!("{name}}}{args}\n{indent}  ");
    let mut insert = format!("{head}{body}\n{indent}\\end{{{name}}}");
    let caret_back = insert.len() - (head.len() + caret);
    if closed {
        // La `}` que puso el editor se queda detrás del cursor: se usa para cerrar el \end.
        insert.pop();
        return Suggestion { label: name.into(), detail: detail.into(), insert, caret_back: caret_back - 1 };
    }
    Suggestion { label: name.into(), detail: detail.into(), insert, caret_back }
}

fn finish(start: usize, query: &str, items: Vec<Suggestion>) -> Option<(usize, Vec<Suggestion>)> {
    let query = query.to_lowercase();
    let mut ranked: Vec<(u8, usize, Suggestion)> = items
        .into_iter()
        .filter_map(|s| {
            let label = s.label.to_lowercase();
            let rank = if label == query {
                0
            } else if label.starts_with(&query) {
                1
            } else if label.contains(query.trim_start_matches('\\')) {
                2
            } else if s.detail.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(query.trim_start_matches('\\'))) {
                // Por la descripción: `\negri` lleva a `\textbf`.
                3
            } else {
                return None;
            };
            Some((rank, label.len(), s))
        })
        .collect();
    // A igual coincidencia se respeta el orden de las listas, que va de más a menos usado.
    ranked.sort_by_key(|(rank, len, _)| (*rank, if query.len() > 1 { *len } else { 0 }));
    let mut seen = std::collections::HashSet::new();
    let items: Vec<_> =
        ranked.into_iter().map(|(_, _, s)| s).filter(|s| seen.insert(s.insert.clone())).take(40).collect();
    (!items.is_empty()).then_some((start, items))
}

/// (nombre, argumentos, cuerpo, descripción)
const ENVIRONMENTS: &[(&str, &str, &str, &str)] = &[
    ("itemize", "", "\\item |", "lista con viñetas"),
    ("enumerate", "", "\\item |", "lista numerada"),
    ("description", "", "\\item[|] ", "lista de definiciones"),
    ("equation", "", "|", "ecuación numerada"),
    ("equation*", "", "|", "ecuación sin número"),
    ("align", "", "| &= ", "ecuaciones alineadas"),
    ("align*", "", "| &= ", "alineadas sin número"),
    ("figure", "[htbp]", "\\centering\n\\includegraphics[width=0.8\\textwidth]{|}\n\\caption{}\n\\label{fig:}", "imagen con pie"),
    ("table", "[htbp]", "\\centering\n\\caption{|}\n\\label{tab:}\n\\begin{tabular}{lcr}\n   &  &  \\\\\n\\end{tabular}", "tabla con título"),
    ("tabular", "{lcr}", "| &  &  \\\\", "tabla"),
    ("center", "", "|", "texto centrado"),
    ("quote", "", "|", "cita breve"),
    ("quotation", "", "|", "cita larga"),
    ("abstract", "", "|", "resumen"),
    ("verbatim", "", "|", "texto literal"),
    ("lstlisting", "", "|", "código fuente (listings)"),
    ("minipage", "{0.48\\textwidth}", "|", "bloque lateral"),
    ("cases", "", "| & \\text{si } \\\\", "función a trozos"),
    ("pmatrix", "", "| &  \\\\", "matriz ( )"),
    ("bmatrix", "", "| &  \\\\", "matriz [ ]"),
    ("vmatrix", "", "| &  \\\\", "determinante"),
    ("theorem", "", "|", "teorema (amsthm)"),
    ("proof", "", "|", "demostración (amsthm)"),
    ("frame", "{Título}", "|", "diapositiva (beamer)"),
    ("block", "{Título}", "|", "recuadro (beamer)"),
    ("columns", "", "\\begin{column}{0.5\\textwidth}\n  |\n\\end{column}", "columnas (beamer)"),
    ("tikzpicture", "", "|", "dibujo TikZ"),
    ("multicols", "{2}", "|", "varias columnas (multicol)"),
    ("thebibliography", "{99}", "\\bibitem{|} ", "bibliografía a mano"),
    ("document", "", "|", "cuerpo del documento"),
];

const CLASSES: &[(&str, &str)] = &[
    ("article", "artículo o trabajo corto"),
    ("report", "informe o memoria con capítulos"),
    ("book", "libro"),
    ("letter", "carta"),
    ("beamer", "presentación"),
    ("scrartcl", "artículo (KOMA)"),
    ("scrreprt", "informe (KOMA)"),
    ("standalone", "figura suelta"),
];

const PACKAGES: &[(&str, &str)] = &[
    ("amsmath", "matemáticas"),
    ("amssymb", "símbolos matemáticos"),
    ("graphicx", "imágenes"),
    ("hyperref", "enlaces e índice navegable"),
    ("babel", "idioma del documento"),
    ("geometry", "márgenes"),
    ("booktabs", "tablas con buen aspecto"),
    ("xcolor", "colores"),
    ("enumitem", "ajustar listas"),
    ("listings", "código fuente"),
    ("amsthm", "teoremas"),
    ("caption", "pies de figura"),
    ("subcaption", "subfiguras"),
    ("float", "fijar figuras con [H]"),
    ("fancyhdr", "encabezados y pies"),
    ("titlesec", "aspecto de los títulos"),
    ("tikz", "dibujos y diagramas"),
    ("pgfplots", "gráficas"),
    ("siunitx", "unidades y números"),
    ("microtype", "ajuste fino del texto"),
    ("lmodern", "tipografía Latin Modern"),
    ("fontenc", "codificación de la fuente"),
    ("fontspec", "fuentes del sistema (XeLaTeX)"),
    ("csquotes", "comillas"),
    ("natbib", "citas"),
    ("multirow", "celdas de varias filas"),
    ("tabularx", "tablas de ancho fijo"),
    ("longtable", "tablas de varias páginas"),
    ("multicol", "varias columnas"),
    ("setspace", "interlineado"),
    ("parskip", "espacio entre párrafos"),
    ("pdfpages", "incluir otros PDF"),
    ("tcolorbox", "recuadros de color"),
    ("cleveref", "referencias inteligentes"),
];

const COMMANDS: &[(&str, &str)] = &[
    ("\\section{}", "sección"),
    ("\\subsection{}", "subsección"),
    ("\\subsubsection{}", "apartado"),
    ("\\chapter{}", "capítulo"),
    ("\\paragraph{}", "párrafo con título"),
    ("\\begin{}", "abrir un entorno"),
    ("\\item |", "elemento de lista"),
    ("\\textbf{}", "negrita"),
    ("\\textit{}", "cursiva"),
    ("\\emph{}", "énfasis"),
    ("\\underline{}", "subrayado"),
    ("\\texttt{}", "monoespaciado"),
    ("\\textsc{}", "versalitas"),
    ("\\textcolor{}{}", "color del texto"),
    ("\\footnote{}", "nota al pie"),
    ("\\label{}", "etiqueta"),
    ("\\ref{}", "referencia a una etiqueta"),
    ("\\eqref{}", "referencia a una ecuación"),
    ("\\pageref{}", "número de página"),
    ("\\cite{}", "cita bibliográfica"),
    ("\\href{}{}", "enlace con texto"),
    ("\\url{}", "dirección web"),
    ("\\includegraphics[width=0.8\\textwidth]{|}", "imagen"),
    ("\\caption{}", "pie de figura o tabla"),
    ("\\centering", "centrar"),
    ("\\input{}", "insertar otro archivo"),
    ("\\include{}", "insertar un capítulo"),
    ("\\usepackage{}", "cargar un paquete"),
    ("\\documentclass{}", "tipo de documento"),
    ("\\title{}", "título"),
    ("\\author{}", "autor"),
    ("\\date{}", "fecha"),
    ("\\today", "fecha de hoy"),
    ("\\maketitle", "imprimir el título"),
    ("\\tableofcontents", "índice"),
    ("\\listoffigures", "índice de figuras"),
    ("\\listoftables", "índice de tablas"),
    ("\\newpage", "página nueva"),
    ("\\clearpage", "página nueva tras las figuras"),
    ("\\vspace{}", "espacio vertical"),
    ("\\hspace{}", "espacio horizontal"),
    ("\\newcommand{|}{}", "definir una orden"),
    ("\\bibliography{}", "bibliografía"),
    ("\\bibliographystyle{}", "estilo de bibliografía"),
    ("\\toprule", "línea superior (booktabs)"),
    ("\\midrule", "línea media (booktabs)"),
    ("\\bottomrule", "línea inferior (booktabs)"),
    ("\\hline", "línea de tabla"),
    ("\\multicolumn{}{}{}", "unir columnas"),
    ("\\frac{}{}", "fracción"),
    ("\\sqrt{}", "raíz"),
    ("\\sum_{|}^{}", "sumatorio"),
    ("\\prod_{|}^{}", "productorio"),
    ("\\int_{|}^{}", "integral"),
    ("\\lim_{|}", "límite"),
    ("\\partial", "derivada parcial"),
    ("\\nabla", "nabla"),
    ("\\infty", "infinito"),
    ("\\left(| \\right)", "paréntesis que se ajustan"),
    ("\\mathbb{}", "conjuntos ℝ, ℕ…"),
    ("\\mathbf{}", "negrita matemática"),
    ("\\mathrm{}", "texto recto matemático"),
    ("\\text{}", "texto dentro de fórmula"),
    ("\\vec{}", "vector"),
    ("\\hat{}", "acento circunflejo"),
    ("\\overline{}", "línea superior"),
    ("\\cdot", "punto de producto ·"),
    ("\\times", "por ×"),
    ("\\pm", "más menos ±"),
    ("\\leq", "menor o igual ≤"),
    ("\\geq", "mayor o igual ≥"),
    ("\\neq", "distinto ≠"),
    ("\\approx", "aproximado ≈"),
    ("\\equiv", "equivalente ≡"),
    ("\\in", "pertenece ∈"),
    ("\\notin", "no pertenece ∉"),
    ("\\subset", "subconjunto ⊂"),
    ("\\cup", "unión ∪"),
    ("\\cap", "intersección ∩"),
    ("\\forall", "para todo ∀"),
    ("\\exists", "existe ∃"),
    ("\\rightarrow", "flecha →"),
    ("\\Rightarrow", "implica ⇒"),
    ("\\Leftrightarrow", "equivale ⇔"),
    ("\\ldots", "puntos suspensivos …"),
    ("\\cdots", "puntos centrados ⋯"),
    ("\\alpha", "α"),
    ("\\beta", "β"),
    ("\\gamma", "γ"),
    ("\\delta", "δ"),
    ("\\epsilon", "ϵ"),
    ("\\varepsilon", "ε"),
    ("\\theta", "θ"),
    ("\\lambda", "λ"),
    ("\\mu", "μ"),
    ("\\pi", "π"),
    ("\\rho", "ρ"),
    ("\\sigma", "σ"),
    ("\\tau", "τ"),
    ("\\phi", "ϕ"),
    ("\\varphi", "φ"),
    ("\\omega", "ω"),
    ("\\Gamma", "Γ"),
    ("\\Delta", "Δ"),
    ("\\Theta", "Θ"),
    ("\\Lambda", "Λ"),
    ("\\Sigma", "Σ"),
    ("\\Phi", "Φ"),
    ("\\Omega", "Ω"),
];

/// Descripciones de las listas, para comprobar que están traducidas.
pub fn visible_texts() -> impl Iterator<Item = &'static str> {
    let pairs = CLASSES.iter().chain(PACKAGES).chain(COMMANDS).map(|(_, d)| *d);
    pairs.chain(ENVIRONMENTS.iter().map(|(.., d)| *d))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Aplica la primera sugerencia y marca el cursor con `|`.
    fn accept(marked: &str, index: &Index) -> String {
        let offset = marked.find('|').unwrap();
        let text = marked.replacen('|', "", 1);
        let (start, items) = suggest(&text, offset, index).expect("sin sugerencias");
        let mut out = format!("{}{}", &text[..start], items[0].insert);
        out.insert(out.len() - items[0].caret_back, '|');
        out + &text[offset..]
    }

    #[test]
    fn commands_put_the_caret_inside() {
        let i = Index::default();
        assert_eq!(accept("hola \\textb|", &i), "hola \\textbf{|}");
        assert_eq!(accept("\\sectio|", &i), "\\section{|}");
        assert_eq!(accept("$\\alph|$", &i), "$\\alpha|$");
    }

    #[test]
    fn environments_close_themselves() {
        let i = Index::default();
        let expected = "  \\begin{itemize}\n    \\item |\n  \\end{itemize}";
        assert_eq!(accept("  \\begin{item|", &i), expected);
        // Con la llave que añade el editor el resultado es el mismo.
        assert_eq!(accept("  \\begin{item|}", &i), expected);
        assert_eq!(accept("\\begin{center}\nx\n\\end{|", &i), "\\begin{center}\nx\n\\end{center}|");
    }

    #[test]
    fn project_names() {
        let mut i = Index::default();
        i.add_tex("\\label{fig:gato}\\newcommand{\\R}{x} % \\label{no}", "a.tex");
        i.add_bib("@book{knuth84,\n title = {The {\\TeX}book},\n}\n@article{otro, title=\"B\"}\n@comment{x, }");
        assert_eq!(i.labels.len(), 1);
        assert_eq!(i.citations.keys().collect::<Vec<_>>(), ["knuth84", "otro"]);
        assert_eq!(accept("\\ref{ga|}", &i), "\\ref{fig:gato|}");
        assert_eq!(accept("\\cite[p.~3]{otro,kn|", &i), "\\cite[p.~3]{otro,knuth84}|");
        i.images.push("imagenes/gato.png".into());
        assert_eq!(accept("\\includegraphics[width=3cm]{g|}", &i), "\\includegraphics[width=3cm]{imagenes/gato.png|}");
    }

    #[test]
    fn stays_quiet_in_comments_and_line_breaks() {
        let i = Index::default();
        for quiet in ["% \\sec", "fila \\\\", "texto normal"] {
            assert!(suggest(quiet, quiet.len(), &i).is_none(), "{quiet}");
        }
    }
}
