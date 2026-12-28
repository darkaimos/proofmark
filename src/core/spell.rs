//! Ortografía: qué palabras de un documento LaTeX son texto y cuáles están mal escritas.
//! Los diccionarios van dentro del programa; no se envía nada a ningún sitio.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use spellbook::Dictionary;

use super::i18n::Lang;
use super::outline::strip_comment;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpellChoice {
    /// El idioma que declare el documento.
    #[default]
    Auto,
    Es,
    En,
    Off,
}

static SPANISH: OnceLock<Option<Dictionary>> = OnceLock::new();
static ENGLISH: OnceLock<Option<Dictionary>> = OnceLock::new();

fn slot(lang: Lang) -> &'static OnceLock<Option<Dictionary>> {
    if lang == Lang::Es { &SPANISH } else { &ENGLISH }
}

/// Tarda un poco la primera vez: se llama desde otro hilo.
pub fn load(lang: Lang) {
    slot(lang).get_or_init(|| {
        let (aff, dic) = match lang {
            Lang::Es => (include_str!("../../assets/diccionarios/es.aff"), include_str!("../../assets/diccionarios/es.dic")),
            Lang::En => (include_str!("../../assets/diccionarios/en.aff"), include_str!("../../assets/diccionarios/en.dic")),
        };
        Dictionary::new(aff, dic).ok()
    });
}

/// Idioma del texto según lo que carga el documento principal.
pub fn document_lang(main: &str) -> Option<Lang> {
    let mut found = None;
    for line in main.lines().map(strip_comment).take_while(|l| !l.contains("\\begin{document}")) {
        let options = if let Some(at) = line.find("{babel}") {
            line[..at].rsplit_once('[').map(|(_, o)| o.trim_end_matches(']'))
        } else {
            ["\\setdefaultlanguage", "\\setmainlanguage", "\\selectlanguage"]
                .iter()
                .find_map(|c| line.split_once(c))
                .and_then(|(_, rest)| rest.split_once('{'))
                .and_then(|(_, name)| name.split_once('}'))
                .map(|(name, _)| name)
        };
        // Con varios idiomas, babel usa el último, o el marcado con `main=`.
        for option in options.unwrap_or("").split(',').map(str::trim) {
            let name = option.strip_prefix("main=").unwrap_or(option);
            let lang = match name {
                "spanish" | "es" => Lang::Es,
                "english" | "american" | "british" | "usenglish" | "ukenglish" | "en" => Lang::En,
                _ => continue,
            };
            found = Some(lang);
            if option.starts_with("main=") {
                return found;
            }
        }
    }
    found
}

#[derive(Default)]
pub struct Speller {
    pub lang: Option<Lang>,
    own: RefCell<HashSet<String>>,
    known: RefCell<HashMap<String, bool>>,
}

impl Speller {
    pub fn new(lang: Option<Lang>) -> Self {
        let own = own_file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        Self { lang, own: RefCell::new(own.lines().map(str::to_string).collect()), known: RefCell::default() }
    }

    fn dictionary(&self) -> Option<&'static Dictionary> {
        slot(self.lang?).get()?.as_ref()
    }

    pub fn wrong(&self, text: &str) -> Vec<Range<usize>> {
        let Some(dictionary) = self.dictionary() else { return Vec::new() };
        let (own, mut known) = (self.own.borrow(), self.known.borrow_mut());
        words(text)
            .into_iter()
            .filter(|range| {
                let word = &text[range.clone()];
                if let Some(right) = known.get(word) {
                    return !right;
                }
                let plain = word.replace('’', "'");
                let right = own.contains(word)
                    || own.contains(&word.to_lowercase())
                    || dictionary.check(&plain)
                    || plain.strip_suffix("'s").is_some_and(|w| dictionary.check(w));
                known.insert(word.to_string(), right);
                !right
            })
            .collect()
    }

    pub fn guesses(&self, word: &str) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(dictionary) = self.dictionary() {
            dictionary.suggest(word, &mut out);
        }
        // «estavan» es casi siempre «estaban», no «estovan»: primero, las que suenan igual.
        let heard = sound(word);
        out.sort_by_key(|guess| sound(guess) != heard);
        out.truncate(6);
        out
    }

    pub fn learn(&self, word: &str) {
        self.own.borrow_mut().insert(word.to_string());
        self.known.borrow_mut().clear();
        if let Some(file) = own_file() {
            let mut all: Vec<String> = self.own.borrow().iter().cloned().collect();
            all.sort();
            let _ = super::project::write_atomic(&file, (all.join("\n") + "\n").as_bytes());
        }
    }
}

/// Cómo suena, más o menos: sin tildes ni haches, y con las letras que más se confunden igualadas.
fn sound(word: &str) -> String {
    let mut text = word.to_lowercase();
    for (from, to) in [
        ("á", "a"), ("é", "e"), ("í", "i"), ("ó", "o"), ("ú", "u"), ("ü", "u"), ("ge", "je"), ("gi", "ji"), ("ce", "se"),
        ("ci", "si"), ("ll", "y"), ("qu", "k"), ("v", "b"), ("z", "s"), ("c", "k"), ("x", "s"), ("h", ""), (" ", "_"),
    ] {
        text = text.replace(from, to);
    }
    text
}

/// Una palabra por línea; se puede editar a mano.
fn own_file() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("Proofmark").join("diccionario.txt"))
}

/// Entornos cuyo contenido no es texto, o está en otro idioma que el del documento.
const SKIP_ENV: &[&str] = &[
    "equation", "align", "gather", "multline", "eqnarray", "displaymath", "math", "flalign", "alignat", "verbatim",
    "lstlisting", "minted", "comment", "tikzpicture", "filecontents", "Verbatim", "axis", "pspicture",
    "otherlanguage",
];
/// Entornos con argumentos que no son texto.
const ARG_ENV: &[&str] = &[
    "tabular", "tabularx", "tabulary", "longtable", "minipage", "multicols", "wrapfigure", "columns", "column",
    "thebibliography", "adjustbox", "spacing", "subfigure", "beamercolorbox",
];
/// Órdenes en las que ningún argumento es texto.
const SKIP_ALL: &[&str] = &[
    "label", "ref", "eqref", "pageref", "autoref", "cref", "Cref", "nameref", "vref", "bibliography", "bibliographystyle",
    "addbibresource", "input", "include", "subfile", "includegraphics", "includepdf", "usepackage", "RequirePackage",
    "documentclass", "url", "path", "vspace", "hspace", "setlength", "addtolength", "setcounter", "addtocounter",
    "newcommand", "renewcommand", "providecommand", "newenvironment", "renewenvironment", "newtheorem", "definecolor",
    "color", "pagestyle", "thispagestyle", "pagenumbering", "lstset", "lstinputlisting", "graphicspath", "hypersetup",
    "geometry", "fontsize", "selectlanguage", "usetheme", "usecolortheme", "usetikzlibrary", "rule", "bibitem", "cline",
    "cmidrule", "titleformat", "titlespacing", "newfontfamily", "setmainfont", "setsansfont", "setmonofont", "texttt",
    "DeclareUnicodeCharacter", "DeclareMathOperator", "ensuremath", "hyphenation", "setlist", "sisetup", "SI", "qty",
    "num", "unit", "ce", "lstinline", "mintinline", "tikz", "index", "gls", "Gls", "acrshort", "acrlong", "rowcolor",
    "cellcolor", "arraystretch", "stepcounter", "refstepcounter", "newcounter", "newlength", "email", "foreignlanguage",
    "addcontentsline", "usebeamerfont", "usebeamercolor",
];
/// Órdenes cuyo primer argumento no es texto y los demás sí.
const SKIP_FIRST: &[&str] = &["href", "textcolor", "colorbox", "multicolumn", "multirow", "parbox", "raisebox", "makebox", "resizebox", "scalebox", "hyperref"];

/// Las palabras que se leerán en el PDF, sin órdenes, fórmulas, direcciones ni siglas.
pub fn words(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    if text.contains("\\documentclass") {
        let Some(at) = text.find("\\begin{document}") else { return out };
        for command in ["\\title{", "\\subtitle{"] {
            if let Some(from) = text[..at].find(command).map(|i| i + command.len() - 1) {
                let end = skip_group(text, from);
                scan(text, from, end.min(at), &mut out);
            }
        }
        start = at;
    }
    scan(text, start, text.len(), &mut out);
    out.sort_by_key(|r| r.start);
    out
}

fn scan(text: &str, mut i: usize, end: usize, out: &mut Vec<Range<usize>>) {
    let bytes = text.as_bytes();
    while i < end {
        match bytes[i] {
            b'%' => i = line_end(text, i),
            b'$' => {
                let double = bytes.get(i + 1) == Some(&b'$');
                i = skip_math(text, i + 1 + double as usize, double);
            }
            b'\\' => i = command(text, i),
            c if c.is_ascii() && !c.is_ascii_alphanumeric() => i += 1,
            _ => i = word(text, i, out),
        }
    }
}

fn line_end(text: &str, i: usize) -> usize {
    text[i..].find('\n').map_or(text.len(), |n| i + n + 1)
}

/// Hasta el `$` de cierre. Una línea en blanco también acaba: la fórmula está sin cerrar.
fn skip_math(text: &str, mut i: usize, double: bool) -> usize {
    let bytes = text.as_bytes();
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'$' if !double => return i + 1,
            b'$' if bytes.get(i + 1) == Some(&b'$') => return i + 2,
            b'\n' if text[i + 1..].trim_start_matches([' ', '\t']).starts_with('\n') => return i,
            _ => i += 1,
        }
    }
    floor(text, i)
}

/// Un `\` al final del archivo o delante de una letra con tilde no puede dejar a medias un carácter.
fn floor(text: &str, i: usize) -> usize {
    let mut i = i.min(text.len());
    while !text.is_char_boundary(i) {
        i += 1;
    }
    i
}

/// Desde una `{` o `[`, la posición tras su pareja.
fn skip_group(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let (open, close) = if bytes[start] == b'[' { (b'[', b']') } else { (b'{', b'}') };
    let (mut depth, mut i) = (0usize, start);
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'%' => i = line_end(text, i) - 1,
            c if c == open => depth += 1,
            c if c == close => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    text.len()
}

/// Salta los argumentos seguidos: los `[…]` siempre y hasta `braces` de los `{…}`.
fn skip_arguments(text: &str, mut i: usize, mut braces: usize) -> usize {
    let bytes = text.as_bytes();
    loop {
        match bytes.get(i) {
            Some(b'[') => i = skip_group(text, i),
            Some(b'{') if braces > 0 => {
                braces -= 1;
                i = skip_group(text, i);
            }
            _ => return i,
        }
    }
}

fn is_accent(c: u8) -> bool {
    b"'`\"^~=.".contains(&c)
}

fn command(text: &str, at: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = at + 1;
    while bytes.get(i).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'@') {
        i += 1;
    }
    let name = &text[at + 1..i];
    if name.is_empty() {
        let closing = match bytes.get(i) {
            Some(b'(') => "\\)",
            Some(b'[') => "\\]",
            _ => return floor(text, i + 1),
        };
        return text[i..].find(closing).map_or(i + 1, |n| i + n + 2);
    }
    if bytes.get(i) == Some(&b'*') {
        i += 1;
    }
    if name == "verb" || name == "lstinline" {
        if let Some(mark) = text[i..].chars().next().filter(|c| !c.is_alphanumeric() && *c != '{') {
            let from = i + mark.len_utf8();
            let line = line_end(text, from);
            return text[from..line].find(mark).map_or(line, |n| from + n + mark.len_utf8());
        }
    }
    if (name == "begin" || name == "end") && bytes.get(i) == Some(&b'{') {
        let after = skip_group(text, i);
        let env = text[i + 1..after].trim_end_matches('}');
        let plain = env.trim_end_matches('*');
        if name == "begin" && SKIP_ENV.contains(&plain) {
            let close = format!("\\end{{{env}}}");
            return text[after..].find(&close).map_or(text.len(), |n| after + n + close.len());
        }
        return skip_arguments(text, after, if name == "begin" && ARG_ENV.contains(&plain) { 3 } else { 0 });
    }
    if name == "item" {
        return i;
    }
    if name == "def" || name == "let" {
        return line_end(text, i);
    }
    if SKIP_ALL.contains(&name) || name.to_ascii_lowercase().contains("cite") || name.ends_with("color") {
        return skip_arguments(text, i, usize::MAX);
    }
    skip_arguments(text, i, SKIP_FIRST.contains(&name) as usize)
}

fn word(text: &str, start: usize, out: &mut Vec<Range<usize>>) -> usize {
    let (mut end, mut clean) = (start, true);
    let mut chars = text[start..].char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let next = text[start + at + c.len_utf8()..].chars().next();
        if c.is_alphabetic() {
            end = start + at + c.len_utf8();
        } else if matches!(c, '\'' | '’') && end > start && next.is_some_and(char::is_alphabetic) {
            continue;
        } else if c.is_numeric() || matches!(c, '@' | '_' | '&') && next.is_some_and(char::is_alphanumeric) {
            clean = false;
            end = start + at + c.len_utf8();
        } else if matches!(c, '.' | ':' | '/') && next.is_some_and(|n| n.is_ascii_alphanumeric() || n == '/') {
            // «main.tex», «http://…», pero no «y/o».
            if c == '/' && clean {
                break;
            }
            clean = false;
            end = start + at + c.len_utf8();
        } else if c == '\\' && next.is_some_and(|n| n.is_ascii() && is_accent(n as u8)) {
            // «canci\'on» escrito a la antigua: no se puede consultar tal cual.
            clean = false;
            chars.next();
            end = start + at + 2;
        } else if !clean && matches!(c, '{' | '}') && next.is_some_and(char::is_alphabetic) && text[..end].ends_with(|p: char| is_accent(p as u8) || p.is_alphabetic()) && text[start..end].contains('\\') {
            end = start + at + 1;
        } else {
            break;
        }
    }
    let end = end.max(start + text[start..].chars().next().map_or(1, char::len_utf8));
    let body = &text[start..end];
    let capitals = body.chars().skip(1).any(char::is_uppercase);
    let letters = body.chars().filter(|c| c.is_alphabetic()).count();
    // «Dic 2024», «pág. 3»: las abreviaturas cortas no están en el diccionario.
    let after = &text[end..];
    let number = after.trim_start_matches(['.', ' ', '~']).starts_with(|c: char| c.is_ascii_digit());
    let short = letters <= 3 && after.starts_with('.') || letters <= 4 && number;
    // Una mayúscula en mitad de una frase es un nombre propio.
    let before = text[..start].trim_end_matches(' ').chars().next_back();
    let name = body.starts_with(char::is_uppercase) && before.is_some_and(|c| c.is_alphanumeric() || c == ',');
    if clean && !capitals && letters > 1 && !short && !name {
        out.push(start..end);
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<&str> {
        words(text).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn only_readable_text_counts() {
        let text = r"\documentclass{article}
\usepackage{graphicx} \title{Un título}
\begin{document}
Hola \textbf{negrita} y \cite{perez2020}, ver \ref{fig:uno}. % comentario raro
El $x$ de \(alfa\) y \[beta\] con $$gama$$ final.
\begin{equation} abc \end{equation}
\begin{tabular}{lcr} celda & otra \\ \end{tabular}
\includegraphics[width=2cm]{foto.png}\href{http://a.es}{enlace}
Vivo en Zaidín, Vergeles. PDF GitHub a1 main.tex yo@casa.es y/o canci\'on ma\~{n}ana físico-químico d'accord \verb|codigo| ya
\begin{frame}{Portada}\end{frame}\begin{otherlanguage}{english} English \end{otherlanguage}
\addcontentsline{toc}{chapter}{Anexo}
\end{document}";
        assert_eq!(
            found(text),
            [
                "Un", "título", "Hola", "negrita", "ver", "El", "de", "con", "final", "celda", "otra", "enlace", "Vivo", "en", "físico",
                "químico", "d'accord", "ya", "Portada"
            ]
        );
    }

    #[test]
    fn unfinished_text_never_panics() {
        let text = "ñ\\ñ \\begin{ \\verb \\verb|a $x \\( { [ \\'{ \\'á \\textbf{ñ \\ü % ñ\n\\cite[ \\\u{e1}";
        for (end, _) in text.char_indices() {
            for (start, _) in text[..end].char_indices() {
                words(&text[start..end]);
            }
        }
    }

    #[test]
    fn languages() {
        assert_eq!(document_lang("\\usepackage[english,spanish,es-tabla]{babel}"), Some(Lang::Es));
        assert_eq!(document_lang("\\usepackage[main=english,spanish]{babel}"), Some(Lang::En));
        assert_eq!(document_lang("\\setdefaultlanguage{spanish}"), Some(Lang::Es));
        assert_eq!(document_lang("% \\usepackage[spanish]{babel}"), None);
    }

    #[test]
    fn dictionaries_work() {
        load(Lang::Es);
        load(Lang::En);
        let es = Speller { lang: Some(Lang::Es), ..Default::default() };
        let text = "Las canciones estaban escritas rapidamente en un hordenador y las guardábamos";
        assert_eq!(es.wrong(text).into_iter().map(|r| &text[r]).collect::<Vec<_>>(), ["rapidamente", "hordenador"]);
        assert!(es.guesses("hordenador").contains(&"ordenador".to_string()), "{:?}", es.guesses("hordenador"));
        assert!(es.guesses("rapidamente").contains(&"rápidamente".to_string()));
        for (wrong, right) in [("estavan", "estaban"), ("rebisa", "revisa"), ("herrores", "errores"), ("recojer", "recoger")] {
            assert_eq!(es.guesses(wrong)[0], right, "{:?}", es.guesses(wrong));
        }
        let en = Speller { lang: Some(Lang::En), ..Default::default() };
        let text = "I don’t recieve the author's letters";
        assert_eq!(en.wrong(text).into_iter().map(|r| &text[r]).collect::<Vec<_>>(), ["recieve"]);
        assert!(en.guesses("recieve").contains(&"receive".to_string()));
    }

    /// Un documento recién creado no puede salir lleno de subrayados.
    #[test]
    fn templates_are_well_spelled() {
        let dir = tempfile::tempdir().unwrap();
        for lang in [Lang::Es, Lang::En] {
            load(lang);
            let speller = Speller { lang: Some(lang), ..Default::default() };
            for template in crate::core::templates::TEMPLATES {
                let folder = dir.path().join(format!("{}{lang:?}", template.id));
                template.create(&folder, lang).unwrap();
                for entry in super::super::project::scan(&folder) {
                    if entry.path.extension().is_some_and(|e| e == "tex") {
                        let text = std::fs::read_to_string(&entry.path).unwrap();
                        let wrong: Vec<_> = speller.wrong(&text).into_iter().map(|r| &text[r]).collect();
                        assert!(wrong.is_empty(), "{} {lang:?}: {wrong:?}", template.id);
                    }
                }
            }
        }
    }

    /// Se revisa entero en cada pulsación.
    #[test]
    fn long_documents_are_quick() {
        load(Lang::Es);
        let speller = Speller { lang: Some(Lang::Es), ..Default::default() };
        let text = "Una línea \\textbf{normal} con $x$ y palabras corrientes, como \\cite{a}.\n".repeat(15_000);
        speller.wrong(&text);
        let start = std::time::Instant::now();
        speller.wrong(&text);
        println!("{} KB en {:?}", text.len() / 1000, start.elapsed());
        assert!(start.elapsed().as_secs() < 3);
    }
}
