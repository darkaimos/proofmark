//! Un PDF con los cambios marcados: lo añadido en azul y subrayado, lo quitado en rojo y tachado.
//!
//! La estructura es siempre la del texto nuevo. Del antiguo solo se rescata lo que se puede
//! enseñar en cualquier sitio (palabras, fórmulas y citas), para que el resultado siempre compile.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use regex::Regex;
use similar::{Algorithm, capture_diff_slices_deadline};

use super::engine::{self, Engine};
use super::history::{History, Version};
use super::i18n::t;
use super::project;
use super::word::flatten;

/// Lo que puede tardar cada intento.
const LIMIT: Duration = Duration::from_secs(180);

pub struct Marked {
    pub pdf: Vec<u8>,
    pub added: usize,
    pub removed: usize,
    /// Ha compilado sin errores y con todas las marcas.
    pub clean: bool,
}

/// Compara el proyecto con una versión anterior. `main` tiene que estar guardado en el disco.
/// `None`: se ha cancelado.
pub fn marked(engine: &Engine, history: &History, version: &Version, main: &Path, cancel: &Arc<AtomicBool>) -> Result<Option<Marked>> {
    let root = main.parent().unwrap_or(Path::new("."));
    // Sin punto inicial: LaTeX no lee imágenes de carpetas ocultas.
    let temp = tempfile::Builder::new().prefix("proofmark").tempdir()?;
    let before = temp.path().join("antes");
    for name in version.files.keys() {
        let path = before.join(name);
        std::fs::create_dir_all(path.parent().unwrap_or(&before))?;
        std::fs::write(path, history.bytes(version, name).unwrap_or_default())?;
    }
    let same = history.name(main).map(|name| before.join(name)).filter(|path| path.is_file());
    let old_main = same.or_else(|| project::main_in(&before)).context(t("Esa versión no tiene ningún documento que comparar."))?;
    let (old, new) = (flatten(&old_main), flatten(main));

    let work = temp.path().join("ahora");
    project::copy_to(root, &work, 200_000_000)?;
    let target = work.join("pmk-cambios.tex");
    let program: String = std::fs::read_to_string(main)?.lines().take(5).filter(|l| l.contains("!TeX") || l.contains("!TEX")).fold(String::new(), |all, l| all + l + "\n");
    let mut first = None;
    for care in [Care::None, Care::NoFormulas, Care::OnlyOutside] {
        let (text, added, removed) = mark(&old, &new, care);
        if added + removed == 0 {
            bail!(t("El texto es igual en las dos versiones."));
        }
        std::fs::write(&target, format!("{program}{text}"))?;
        let out = engine::compile_within(engine, &target, LIMIT, cancel)?;
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let ok = out.ok;
        if let Some(pdf) = out.pdf {
            let done = Marked { pdf, added, removed, clean: ok && care == Care::None };
            if ok {
                return Ok(Some(done));
            }
            // Si nada compila limpio, el fallo es del documento: vale el que más marcas tiene.
            first.get_or_insert(done);
        }
    }
    first.map(Some).context(t("El documento no se puede compilar. Arregla primero los errores que salen en «Problemas»."))
}

/// Cuánto se evita, si lo anterior no ha compilado.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Care {
    #[default]
    None,
    /// Las fórmulas antiguas pueden usar órdenes que ya no existen.
    NoFormulas,
    /// Nada dentro de los argumentos de una orden.
    OnlyOutside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Word,
    Space,
    /// Línea en blanco.
    Par,
    Math,
    /// Una fórmula en su propio renglón.
    Display,
    /// Código: se puede colorear entero, pero no por dentro.
    Code,
    Cite,
    Image,
    /// Todo lo demás: da forma al documento y no se marca.
    Shape,
}

#[derive(Clone, Copy, Debug)]
struct Token<'a> {
    kind: Kind,
    text: &'a str,
}

impl<'a> Token<'a> {
    /// Lo que se compara: los saltos de línea dentro de un párrafo dan igual.
    fn key(&self) -> Cow<'a, str> {
        match self.kind {
            Kind::Space => " ".into(),
            Kind::Par => "\n\n".into(),
            // Cambiar la etiqueta o los espacios de una fórmula no la cambia.
            Kind::Math | Kind::Display => unnumbered(self.text).split_whitespace().collect::<String>().into(),
            _ => self.text.into(),
        }
    }
}

const PREAMBLE: &str = r"
% Marcas de los cambios
\makeatletter
\@ifpackageloaded{xcolor}{}{\usepackage{xcolor}}
% Sin conexión puede faltar: entonces solo hay colores
\@ifpackageloaded{ulem}{}{\IfFileExists{ulem.sty}{\usepackage[normalem]{ulem}}{}}
\providecommand{\uline}[1]{#1}
\providecommand{\sout}[1]{#1}
\makeatother
\definecolor{PMKadd}{RGB}{0,84,190}
\definecolor{PMKdel}{RGB}{200,30,30}
\DeclareRobustCommand{\PMKadd}[1]{{\color{PMKadd}\uline{#1}}}
\DeclareRobustCommand{\PMKdel}[1]{{\color{PMKdel}\sout{#1}}}
\DeclareRobustCommand{\PMKaddm}[1]{{\color{PMKadd}#1}}
\DeclareRobustCommand{\PMKdelm}[1]{{\color{PMKdel}#1}}
\DeclareRobustCommand{\PMKimage}[1]{{\setlength{\fboxsep}{0pt}\setlength{\fboxrule}{1.5pt}\fcolorbox{PMKadd}{white}{#1}}}
\ifdefined\pdfstringdefDisableCommands
  \pdfstringdefDisableCommands{\def\PMKadd#1{#1}\def\PMKdel#1{}\def\PMKaddm#1{#1}\def\PMKdelm#1{}}
\fi
";

/// El texto nuevo con las marcas, y cuántas palabras se han añadido y quitado.
fn mark(old: &str, new: &str, care: Care) -> (String, usize, usize) {
    let split = |text: &str| text.find("\\begin{document}").map_or((0, 0), |at| (at, at + "\\begin{document}".len()));
    let (old_body, (new_at, new_from)) = (&old[split(old).1..], split(new));
    let new_body = &new[new_from..];
    let mut writer = Writer { care, lost: lost_commands(old, new), ..Writer::default() };
    let head = if care == Care::None { writer.fields(&old[..split(old).0], &new[..new_at]) } else { new[..new_at].to_string() };
    writer.out = format!("{head}{PREAMBLE}{}", &new[new_at..new_from]);
    writer.compare(old_body, new_body);
    writer.flush();
    (writer.out, writer.added, writer.removed)
}

/// Dónde se puede meter texto suelto.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Place {
    #[default]
    Text,
    /// Al empezar una casilla: podría venir un `\multicolumn`, que tiene que ser lo primero.
    Cell,
    /// Al empezar una fila: podría venir una raya.
    Row,
    /// En una lista, antes del primer `\item`.
    List,
}

#[derive(Default)]
struct Writer<'a> {
    out: String,
    care: Care,
    /// Órdenes que el texto antiguo definía y el nuevo no.
    lost: Vec<String>,
    place: Place,
    /// Llaves abiertas.
    depth: i32,
    tables: usize,
    pending: Vec<Token<'a>>,
    added: usize,
    removed: usize,
}

impl<'a> Writer<'a> {
    fn compare(&mut self, old: &'a str, new: &'a str) {
        let (a, b) = (tokens(old), tokens(new));
        let (keys_a, keys_b): (Vec<Cow<str>>, Vec<Cow<str>>) = (a.iter().map(Token::key).collect(), b.iter().map(Token::key).collect());
        let deadline = Some(Instant::now() + Duration::from_secs(20));
        let ops = capture_diff_slices_deadline(Algorithm::Patience, &keys_a, &keys_b, deadline);
        // (quitado, puesto, cambia)
        let mut parts: Vec<(&[Token], &[Token], bool)> = Vec::new();
        for op in ops {
            let (tag, from, to) = op.as_tag_tuple();
            let changes = tag != similar::DiffTag::Equal;
            // Dos cambios separados solo por un espacio se leen mejor juntos.
            let blank = !changes && b[to.clone()].iter().all(|t| t.kind == Kind::Space);
            parts.push((&a[from], &b[to], changes || blank));
        }
        let mut ix = 0;
        while ix < parts.len() {
            if !parts[ix].2 {
                parts[ix].1.iter().for_each(|token| self.keep(token));
                ix += 1;
                continue;
            }
            let end = ix + parts[ix..].iter().take_while(|p| p.2).count();
            let gone: Vec<Token> = parts[ix..end].iter().flat_map(|p| p.0).copied().collect();
            let come: Vec<Token> = parts[ix..end].iter().flat_map(|p| p.1).copied().collect();
            if gone.iter().map(Token::key).eq(come.iter().map(Token::key)) {
                come.iter().for_each(|token| self.keep(token));
            } else {
                self.pending.extend(gone);
                self.add(&come);
            }
            ix = end;
        }
    }

    /// El título, el autor y los datos de la portada, que están en el preámbulo.
    fn fields(&mut self, old: &'a str, new: &'a str) -> String {
        static FIELD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\(?:title|subtitle|author|date|institute)\s*(?:\[[^\]]*\])?\s*\{|\\newcommand\*?\s*\{?(\\[A-Za-z]+)\}?\s*\{").unwrap());
        let places = |text: &'a str| -> Vec<(String, std::ops::Range<usize>)> {
            FIELD
                .captures_iter(text)
                .filter_map(|c| {
                    let (all, own) = (c.get(0)?, c.get(1));
                    let end = brace(text, all.end() - 1)? - 1;
                    let inside = &text[all.end()..end];
                    // De las órdenes propias, solo las que son un texto: `\newcommand{\autor}{Ana Ruiz}`.
                    let plain = own.is_none() || inside.starts_with(char::is_uppercase) && !inside.contains(['\\', '#', '$', '=']);
                    let name = own.map_or_else(|| name(all.as_str()), |m| m.as_str());
                    plain.then(|| (name.to_string(), all.end()..end))
                })
                .collect()
        };
        let before = places(old);
        let mut out = String::new();
        let mut from = 0;
        for (name, range) in places(new) {
            let Some((_, was)) = before.iter().find(|(other, _)| *other == name) else { continue };
            if range.start < from {
                continue;
            }
            out.push_str(&new[from..range.start]);
            from = range.end;
            self.depth = 1;
            self.compare(&old[was.clone()], &new[range]);
            self.flush();
            self.depth = 0;
            out.push_str(std::mem::take(&mut self.out).trim_end());
        }
        out.push_str(&new[from..]);
        out
    }

    fn keep(&mut self, token: &Token<'a>) {
        self.before(token);
        self.out.push_str(token.text);
        self.after(token);
    }

    fn add(&mut self, tokens: &[Token<'a>]) {
        let mut ix = 0;
        while ix < tokens.len() {
            let token = &tokens[ix];
            let off = self.care == Care::OnlyOutside && self.depth > 0;
            match token.kind {
                Kind::Word => {
                    // Las palabras seguidas van en una sola marca.
                    let mut end = ix + tokens[ix..].iter().take_while(|t| matches!(t.kind, Kind::Word | Kind::Space)).count();
                    while tokens[end - 1].kind == Kind::Space {
                        end -= 1;
                    }
                    let run = &tokens[ix..end];
                    self.added += words(run);
                    self.before(token);
                    let text: String = run.iter().map(|t| t.text).collect();
                    if off {
                        self.out.push_str(&text);
                    } else {
                        let _ = write!(self.out, "\\PMKadd{{{text}}}");
                    }
                    self.after(token);
                    ix = end;
                    continue;
                }
                Kind::Math | Kind::Cite if !off => {
                    self.before(token);
                    let _ = write!(self.out, "\\PMKaddm{{{}}}", token.text);
                    self.after(token);
                }
                Kind::Image if !off => {
                    self.before(token);
                    let _ = write!(self.out, "\\PMKimage{{{}}}", token.text);
                    self.after(token);
                }
                Kind::Display | Kind::Code if self.depth == 0 && self.care == Care::None => {
                    self.before(token);
                    let _ = write!(self.out, "{{\\color{{PMKadd}}{}}}", block(token.text));
                    self.after(token);
                }
                _ => self.keep(token),
            }
            ix += 1;
        }
    }

    /// Antes de `token`, lo quitado, si aquí cabe.
    fn before(&mut self, token: &Token) {
        if self.pending.is_empty() {
            return;
        }
        let words = !matches!(token.kind, Kind::Shape | Kind::Space | Kind::Par);
        let fits = match self.place {
            // Una coma quitada va pegada a su palabra; lo demás, después del espacio.
            Place::Text => token.kind != Kind::Space || self.pending[0].text.starts_with(PUNCTUATION),
            Place::Cell | Place::Row => words || token.text == "&" || self.place == Place::Cell && token.text.starts_with("\\\\"),
            Place::List => false,
        };
        if fits {
            self.flush();
            if (token.kind == Kind::Space || token.text.starts_with(PUNCTUATION)) && self.out.ends_with("} ") {
                self.out.pop();
            }
        }
    }

    fn after(&mut self, token: &Token) {
        if token.kind != Kind::Shape {
            if !matches!(token.kind, Kind::Space | Kind::Par) {
                self.place = Place::Text;
            }
            return;
        }
        let text = token.text;
        self.depth += text.ends_with('{') as i32 - (text == "}") as i32;
        let env = |command: &str| text.strip_prefix(command).and_then(|rest| rest.split('}').next()).map(|e| e.trim_end_matches('*'));
        if let Some(env) = env("\\begin{") {
            self.place = if TABLES.contains(&env) {
                self.tables += 1;
                Place::Row
            } else if LISTS.contains(&env) {
                Place::List
            } else {
                Place::Text
            };
        } else if let Some(env) = env("\\end{") {
            if TABLES.contains(&env) {
                self.tables = self.tables.saturating_sub(1);
            }
            self.place = Place::Text;
        } else if text == "&" {
            self.place = Place::Cell;
        } else if self.tables > 0 && (text.starts_with("\\\\") || RULES.iter().any(|rule| text.starts_with(rule))) {
            self.place = Place::Row;
        } else if ITEMS.contains(&name(text)) {
            self.place = Place::Text;
        } else if self.place != Place::List && self.place != Place::Row {
            self.place = Place::Text;
        }
    }

    /// Escribe lo quitado que se puede enseñar.
    fn flush(&mut self) {
        let gone = std::mem::take(&mut self.pending);
        if self.care == Care::OnlyOutside && self.depth > 0 {
            return;
        }
        let mut run = String::new();
        let mut any = false;
        let mut count = 0;
        let close = |out: &mut String, run: &mut String| {
            let text = run.trim();
            if !text.is_empty() {
                let _ = write!(out, "\\PMKdel{{{text}}} ");
            }
            run.clear();
        };
        // Se cambia de párrafo solo si después viene algo.
        let mut turn = false;
        let mut heading = false;
        for token in &gone {
            let shown = match token.kind {
                Kind::Word => true,
                Kind::Math => self.care < Care::NoFormulas && !self.uses_lost(token.text),
                Kind::Display | Kind::Code => self.care == Care::None && self.depth == 0 && self.tables == 0 && !self.uses_lost(token.text),
                Kind::Cite => true,
                Kind::Space => {
                    run.push(' ');
                    false
                }
                Kind::Par => {
                    turn = true;
                    false
                }
                Kind::Shape => {
                    // Lo que sigue al título de un apartado quitado, en otro renglón.
                    turn |= heading && token.text == "}";
                    heading = HEADINGS.contains(&name(token.text)) || heading && token.text != "}";
                    turn |= ITEMS.contains(&name(token.text)) || token.text.starts_with("\\begin{") || token.text.starts_with("\\end{") || HEADINGS.contains(&name(token.text));
                    run.push(' ');
                    false
                }
                Kind::Image => true,
            };
            if !shown {
                continue;
            }
            if turn && any {
                close(&mut self.out, &mut run);
                self.out.push_str(if self.depth == 0 && self.tables == 0 { "\\par " } else { " " });
            }
            if !any && gone[0].kind != Kind::Word && !self.out.ends_with(char::is_whitespace) {
                self.out.push(' ');
            }
            turn = false;
            any = true;
            match token.kind {
                Kind::Word => {
                    count += words(&[*token]);
                    run.push_str(token.text);
                }
                // Puede que ya no esté en la bibliografía.
                Kind::Cite | Kind::Image => {
                    let keys = token.text.rsplit('{').next().unwrap_or("").trim_end_matches('}').replace('_', "\\_");
                    let _ = write!(run, "[{keys}]");
                }
                Kind::Math => {
                    close(&mut self.out, &mut run);
                    let _ = write!(self.out, "\\PMKdelm{{{}}} ", token.text);
                }
                _ => {
                    close(&mut self.out, &mut run);
                    let _ = write!(self.out, "{{\\color{{PMKdel}}{}}}", block(&unnumbered(token.text)));
                }
            }
        }
        close(&mut self.out, &mut run);
        self.removed += count;
    }

    fn uses_lost(&self, text: &str) -> bool {
        self.lost.iter().any(|name| text.match_indices(name.as_str()).any(|(at, _)| !text[at + name.len()..].starts_with(|c: char| c.is_ascii_alphabetic())))
    }
}

const TABLES: [&str; 10] = ["tabular", "tabularx", "tabulary", "longtable", "array", "tblr", "longtblr", "xltabular", "supertabular", "NiceTabular"];
const LISTS: [&str; 12] = [
    "itemize", "enumerate", "description", "questions", "parts", "subparts", "choices", "checkboxes", "oneparchoices", "thebibliography", "columns", "tasks",
];
const RULES: [&str; 8] = ["\\hline", "\\toprule", "\\midrule", "\\bottomrule", "\\cmidrule", "\\cline", "\\addlinespace", "\\endhead"];
const ITEMS: [&str; 9] = ["item", "question", "titledquestion", "part", "subpart", "choice", "CorrectChoice", "bibitem", "task"];
const HEADINGS: [&str; 6] = ["chapter", "section", "subsection", "subsubsection", "paragraph", "subparagraph"];
/// Con texto en su último argumento. Los de delante, si los hay, no lo son.
const TEXTUAL: [&str; 40] = [
    "chapter", "section", "subsection", "subsubsection", "paragraph", "subparagraph", "part", "textbf", "textit", "emph", "textsc", "textsf", "texttt", "textrm", "textsl",
    "textmd", "textup", "underline", "uline", "sout", "caption", "footnote", "footnotetext", "frametitle", "framesubtitle", "enquote", "mbox", "textcolor", "href", "MakeUppercase",
    "thanks", "alert", "textsuperscript", "textsubscript", "marginpar", "hyperref", "title", "author", "date", "centerline",
];
/// Signos con nombre: son parte de las palabras.
const SIGNS: [&str; 24] = [
    "ldots", "dots", "textellipsis", "ss", "o", "O", "ae", "AE", "oe", "l", "L", "aa", "AA", "i", "S", "P", "copyright", "euro", "og", "fg", "textdegree", "textquotesingle", "LaTeX", "TeX",
];
const PUNCTUATION: [char; 9] = ['.', ',', ';', ':', '!', '?', ')', '»', '”'];
const LITERAL: [&str; 5] = ["verbatim", "verbatim*", "lstlisting", "minted", "Verbatim"];
const DRAWINGS: [&str; 6] = ["tikzpicture", "tikzcd", "circuitikz", "forest", "pspicture", "axis"];
const DISPLAYS: [&str; 9] = ["equation", "align", "gather", "multline", "eqnarray", "flalign", "alignat", "displaymath", "math"];

/// Las palabras de verdad que hay, sin contar los signos sueltos.
fn words(tokens: &[Token]) -> usize {
    tokens.iter().filter(|t| t.kind == Kind::Word && t.text.chars().any(char::is_alphanumeric)).count()
}

/// El nombre de una orden: `section` en `\section*{`.
fn name(text: &str) -> &str {
    let rest = text.strip_prefix('\\').unwrap_or("");
    &rest[..rest.bytes().take_while(u8::is_ascii_alphabetic).count()]
}

/// El `\end{verbatim}` tiene que quedarse solo en su línea.
fn block(text: &str) -> String {
    if text.starts_with("\\begin{") { format!("{text}\n") } else { text.to_string() }
}

/// Una ecuación antigua, sin número ni etiqueta: no puede mover los números de ahora.
fn unnumbered(text: &str) -> String {
    static LISTING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:caption|label)\s*=\s*(?:\{(?:[^{}]|\{[^{}]*\})*\}|[^,\]]+)\s*,?").unwrap());
    if text.starts_with("\\begin{lstlisting}[") {
        let end = bracket(text, "\\begin{lstlisting}".len()).unwrap_or(0);
        return format!("{}{}", LISTING.replace_all(&text[..end], ""), &text[end..]);
    }
    static LABEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\label\s*\{[^{}]*\}|\\tag\*?\s*\{[^{}]*\}|\\(?:nonumber|notag)\b").unwrap());
    let text = LABEL.replace_all(text, "");
    // Una línea en blanco dentro de una fórmula es un error.
    let text = text.lines().filter(|line| !line.trim().is_empty()).collect::<Vec<_>>().join("\n");
    let Some(env) = text.strip_prefix("\\begin{").and_then(|rest| rest.split('}').next()) else { return text };
    match env {
        // Esta no necesita ningún paquete.
        "equation" => text.replace("\\begin{equation}", "\\[").replace("\\end{equation}", "\\]"),
        _ if env.ends_with('*') || !DISPLAYS.contains(&env) || env.ends_with("math") => text,
        _ => text.replace(&format!("\\begin{{{env}}}"), &format!("\\begin{{{env}*}}")).replace(&format!("\\end{{{env}}}"), &format!("\\end{{{env}*}}")),
    }
}

fn lost_commands(old: &str, new: &str) -> Vec<String> {
    static DEFINED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\\(?:(?:re)?newcommand|providecommand|DeclareMathOperator|DeclareRobustCommand|DeclarePairedDelimiter)\*?\s*\{?\s*(\\[A-Za-z]+)|\\def\s*(\\[A-Za-z]+)").unwrap());
    let names = |text: &str| -> Vec<String> { DEFINED.captures_iter(text).filter_map(|c| c.get(1).or(c.get(2))).map(|m| m.as_str().to_string()).collect() };
    let now = names(new);
    names(old).into_iter().filter(|name| !now.contains(name)).collect()
}

fn tokens(text: &str) -> Vec<Token<'_>> {
    let bytes = text.as_bytes();
    let mut out: Vec<Token> = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let (kind, len) = match bytes[at] {
            b' ' | b'\t' | b'\n' | b'~' => {
                let len = rest.bytes().take_while(|b| matches!(b, b' ' | b'\t' | b'\n' | b'~')).count();
                (if rest[..len].matches('\n').count() > 1 { Kind::Par } else { Kind::Space }, len)
            }
            b'{' | b'}' | b'&' | b'#' | b'^' | b'_' => (Kind::Shape, 1),
            b'$' if rest.starts_with("$$") => (Kind::Display, rest[2..].find("$$").map_or(rest.len(), |i| i + 4)),
            b'$' => (Kind::Math, math_end(rest)),
            b'%' => (Kind::Shape, rest.find('\n').unwrap_or(rest.len())),
            b'\\' => command(text, at),
            _ => (Kind::Word, word_end(rest)),
        };
        let len = len.max(1);
        out.push(Token { kind, text: &text[at..at + len] });
        at += len;
    }
    out
}

fn math_end(rest: &str) -> usize {
    let bytes = rest.as_bytes();
    let mut i = 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'$' => return i + 1,
            // Sin cerrar.
            b'\n' if bytes.get(i + 1) == Some(&b'\n') => return 1,
            _ => {}
        }
        i += 1;
    }
    1
}

fn word_end(rest: &str) -> usize {
    let mut i = 0;
    while i < rest.len() {
        let c = rest[i..].chars().next().unwrap();
        if c == '\\' {
            match sign(&rest[i..]) {
                Some(len) => i += len,
                None => break,
            }
        } else if c.is_whitespace() || "{}$&%#~^_".contains(c) {
            break;
        } else if PUNCTUATION.contains(&c) && !rest[i + c.len_utf8()..].starts_with(char::is_alphanumeric) {
            // Aparte, para que un punto más o menos no marque la palabra entera. «12,4» no se parte.
            return if i == 0 { c.len_utf8() } else { i };
        } else {
            i += c.len_utf8();
        }
    }
    i
}

/// Lo que mide un signo escrito con una orden: `\%`, `\'a`, `\ldots{}`.
fn sign(rest: &str) -> Option<usize> {
    let c = rest[1..].chars().next()?;
    match c {
        '%' | '&' | '#' | '_' | '$' | '{' | '}' | ',' | ';' | ':' | '!' | '-' | '/' | '@' | ' ' => Some(2),
        '\'' | '`' | '^' | '"' | '~' | '=' | '.' => {
            let after = &rest[2..];
            if after.starts_with('{') {
                after.find('}').filter(|i| *i < 6).map(|i| i + 3)
            } else if after.starts_with("\\i") {
                Some(4)
            } else {
                after.chars().next().filter(|c| c.is_alphabetic()).map(|c| 2 + c.len_utf8())
            }
        }
        _ if c.is_ascii_alphabetic() => {
            let name = name(rest);
            let len = 1 + name.len();
            SIGNS.contains(&name).then(|| len + if rest[len..].starts_with("{}") { 2 } else { 0 })
        }
        _ => None,
    }
}

fn command(text: &str, at: usize) -> (Kind, usize) {
    let rest = &text[at..];
    if let Some(len) = sign(rest) {
        return (Kind::Word, len.max(word_end(rest)));
    }
    let until = |end: &str| rest.find(end).map_or(rest.len(), |i| i + end.len());
    if rest.starts_with("\\(") {
        return (Kind::Math, until("\\)"));
    }
    if rest.starts_with("\\[") {
        return (Kind::Display, until("\\]"));
    }
    if rest.starts_with("\\\\") {
        let star = 2 + rest[2..].starts_with('*') as usize;
        return (Kind::Shape, bracket(rest, star).unwrap_or(star));
    }
    let name = name(rest);
    if name.is_empty() {
        return (Kind::Shape, 1 + rest[1..].chars().next().map_or(0, char::len_utf8));
    }
    let mut end = 1 + name.len();
    if rest[end..].starts_with('*') {
        end += 1;
    }
    if name == "verb" || name == "lstinline" && !rest[end..].starts_with(['{', '[']) {
        let mark = rest[end..].chars().next().unwrap_or(' ');
        let from = end + mark.len_utf8().min(rest.len() - end);
        return (Kind::Shape, rest[from..].find(mark).map_or(end, |i| from + i + mark.len_utf8()));
    }
    if name == "begin" {
        let Some(close) = brace(rest, end) else { return (Kind::Shape, end) };
        let env = rest[end..close].trim_matches(['{', '}', ' ']);
        let whole = || until(&format!("\\end{{{env}}}"));
        if LITERAL.contains(&env) {
            return (Kind::Code, whole());
        }
        if DISPLAYS.contains(&env.trim_end_matches('*')) {
            return (Kind::Display, whole());
        }
        if DRAWINGS.contains(&env) {
            return (Kind::Shape, whole());
        }
        return (Kind::Shape, arguments(rest, close));
    }
    if TEXTUAL.contains(&name) {
        // Se abre la última llave; lo de dentro se compara palabra por palabra.
        let mut open = end;
        while let Some(next) = bracket(rest, open) {
            open = next;
        }
        if ["textcolor", "href"].contains(&name) {
            open = brace(rest, open).unwrap_or(open);
        }
        return (Kind::Shape, if rest[open..].starts_with('{') { open + 1 } else { open.max(end) });
    }
    // Otra orden con argumentos: si alguno parece texto, se entra en él.
    let mut from = end;
    loop {
        if let Some(next) = bracket(rest, from) {
            from = next;
        } else if let Some(next) = brace(rest, from) {
            let inside = &rest[from + 1..next - 1];
            let text = inside.trim().contains(char::is_whitespace) && inside.chars().filter(|c| c.is_alphabetic()).count() > 3 && !inside.contains(['=', '#']);
            let defines = name.contains("command") || name.contains("environment") || ["def", "setlength", "newtheorem", "tikzset", "bibliography"].contains(&name);
            if text && !defines && !CITES.is_match(name) && name != "includegraphics" {
                return (Kind::Shape, from + 1);
            }
            from = next;
        } else {
            break;
        }
    }
    let kind = match name {
        "nocite" => Kind::Shape,
        _ if CITES.is_match(name) => Kind::Cite,
        "includegraphics" => Kind::Image,
        _ => Kind::Shape,
    };
    (kind, from)
}

static CITES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^[a-z]*cite[a-z]*$").unwrap());

/// Todos los `[…]` y `{…}` que van pegados.
fn arguments(rest: &str, mut from: usize) -> usize {
    while let Some(next) = bracket(rest, from).or_else(|| brace(rest, from)) {
        from = next;
    }
    from
}

fn bracket(rest: &str, at: usize) -> Option<usize> {
    group(rest, at, b'[', b']')
}

fn brace(rest: &str, at: usize) -> Option<usize> {
    group(rest, at, b'{', b'}')
}

fn group(text: &str, at: usize, open: u8, close: u8) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(at) != Some(&open) {
        return None;
    }
    let (mut i, mut depth) = (at + 1, 0);
    while i < bytes.len() {
        match bytes[i] {
            b if b == close && depth == 0 => return Some(i + 1),
            b'\\' => i += 1,
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(old: &str, new: &str) -> String {
        let doc = |text: &str| format!("\\documentclass{{article}}\\begin{{document}}{text}\\end{{document}}");
        let (text, ..) = mark(&doc(old), &doc(new), Care::None);
        text.split_once("\\begin{document}").unwrap().1.trim_end_matches("\\end{document}").to_string()
    }

    #[test]
    fn words_are_marked() {
        assert_eq!(body("El gato negro duerme.", "El perro negro duerme mucho."), "El \\PMKdel{gato} \\PMKadd{perro} negro duerme \\PMKadd{mucho}.");
        assert_eq!(body("Son 12,4 kg, casi.", "Son 13,5 kg casi"), "Son \\PMKdel{12,4} \\PMKadd{13,5} kg\\PMKdel{,} casi\\PMKdel{.} ");
        assert_eq!(body("\\begin{equation}a\\label{x}\\end{equation}", "\\begin{equation}a \\label{y}\\end{equation}"), "\\begin{equation}a \\label{y}\\end{equation}");
        assert_eq!(body("a  b\nc", "a b c"), "a b c");
        assert_eq!(body("Uno $x$ dos \\cite{k_1}", "Uno $y$ dos"), "Uno \\PMKdelm{$x$} \\PMKaddm{$y$} dos \\PMKdel{[k\\_1]} ");
        assert_eq!(body("\\section{Mi título}\\label{a}", "\\section{Tu título}\\label{b}"), "\\section{\\PMKdel{Mi} \\PMKadd{Tu} título}\\label{b}");
    }

    #[test]
    fn the_structure_is_always_the_new_one() {
        // Un punto borrado no puede quedar antes del primer \item, ni una fila detrás de las rayas.
        let list = body("\\begin{itemize}\\item uno\\item dos\\end{itemize}", "\\begin{itemize}\\item dos\\end{itemize}");
        assert_eq!(list.matches("\\item").count(), 1);
        assert!(list.find("\\item").unwrap() < list.find("\\PMKdel").unwrap(), "{list}");
        let table = body("\\begin{tabular}{l}\\hline a\\\\ b\\\\\\hline\\end{tabular}", "\\begin{tabular}{l}\\hline a\\\\\\hline\\end{tabular} fin");
        assert!(table.contains("a\\\\\\hline\\end{tabular}"), "{table}");
        assert!(body("x", "\\begin{verbatim}\n a\n\\end{verbatim}").contains("{\\color{PMKadd}\\begin{verbatim}\n a\n\\end{verbatim}\n}"));
        assert!(body("\\begin{equation}a\\label{e}\\end{equation}", "b").contains("{\\color{PMKdel}\\[a\\]}"));
    }

    #[test]
    fn the_title_page_is_compared_too() {
        let doc = |title: &str, name: &str| format!("\\documentclass{{a}}\\title[x]{{{title}}}\\newcommand{{\\autor}}{{{name}}}\\newcommand{{\\n}}[1]{{#1}}\\begin{{document}}Hola\\end{{document}}");
        let (text, added, removed) = mark(&doc("Uno viejo", "Ana"), &doc("Uno nuevo", "Eva"), Care::None);
        assert!(text.contains("\\title[x]{Uno \\PMKdel{viejo} \\PMKadd{nuevo}}") && text.contains("{\\autor}{\\PMKdel{Ana} \\PMKadd{Eva}}"), "{text}");
        assert_eq!((added, removed), (2, 2));
        assert!(unnumbered("\\begin{lstlisting}[language=C, caption={a, b}, label=x]\nz").starts_with("\\begin{lstlisting}[language=C,  ]"));
    }

    #[test]
    fn tokens_lose_nothing_and_never_fail() {
        let text = "Hola \\'a\\'{e} \\% \\textbf{a \\emph{b}} $a\\$b$ \\[x\\] \\foo[a]{b c}{3cm} \\\\[2mm] \\verb|a}| ñ\\ñ{ $sin \\begin{align}a&b\\end{align} \\begin{x} \\cite[p. 3]{a,b} \\begin{verbatim}%\\end{verbatim} \\";
        for (i, _) in text.char_indices() {
            for part in [&text[..i], &text[i..]] {
                assert_eq!(tokens(part).iter().map(|t| t.text).collect::<String>(), part);
                mark(part, text, Care::None);
                mark(text, part, Care::None);
            }
        }
    }
}
