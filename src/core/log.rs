//! Convierte la salida de LaTeX en avisos que se entienden.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::i18n::{t, tf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    /// Cajas desbordadas y similares: cuestiones de maquetación, no fallos.
    Layout,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub severity: Severity,
    pub file: Option<PathBuf>,
    /// Empieza en 1, como en los editores.
    pub line: Option<u32>,
    /// Mensaje original de LaTeX.
    pub message: String,
    /// Qué significa y qué hacer, cuando lo sabemos.
    pub hint: Option<String>,
    /// Se puede resolver con un botón.
    pub fix: Option<super::fixes::Fix>,
}

/// Aviso propio: el documento usa una codificación que Tectonic no interpreta bien.
pub const ENCODING: &str = "T1 font encoding with Tectonic";

pub fn encoding_issue(file: &Path, line: u32) -> Issue {
    Issue {
        severity: Severity::Warning,
        file: Some(file.to_path_buf()),
        line: Some(line),
        message: ENCODING.into(),
        hint: explain(ENCODING, None),
        fix: None,
    }
}

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
    };
}

re!(FILE_LINE, r"^((?:[A-Za-z]:)?[^:]+\.[A-Za-z]{2,4}):(\d+): (.+)$");
re!(TECTONIC, r"^(error|warning): (?:((?:[A-Za-z]:)?[^:]+\.[A-Za-z]{2,4}):(\d+): )?(.+)$");
re!(LINE_MARK, r"^l\.(\d+) ?(.*)$");
re!(ON_LINE, r"on input line (\d+)");
re!(AT_LINES, r"at lines? (\d+)");
re!(QUOTED, r"[`']([^`']+)[`']");
re!(LATEX_WARNING, r"^(?:LaTeX|Package [\w.@-]+|Class [\w.@-]+)(?: Font)? Warning: (.+)$");

/// Analiza el registro completo. `root` es la carpeta desde la que se compiló.
pub fn parse(log: &str, root: &Path) -> Vec<Issue> {
    let lines: Vec<&str> = log.lines().collect();
    let mut issues: Vec<Issue> = Vec::new();
    let mut open_files: Vec<Option<PathBuf>> = Vec::new();

    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end();

        if let Some(c) = TECTONIC.captures(line) {
            let message = c[4].trim().to_string();
            if !is_noise(&message) {
                let severity = if message.starts_with("Overfull") || message.starts_with("Underfull") {
                    Severity::Layout
                } else if &c[1] == "error" {
                    Severity::Error
                } else {
                    Severity::Warning
                };
                let line_no = c
                    .get(3)
                    .and_then(|m| m.as_str().parse().ok())
                    .or_else(|| capture_line(&message));
                let command = (severity == Severity::Error).then(|| offending_command(&lines, i)).flatten();
                push(
                    &mut issues,
                    severity,
                    c.get(2).map(|m| resolve(root, m.as_str())),
                    line_no,
                    message,
                    command,
                );
            }
        } else if let Some(c) = FILE_LINE.captures(line) {
            let message = c[3].trim().to_string();
            // «==> Fatal error occurred» repite un error que ya se ha contado.
            if !message.trim_start().starts_with("==>") && !is_noise(&message) {
                push(
                    &mut issues,
                    Severity::Error,
                    Some(resolve(root, &c[1])),
                    c[2].parse().ok(),
                    message,
                    offending_command(&lines, i),
                );
            }
        } else if let Some(message) = line.strip_prefix("! ") {
            if !message.trim_start().starts_with("==>") && !is_noise(message) {
                let line_no = lines[i + 1..]
                    .iter()
                    .take(12)
                    .find_map(|l| LINE_MARK.captures(l))
                    .and_then(|c| c[1].parse().ok());
                push(
                    &mut issues,
                    Severity::Error,
                    current(&open_files),
                    line_no,
                    message.to_string(),
                    offending_command(&lines, i),
                );
            }
        } else if let Some(c) = LATEX_WARNING.captures(line) {
            let mut message = c[1].to_string();
            // Los avisos de paquetes continúan en líneas «(paquete)   …».
            let mut j = i + 1;
            while j < lines.len() && lines[j].starts_with('(') && lines[j].contains(")  ") {
                if let Some((_, rest)) = lines[j].split_once(')') {
                    message.push(' ');
                    message.push_str(rest.trim());
                }
                j += 1;
            }
            i = j - 1;
            if !is_noise(&message) {
                let line_no = capture_line(&message);
                push(&mut issues, Severity::Warning, current(&open_files), line_no, message, None);
            }
        } else if line.starts_with("Overfull \\") || line.starts_with("Underfull \\") {
            let line_no = capture_line(line);
            push(&mut issues, Severity::Layout, current(&open_files), line_no, line.to_string(), None);
            // La línea siguiente es el texto de la caja: sus paréntesis no son archivos.
            i += 1;
        } else {
            track_files(line, root, &mut open_files);
        }
        i += 1;
    }

    issues.sort_by_key(|issue| issue.severity);
    issues
}

fn push(
    issues: &mut Vec<Issue>,
    severity: Severity,
    file: Option<PathBuf>,
    line: Option<u32>,
    message: String,
    command: Option<String>,
) {
    let hint = explain(&message, command.as_deref());
    // Tectonic a veces repite el error sin decir qué orden falla.
    let repeated = command.is_none() && issues.iter().any(|old| {
        old.severity == severity && old.file == file && old.line == line && line.is_some() && old.message.starts_with(&format!("{message}: "))
    });
    if repeated {
        return;
    }
    let message = match command {
        Some(command) if message.starts_with("Undefined control sequence") => {
            format!("Undefined control sequence: {command}")
        }
        _ => message,
    };
    let issue = Issue { severity, file, line, message, hint, fix: None };
    // Un solo despiste suele repetirse en las líneas siguientes: basta con el primero.
    let echo = issues.iter().any(|old| {
        severity == Severity::Error
            && old.severity == severity
            && old.file == issue.file
            && old.message == issue.message
            && matches!((old.line, issue.line), (Some(a), Some(b)) if (1..=2).contains(&b.saturating_sub(a)))
    });
    if echo {
        return;
    }
    if !issues.contains(&issue) {
        issues.push(issue);
    }
}

fn capture_line(message: &str) -> Option<u32> {
    ON_LINE
        .captures(message)
        .or_else(|| AT_LINES.captures(message))
        .and_then(|c| c[1].parse().ok())
}

/// El contexto «l.12 texto \comando» termina justo en la orden que falló.
fn offending_command(lines: &[&str], from: usize) -> Option<String> {
    let mark = lines[from + 1..].iter().take(12).find_map(|l| LINE_MARK.captures(l))?;
    let text = mark.get(2)?.as_str().trim_end();
    let start = text.rfind('\\')?;
    let command: String = text[start..]
        .chars()
        .enumerate()
        .take_while(|(i, c)| *i == 0 || c.is_ascii_alphabetic() || *c == '@')
        .map(|(_, c)| c)
        .collect();
    (command.len() > 1).then_some(command)
}

fn resolve(root: &Path, name: &str) -> PathBuf {
    let path = Path::new(name.trim());
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path.strip_prefix("./").unwrap_or(path))
    }
}

/// Solo se sigue la pista a archivos del proyecto; los del sistema dan `None`.
fn current(open: &[Option<PathBuf>]) -> Option<PathBuf> {
    open.iter().rev().find_map(|f| f.clone())
}

/// LaTeX abre un paréntesis por cada archivo que lee y lo cierra al terminar.
fn track_files(line: &str, root: &Path, open: &mut Vec<Option<PathBuf>>) {
    let mut rest = line;
    while let Some(at) = rest.find(['(', ')']) {
        let opening = rest.as_bytes()[at] == b'(';
        rest = &rest[at + 1..];
        if !opening {
            open.pop();
            continue;
        }
        let end = rest.find(['(', ')']).unwrap_or(rest.len());
        let candidate = rest[..end].trim_matches(['"', ' ']);
        // Un nombre puede llevar espacios; si no existe tal cual, se corta en el primero.
        let file = [candidate, candidate.split(' ').next().unwrap_or("")]
            .into_iter()
            .filter(|name| name.ends_with(".tex") || name.ends_with(".ltx"))
            .map(|name| resolve(root, name))
            .find(|path| path.starts_with(root) && path.is_file());
        open.push(file);
    }
}

/// Mensajes que no aportan nada a quien escribe el documento.
fn is_noise(message: &str) -> bool {
    const NOISE: &[&str] = &[
        "Label(s) may have changed",
        "Rerun to get",
        "There were undefined references",
        "There were undefined citations",
        "There were multiply-defined labels",
        "Some font shapes were not available",
        "inputenc package ignored",
        "Emergency stop",
        "halted on potentially-recoverable error",
        "accessing absolute path",
        "warnings were issued by the TeX engine",
        "errors were issued by",
        "the TeX engine had an unrecoverable error",
        // Tectonic avisa de enlaces internos repetidos, inofensivos en portadas.
        "Object @",
        "open of input /dev/null",
        // Continuación de «could not represent character», que ya se explica entero.
        "you may need to load the `fontspec`",
        "choose a different font that covers",
    ];
    NOISE.iter().any(|n| message.contains(n))
}

/// Traduce los fallos más habituales a una explicación con solución.
fn explain(message: &str, command: Option<&str>) -> Option<String> {
    let quoted = || QUOTED.captures(message).map(|c| c[1].to_string());
    let has = |text: &str| message.contains(text);

    let hint = if has("Undefined control sequence") {
        match command {
            Some(c) => tf(
                "LaTeX no conoce {}. Revisa si está bien escrito o si falta cargar un paquete con \\usepackage.",
                &[&c],
            ),
            None => t("Hay una orden que LaTeX no conoce: revisa si está bien escrita o si falta un paquete.").into(),
        }
    } else if has("allowed only in math mode") {
        let name = message.split_whitespace().find(|w| w.starts_with('\\')).unwrap_or("\\…");
        tf("{} solo funciona dentro de una fórmula. Ponlo entre $…$.", &[&name])
    } else if has("Missing $ inserted") {
        t("Hay un símbolo matemático fuera de una fórmula. Ponlo entre $…$.").into()
    } else if has("File") && has("not found") {
        match quoted() {
            Some(f) if f.ends_with(".sty") => tf("Falta el paquete {}. Comprueba el nombre en \\usepackage.", &[&f]),
            Some(f) if f.ends_with(".cls") => tf("No existe la clase {}. Comprueba el nombre en \\documentclass.", &[&f]),
            Some(f) => tf("No encuentro «{}». Comprueba el nombre y que esté dentro de la carpeta del proyecto.", &[&f]),
            None => t("No encuentro un archivo que usa el documento. Comprueba el nombre y la carpeta.").into(),
        }
    } else if has("could not represent character") {
        let shown = message.split('"').nth(1).unwrap_or("?");
        tf("El carácter «{}» no existe en la fuente del documento y no sale en el PDF.", &[&shown])
    } else if has("Font shape") && has("undefined") {
        t("Una fuente del documento no está disponible con este motor y se ha usado otra parecida.").into()
    } else if message == ENCODING {
        t("Con este motor, la línea \\usepackage[T1]{fontenc} hace que salgan mal signos como ¿ ¡ « » “ ” €. Pulsa «Arreglar» para corregirla.").into()
    } else if has("biber") {
        t("La bibliografía usa Biber, que no viene con Tectonic. Instálalo, o carga biblatex con la opción backend=bibtex.").into()
    } else if has("Unable to load picture") || has("Cannot determine size of graphic") {
        t("No puedo cargar una imagen. Comprueba el nombre y que sea PNG, JPG o PDF.").into()
    } else if has("Environment") && has("undefined") {
        match message.split_whitespace().nth(3) {
            Some(env) => tf("El entorno «{}» no existe. Revisa el nombre o carga el paquete que lo define.", &[&env]),
            None => t("Has usado un entorno que no existe. Revisa el nombre.").into(),
        }
    } else if has("\\begin{") && has("ended by") {
        t("Un \\begin se ha cerrado con un \\end distinto. Cada \\begin{x} necesita su \\end{x}, en orden.").into()
    } else if has("Runaway argument") || has("Paragraph ended before") || has("File ended while scanning") {
        t("Falta cerrar una llave }. Búscala en esta línea o un poco más arriba.").into()
    } else if has("Missing } inserted") || has("Extra }, or forgotten $") || has("Too many }'s") {
        t("Las llaves { } o los $ no están emparejados en esta zona.").into()
    } else if has("Missing \\begin{document}") {
        t("Hay texto antes de \\begin{document}. Muévelo dentro del documento.").into()
    } else if has("Extra alignment tab") {
        t("Una fila de la tabla tiene más columnas (&) de las definidas. Si querías escribir &, usa \\&.").into()
    } else if has("Misplaced alignment tab") {
        t("El carácter & solo se usa en tablas. Para escribirlo tal cual usa \\&.").into()
    } else if has("something's wrong--perhaps a missing \\item") {
        t("Falta un \\item dentro de la lista.").into()
    } else if has("There's no line here to end") {
        t("Sobra un salto de línea \\\\. Para separar párrafos deja una línea en blanco.").into()
    } else if has("macro parameter character #") {
        t("El carácter # tiene un significado especial. Para escribirlo tal cual usa \\#.").into()
    } else if has("Lonely \\item") {
        t("Este \\item está fuera de una lista. Ponlo entre \\begin{itemize} y \\end{itemize}.").into()
    } else if has("Missing \\right") {
        t("Un \\left( no tiene su \\right). Tienen que ir los dos en la misma fórmula.").into()
    } else if has("Extra \\right") {
        t("Hay un \\right) sin su \\left( delante.").into()
    } else if has("No \\author given") || has("No \\title given") {
        t("La portada está incompleta. Añade \\title{…} y \\author{…} antes de \\begin{document}.").into()
    } else if has("Can be used only in preamble") {
        t("Esta línea tiene que ir antes de \\begin{document}.").into()
    } else if has("Illegal unit of measure") || has("Missing number") {
        t("Falta una medida o no tiene unidad. Por ejemplo: 2cm, 12pt o 0.5\\textwidth.").into()
    } else if has("Empty `thebibliography'") {
        t("La bibliografía sale vacía: no se ha citado nada con \\cite o no se encuentra el archivo .bib.").into()
    } else if has("Not allowed in LR mode") || has("Not in outer par mode") {
        t("Una figura o tabla no puede ir dentro de otro recuadro. Sácala fuera.").into()
    } else if has("Double superscript") || has("Double subscript") {
        t("Dos exponentes o subíndices seguidos. Agrúpalos con llaves: x^{a^{b}}.").into()
    } else if has("Unicode character") {
        t("Hay un carácter que esta fuente no admite (un emoji, por ejemplo). Quítalo o usa XeLaTeX.").into()
    } else if has("fontspec") && (has("requires either XeTeX") || has("XeTeX or LuaTeX")) {
        t("Este documento necesita XeLaTeX. Añade «% !TeX program = xelatex» en la primera línea.").into()
    } else if has("Option clash") {
        t("El mismo paquete se carga dos veces con opciones distintas. Deja una sola línea.").into()
    } else if has("Command") && has("already defined") {
        t("Ya existe una orden con ese nombre. Usa \\renewcommand o elige otro.").into()
    } else if has("Reference") && has("undefined") {
        match quoted() {
            Some(r) => tf("No hay ningún \\label{{}}. Revisa el nombre de la referencia.", &[&r]),
            None => t("Una referencia apunta a una etiqueta que no existe.").into(),
        }
    } else if has("Citation") && has("undefined") {
        match quoted() {
            Some(r) => tf("«{}» no está en tu bibliografía. Revisa la clave en el archivo .bib.", &[&r]),
            None => t("Una cita no está en la bibliografía.").into(),
        }
    } else if has("multiply defined") {
        t("La misma etiqueta \\label se usa dos veces. Cambia una de ellas.").into()
    } else if message.starts_with("Overfull \\hbox") {
        t("El texto se sale por el margen derecho. Suele arreglarse reescribiendo la frase o haciendo más estrecha la tabla o imagen.").into()
    } else if message.starts_with("Underfull \\hbox") {
        t("Una línea ha quedado con demasiado espacio. Suele ser por un \\\\ de más al final de un párrafo.").into()
    } else if message.starts_with("Overfull \\vbox") || message.starts_with("Underfull \\vbox") {
        t("La página ha quedado demasiado llena o demasiado vacía. Normalmente se puede ignorar.").into()
    } else {
        return None;
    };
    Some(hint)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_in(log: &str) -> Vec<Issue> {
        parse(log, Path::new("/p"))
    }

    #[test]
    fn undefined_command_names_the_command() {
        let issues = parse_in("./main.tex:7: Undefined control sequence.\nl.7 Hola \\negrta\n                {mundo}\n");
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].file.as_deref(), Some(Path::new("/p/main.tex")));
        assert_eq!(issues[0].line, Some(7));
        assert!(issues[0].message.ends_with("\\negrta"));
        assert!(issues[0].hint.as_ref().unwrap().contains("\\negrta"));
    }

    #[test]
    fn two_errors_on_one_line_are_two() {
        let issues = parse_in("./m.tex:8: Undefined control sequence.\nl.8 \\negrta\n        {x}\n./m.tex:8: Undefined control sequence.\nl.8 \\negrta{x} $\\mathbb\n     {R}\n");
        assert_eq!(issues.len(), 2);
        assert!(issues[1].message.ends_with("\\mathbb"));
    }

    #[test]
    fn tectonic_repeats_are_dropped() {
        let issues = parse_in("error: main.tex:35: Undefined control sequence\nl.35 \\negrta\nerror: main.tex:35: Undefined control sequence\nwarning: could not represent character \"€\" (0x20ac) in font \"phvr8t\"\nwarning:   you may need to load the `fontspec` package and use (e.g.) \\setmainfont to\nwarning:   choose a different font that covers the unrepresentable character(s)\n");
        assert_eq!(issues.len(), 2, "{issues:#?}");
        assert!(issues[1].hint.as_ref().unwrap().contains("«€»"));
    }

    #[test]
    fn tectonic_format() {
        let issues = parse_in("note: Running TeX ...\nerror: cap/uno.tex:3: Missing $ inserted\nwarning: main.tex:9: Overfull \\hbox (4.0pt too wide) in paragraph at lines 9--10\nerror: halted on potentially-recoverable error as specified\n");
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].file.as_deref(), Some(Path::new("/p/cap/uno.tex")));
        assert_eq!((issues[0].severity, issues[0].line), (Severity::Error, Some(3)));
        assert_eq!((issues[1].severity, issues[1].line), (Severity::Layout, Some(9)));
    }

    #[test]
    fn windows_paths_keep_the_drive() {
        let math = explain("LaTeX Error: \\mathbf allowed only in math mode.", None);
        assert!(math.is_some_and(|m| m.starts_with("\\mathbf ")));
        let issues = parse_in("C:/Users/ana/doc/main.tex:12: Missing $ inserted.\n");
        assert_eq!(issues[0].line, Some(12));
        assert!(issues[0].file.as_ref().unwrap().to_string_lossy().contains("C:/Users/ana"));
    }

    #[test]
    fn warnings_and_duplicates() {
        let log = "LaTeX Warning: Reference `fig:a' on page 1 undefined on input line 22.\n\
                   LaTeX Warning: Reference `fig:a' on page 1 undefined on input line 22.\n\
                   LaTeX Warning: There were undefined references.\n\
                   Package hyperref Warning: Token not allowed in a PDF string,\n\
                   (hyperref)                removing `math shift' on input line 30.\n";
        let issues = parse_in(log);
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].line, Some(22));
        assert!(issues[0].hint.as_ref().unwrap().contains("fig:a"));
        assert_eq!(issues[1].line, Some(30));
    }

    #[test]
    fn an_error_and_its_echo_are_one() {
        let issues = parse_in("./a.tex:41: Missing $ inserted.\n./a.tex:42: Missing $ inserted.\n./a.tex:60: Missing $ inserted.\n");
        assert_eq!(issues.iter().map(|i| i.line).collect::<Vec<_>>(), [Some(41), Some(60)]);
    }

    #[test]
    fn errors_come_first() {
        let issues = parse_in("Overfull \\hbox (1pt too wide) in paragraph at lines 5--6\n[]texto\n! Missing $ inserted.\n<inserted text>\nl.8 a_\n      b\n");
        assert_eq!(issues[0].severity, Severity::Error);
        assert_eq!(issues[0].line, Some(8));
        assert_eq!(issues[1].line, Some(5));
    }
}
