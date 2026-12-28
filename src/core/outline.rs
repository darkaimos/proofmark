//! Índice del documento: capítulos, secciones y subsecciones.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    pub title: String,
    /// Empieza en 0.
    pub line: u32,
}

static HEADING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\\(part|chapter|section|subsection|subsubsection|frametitle)\*?\s*(?:\[[^\]]*\])?\s*\{").unwrap()
});
static FRAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\begin\{frame\}(?:\[[^\]]*\])?\{").unwrap());
static COMMAND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\[A-Za-z]+\*?\s*").unwrap());

/// Quita el comentario de una línea, respetando `\%`.
pub fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'%' => return &line[..i],
            _ => i += 1,
        }
    }
    line
}

pub(super) static INCLUDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\(?:include|input|subfile)\{([^{}]+)\}").unwrap());

/// Títulos de un documento con los de sus capítulos en el lugar que les toca, y el total de palabras.
/// `read` da el texto de un archivo; lo que no se puede leer se salta.
pub fn project(main: &Path, read: &dyn Fn(&Path) -> Option<String>) -> (Vec<(PathBuf, Heading)>, usize) {
    let (mut found, mut words, mut own) = (Vec::new(), 0, Own::default());
    collect(main, main.parent().unwrap_or(main), read, 0, &mut own, &mut found, &mut words);
    let min = found.iter().map(|(_, h)| h.level).min().unwrap_or(0);
    for (_, heading) in &mut found {
        heading.level -= min;
    }
    (found, words)
}

fn collect(
    file: &Path,
    root: &Path,
    read: &dyn Fn(&Path) -> Option<String>,
    depth: usize,
    commands: &mut Own,
    found: &mut Vec<(PathBuf, Heading)>,
    words: &mut usize,
) {
    let Some(text) = read(file) else { return };
    *words += word_count(&text);
    let mut own = raw_headings(&text, commands).into_iter().peekable();
    for (row, line) in text.lines().enumerate() {
        while let Some(heading) = own.next_if(|h| h.line as usize <= row) {
            found.push((file.to_path_buf(), heading));
        }
        // El límite corta también los archivos que se incluyen a sí mismos.
        if depth < 4 && found.len() < 2000 {
            for c in INCLUDE.captures_iter(strip_comment(line)) {
                let name = c[1].trim();
                let name = if name.ends_with(".tex") { name.to_string() } else { format!("{name}.tex") };
                collect(&root.join(name), root, read, depth + 1, commands, found, words);
            }
        }
    }
}

/// Lo que se va sabiendo del documento al leer sus archivos en orden.
#[derive(Default)]
struct Own {
    /// Órdenes propias que hacen de título, como `\\newcommand{\\apartado}[1]{\\section{#1}}`.
    commands: std::collections::HashMap<String, u8>,
    /// Preguntas de un examen (clase `exam`) contadas hasta ahora.
    questions: usize,
    /// Un póster no tiene secciones: sus partes son los bloques.
    poster: bool,
}

static QUESTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\question(?:\[[^\]]*\])?(?:\s+|$)|\\titledquestion\{").unwrap());
static BLOCK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\begin\{(?:alert|example)?block\}(?:<[^>]*>)?\s*\{").unwrap());

static DEFINITION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\\(?:(?:re|provide)?newcommand|(?:New|Renew|Provide)DocumentCommand|def|titleformat|titlespacing)\*?\s*\{?\s*\\([A-Za-z]+)").unwrap()
});
static ANY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\([A-Za-z]+)\*?\s*(?:\[[^\]]*\])?\s*\{").unwrap());

fn level_of(name: &str) -> Option<u8> {
    Some(match name {
        "part" => 0,
        "chapter" => 1,
        "section" => 2,
        "subsection" | "frametitle" => 3,
        "subsubsection" => 4,
        _ => return None,
    })
}

fn raw_headings(text: &str, own: &mut Own) -> Vec<Heading> {
    let mut found = Vec::new();
    own.poster |= text.lines().any(|l| strip_comment(l).contains("{beamerposter}"));
    for (row, line) in text.lines().enumerate() {
        let line = strip_comment(line);
        // Definir una orden no es usarla.
        if let Some(c) = DEFINITION.captures(line) {
            let rest = &line[c.get(0).unwrap().end()..];
            let level = HEADING.captures(rest).filter(|h| rest[h.get(0).unwrap().end()..].contains("#1"));
            if let Some(level) = level.and_then(|h| level_of(&h[1])) {
                own.commands.insert(c[1].to_string(), level);
            }
            continue;
        }
        let mut add = |level: u8, open: usize| {
            if let Some(title) = braced(&line[open..]) {
                let title = plain(title);
                if !title.is_empty() {
                    found.push(Heading { level, title, line: row as u32 });
                }
            }
        };
        for c in ANY.captures_iter(line) {
            if let Some(level) = level_of(&c[1]).or_else(|| own.commands.get(&c[1]).copied()) {
                add(level, c.get(0).unwrap().end() - 1);
            }
        }
        for m in FRAME.find_iter(line) {
            add(3, m.end() - 1);
        }
        if own.poster {
            for m in BLOCK.find_iter(line) {
                add(4, m.end() - 1);
            }
        }
        for m in QUESTION.find_iter(line) {
            own.questions += 1;
            let rest = &line[m.end()..];
            // El enunciado suele ir en la línea siguiente.
            let words = if m.as_str().ends_with('{') {
                braced(&line[m.end() - 1..]).unwrap_or(rest)
            } else if rest.trim().is_empty() {
                strip_comment(text.lines().nth(row + 1).unwrap_or_default())
            } else {
                rest
            };
            let title = plain(words);
            let title = format!("{}. {}", own.questions, if title.is_empty() { "…" } else { &title });
            found.push(Heading { level: 3, title, line: row as u32 });
        }
    }
    found
}

/// El texto sin órdenes ni llaves.
fn plain(text: &str) -> String {
    COMMAND.replace_all(text, "").replace(['{', '}', '$'], "").trim().to_string()
}

/// Contenido de `{…}` teniendo en cuenta llaves anidadas.
fn braced(text: &str) -> Option<&str> {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[1..i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Palabras aproximadas: ignora comentarios, preámbulo y órdenes.
pub fn word_count(text: &str) -> usize {
    static SKIP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\\(?:begin|end|label|ref|cite|includegraphics|input|include|usepackage|bibliography|bibliographystyle|url|vspace|hspace)\*?(?:\[[^\]]*\])?(?:\{[^}]*\})?|\\[A-Za-z@]+\*?(?:\[[^\]]*\])?|\$[^$]*\$").unwrap()
    });
    let body = text.split_once("\\begin{document}").map_or(text, |(_, body)| body);
    body.lines()
        .map(|line| {
            SKIP.replace_all(strip_comment(line), " ")
                .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '\'' || c == '’'))
                .filter(|w| w.chars().any(char::is_alphabetic))
                .count()
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_headings_with_nested_braces() {
        let text = "\\section{Uno \\textbf{dos}}\n% \\section{no}\n\\subsection*[c]{Tres}\n100\\% \\section{Cuatro}";
        let h = raw_headings(text, &mut Own::default());
        assert_eq!(h.len(), 3);
        assert_eq!((h[0].level, h[0].title.as_str(), h[0].line), (2, "Uno dos", 0));
        assert_eq!((h[1].level, h[1].title.as_str(), h[1].line), (3, "Tres", 2));
        assert_eq!(h[2].title, "Cuatro");
    }

    #[test]
    fn own_commands_can_be_headings() {
        let text = "\\newcommand{\\apartado}[1]{\\section{#1}}\n\\renewcommand{\\section}[1]{\\textbf{#1}}\n\\apartado{Uno}\n\\section{Dos}\n\\textbf{\\apartado{Tres}}";
        let titles: Vec<_> = raw_headings(text, &mut Own::default()).into_iter().map(|h| (h.level, h.title, h.line)).collect();
        assert_eq!(titles, [(2, "Uno".to_string(), 2), (2, "Dos".to_string(), 3), (2, "Tres".to_string(), 4)]);
    }

    #[test]
    fn questions_and_poster_blocks_are_listed() {
        let titles = |text: &str| raw_headings(text, &mut Own::default()).into_iter().map(|h| (h.title, h.line)).collect::<Vec<_>>();
        let exam = "\\begin{questions}\n\\question[2]\nResuelve $x=1$.\n\\question ¿Por qué?\n% \\question no\n\\titledquestion{Tema}[1]\n\\questionlabel\n\\question";
        assert_eq!(titles(exam), [("1. Resuelve x=1.".into(), 1), ("2. ¿Por qué?".into(), 3), ("3. Tema".into(), 5), ("4. …".into(), 7)]);
        let block = "\\begin{block}{Método}";
        assert_eq!(titles(block), []);
        assert_eq!(titles(&format!("\\usepackage[size=a0]{{beamerposter}}\n{block}")), [("Método".into(), 1)]);
    }

    #[test]
    fn follows_the_chapters() {
        let read = |p: &Path| {
            // En Windows, las rutas unidas llevan «\\».
            Some(match p.to_str()?.replace('\\', "/").as_str() {
                "/d/main.tex" => "\\chapter{Cero}\n\\include{cap/uno}\n% \\input{no}\n\\chapter{Dos}\n\\input{main}",
                "/d/cap/uno.tex" => "\\chapter{Uno}\n\\section{Dentro}",
                _ => return None,
            }
            .to_string())
        };
        let (all, _) = project(Path::new("/d/main.tex"), &read);
        let first: Vec<_> = all.iter().take(4).map(|(_, h)| (h.level, h.title.as_str())).collect();
        assert_eq!(first, [(0, "Cero"), (0, "Uno"), (1, "Dentro"), (0, "Dos")]);
        assert_eq!(all[2].0, Path::new("/d/cap/uno.tex"));
    }

    #[test]
    fn counts_words_only_in_the_body() {
        let text = "\\usepackage{x}\nno cuenta\n\\begin{document}\n\\section{Hola mundo}\nTres \\textbf{palabras más} $x+y$ % nada\n\\end{document}";
        assert_eq!(word_count(text), 5);
    }
}
