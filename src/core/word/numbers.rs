//! Prepara el LaTeX para Pandoc: junta los archivos, pone los números que LaTeX pondría al
//! compilar y cambia lo que Pandoc no entiende por algo que sí.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::super::i18n::{Lang, t, translate};
use super::super::outline::strip_comment;

/// Párrafos que el filtro cambia por algo de Word.
pub const PAGE: &str = "PMKPAGINA";
pub const TOC: &str = "PMKINDICE";
pub const TAB: &str = "PMKTABULADOR";
pub const REFERENCES: &str = "PMKREFERENCIAS";

static CLASS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\documentclass\s*(?:\[[^\]]*\])?\s*\{([^{}]+)\}").unwrap());
static INCLUDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\(?:input|include|subfile)\s*\{([^{}]+)\}").unwrap());
static LITERAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\(begin|end)\{(verbatim\*?|Verbatim|lstlisting|minted|comment)\}").unwrap());
static THEOREM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\newtheorem\*?\s*\{(\w+)\}").unwrap());
static WITHIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\(?:numberwithin|counterwithin)\s*\{(\w+)\}\s*\{(\w+)\}").unwrap());

const SECTIONS: [&str; 5] = ["chapter", "section", "subsection", "subsubsection", "paragraph"];
const DRAWINGS: [&str; 5] = ["tikzpicture", "tikzcd", "circuitikz", "forest", "pspicture"];
/// Con un número por renglón, y con uno solo.
const MANY: [&str; 6] = ["align", "gather", "eqnarray", "flalign", "alignat", "dmath"];
const ONE: [&str; 2] = ["equation", "multline"];

#[derive(Default)]
pub struct Prepared {
    pub preamble: String,
    pub body: String,
    pub class: String,
    pub lang: Option<Lang>,
    /// Tiene capítulos: libro, informe o tesis.
    pub chapters: bool,
    pub titled: bool,
    /// Los dibujos, que hay que compilar aparte. En el texto, `\includegraphics{pmk-dibujo-N}`.
    pub drawings: Vec<String>,
    /// Órdenes que afectan a los dibujos y están fuera del preámbulo.
    pub settings: Vec<String>,
    /// Lo que pide `\includegraphics`, tal como está escrito.
    pub images: Vec<String>,
    pub bibliographies: Vec<String>,
    pub style: String,
}

/// El documento entero en un solo texto y sin comentarios.
pub fn flatten(main: &Path) -> String {
    let root = main.parent().unwrap_or(Path::new("."));
    let mut out = String::new();
    append(main, root, 0, &mut out);
    out
}

fn append(path: &Path, root: &Path, depth: usize, out: &mut String) {
    let Ok(bytes) = std::fs::read(path) else { return };
    let text = String::from_utf8(bytes).unwrap_or_else(|error| super::super::project::from_legacy(error.as_bytes()));
    let mut literal: Option<String> = None;
    for full in text.trim_start_matches('\u{feff}').replace("\r\n", "\n").split_inclusive('\n') {
        if literal.is_some() || LITERAL.is_match(full) {
            for c in LITERAL.captures_iter(full) {
                match &literal {
                    None if &c[1] == "begin" => literal = Some(c[2].to_string()),
                    Some(open) if &c[1] == "end" && *open == c[2] => literal = None,
                    _ => {}
                }
            }
            out.push_str(full);
            continue;
        }
        let line = full.trim_end_matches('\n');
        let code = strip_comment(line);
        let mut from = 0;
        for c in INCLUDE.captures_iter(code) {
            let all = c.get(0).unwrap();
            out.push_str(&code[from..all.start()]);
            from = all.end();
            let name = c[1].trim();
            let file = [format!("{name}.tex"), name.to_string()].into_iter().map(|n| root.join(n)).find(|f| f.is_file());
            match file {
                Some(file) if depth < 8 => {
                    let page = all.as_str().starts_with("\\include{");
                    if page {
                        out.push_str("\n\\clearpage\n");
                    }
                    append(&file, root, depth + 1, out);
                    if page {
                        out.push_str("\n\\clearpage\n");
                    }
                }
                _ => {}
            }
        }
        out.push_str(&code[from..]);
        // El % se come también el salto de línea.
        if code.len() == line.len() {
            out.push('\n');
        }
    }
}

struct Label {
    kind: &'static str,
    number: String,
}

struct Scan {
    out: Prepared,
    levels: [u32; 5],
    /// Hasta qué nivel se numera.
    depth: usize,
    numbered: bool,
    appendix: bool,
    figure: u32,
    table: u32,
    equation: u32,
    /// `\numberwithin{equation}{section}`.
    equation_in_section: bool,
    floats: Vec<(&'static str, u32)>,
    here: (&'static str, String),
    labels: HashMap<String, Label>,
    solutions: bool,
    exam: bool,
    points: f32,
    bibitems: Vec<String>,
    /// La bibliografía está escrita a mano en el propio documento.
    manual: bool,
    theorems: Vec<String>,
    /// A qué se refería `\label` antes de entrar en cada figura, lista o teorema.
    outside: Vec<(&'static str, String)>,
    /// Por qué punto va cada lista numerada abierta.
    lists: Vec<u32>,
}

pub fn prepare(source: &str, today: &str) -> Prepared {
    let class = CLASS.captures(source).map(|c| c[1].trim().to_string()).unwrap_or_default();
    let (preamble, body) = match source.split_once("\\begin{document}") {
        Some((before, after)) => (before, after.split("\\end{document}").next().unwrap_or(after)),
        None => ("", source),
    };
    let chapters = ["report", "book", "memoir", "scrreprt", "scrbook"].contains(&class.as_str());
    let exam = class == "exam";
    let numbered = !(exam || class == "letter" || class == "scrlttr2" || class == "beamer" || bare_titles(preamble));
    let mut scan = Scan {
        manual: body.contains("\\begin{thebibliography}"),
        theorems: THEOREM.captures_iter(preamble).map(|c| c[1].to_string()).collect(),
        outside: Vec::new(),
        lists: Vec::new(),
        levels: [0; 5],
        depth: if preamble.contains("\\setcounter{secnumdepth}{0}") || preamble.contains("\\setcounter{secnumdepth}{-") { 0 } else if chapters { 3 } else { 4 },
        numbered,
        appendix: false,
        figure: 0,
        table: 0,
        equation: 0,
        equation_in_section: WITHIN.captures_iter(preamble).any(|c| &c[1] == "equation" && &c[2] == "section"),
        floats: Vec::new(),
        here: ("section", String::new()),
        labels: HashMap::new(),
        solutions: source.contains("\\printanswers"),
        exam,
        points: 0.0,
        bibitems: Vec::new(),
        out: Prepared { lang: super::super::spell::document_lang(source), chapters, class, ..Prepared::default() },
    };
    let mut text = scan.run(body);
    if exam {
        // La cabecera de la primera página, que en Word se perdería.
        if let Some(at) = preamble.find("\\firstpageheader") {
            let mut end = at + "\\firstpageheader".len();
            let mut parts = Vec::new();
            while let Some((part, next)) = braces(preamble, end).filter(|_| parts.len() < 3) {
                if !part.trim().is_empty() {
                    parts.push(part.trim().to_string());
                }
                end = next;
            }
            text = format!("\\begin{{center}}{}\\end{{center}}\n\n{text}", parts.join("\\\\ "));
        }
        text = text.replace("\\numpoints", &scan.points.to_string());
    }
    let mut out = scan.out;
    let labels = scan.labels;
    let lang = out.lang.unwrap_or(Lang::Es);
    out.body = resolve(&text, &labels, &scan.bibitems, lang).replace("\\today", today);
    out.preamble = preamble.replace("\\today", today).replace("\\hfill", TAB);
    out
}

impl Scan {
    fn leave(&mut self) {
        if let Some(before) = self.outside.pop() {
            self.here = before;
        }
    }

    fn lang(&self) -> Lang {
        self.out.lang.unwrap_or(Lang::Es)
    }

    fn run(&mut self, text: &str) -> String {
        let bytes = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        while at < text.len() {
            let Some(next) = text[at..].find('\\') else {
                out.push_str(&text[at..]);
                break;
            };
            out.push_str(&text[at..at + next]);
            at += next;
            let name_len = text[at + 1..].bytes().take_while(u8::is_ascii_alphabetic).count();
            if name_len == 0 {
                let len = text[at + 1..].chars().next().map_or(0, char::len_utf8);
                out.push_str(&text[at..at + 1 + len]);
                at += 1 + len;
                continue;
            }
            let name = &text[at + 1..at + 1 + name_len];
            let after = at + 1 + name_len;
            let star = bytes.get(after) == Some(&b'*');
            let args = after + star as usize;
            let consumed = self.command(text, name, star, at, args, &mut out);
            at = consumed.unwrap_or_else(|| {
                out.push_str(&text[at..after]);
                after
            });
        }
        out
    }

    /// Escribe lo que corresponda y devuelve por dónde seguir. `None`: se copia tal cual.
    fn command(&mut self, text: &str, name: &str, star: bool, start: usize, args: usize, out: &mut String) -> Option<usize> {
        if let Some(level) = SECTIONS.iter().position(|s| *s == name) {
            return self.section(text, level, star, args, out);
        }
        match name {
            "begin" => self.begin(text, args, out),
            "end" => {
                let (env, end) = braces(text, args)?;
                if ["figure", "table", "wrapfigure", "sidewaystable", "sidewaysfigure", "longtable", "subfigure", "subtable"].contains(&env.trim_end_matches('*')) {
                    self.floats.pop();
                    self.leave();
                } else if env == "enumerate" {
                    self.lists.pop();
                    self.leave();
                } else if self.theorems.iter().any(|name| name == env) {
                    self.leave();
                }
                if env == "frame" || ["block", "alertblock", "exampleblock", "columns", "column", "beamercolorbox"].contains(&env) {
                    out.push_str("\n\n");
                    return Some(end);
                }
                if self.exam && ["questions", "parts", "subparts", "choices", "checkboxes", "oneparchoices", "oneparcheckboxes"].contains(&env) {
                    out.push_str("\\end{enumerate}");
                    return Some(end);
                }
                None
            }
            // Sus cuerpos no son texto del documento.
            "newcommand" | "renewcommand" | "providecommand" | "newenvironment" | "renewenvironment" | "def" | "let" | "newtheorem" => {
                let mut end = args;
                if name == "def" {
                    end = text[args..].find('{').map(|i| args + i)?;
                }
                let mut groups = 0;
                loop {
                    if let Some((_, next)) = brackets(text, end) {
                        end = next;
                    } else if let Some((_, next)) = braces(text, end) {
                        end = next;
                        groups += 1;
                    } else if groups == 0 && text[end..].trim_start().starts_with('\\') {
                        let at = end + text[end..].find('\\').unwrap() + 1;
                        end = at + text[at..].bytes().take_while(u8::is_ascii_alphabetic).count().max(1);
                        groups += 1;
                    } else {
                        break;
                    }
                    if name == "let" || name == "def" && groups > 0 {
                        break;
                    }
                }
                out.push_str(&text[start..end].replace("\\hfill", TAB));
                Some(end)
            }
            "verb" | "lstinline" => {
                let mark = text[args..].chars().next()?;
                let from = args + mark.len_utf8();
                let close = if mark == '{' { '}' } else { mark };
                let end = from + text[from..].find(close)? + close.len_utf8();
                out.push_str(&text[start..end]);
                Some(end)
            }
            "label" => {
                let (key, end) = braces(text, args)?;
                let (kind, number) = self.here.clone();
                if !number.is_empty() {
                    self.labels.insert(key.trim().to_string(), Label { kind, number });
                }
                out.push_str(&text[start..end]);
                Some(end)
            }
            "caption" | "captionof" => {
                let mut at = args;
                let mut kind = self.floats.last().map(|f| f.0);
                if name == "captionof" {
                    let (which, end) = braces(text, at)?;
                    kind = Some(if which == "table" { "table" } else { "figure" });
                    at = end;
                }
                while let Some((_, end)) = brackets(text, at) {
                    at = end;
                }
                let (inside, end) = braces(text, at)?;
                let inside = self.run(inside);
                let mut head = String::new();
                if !star && let Some(kind) = kind {
                    head = self.count_float(kind);
                }
                if name == "captionof" {
                    let _ = write!(out, "\n\n{head}{inside}\n\n");
                } else {
                    let _ = write!(out, "\\caption{{{head}{inside}}}");
                }
                Some(end)
            }
            "ref" | "eqref" | "autoref" | "cref" | "Cref" | "vref" | "pageref" | "nameref" | "labelcref" => {
                let (keys, end) = braces(text, args)?;
                // Los números de después aún no se saben: se resuelve al final.
                let _ = write!(out, "\u{E000}{name}\u{E001}{keys}\u{E002}");
                Some(end)
            }
            "cite" | "citep" | "citet" | "parencite" | "textcite" | "autocite" if self.manual => {
                let mut at = args;
                while let Some((_, end)) = brackets(text, at) {
                    at = end;
                }
                let (keys, end) = braces(text, at)?;
                let _ = write!(out, "\u{E000}bib\u{E001}{keys}\u{E002}");
                Some(end)
            }
            "bibitem" => {
                let at = brackets(text, args).map_or(args, |(_, end)| end);
                let (key, end) = braces(text, at)?;
                self.bibitems.push(key.trim().to_string());
                let _ = write!(out, "\n\n[{}] ", self.bibitems.len());
                Some(end)
            }
            "includegraphics" => {
                let at = brackets(text, args).map_or(args, |(_, end)| end);
                let (file, end) = braces(text, at)?;
                self.out.images.push(file.trim().to_string());
                out.push_str(&text[start..end]);
                Some(end)
            }
            "bibliography" | "addbibresource" => {
                let at = brackets(text, args).map_or(args, |(_, end)| end);
                let (files, end) = braces(text, at)?;
                self.out.bibliographies.extend(files.split(',').map(|f| f.trim().to_string()));
                if name == "bibliography" {
                    let _ = write!(out, "\n\n{REFERENCES}\n\n");
                }
                Some(end)
            }
            "printbibliography" => {
                let _ = write!(out, "\n\n{REFERENCES}\n\n");
                Some(brackets(text, args).map_or(args, |(_, end)| end))
            }
            "bibliographystyle" => {
                let (style, end) = braces(text, args)?;
                self.out.style = style.to_string();
                Some(end)
            }
            "tableofcontents" => {
                let _ = write!(out, "\n\n{TOC}\n\n");
                Some(args)
            }
            "clearpage" | "newpage" | "cleardoublepage" | "pagebreak" => {
                let _ = write!(out, "\n\n{PAGE}\n\n");
                Some(brackets(text, args).map_or(args, |(_, end)| end))
            }
            "item" if !self.lists.is_empty() => {
                let count = self.lists.len();
                self.lists[count - 1] += 1;
                let number: String = self.lists.iter().enumerate().map(|(depth, n)| match depth {
                    1 => char::from(b'a' + ((*n).clamp(1, 26) - 1) as u8).to_string(),
                    _ => n.to_string(),
                }).collect();
                self.here = ("item", number);
                None
            }
            "part" if !self.exam => {
                let at = brackets(text, args).map_or(args, |(_, end)| end);
                let (title, end) = braces(text, at)?;
                let _ = write!(out, "\\{}*{{{}}}", if self.out.chapters { "chapter" } else { "section" }, self.run(title));
                Some(end)
            }
            "maketitle" => {
                self.out.titled = true;
                None
            }
            "appendix" => {
                self.appendix = true;
                self.levels = [0; 5];
                Some(args)
            }
            // Pandoc toma el número que haya detrás por una medida, y lo borra: «\\quad 600» se quedaba en nada.
            "quad" | "qquad" => {
                out.push_str("\\ \\ ");
                Some(args)
            }
            "enspace" | "enskip" | "thinspace" => {
                out.push_str("\\ ");
                Some(args)
            }
            "tiny" | "scriptsize" | "footnotesize" | "small" | "normalsize" | "large" | "Large" | "LARGE" | "huge" | "Huge" | "noindent" | "indent"
            | "centering" | "raggedright" | "raggedleft" | "sloppy" | "null" | "strut" | "leavevmode" | "normalfont" | "selectfont" | "onehalfspacing"
            | "singlespacing" | "doublespacing" | "frenchspacing" | "listoffigures" | "listoftables" | "protect" => {
                out.push_str("{}");
                Some(args)
            }
            "smallskip" | "medskip" | "bigskip" | "vfill" | "vfil" => {
                out.push_str("\n\n");
                Some(args)
            }
            // En el editor hay huecos para rellenar a mano; en Word, rayas.
            "hrulefill" | "dotfill" => {
                out.push_str("\\_".repeat(24).as_str());
                Some(args)
            }
            "underline" => {
                let (inside, end) = braces(text, args)?;
                if !inside.trim_start().starts_with("\\hspace") {
                    return None;
                }
                out.push_str("\\_".repeat(12).as_str());
                Some(end)
            }
            "hfill" => {
                out.push_str(TAB);
                Some(args)
            }
            "hrule" => Some(args),
            "fbox" | "mbox" | "framebox" => {
                let (inside, end) = braces(text, args)?;
                let inside = self.run(inside);
                out.push_str(&inside);
                Some(end)
            }
            "parbox" => {
                let mut at = args;
                while let Some((_, end)) = brackets(text, at) {
                    at = end;
                }
                let (_, end) = braces(text, at)?;
                let (inside, end) = braces(text, end)?;
                let inside = self.run(inside);
                out.push_str(&inside);
                Some(end)
            }
            "frametitle" => {
                let (title, end) = braces(text, args)?;
                let title = self.run(title);
                let _ = write!(out, "\n\n\\section*{{{title}}}\n\n");
                Some(end)
            }
            "column" if self.out.class == "beamer" => Some(braces(text, args)?.1),
            "tikzset" | "pgfplotsset" | "usetikzlibrary" | "ctikzset" => {
                let (_, end) = braces(text, args)?;
                self.out.settings.push(text[start..end].to_string());
                Some(end)
            }
            "question" | "titledquestion" | "part" | "subpart" if self.exam => {
                let mut at = args;
                let mut title = String::new();
                if name == "titledquestion" {
                    let (inside, end) = braces(text, at)?;
                    title = format!("\\textbf{{{inside}}} ");
                    at = end;
                }
                let points = brackets(text, at);
                let end = points.map_or(at, |(_, end)| end);
                let _ = write!(out, "\\item {title}");
                if let Some((points, _)) = points {
                    self.points += points.trim().parse().unwrap_or(0.0);
                    let word = match (points.trim(), self.lang()) {
                        ("1", Lang::Es) => "punto",
                        (_, Lang::Es) => "puntos",
                        ("1", Lang::En) => "point",
                        (_, Lang::En) => "points",
                    };
                    let _ = write!(out, "({} {word}) ", points.trim());
                }
                Some(end)
            }
            "choice" | "CorrectChoice" | "correctchoice" if self.exam => {
                out.push_str("\\item ");
                Some(args)
            }
            _ => None,
        }
    }

    fn section(&mut self, text: &str, level: usize, star: bool, args: usize, out: &mut String) -> Option<usize> {
        let at = brackets(text, args).map_or(args, |(_, end)| end);
        let (title, end) = braces(text, at)?;
        let name = SECTIONS[level];
        let title = self.run(title);
        if self.out.class == "beamer" {
            return Some(end); // En las diapositivas solo se ven en el índice.
        }
        let numbered = self.numbered && !star && level < self.depth && (level > 0 || self.out.chapters);
        if !numbered {
            let _ = write!(out, "\\{name}*{{{title}}}");
            return Some(end);
        }
        self.levels[level] += 1;
        self.levels[level + 1..].fill(0);
        if level == 0 {
            (self.figure, self.table, self.equation) = (0, 0, 0);
        }
        if level == 1 && self.equation_in_section {
            self.equation = 0;
        }
        let number = self.section_number(level);
        self.here = (if level == 0 { "chapter" } else { "section" }, number.clone());
        // Los números van escritos: Word y Pandoc no contarían igual los apéndices.
        let _ = write!(out, "\\{name}*{{{number}~~{title}}}");
        Some(end)
    }

    fn section_number(&self, level: usize) -> String {
        let first = if self.out.chapters { 0 } else { 1 };
        (first..=level.max(first))
            .map(|l| {
                let n = self.levels[l];
                if self.appendix && l == first && n > 0 { char::from(b'A' + (n.min(26) - 1) as u8).to_string() } else { n.to_string() }
            })
            .collect::<Vec<_>>()
            .join(".")
    }

    /// `Figura 3.1: ` y apunta el número para la etiqueta que venga detrás.
    fn count_float(&mut self, kind: &'static str) -> String {
        if let Some(letter) = kind.strip_prefix("sub") {
            let outer = self.floats.len().checked_sub(2).and_then(|i| self.floats.get(i).copied());
            let ix = self.floats.len().saturating_sub(2);
            let n = outer.map_or(1, |o| o.1 + 1);
            if let Some(outer) = self.floats.get_mut(ix) {
                outer.1 = n;
            }
            let sign = char::from(b'a' + (n.min(26) - 1) as u8);
            let next = if letter == "table" { self.table } else { self.figure } + 1;
            let number = format!("{}{sign}", self.chaptered(next));
            self.here = (if letter == "table" { "table" } else { "figure" }, number);
            return format!("({sign}) ");
        }
        let n = if kind == "table" {
            self.table += 1;
            self.table
        } else {
            self.figure += 1;
            self.figure
        };
        let number = self.chaptered(n);
        let word = name_of(kind, self.lang(), true);
        self.here = (kind, number.clone());
        format!("{word} {number}: ")
    }

    fn chaptered(&self, n: u32) -> String {
        if self.out.chapters && self.levels[0] > 0 { format!("{}.{n}", self.section_number(0)) } else { n.to_string() }
    }

    fn begin(&mut self, text: &str, args: usize, out: &mut String) -> Option<usize> {
        let (env, end) = braces(text, args)?;
        let plain = env.trim_end_matches('*');
        let close = |env: &str| text[end..].find(&format!("\\end{{{env}}}")).map(|i| (end + i, end + i + env.len() + 6));
        if LITERAL.is_match(&format!("\\begin{{{env}}}")) {
            let (_, after) = close(env)?;
            if env != "comment" {
                out.push_str(&text[args - "\\begin".len()..after]);
            }
            return Some(after);
        }
        if DRAWINGS.contains(&plain) {
            // Puede haber uno dentro de otro.
            let (open, shut) = (format!("\\begin{{{env}}}"), format!("\\end{{{env}}}"));
            let (mut at, mut depth) = (end, 1);
            while depth > 0 {
                let next = at + text[at..].find(&shut)?;
                depth += text[at..next].matches(&open).count();
                depth -= 1;
                at = next + shut.len();
            }
            let _ = write!(out, "\\includegraphics{{pmk-dibujo-{}}}", self.out.drawings.len());
            self.out.drawings.push(text[args - "\\begin".len()..at].to_string());
            return Some(at);
        }
        if ONE.contains(&plain) || MANY.contains(&plain) {
            let (stop, after) = close(env)?;
            let inside = &text[end..stop];
            let _ = write!(out, "\\begin{{{plain}*}}");
            let body = self.equations(inside, env.ends_with('*'), MANY.contains(&plain));
            let _ = write!(out, "{body}\\end{{{plain}*}}");
            return Some(after);
        }
        if self.exam {
            if ["questions", "parts", "subparts", "choices", "checkboxes", "oneparchoices", "oneparcheckboxes"].contains(&env) {
                out.push_str(if env.contains("choices") || env.contains("checkboxes") {
                    "\\begin{enumerate}[A.]"
                } else if env == "questions" {
                    "\\begin{enumerate}"
                } else {
                    "\\begin{enumerate}[(a)]"
                });
                return Some(end);
            }
            if ["solution", "solutionorbox", "solutionorlines", "solutionordottedlines", "solutionbox"].contains(&env) {
                let (stop, after) = close(env)?;
                if self.solutions {
                    let from = brackets(text, end).map_or(end, |(_, e)| e);
                    let inside = self.run(&text[from..stop]);
                    let _ = write!(out, "\n\n\\textbf{{{}}} {}\n\n", if self.lang() == Lang::Es { "Solución:" } else { "Solution:" }, inside.trim());
                }
                return Some(after);
            }
        }
        match env {
            "block" | "alertblock" | "exampleblock" => {
                let (title, end) = braces(text, end)?;
                let title = self.run(title);
                let _ = write!(out, "\n\n\\subsection*{{{title}}}\n\n");
                return Some(end);
            }
            "frame" if self.out.class == "beamer" => {
                let mut at = end;
                if text[at..].starts_with('<') {
                    at += text[at..].find('>')? + 1;
                }
                while let Some((_, end)) = brackets(text, at) {
                    at = end;
                }
                out.push_str("\n\n");
                // En la misma línea: si no, es texto entre llaves.
                if let Some((title, end)) = text[at..].starts_with('{').then(|| braces(text, at)).flatten() {
                    let title = self.run(title);
                    let _ = write!(out, "\\section*{{{title}}}\n\n");
                    at = end;
                }
                return Some(at);
            }
            "columns" | "column" | "beamercolorbox" => {
                let from = brackets(text, end).map_or(end, |(_, end)| end);
                out.push_str("\n\n");
                return Some(if env == "columns" { from } else { braces(text, from).map_or(from, |(_, end)| end) });
            }
            _ => {}
        }
        if env == "thebibliography" {
            let (stop, after) = close(env)?;
            let from = braces(text, end).map_or(end, |(_, e)| e);
            let title = references_title(self.lang(), self.out.chapters);
            let inside = self.run(&text[from..stop]);
            let _ = write!(out, "\n\n\\{}*{{{title}}}\n\n{inside}\n\n", if self.out.chapters { "chapter" } else { "section" });
            return Some(after);
        }
        let float = match plain {
            "figure" | "wrapfigure" | "sidewaysfigure" => "figure",
            "table" | "sidewaystable" | "longtable" => "table",
            "subfigure" => "subfigure",
            "subtable" => "subtable",
            _ => {
                if env == "enumerate" {
                    self.outside.push(self.here.clone());
                    self.lists.push(0);
                } else if self.theorems.iter().any(|name| name == env) {
                    // Los cuenta Pandoc.
                    let before = std::mem::take(&mut self.here);
                    self.outside.push(before);
                }
                return None;
            }
        };
        self.outside.push(self.here.clone());
        self.floats.push((float, 0));
        None
    }

    /// El número de cada renglón, escrito a la derecha.
    fn equations(&mut self, inside: &str, star: bool, many: bool) -> String {
        let rows = if many { rows(inside) } else { vec![inside] };
        let count = rows.len();
        let mut out = Vec::new();
        for (ix, row) in rows.into_iter().enumerate() {
            let mut text = String::new();
            let (mut keys, mut tag, mut silent) = (Vec::new(), None, star);
            let mut at = 0;
            while let Some(next) = text_command(row, at) {
                let (from, name, after) = next;
                let arg = braces(row, after + row[after..].starts_with('*') as usize);
                text.push_str(&row[at..from]);
                at = match (name, arg) {
                    ("label", Some((key, end))) => {
                        keys.push(key.trim().to_string());
                        end
                    }
                    ("tag", Some((sign, end))) => {
                        tag = Some(sign.to_string());
                        end
                    }
                    ("nonumber" | "notag", _) => {
                        silent = true;
                        after
                    }
                    _ => {
                        text.push_str(&row[from..after]);
                        after
                    }
                };
            }
            text.push_str(&row[at..]);
            // El último renglón vacío no cuenta.
            let blank = many && ix + 1 == count && text.trim().is_empty() && keys.is_empty();
            let number = if blank {
                None
            } else if tag.is_some() {
                tag
            } else if silent {
                None
            } else {
                self.equation += 1;
                Some(if self.equation_in_section && !self.out.chapters {
                    format!("{}.{}", self.section_number(1), self.equation)
                } else {
                    self.chaptered(self.equation)
                })
            };
            if let Some(number) = number {
                for key in keys {
                    self.labels.insert(key, Label { kind: "equation", number: number.clone() });
                }
                let number = if number.chars().all(|c| c.is_ascii_digit() || c == '.') { number } else { format!("\\mathrm{{{number}}}") };
                text = format!("{}\\qquad({number}){}", text.trim_end(), if text.ends_with('\n') { "\n" } else { "" });
            }
            out.push(text);
        }
        out.join("\\\\")
    }
}

/// `\titleformat{\section}{…}{}…`: los títulos van sin número.
fn bare_titles(preamble: &str) -> bool {
    let command = "\\titleformat";
    preamble.match_indices(command).any(|(at, _)| {
        let Some((what, end)) = braces(preamble, at + command.len()) else { return false };
        let end = brackets(preamble, end).map_or(end, |(_, end)| end);
        let label = braces(preamble, end).and_then(|(_, end)| braces(preamble, end));
        what.trim() == "\\section" && label.is_some_and(|(label, _)| label.trim().is_empty())
    })
}

/// La siguiente orden con nombre: (dónde empieza, nombre, dónde acaba el nombre).
fn text_command(text: &str, from: usize) -> Option<(usize, &str, usize)> {
    let mut at = from;
    loop {
        let start = at + text[at..].find('\\')?;
        let len = text[start + 1..].bytes().take_while(u8::is_ascii_alphabetic).count();
        if len > 0 {
            return Some((start, &text[start + 1..start + 1 + len], start + 1 + len));
        }
        at = start + 1 + text[start + 1..].chars().next().map_or(0, char::len_utf8);
    }
}

/// Los renglones de una ecuación, sin partir los de una matriz de dentro.
fn rows(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let (mut out, mut from, mut at, mut depth) = (Vec::new(), 0, 0, 0i32);
    while at < text.len() {
        match bytes[at] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            b'\\' => {
                let rest = &text[at..];
                if rest.starts_with("\\begin{") {
                    depth += 1;
                } else if rest.starts_with("\\end{") {
                    depth -= 1;
                } else if rest.starts_with("\\\\") && depth == 0 {
                    out.push(&text[from..at]);
                    at += 2;
                    // La separación opcional: `\\[2mm]`.
                    if let Some((_, end)) = text[at..].starts_with('[').then(|| brackets(text, at)).flatten() {
                        at = end;
                    }
                    from = at;
                    continue;
                }
                at += 1;
            }
            _ => {}
        }
        at += 1;
        while at < text.len() && !text.is_char_boundary(at) {
            at += 1;
        }
    }
    out.push(&text[from..]);
    out
}

/// Lo de dentro de `{…}` si es lo siguiente, y dónde acaba.
fn braces(text: &str, at: usize) -> Option<(&str, usize)> {
    group(text, at, b'{', b'}')
}

fn brackets(text: &str, at: usize) -> Option<(&str, usize)> {
    group(text, at, b'[', b']')
}

fn group(text: &str, at: usize, open: u8, close: u8) -> Option<(&str, usize)> {
    let bytes = text.as_bytes();
    let start = at + text.get(at..)?.find(|c: char| !matches!(c, ' ' | '\t' | '\n'))?;
    // Una línea en blanco separa: lo que venga ya no es su argumento.
    if bytes[start] != open || text[at..start].matches('\n').count() > 1 {
        return None;
    }
    let (mut i, mut depth) = (start + 1, 0);
    while i < bytes.len() {
        match bytes[i] {
            b if b == close && depth == 0 => return Some((&text[start + 1..i], i + 1)),
            b'\\' => i += 1,
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    None
}

fn name_of(kind: &str, lang: Lang, capital: bool) -> String {
    let word = match (kind, lang) {
        ("figure", Lang::Es) => "figura",
        ("table", Lang::Es) => "tabla",
        ("equation", Lang::Es) => "ecuación",
        ("chapter", Lang::Es) => "capítulo",
        (_, Lang::Es) => "sección",
        ("figure", Lang::En) => "figure",
        ("table", Lang::En) => "table",
        ("equation", Lang::En) => "equation",
        ("chapter", Lang::En) => "chapter",
        (_, Lang::En) => "section",
    };
    if capital {
        let mut chars = word.chars();
        chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
    } else {
        word.to_string()
    }
}

pub fn references_title(lang: Lang, chapters: bool) -> &'static str {
    match (lang, chapters) {
        (Lang::Es, true) => "Bibliografía",
        (Lang::Es, false) => "Referencias",
        (Lang::En, true) => "Bibliography",
        (Lang::En, false) => "References",
    }
}

/// Pone los números donde se mencionan.
fn resolve(text: &str, labels: &HashMap<String, Label>, bibitems: &[String], lang: Lang) -> String {
    static MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new("\u{E000}([A-Za-z]+)\u{E001}([^\u{E002}]*)\u{E002}").unwrap());
    MARK.replace_all(text, |c: &regex::Captures| {
        let command = &c[1];
        let keys: Vec<&str> = c[2].split(',').map(str::trim).collect();
        if command == "bib" {
            let numbers = keys.iter().map(|k| bibitems.iter().position(|b| b == k).map_or("?".into(), |i| (i + 1).to_string()));
            return format!("[{}]", numbers.collect::<Vec<_>>().join(", "));
        }
        let mut out = Vec::new();
        for key in &keys {
            let Some(label) = labels.get(*key) else {
                // Un teorema o un punto de una lista: esos los cuenta Pandoc.
                let known = if ["cref", "Cref", "vref", "labelcref"].contains(&command) { "ref" } else { command };
                out.push(format!("\\{known}{{{key}}}"));
                continue;
            };
            let number = if command == "eqref" || label.kind == "equation" && matches!(command, "cref" | "Cref") { format!("({})", label.number) } else { label.number.clone() };
            let name = match command {
                _ if label.kind == "item" => String::new(),
                "autoref" | "Cref" => name_of(label.kind, lang, true) + "~",
                "cref" => name_of(label.kind, lang, false) + "~",
                _ => String::new(),
            };
            // Las ecuaciones y los puntos de una lista no tienen sitio al que enlazar en Word.
            out.push(if ["equation", "item"].contains(&label.kind) { format!("{name}{number}") } else { format!("\\hyperref[{key}]{{{name}{number}}}") });
        }
        out.join(if lang == Lang::Es { " y " } else { " and " })
    })
    .into_owned()
}

/// Los nombres con los que un documento puede pedir una imagen, y dónde está.
pub fn find_image(name: &str, root: &Path, source: &str) -> Option<PathBuf> {
    static FOLDERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\graphicspath\s*\{((?:\s*\{[^{}]*\})+)\s*\}").unwrap());
    let mut folders = vec![root.to_path_buf()];
    if let Some(c) = FOLDERS.captures(source) {
        folders.extend(c[1].split(['{', '}']).map(str::trim).filter(|f| !f.is_empty()).map(|f| root.join(f)));
    }
    let endings = ["", ".pdf", ".png", ".jpg", ".jpeg", ".PNG", ".JPG", ".PDF"];
    folders.iter().find_map(|folder| endings.iter().map(|e| folder.join(format!("{name}{e}"))).find(|p| p.is_file()))
}

/// Lo que se escribe en el documento va en su idioma, no en el de la app.
pub fn say(text: &'static str, lang: Option<Lang>) -> &'static str {
    lang.map_or_else(|| t(text), |lang| translate(text, lang))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(class: &str, text: &str) -> String {
        prepare(&format!("\\documentclass{{{class}}}\\usepackage[spanish]{{babel}}\\begin{{document}}{text}\\end{{document}}"), "hoy").body
    }

    #[test]
    fn numbers_are_the_ones_latex_would_print() {
        let text = body("report", "\\ref{f} \\eqref{e}\\chapter{Uno}\\section{A}\\label{s}\\begin{equation}x\\label{e}\\end{equation}\\chapter*{No}\\chapter{Dos}\\begin{figure}\\caption[c]{Pie}\\label{f}\\end{figure}\\label{d}\\appendix\\chapter{Más}\\label{a}\\cref{d,a} \\autoref{s}");
        assert!(text.starts_with("\\hyperref[f]{2.1} (1.1)\\chapter*{1~~Uno}\\section*{1.1~~A}"), "{text}");
        assert!(text.contains("x\\qquad(1.1)\\end{equation*}\\chapter*{No}\\chapter*{2~~Dos}") && text.contains("\\caption{Figura 2.1: Pie}"), "{text}");
        assert!(text.contains("\\chapter*{A~~Más}") && text.ends_with("\\hyperref[d]{capítulo~2} y \\hyperref[a]{capítulo~A} \\hyperref[s]{Sección~1.1}"), "{text}");
    }

    #[test]
    fn every_line_of_an_align_counts() {
        let text = body("article", "\\begin{align}a&=\\begin{pmatrix}1\\\\2\\end{pmatrix}\\\\[2mm] b\\notag\\\\ c\\tag{*}\\\\ d\\end{align}\\begin{align*}z\\end{align*}");
        assert_eq!(text, "\\begin{align*}a&=\\begin{pmatrix}1\\\\2\\end{pmatrix}\\qquad(1)\\\\ b\\\\ c\\qquad(\\mathrm{*})\\\\ d\\qquad(2)\\end{align*}\\begin{align*}z\\end{align*}");
    }

    #[test]
    fn code_and_definitions_are_left_alone() {
        let text = "\\newcommand{\\x}[1]{\\section{#1}}\\verb|\\section{a}|\\begin{verbatim}\\ref{b}\\end{verbatim}";
        assert_eq!(body("article", text), text);
        // Pandoc borraría ese 600.
        assert_eq!(body("article", "\\small 600\\quad 700"), "{} 600\\ \\  700");
        // Sin cerrar, a medio escribir: no puede fallar.
        for broken in ["\\section{", "\\begin{align}a\\\\", "\\begin{", "\\caption[", "\\", "\\ref", "\\begin{tikzpicture}", "\\newcommand", "ñ\\ñ{", "\\verb"] {
            body("report", broken);
            body("exam", broken);
        }
    }

    #[test]
    fn exams_become_lists() {
        let text = body("exam", "\\begin{questions}\\question[2] Uno\\begin{solution}[1cm]no\\end{solution}\\begin{choices}\\choice a\\CorrectChoice b\\end{choices}\\end{questions} \\numpoints");
        assert_eq!(text, "\\begin{enumerate}\\item (2 puntos)  Uno\\begin{enumerate}[A.]\\item  a\\item  b\\end{enumerate}\\end{enumerate} 2");
    }
}
