//! Notas para uno mismo: comentarios `% TODO: …` que no salen en el PDF.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use super::outline::strip_comment;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// Empieza en 1.
    pub line: u32,
    pub text: String,
}

/// Con dos puntos: «% todo el código» es un comentario corriente.
static COMMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^%+\s*(?:TODO|FIXME|NOTA|NOTE|XXX)(?:\([^)]*\))?\s*:\s*(.*?)\s*$").unwrap());
/// La orden de los paquetes `todonotes` y parecidos, que sí sale en el PDF.
static COMMAND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\(?:todo|fixme)\s*(?:\[[^\]]*\])?\{").unwrap());
static LITERAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\(begin|end)\{(?:verbatim\*?|lstlisting|minted)\}").unwrap());

pub fn find(text: &str) -> Vec<Note> {
    places(text).into_iter().map(|(note, _)| note).collect()
}

/// Qué borrar del texto para dar la nota por hecha. Si ha cambiado de sitio, la de igual texto más cercana.
pub fn removal(text: &str, note: &Note) -> Option<Range<usize>> {
    places(text)
        .into_iter()
        .filter(|(n, _)| n.text == note.text)
        .min_by_key(|(n, _)| n.line.abs_diff(note.line))
        .map(|(_, range)| range)
}

fn places(text: &str) -> Vec<(Note, Range<usize>)> {
    let mut out = Vec::new();
    let mut literal = false;
    let mut start = 0;
    for (row, full) in text.split_inclusive('\n').enumerate() {
        let line = full.trim_end_matches(['\n', '\r']);
        let from = start;
        start += full.len();
        if let Some(c) = LITERAL.captures(line) {
            literal = &c[1] == "begin";
            continue;
        }
        if literal {
            continue;
        }
        let row = row as u32 + 1;
        let code = strip_comment(line);
        for m in COMMAND.find_iter(code) {
            if code[..m.start()].contains("command") {
                continue; // la está definiendo
            }
            let Some(len) = closing(&text[from + m.end()..]) else { continue };
            let inside = &text[from + m.end()..from + m.end() + len];
            let note = Note { line: row, text: inside.split_whitespace().collect::<Vec<_>>().join(" ") };
            let whole = from + m.start()..from + m.end() + len + 1;
            out.push((note, with_line(text, whole)));
        }
        if let Some(c) = COMMENT.captures(&line[code.len()..]) {
            let note = Note { line: row, text: c[1].to_string() };
            // «texto% TODO» se come el salto de línea: el % tiene que seguir ahí.
            let glued = code.ends_with(|c: char| !c.is_whitespace());
            let kept = if glued { code.len() + 1 } else { code.trim_end().len() };
            let range = if code.trim().is_empty() { from..start } else { from + kept..from + line.len() };
            out.push((note, range));
        }
    }
    out
}

/// Hasta la llave que cierra, contando las de dentro.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0;
    let mut escaped = false;
    for (i, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '{' => depth += 1,
            '}' if depth == 0 => return Some(i),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Si la orden está sola en su línea, se va la línea: vacía separaría el párrafo en dos.
fn with_line(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let end = text[range.end..].find('\n').map_or(text.len(), |i| range.end + i + 1);
    let alone = text[start..range.start].trim().is_empty() && text[range.end..end].trim().is_empty();
    if alone { start..end } else { range }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "Hola % TODO: revisar esto\n  % NOTA(ana): buscar cita \n% todo el código\nfin% FIXME: ya\n100\\% TODO: no\n\\begin{verbatim}\n% TODO: no\n\\end{verbatim}\nA \\todo[inline]{una {doble}\n cosa} b\n\\newcommand{\\x}{\\todo{no}}\n\\todo{sola}\nz";

    #[test]
    fn only_real_notes_are_found() {
        let found: Vec<_> = find(TEXT).into_iter().map(|n| (n.line, n.text)).collect();
        let want = [(1, "revisar esto"), (2, "buscar cita"), (4, "ya"), (9, "una {doble} cosa"), (12, "sola")];
        assert_eq!(found, want.map(|(l, t)| (l, t.to_string())));
        assert!(find("% TODO: ").len() == 1 && find("\\todo{sin cerrar").is_empty());
    }

    #[test]
    fn a_finished_note_leaves_no_trace() {
        let after = |text: &str, line, note: &str| {
            let mut text = text.to_string();
            text.replace_range(removal(&text, &Note { line, text: note.into() }).unwrap(), "");
            text
        };
        assert_eq!(after("uno % TODO: a\ndos", 1, "a"), "uno\ndos");
        assert_eq!(after("uno% TODO: a\ndos", 1, "a"), "uno%\ndos");
        assert_eq!(after("uno\r\n  % TODO: a\r\ndos", 2, "a"), "uno\r\ndos");
        assert_eq!(after("a \\todo{x} b", 1, "x"), "a  b");
        assert_eq!(after("a\n\\todo{x}\nb", 2, "x"), "a\nb");
        // Se ha movido; hay dos iguales y se quita la más cercana.
        assert_eq!(after("% TODO: a\n\n\n\n% TODO: a\nz", 4, "a"), "% TODO: a\n\n\n\nz");
        assert_eq!(removal("% TODO: a", &Note { line: 1, text: "b".into() }), None);
    }
}
