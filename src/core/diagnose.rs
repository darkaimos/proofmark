//! Segunda lectura de los problemas: quita lo que solo entiende el motor, busca en qué línea
//! está cada fallo cuando LaTeX no lo dice y avisa de despistes que LaTeX se traga en silencio.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::fixes::Fix;
use super::i18n::{t, tf};
use super::log::{Issue, Severity};
use super::outline::strip_comment;

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
    };
}

re!(INCLUDE, r"\\(?:include|input|subfile)\{([^{}]+)\}");
re!(MISSING, r"File [`']([^`']+)' not found");
re!(PAIR, r"\\begin\{(.+?)\} on input line (\d+) ended by \\end\{(.+?)\}");
re!(LABEL, r"Label [`']([^`']+)' multiply defined");
re!(OPTION, r"Unknown option [`']([^`']+)'");
re!(PERCENT, r"\d\s?%\s*\p{Ll}{2}");
re!(OPTIONAL, r"\\(include|bibliography|addbibresource)(?:\[[^\]]*\])?\{([^{}]+)\}");
re!(LITERAL, r"\\(begin|end)\{(verbatim\*?|lstlisting|minted|comment)\}");
re!(ARGUMENT, r"\\(?:[a-zA-Z]*ref|[a-zA-Z]*cite[a-zA-Z]*|label|input|include|subfile|includegraphics|url|href|bibliography|addbibresource|usepackage|begin|end|path)\*?(?:\[[^\]]*\])*\{[^{}]*\}|\\verb\*?(?:\|[^|]*\||\+[^+]*\+)");

/// El documento principal y los que incluye, en orden.
pub fn sources(main: &Path, text: &str) -> Vec<(PathBuf, String)> {
    let base = main.parent().unwrap_or(main);
    let mut found = vec![(main.to_path_buf(), text.to_string())];
    let mut next = 0;
    while next < found.len() && found.len() < 300 {
        let names: Vec<String> = found[next]
            .1
            .lines()
            .flat_map(|l| INCLUDE.captures_iter(strip_comment(l)).map(|c| c[1].trim().to_string()).collect::<Vec<_>>())
            .collect();
        for name in names {
            let path = base.join(if name.ends_with(".tex") { name } else { format!("{name}.tex") });
            if found.iter().all(|(p, _)| *p != path) {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    found.push((path, text));
                }
            }
        }
        next += 1;
    }
    found
}

pub fn refine(issues: &mut Vec<Issue>, main: &Path, files: &[(PathBuf, String)]) {
    let source = files.first().map_or("", |(_, text)| text.as_str());
    let body = source.split_once("\\begin{document}").map(|(_, b)| b);
    let closed = source.lines().any(|l| strip_comment(l).contains("\\end{document}"));

    // «Algo ha ido mal dentro de XeTeX» solo cuenta si no se sabe nada más.
    let engine = |i: &Issue| i.message.contains("something bad happened inside") || i.message.contains("engine had an unrecoverable error")
        || i.message.contains("==> Fatal error") || i.message == t("La compilación ha fallado");
    let known = |i: &Issue| i.severity == Severity::Error && !engine(i);
    let empty = body.and_then(|b| b.split_once("\\end{document}")).is_some_and(|(b, _)| {
        b.lines().all(|l| matches!(strip_comment(l).trim(), "" | "\\maketitle" | "\\thispagestyle{empty}" | "\\pagestyle{empty}"))
    });
    if !issues.iter().any(known) && issues.iter().any(|i| i.severity == Severity::Error) {
        if body.is_some() && !closed {
            issues.retain(|i| i.severity != Severity::Error);
            let mut issue = own(Severity::Error, main, source.lines().count().max(1), "Missing \\end{document}", t("Falta \\end{document} al final del documento.").into());
            issue.fix = Some(Fix::EndDocument);
            issues.insert(0, issue);
        } else if empty {
            issues.clear();
            let line = source.lines().position(|l| l.contains("\\begin{document}")).unwrap_or(0) + 2;
            issues.push(own(Severity::Error, main, line, "Empty document", t("El documento está vacío. Escribe algo después de \\begin{document} y saldrá el PDF.").into()));
        }
    }
    if issues.iter().any(known) {
        issues.retain(|i| !engine(i));
    }

    for issue in issues.iter_mut() {
        if let Some(rest) = issue.message.strip_prefix('!') {
            issue.message = rest.trim_start().to_string();
        }
        // Un número de línea de un paquete no sirve para nada aquí.
        if let (Some(file), Some(line)) = (&issue.file, issue.line) {
            let known = files.iter().find(|(p, _)| p == file);
            let beyond = known.is_some_and(|(_, text)| line as usize > text.lines().count() + 1);
            if beyond || (known.is_none() && !(file.is_file() && main.parent().is_some_and(|base| file.starts_with(base)))) {
                (issue.file, issue.line) = (None, None);
            }
        }
        locate(issue, files);
    }
    let mut seen: Vec<(Severity, String, Option<u32>)> = Vec::new();
    issues.retain(|i| {
        let key = (i.severity, i.message.trim_end_matches([' ', '.']).to_string(), i.line);
        !seen.contains(&key) && {
            seen.push(key);
            true
        }
    });

    // Una imagen que falta da un error y, además, un aviso con mejor explicación.
    let absent: Vec<(Option<u32>, Option<String>)> =
        issues.iter().filter(|i| i.severity == Severity::Warning && MISSING.is_match(&i.message)).map(|i| (i.line, i.hint.clone())).collect();
    for issue in issues.iter_mut().filter(|i| i.message.starts_with("Unable to load picture")) {
        if let Some((_, hint)) = absent.iter().find(|(line, _)| *line == issue.line) {
            issue.hint = hint.clone();
        }
    }
    let pictures: Vec<_> = issues.iter().filter(|i| i.severity == Severity::Error && (i.message.starts_with("Unable to load picture") || MISSING.is_match(&i.message))).map(|i| i.line).collect();
    issues.retain(|i| !(i.severity == Severity::Warning && MISSING.is_match(&i.message) && pictures.contains(&i.line)));

    // Consecuencias de un error que ya está en la lista.
    let dollars: Vec<_> = issues.iter().filter(|i| i.message.starts_with("Missing $")).map(|i| (i.file.clone(), i.line)).collect();
    issues.retain(|i| !(i.message.starts_with("Extra }, or forgotten $") && dollars.contains(&(i.file.clone(), i.line))));

    group_characters(issues, files);
    quiet_mistakes(issues, main, files);
    issues.sort_by_key(|i| i.severity);
}

fn own(severity: Severity, file: &Path, line: usize, message: &str, hint: String) -> Issue {
    Issue { severity, file: Some(file.to_path_buf()), line: Some(line as u32), message: message.into(), hint: Some(hint), fix: None }
}

fn find(files: &[(PathBuf, String)], test: impl Fn(&str) -> bool) -> Option<(PathBuf, u32)> {
    files.iter().find_map(|(path, text)| {
        text.lines().position(|l| test(strip_comment(l))).map(|row| (path.clone(), row as u32 + 1))
    })
}

fn locate(issue: &mut Issue, files: &[(PathBuf, String)]) {
    if let Some(c) = PAIR.captures(&issue.message) {
        let (name, opened, end) = (c[1].to_string(), c[2].to_string(), c[3].to_string());
        if end == "document" {
            issue.hint = Some(tf("Falta \\end{{}}: el entorno se abre en la línea {} y no se cierra.", &[&name, &opened]));
            // Se señala dónde se abre, que es donde hay que mirar.
            if let Some((path, line)) = opened.parse().ok().and_then(|line: u32| {
                let needle = format!("\\begin{{{name}}}");
                files.iter().find(|(_, t)| t.lines().nth(line as usize - 1).is_some_and(|l| l.contains(&needle))).map(|(p, _)| (p.clone(), line))
            }) {
                (issue.file, issue.line) = (Some(path), Some(line));
            }
        } else {
            issue.hint = Some(tf("«{}» se abre en la línea {} y aquí se cierra «{}». Tienen que llevar el mismo nombre.", &[&name, &opened, &end]));
        }
        return;
    }
    // El motor se entera de que falta un paquete una línea más tarde.
    let late = MISSING.captures(&issue.message).is_some_and(|c| c[1].ends_with(".sty") || c[1].ends_with(".cls"));
    if issue.line.is_some() && !late {
        return;
    }
    let place = if let Some(c) = MISSING.captures(&issue.message) {
        let full = c[1].to_string();
        let short = full.rsplit_once('.').map_or(full.as_str(), |(s, _)| s).to_string();
        find(files, |l| {
            l.match_indices(&short).any(|(at, _)| {
                l[..at].ends_with(['{', ',', ' ', '/']) && l[at + short.len()..].starts_with(['}', ',', '.', ' '])
            })
        })
    } else if let Some(c) = OPTION.captures(&issue.message) {
        let name = c[1].to_string();
        issue.hint = Some(tf("La opción «{}» no existe en ese paquete. Revisa cómo está escrita.", &[&name]));
        find(files, |l| l.contains('[') && l.contains(&name))
    } else if let Some(c) = LABEL.captures(&issue.message) {
        let label = format!("\\label{{{}}}", &c[1]);
        let places = files.iter().flat_map(|(p, t)| {
            t.lines().enumerate().filter(|(_, l)| strip_comment(l).contains(&label)).map(|(row, _)| (p.clone(), row as u32 + 1)).collect::<Vec<_>>()
        });
        places.last()
    } else if issue.message.contains("File ended while scanning") {
        let literal = ["verbatim", "lstlisting", "comment"].into_iter().find(|n| issue.message.contains(&format!("x{n}")) || (*n == "lstlisting" && issue.message.contains("lst@")));
        match literal {
            Some(name) => {
                issue.hint = Some(tf("Falta \\end{{}}.", &[&name]));
                let open = format!("\\begin{{{name}}}");
                find(files, |l| l.contains(&open))
            }
            None => files.iter().find_map(|(path, text)| unclosed_brace(text).map(|line| (path.clone(), line))),
        }
    } else {
        None
    };
    if let Some((path, line)) = place {
        (issue.file, issue.line) = (Some(path), Some(line));
    }
}

/// Línea de la primera `{` que se queda sin pareja en su párrafo.
fn unclosed_brace(text: &str) -> Option<u32> {
    let mut open: Vec<u32> = Vec::new();
    for (row, line) in text.lines().enumerate() {
        let mut escaped = false;
        for c in strip_comment(line).chars() {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '{' => open.push(row as u32 + 1),
                '}' => {
                    open.pop();
                }
                _ => {}
            }
        }
    }
    open.first().copied()
}

/// Un aviso por cada letra de una frase en ruso no ayuda: se juntan en uno.
fn group_characters(issues: &mut Vec<Issue>, files: &[(PathBuf, String)]) {
    let is = |i: &Issue| i.message.starts_with("could not represent character") || i.message.contains("Error: Unicode character");
    let mut found: Vec<String> = Vec::new();
    for issue in issues.iter().filter(|i| is(i)) {
        let shown = match issue.message.split_once("Unicode character ") {
            Some((_, rest)) => rest.split(' ').next(),
            None => issue.message.split('"').nth(1),
        };
        if let Some(c) = shown.filter(|c| !c.is_empty() && !found.iter().any(|f| f == c)) {
            found.push(c.to_string());
        }
    }
    let Some(first) = found.first().cloned() else { return };
    let Some(at) = issues.iter().position(is) else { return };
    let mut kept = issues[at].clone();
    issues.retain(|i| !is(i));
    if let Some((path, line)) = find(files, |l| found.iter().any(|c| l.contains(c.as_str()))) {
        (kept.file, kept.line) = (Some(path), Some(line));
    }
    if found.len() > 1 {
        let mut shown = found.iter().take(12).cloned().collect::<Vec<_>>().join(" ");
        if found.len() > 12 {
            shown.push_str(" …");
        }
        kept.message = format!("could not represent characters: {shown}");
        kept.hint = Some(tf("La fuente del documento no tiene estos caracteres y no salen en el PDF: {}", &[&shown]));
    } else {
        kept.hint = Some(tf("El carácter «{}» no existe en la fuente del documento y no sale en el PDF.", &[&first]));
    }
    issues.insert(at.min(issues.len()), kept);
}

/// Cosas que compilan sin queja y dejan el PDF mal.
fn quiet_mistakes(issues: &mut Vec<Issue>, main: &Path, files: &[(PathBuf, String)]) {
    let base = main.parent().unwrap_or(main);
    for (path, text) in files {
        let mut writing = path != main;
        let mut literal = false;
        for (row, raw) in text.lines().enumerate() {
            for c in LITERAL.captures_iter(raw) {
                literal = &c[1] == "begin";
            }
            if raw.contains("\\begin{document}") {
                writing = true;
            }
            if literal {
                continue;
            }
            let line = strip_comment(raw);
            // «El 50% de los casos»: todo lo que sigue al % se pierde.
            if writing && line.len() < raw.len() && PERCENT.find(raw).is_some_and(|m| raw[..m.end()].find('%') == Some(line.len())) {
                let mut issue = own(Severity::Warning, path, row + 1, "Text after % is ignored", t("Lo que va detrás de % es un comentario y no sale en el PDF. Si es un porcentaje, escribe \\%.").into());
                issue.fix = Some(Fix::Escape('%'));
                issues.push(issue);
            }
            for c in OPTIONAL.captures_iter(line) {
                let ext = if &c[1] == "include" { "tex" } else { "bib" };
                for name in c[2].split(',').map(str::trim).filter(|n| !n.is_empty() && !n.contains(['\\', '#'])) {
                    let file = if name.ends_with(&format!(".{ext}")) { name.to_string() } else { format!("{name}.{ext}") };
                    if !base.join(&file).exists() {
                        let hint = tf("No encuentro «{}». Comprueba el nombre y que esté dentro de la carpeta del proyecto.", &[&file]);
                        issues.push(own(Severity::Warning, path, row + 1, &format!("No file {file}"), hint));
                    }
                }
            }
        }
    }
}

/// Trozos de una línea que son texto normal: ni fórmulas ni nombres de archivos o etiquetas.
pub fn plain_positions(line: &str, wanted: char) -> Vec<usize> {
    let end = if wanted == '%' { line.len() } else { strip_comment(line).len() };
    let skip: Vec<std::ops::Range<usize>> = ARGUMENT.find_iter(line).map(|m| m.range()).collect();
    let (mut math, mut escaped, mut out) = (false, false, Vec::new());
    for (at, c) in line[..end].char_indices() {
        if escaped {
            match c {
                '(' | '[' => math = true,
                ')' | ']' => math = false,
                _ => {}
            }
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '$' {
            math = !math;
        } else if c == wanted && !math && !skip.iter().any(|r| r.contains(&at)) {
            out.push(at);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::log;

    fn run(text: &str, log: &str) -> Vec<Issue> {
        let main = Path::new("/p/main.tex");
        let mut issues = log::parse(log, Path::new("/p"));
        refine(&mut issues, main, &[(main.to_path_buf(), text.to_string())]);
        issues
    }

    const DOC: &str = "\\documentclass{article}\n\\usepackage{nada}\n\\begin{document}\nHola \\textbf{x\n\\end{document}\n";

    #[test]
    fn engine_noise_goes_away_and_lines_are_found() {
        let found = run(DOC, "error: something bad happened inside XeTeX; its output follows:\nerror: File `nada.sty' not found.\nerror: the XeTeX engine had an unrecoverable error\n");
        assert_eq!((found.len(), found[0].line), (1, Some(2)), "{found:#?}");
        let found = run(DOC, "error: !File ended while scanning use of \\textbf\nerror: File ended while scanning use of \\textbf .\n");
        assert_eq!((found.len(), found[0].line), (1, Some(4)), "{found:#?}");
    }

    #[test]
    fn characters_are_grouped() {
        let found = run(DOC, "./main.tex:4: LaTeX Error: Unicode character \u{43f} (U+043F)\n./main.tex:4: LaTeX Error: Unicode character \u{440} (U+0440)\n");
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(found[0].hint.as_ref().unwrap().contains("\u{43f} \u{440}"));
    }

    #[test]
    fn silent_mistakes_are_reported() {
        let text = "\\documentclass{a}\n% 50% no\n\\begin{document}\nEl 50% de los casos y 3\\% de otros\n\\hspace{3pt}% nota\n\\begin{verbatim}\n5% de x\n\\end{verbatim}\n\\bibliography{refs}\n\\end{document}\n";
        let found = run(text, "");
        assert_eq!(found.iter().map(|i| (i.line.unwrap(), i.message.as_str())).collect::<Vec<_>>(), [(4, "Text after % is ignored"), (9, "No file refs.bib")]);
    }

    #[test]
    fn an_unfinished_document_says_so() {
        let failed = "error: something bad happened inside XeTeX; its output follows:\n";
        assert_eq!(run("\\documentclass{a}\n\\begin{document}\nHola\n", failed)[0].fix, Some(Fix::EndDocument));
        assert_eq!(run("\\documentclass{a}\n\\begin{document}\n\n\\end{document}\n", failed)[0].message, "Empty document");
    }

    #[test]
    fn only_plain_text_is_escaped() {
        let line = "a_b $x_1$ \\ref{fig_1} \\_ \\(y_2\\) c_d % _";
        assert_eq!(plain_positions(line, '_'), [1, line.find("c_d").unwrap() + 1]);
    }
}
