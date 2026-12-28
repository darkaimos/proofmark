//! Etiquetas y claves de citas: dónde aparecen, para cambiarles el nombre en todo el proyecto.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use super::i18n::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameKind {
    Label,
    Citation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    pub kind: NameKind,
    pub range: Range<usize>,
    /// Aquí se le pone el nombre; en los demás sitios se usa.
    pub definition: bool,
}

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
    };
}

re!(COMMAND, r"\\([A-Za-z]+)\*?");
// Los códigos y las diapositivas llevan la etiqueta entre sus opciones.
re!(OPTION, r"\\(?:begin\{(?:lstlisting|frame|listing)\}|lstinputlisting)\s*\[[^\]]*?\blabel\s*=\s*\{?([^,\]\}\s]+)");
re!(ENTRY, r"(?m)^\s*@(\w+)\s*[{(]\s*([^,\s}]+)\s*,");
re!(FIELD, r#"(?im)^\s*(?:crossref|xref|xdata|related|entryset)\s*=\s*[{"]([^}"]*)[}"]"#);

/// Todos los de un archivo, en orden. `bib`: es una bibliografía.
pub fn all(text: &str, bib: bool) -> Vec<Name> {
    let mut out = Vec::new();
    if bib {
        let kind = NameKind::Citation;
        for c in ENTRY.captures_iter(text) {
            if !["comment", "string", "preamble"].contains(&c[1].to_lowercase().as_str()) {
                out.push(Name { kind, range: c.get(2).unwrap().range(), definition: true });
            }
        }
        for c in FIELD.captures_iter(text) {
            split(text, c.get(1).unwrap().range(), kind, false, &mut out);
        }
        out.sort_by_key(|n| n.range.start);
        return out;
    }
    for c in COMMAND.captures_iter(text) {
        let name = &c[1];
        let mut at = c.get(0).unwrap().end();
        let lower = name.to_ascii_lowercase();
        let (kind, definition, groups) = match name {
            "label" => (NameKind::Label, true, 1),
            "bibitem" => (NameKind::Citation, true, 1),
            "bibentry" => (NameKind::Citation, false, 1),
            "hyperref" => {
                if let Some(range) = group(text, at, b'[', b']') {
                    split(text, range, NameKind::Label, false, &mut out);
                }
                continue;
            }
            "href" | "citestyle" | "setcitestyle" | "citetext" | "newcites" => continue,
            _ if lower.ends_with("refrange") => (NameKind::Label, false, 2),
            _ if lower.ends_with("ref") => (NameKind::Label, false, 1),
            _ if lower.contains("cite") => (NameKind::Citation, false, if lower.ends_with("cites") { usize::MAX } else { 1 }),
            _ => continue,
        };
        for _ in 0..groups {
            while let Some(range) = group(text, at, b'[', b']') {
                at = range.end + 1;
            }
            let Some(range) = group(text, at, b'{', b'}') else { break };
            at = range.end + 1;
            split(text, range, kind, definition, &mut out);
        }
    }
    for c in OPTION.captures_iter(text) {
        out.push(Name { kind: NameKind::Label, range: c.get(1).unwrap().range(), definition: true });
    }
    out.sort_by_key(|n| n.range.start);
    out
}

/// El que está bajo el cursor.
pub fn at(text: &str, offset: usize, bib: bool) -> Option<Name> {
    all(text, bib).into_iter().find(|n| n.range.start <= offset && offset <= n.range.end)
}

/// El texto con el nombre cambiado, y en cuántos sitios. `None` si no aparece.
pub fn rename(text: &str, bib: bool, kind: NameKind, old: &str, new: &str) -> Option<(String, usize)> {
    let mut out = String::with_capacity(text.len());
    let (mut from, mut count) = (0, 0);
    for name in all(text, bib).into_iter().filter(|n| n.kind == kind && &text[n.range.clone()] == old) {
        out.push_str(&text[from..name.range.start]);
        out.push_str(new);
        from = name.range.end;
        count += 1;
    }
    out.push_str(&text[from..]);
    (count > 0).then_some((out, count))
}

pub fn valid(name: &str) -> Result<&str, &'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Err(t("Escribe un nombre."));
    }
    if name.chars().any(|c| c.is_whitespace() || c.is_control() || r"\{}[]%#,~^$&".contains(c)) {
        return Err(t("El nombre no puede llevar espacios, comas ni \\ { } [ ] % # ~ ^ $ &"));
    }
    Ok(name)
}

/// Lo de dentro de un argumento, si lo hay a continuación. Las llaves de dentro van por parejas.
fn group(text: &str, at: usize, open: u8, close: u8) -> Option<Range<usize>> {
    let bytes = text.as_bytes();
    let start = at + text.get(at..)?.find(|c: char| !matches!(c, ' ' | '\t'))?;
    if bytes[start] != open {
        return None;
    }
    let mut depth = 0;
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b if b == close && depth == 0 => return Some(start + 1..i),
            b'\\' => i += 1,
            b'{' => depth += 1,
            b'}' => depth -= 1,
            // Una línea en blanco: está sin cerrar.
            b'\n' if bytes.get(i + 1) == Some(&b'\n') => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

/// Las claves de `{uno, dos}`.
fn split(text: &str, range: Range<usize>, kind: NameKind, definition: bool, out: &mut Vec<Name>) {
    let mut at = range.start;
    for part in text[range].split(',') {
        let start = at + (part.len() - part.trim_start().len());
        let len = part.trim().len();
        at += part.len() + 1;
        // «#1» es el argumento de una orden propia, y `\nocite{*}` las cita todas.
        if len > 0 && part.trim() != "*" && !part.contains(['#', '\\', '{']) {
            out.push(Name { kind, range: start..start + len, definition });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str, bib: bool) -> Vec<(&str, bool)> {
        all(text, bib).into_iter().map(|n| (&text[n.range], n.definition)).collect()
    }

    #[test]
    fn finds_labels_and_citations() {
        let text = r"\label{fig:uno} \ref{fig:uno} \cref{a, b} \hyperref[c d]{texto} \crefrange{e}{f} \href{http://x}{y}
\cite[véase][p.~3]{knuth, lamport} \parencites[1]{k}{l} \bibitem[K]{knuth} \nocite{*} \newcommand{\x}[1]{\ref{#1}}
\begin{lstlisting}[language=C, label={lst:a}] \begin{enumerate}[label=a)] \ref{sin cerrar";
        let found = names(text, false);
        let uses: Vec<_> = found.iter().filter(|n| !n.1).map(|n| n.0).collect();
        assert_eq!(uses, ["fig:uno", "a", "b", "c d", "e", "f", "knuth", "lamport", "k", "l"]);
        let made: Vec<_> = found.iter().filter(|n| n.1).map(|n| n.0).collect();
        assert_eq!(made, ["fig:uno", "knuth", "lst:a"]);
        let bib = "@book{knuth,\n  title={X},\n  crossref = {otro}\n}\n@comment{no,}\n@Article(ñu,";
        assert_eq!(names(bib, true), [("knuth", true), ("otro", false), ("ñu", true)]);
    }

    #[test]
    fn the_one_under_the_cursor() {
        let text = "ñ \\cite{uno,dos} fin";
        for (offset, want) in [(0, None), (9, Some("uno")), (12, Some("uno")), (13, Some("dos")), (18, None)] {
            assert_eq!(at(text, offset, false).map(|n| &text[n.range]), want, "{offset}");
        }
    }

    #[test]
    fn only_that_name_changes() {
        let text = "\\label{a}\r\n\\ref{a} \\ref{ab} \\cite{a} a \\eqref{b,a}";
        let (new, count) = rename(text, false, NameKind::Label, "a", "eq:ñ").unwrap();
        assert_eq!((new.as_str(), count), ("\\label{eq:ñ}\r\n\\ref{eq:ñ} \\ref{ab} \\cite{a} a \\eqref{b,eq:ñ}", 3));
        assert!(rename(text, false, NameKind::Citation, "b", "c").is_none());
        assert!(valid(" fig:uno ").is_ok() && valid("a b").is_err() && valid("a,b").is_err() && valid(" ").is_err());
    }
}
