//! Buscar y reemplazar en todos los archivos del proyecto.

use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;

use regex::{Regex, RegexBuilder};

/// Más no hay quien los mire, y una sola letra en una tesis da muchos más.
const MOST: usize = 20_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub text: String,
    /// Distinguir mayúsculas.
    pub case: bool,
    /// Solo palabras enteras.
    pub word: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub file: PathBuf,
    /// Empieza en 1.
    pub line: u32,
    /// Cuál es dentro de su archivo. A diferencia de la posición, no cambia con los saltos de línea de Windows.
    pub order: usize,
    /// El renglón, recortado si es largo, y dónde está ahí lo buscado.
    pub shown: String,
    pub range: Range<usize>,
}

pub struct Finder {
    regex: Regex,
    word: bool,
}

impl Finder {
    /// `None` si no hay nada que buscar.
    pub fn new(query: &Query) -> Option<Self> {
        if query.text.is_empty() {
            return None;
        }
        let regex = RegexBuilder::new(&regex::escape(&query.text)).case_insensitive(!query.case).build().ok()?;
        Some(Self { regex, word: query.word })
    }

    pub fn find<'a>(&'a self, text: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
        self.regex.find_iter(text).map(|m| m.range()).filter(move |r| !self.word || is_word(text, r))
    }

    /// Añade los de un archivo. `false` si ya hay demasiados.
    pub fn collect(&self, file: &std::path::Path, text: &str, out: &mut Vec<Hit>) -> bool {
        let (mut line, mut counted) = (1, 0);
        for (order, range) in self.find(text).enumerate() {
            if out.len() >= MOST {
                return false;
            }
            line += text[counted..range.start].matches('\n').count() as u32;
            counted = range.start;
            let (shown, range) = excerpt(text, range);
            out.push(Hit { file: file.to_path_buf(), line, order, shown, range });
        }
        true
    }

    /// Cambia los elegidos, o ninguno si el archivo ya no tiene los mismos que cuando se buscó.
    pub fn replace(&self, text: &str, orders: &[usize], total: usize, new: &str) -> Option<String> {
        let found: Vec<Range<usize>> = self.find(text).collect();
        if found.len() != total {
            return None;
        }
        let mut out = String::with_capacity(text.len());
        let mut from = 0;
        let chosen: HashSet<usize> = orders.iter().copied().collect();
        for (_, range) in found.into_iter().enumerate().filter(|(order, _)| chosen.contains(order)) {
            out.push_str(&text[from..range.start]);
            out.push_str(new);
            from = range.end;
        }
        out.push_str(&text[from..]);
        Some(out)
    }
}

/// Lo que hay que cambiar de `old` para que sea `new`: qué trozo y por qué.
pub fn changed_part<'a>(old: &str, new: &'a str) -> (Range<usize>, &'a str) {
    let same = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| -> usize {
        a.zip(b).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum()
    };
    let start = same(&mut old.chars(), &mut new.chars());
    let end = same(&mut old[start..].chars().rev(), &mut new[start..].chars().rev());
    (start..old.len() - end, &new[start..new.len() - end])
}

/// Por los lados en que lo buscado es letra, no sigue otra letra. «\ref» y «a_b» también valen.
fn is_word(text: &str, range: &Range<usize>) -> bool {
    let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let inside = &text[range.clone()];
    let before = letter(text[..range.start].chars().next_back()) && letter(inside.chars().next());
    let after = letter(text[range.end..].chars().next()) && letter(inside.chars().next_back());
    !before && !after
}

/// El renglón alrededor de lo encontrado, sin la sangría y con sitio para que se vea.
fn excerpt(text: &str, range: Range<usize>) -> (String, Range<usize>) {
    const BEFORE: usize = 40;
    const AFTER: usize = 160;
    let start = text[..range.start].rfind('\n').map_or(0, |n| n + 1);
    let end = text[range.end..].find('\n').map_or(text.len(), |n| range.end + n);
    let before = text[start..range.start].trim_start();
    let skipped = before.chars().count().saturating_sub(BEFORE);
    let mut shown = String::new();
    if skipped > 0 {
        shown.push('…');
    }
    shown.extend(before.chars().skip(skipped));
    let at = shown.len();
    shown.push_str(&text[range.clone()]);
    let mark = at..shown.len();
    shown.extend(text[range.end..end].trim_end().chars().take(AFTER));
    (shown, mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finder(text: &str, case: bool, word: bool) -> Finder {
        Finder::new(&Query { text: text.into(), case, word }).unwrap()
    }

    fn count(query: &str, case: bool, word: bool, text: &str) -> usize {
        finder(query, case, word).find(text).count()
    }

    #[test]
    fn capitals_and_whole_words() {
        let text = "Árbol, árbol y arboleda; ÁRBOLES";
        assert_eq!(count("árbol", false, false, text), 3);
        assert_eq!(count("árbol", true, false, text), 1);
        assert_eq!(count("árbol", false, true, text), 2);
        // Los signos no son órdenes de búsqueda.
        assert_eq!(count("\\ref{a.b}", false, true, "\\ref{a.b} \\ref{axb} x\\ref{a.b}"), 2);
        assert_eq!(count("$x$", true, true, "a $x$ b"), 1);
        assert!(Finder::new(&Query::default()).is_none());
    }

    #[test]
    fn results_say_where_they_are() {
        let text = format!("uno\n\n   dos uno\n{}uno{}\n", "ñ".repeat(60), "z".repeat(400));
        let mut hits = Vec::new();
        assert!(finder("uno", false, false).collect("a.tex".as_ref(), &text, &mut hits));
        assert_eq!(hits.iter().map(|h| (h.line, h.order)).collect::<Vec<_>>(), [(1, 0), (3, 1), (4, 2)]);
        assert_eq!(hits[1].shown, "dos uno");
        for hit in &hits {
            assert_eq!(&hit.shown[hit.range.clone()], "uno");
        }
        assert!(hits[2].shown.starts_with("…ñ") && hits[2].shown.chars().count() == 1 + 40 + 3 + 160);
    }

    #[test]
    fn only_the_chosen_ones_are_replaced() {
        let finder = finder("casa", false, false);
        // Con saltos de línea de Windows, que se conservan.
        let text = "Casa y casa\r\nla casa\r\n";
        assert_eq!(finder.replace(text, &[0, 2], 3, "$1 \\hogar").unwrap(), "$1 \\hogar y casa\r\nla $1 \\hogar\r\n");
        assert_eq!(finder.replace(text, &[0, 1, 2], 3, "").unwrap(), " y \r\nla \r\n");
        // Ha cambiado desde que se buscó.
        assert_eq!(finder.replace(text, &[0], 2, "x"), None);
    }

    #[test]
    fn only_what_changes_is_touched() {
        for (old, new, part) in [("la casa ñ", "la finca ñ", "finc"), ("aa", "aaa", "a"), ("ñá", "ñé", "é"), ("x", "x", ""), ("abc", "", "")] {
            let (range, found) = changed_part(old, new);
            assert_eq!(found, part);
            assert_eq!(format!("{}{found}{}", &old[..range.start], &old[range.end..]), new);
        }
    }

    #[test]
    fn there_is_a_limit() {
        let mut hits = Vec::new();
        assert!(!finder("a", false, false).collect("a.tex".as_ref(), &"a ".repeat(MOST + 5), &mut hits));
        assert_eq!(hits.len(), MOST);
    }
}
