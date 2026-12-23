//! Referencias: leer una entrada BibTeX, buscarla por DOI, arXiv o ISBN y escribirla en el proyecto.

use std::collections::HashSet;
use std::sync::LazyLock;

use anyhow::{Context as _, Result, bail};
use regex::Regex;

use super::i18n::t;
use super::outline::strip_comment;
use super::project::slug;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reference {
    pub kind: String,
    pub key: String,
    pub fields: Vec<(String, String)>,
}

impl Reference {
    pub fn get(&self, name: &str) -> &str {
        self.fields.iter().find(|(n, _)| n == name).map_or("", |(_, v)| v)
    }

    pub fn set(&mut self, name: &str, value: &str) {
        let value = value.trim();
        self.fields.retain(|(n, _)| n != name || !value.is_empty());
        if value.is_empty() {
            return;
        }
        match self.fields.iter_mut().find(|(n, _)| n == name) {
            Some((_, old)) => *old = value.to_string(),
            None => self.fields.push((name.to_string(), value.to_string())),
        }
    }

    /// Apellido y año, como `perez2020`, sin repetir ninguna que ya exista.
    pub fn choose_key(&mut self, taken: &HashSet<String>) {
        let first = self.get("author").split(" and ").next().unwrap_or("").trim();
        let surname = match first.split_once(',') {
            Some((surname, _)) => surname,
            None => first.rsplit(' ').next().unwrap_or(""),
        };
        let mut base = slug(&surname.replace(['{', '}', '\\', ' '], "")).replace('-', "");
        if base.is_empty() || surname.trim().is_empty() {
            base = slug(self.get("title").split_whitespace().find(|w| w.chars().count() > 3).unwrap_or("ref"));
        }
        base.push_str(&self.get("year").chars().filter(char::is_ascii_digit).take(4).collect::<String>());
        self.key = std::iter::once(base.clone())
            .chain(('b'..='z').map(|c| format!("{base}{c}")))
            .chain((2..).map(|n| format!("{base}-{n}")))
            .find(|key| !taken.contains(key))
            .unwrap_or(base);
    }

    pub fn write(&self) -> String {
        let width = self.fields.iter().map(|(n, _)| n.len()).max().unwrap_or(0);
        let mut out = format!("@{}{{{},\n", self.kind, self.key);
        for (name, value) in &self.fields {
            let value = if matches!(name.as_str(), "url" | "doi" | "eprint" | "file") || value.starts_with("\\url{") { value.clone() } else { safe(value) };
            out.push_str(&format!("  {name:width$} = {{{value}}},\n"));
        }
        out.push_str("}\n");
        out
    }
}

/// Los caracteres especiales de LaTeX que llegan sueltos en los datos de las editoriales.
fn safe(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let (mut before, mut math) = (' ', false);
    for c in value.chars() {
        if c == '$' && before != '\\' {
            math = !math;
        }
        if matches!(c, '&' | '%' | '#') && before != '\\' || c == '_' && before != '\\' && !math {
            out.push('\\');
        }
        out.push(c);
        before = c;
    }
    // Una llave suelta rompería todo el archivo.
    if balanced(&out) { out } else { out.replace(['{', '}'], "") }
}

fn balanced(text: &str) -> bool {
    let mut depth = 0i32;
    text.chars().all(|c| {
        depth += (c == '{') as i32 - (c == '}') as i32;
        depth >= 0
    }) && depth == 0
}

/// Claves que ya hay en un `.bib`.
pub fn keys(text: &str) -> impl Iterator<Item = String> + '_ {
    static KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\s*@\w+\s*[{(]\s*([^,\s]+)\s*,").unwrap());
    KEY.captures_iter(text).map(|c| c[1].to_string())
}

/// La primera entrada de un texto BibTeX.
pub fn parse(text: &str) -> Option<Reference> {
    let start = text.find('@')?;
    let (kind, rest) = text[start + 1..].split_once('{')?;
    let (key, mut rest) = rest.split_once(',')?;
    let mut out = Reference { kind: kind.trim().to_lowercase(), key: key.trim().to_string(), fields: Vec::new() };
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        if rest.is_empty() || rest.starts_with('}') {
            break;
        }
        let Some((name, after)) = rest.split_once('=') else { break };
        let after = after.trim_start();
        let (value, tail) = match after.chars().next()? {
            '{' => {
                let mut depth = 0;
                let end = after.char_indices().find(|(_, c)| {
                    depth += (*c == '{') as i32 - (*c == '}') as i32;
                    depth == 0
                })?;
                (&after[1..end.0], &after[end.0 + 1..])
            }
            '"' => {
                let mut depth = 0;
                let end = after.char_indices().skip(1).find(|(_, c)| {
                    depth += (*c == '{') as i32 - (*c == '}') as i32;
                    depth == 0 && *c == '"'
                })?;
                (&after[1..end.0], &after[end.0 + 1..])
            }
            _ => {
                let end = after.find([',', '}', '\n']).unwrap_or(after.len());
                (after[..end].trim(), &after[end..])
            }
        };
        let value = value.split_whitespace().collect::<Vec<_>>().join(" ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">");
        let name = name.trim().to_lowercase();
        // Repetir la dirección del DOI no aporta nada.
        if !(name == "url" && value.contains("doi.org/")) && name != "month" {
            out.set(&name, &value);
        }
        rest = tail;
    }
    (!out.fields.is_empty()).then_some(out)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Query {
    Doi(String),
    Isbn(String),
}

/// Reconoce un DOI, un artículo de arXiv o un ISBN aunque venga dentro de una dirección web.
pub fn recognise(text: &str) -> Option<Query> {
    static DOI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\b10\.\d{4,9}/[^\s"<>]+"#).unwrap());
    static ARXIV: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:arxiv(?:\.org/(?:abs|pdf)/|:\s*)|^)(\d{4}\.\d{4,5})(?:v\d+)?").unwrap());
    let text = text.trim();
    if let Some(found) = DOI.find(text) {
        return Some(Query::Doi(found.as_str().trim_end_matches(['.', ',', ';', ')']).to_string()));
    }
    if let Some(found) = ARXIV.captures(text) {
        return Some(Query::Doi(format!("10.48550/arXiv.{}", &found[1])));
    }
    let digits: String = text.trim_start_matches("ISBN").chars().filter(|c| !matches!(c, '-' | ' ' | ':')).collect();
    let valid = matches!(digits.len(), 10 | 13) && digits.char_indices().all(|(i, c)| c.is_ascii_digit() || (i == 9 && c.eq_ignore_ascii_case(&'x')));
    valid.then(|| Query::Isbn(digits.to_uppercase()))
}

/// Pregunta a doi.org o a Open Library. Solo se llama cuando alguien pulsa «Buscar».
pub fn fetch(query: &Query) -> Result<Reference> {
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(std::time::Duration::from_secs(25)))
        .build()
        .into();
    let ask = |url: &str, accept: &str| -> Result<String> {
        match agent.get(url).header("Accept", accept).call() {
            Ok(mut answer) => Ok(answer.body_mut().with_config().limit(1_000_000).read_to_string()?),
            Err(ureq::Error::StatusCode(404)) => bail!(t("No existe ninguna referencia con ese código.")),
            Err(error) => Err(error).context(t("No se pudo consultar. Revisa la conexión a internet.")),
        }
    };
    match query {
        Query::Doi(doi) => {
            let safe: String = doi.chars().map(|c| if matches!(c, '#' | '?' | '%') { format!("%{:02X}", c as u32) } else { c.to_string() }).collect();
            let text = ask(&format!("https://doi.org/{safe}"), "application/x-bibtex; charset=utf-8")?;
            parse(&text).context(t("La respuesta no se entiende. Escribe los datos a mano."))
        }
        Query::Isbn(isbn) => {
            let text = ask(&format!("https://openlibrary.org/api/books?bibkeys=ISBN:{isbn}&format=json&jscmd=data"), "application/json")?;
            book(&text, isbn).context(t("No existe ninguna referencia con ese código."))
        }
    }
}

/// La respuesta de Open Library.
fn book(json: &str, isbn: &str) -> Option<Reference> {
    let all: serde_json::Value = serde_json::from_str(json).ok()?;
    let data = all.get(format!("ISBN:{isbn}"))?;
    let names = |field: &str| -> Vec<String> {
        let list = data.get(field).and_then(|v| v.as_array()).cloned().unwrap_or_default();
        list.iter().filter_map(|a| a.get("name")?.as_str().map(String::from)).collect()
    };
    let text = |field: &str| data.get(field).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let mut out = Reference { kind: "book".into(), ..Default::default() };
    let title = [text("title"), text("subtitle")].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(": ");
    out.set("title", &title);
    out.set("author", &names("authors").join(" and "));
    out.set("publisher", names("publishers").first().map_or("", |p| p));
    static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(1[5-9]|20)\d\d\b").unwrap());
    out.set("year", YEAR.find(&text("publish_date")).map_or("", |m| m.as_str()));
    out.set("isbn", isbn);
    (!title.is_empty()).then_some(out)
}

/// El `.bib` que carga el documento, si carga alguno.
pub fn declared(main: &str) -> Option<String> {
    static USED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\\(?:bibliography|addbibresource)(?:\[[^\]]*\])?\{\s*([^{},]+)").unwrap());
    let name = main.lines().find_map(|l| USED.captures(strip_comment(l)).map(|c| c[1].trim().to_string()))?;
    Some(if name.ends_with(".bib") { name } else { format!("{name}.bib") })
}

/// Lo que hay que añadir al documento para que use `file` (sin extensión), con su posición.
pub fn declaration(main: &str, file: &str) -> Vec<(usize, String)> {
    let find = |needle: &str| {
        let mut at = 0;
        for line in main.split_inclusive('\n') {
            if let Some(here) = strip_comment(line).find(needle) {
                return Some(at + here);
            }
            at += line.len();
        }
        None
    };
    let Some(end) = find("\\end{document}") else { return Vec::new() };
    let gap = if main[..end].ends_with("\n\n") { "" } else { "\n" };
    if main.lines().any(|l| strip_comment(l).contains("{biblatex}")) {
        let Some(begin) = find("\\begin{document}") else { return Vec::new() };
        return vec![(end, format!("{gap}\\printbibliography\n\n")), (begin, format!("\\addbibresource{{{file}.bib}}\n\n"))];
    }
    vec![(end, format!("{gap}\\bibliographystyle{{plain}}\n\\bibliography{{{file}}}\n\n"))]
}

/// La clave con la que ya está guardado, si es el mismo DOI o el mismo título y año.
pub fn repeated(text: &str, new: &Reference) -> Option<String> {
    let same = |a: &str, b: &str| !a.is_empty() && a.trim().to_lowercase() == b.trim().to_lowercase();
    let mut starts: Vec<usize> = text.match_indices('@').map(|(i, _)| i).filter(|i| *i == 0 || text[..*i].ends_with('\n')).collect();
    starts.push(text.len());
    starts.windows(2).filter_map(|w| parse(&text[w[0]..w[1]])).find_map(|old| {
        let equal = same(old.get("doi"), new.get("doi"))
            || same(old.get("title"), &safe(new.get("title"))) && same(old.get("year"), new.get("year"));
        equal.then_some(old.key)
    })
}

/// Qué se escribe y dónde: `\cite{clave}`, o solo la clave si se está dentro de una cita o justo detrás.
pub fn citation(text: &str, at: usize, key: &str) -> (usize, String) {
    // Dos citas seguidas saldrían como [1][2] en vez de [1, 2].
    if text[..at].ends_with('}') && open_citation(text, at - 1).is_some() {
        return (at - 1, cite(text, at - 1, key));
    }
    (at, cite(text, at, key))
}

fn open_citation(text: &str, at: usize) -> Option<String> {
    static INSIDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\\w*cite\w*\*?(?:\[[^\]\n]*\])*\{([^{}\n]*)$").unwrap());
    let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
    INSIDE.captures(&text[line..at]).map(|found| found[1].trim().to_string())
}

fn cite(text: &str, at: usize, key: &str) -> String {
    match open_citation(text, at) {
        Some(found) => {
            let before = if found.is_empty() || found.ends_with(',') { "" } else { "," };
            let after = if text[at..].starts_with(|c: char| c != '}' && c != ',' && !c.is_whitespace()) { "," } else { "" };
            format!("{before}{key}{after}")
        }
        None => format!("\\cite{{{key}}}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publisher_entries_are_read() {
        // Así responde doi.org.
        let text = " @article{Watson_1953, title={Molecular Structure of Nucleic Acids: A &amp; B}, volume={171}, ISSN={1476-4687}, url={http://dx.doi.org/10.1038/171737a0}, DOI={10.1038/171737a0}, number={4356}, journal={Nature}, author={WATSON, J. D. and CRICK, F. H. C.}, year={1953}, month=apr, pages={737–738} }\n";
        let mut found = parse(text).unwrap();
        assert_eq!((found.kind.as_str(), found.get("journal"), found.get("url")), ("article", "Nature", ""));
        found.choose_key(&HashSet::from(["watson1953".to_string()]));
        assert_eq!(found.key, "watson1953b");
        let written = found.write();
        assert!(written.contains("A \\& B"), "{written}");
        assert_eq!(parse(&written).unwrap().get("doi"), "10.1038/171737a0");
        assert_eq!(keys(&written).collect::<Vec<_>>(), ["watson1953b"]);
    }

    #[test]
    fn keys_come_from_the_surname() {
        let key = |author: &str, title: &str| {
            let mut r = Reference::default();
            r.set("author", author);
            r.set("title", title);
            r.set("year", "2020");
            r.choose_key(&HashSet::new());
            r.key
        };
        assert_eq!(key("Ana Pérez and Luis Gil", "x"), "perez2020");
        assert_eq!(key("de la Peña, José", "x"), "delapena2020");
        assert_eq!(key("", "El Quijote"), "quijote2020");
    }

    #[test]
    fn codes_are_recognised() {
        let doi = |s: &str| Some(Query::Doi(s.into()));
        assert_eq!(recognise("https://doi.org/10.1038/171737a0."), doi("10.1038/171737a0"));
        assert_eq!(recognise("https://arxiv.org/abs/1706.03762v5"), doi("10.48550/arXiv.1706.03762"));
        assert_eq!(recognise("978-84-376-0494-7"), Some(Query::Isbn("9788437604947".into())));
        assert_eq!(recognise("080442957X"), Some(Query::Isbn("080442957X".into())));
        assert_eq!(recognise("hola"), None);
    }

    #[test]
    fn books_are_read() {
        let json = r#"{"ISBN:0201134489":{"title":"The TeXbook","authors":[{"name":"Donald Knuth"}],"publishers":[{"name":"Addison-Wesley"}],"publish_date":"May 1984"}}"#;
        let found = book(json, "0201134489").unwrap();
        assert_eq!((found.get("author"), found.get("year"), found.get("publisher")), ("Donald Knuth", "1984", "Addison-Wesley"));
        assert!(book("{}", "1").is_none());
    }

    #[test]
    fn the_document_loads_the_bibliography() {
        assert_eq!(declared("% \\bibliography{no}\n\\bibliography{refs, otras}").as_deref(), Some("refs.bib"));
        assert_eq!(declared("\\addbibresource{a.bib}").as_deref(), Some("a.bib"));
        let apply = |text: &str| {
            let mut out = text.to_string();
            declaration(text, "bibliografia").into_iter().for_each(|(at, new)| out.insert_str(at, &new));
            out
        };
        let out = apply("\\begin{document}\nHola\n% \\end{document}\n\\end{document}\n");
        assert_eq!(out, "\\begin{document}\nHola\n% \\end{document}\n\n\\bibliographystyle{plain}\n\\bibliography{bibliografia}\n\n\\end{document}\n");
        let out = apply("\\usepackage{biblatex}\n\\begin{document}\nHola\n\\end{document}\n");
        assert!(out.starts_with("\\usepackage{biblatex}\n\\addbibresource{bibliografia.bib}\n\n\\begin") && out.contains("\\printbibliography"));
    }

    #[test]
    fn citations_join_the_open_one() {
        let apply = |text: &str, at: usize| {
            let (at, new) = citation(text, at, "a");
            format!("{}{new}{}", &text[..at], &text[at..])
        };
        assert_eq!(apply("Hola ", 5), "Hola \\cite{a}");
        assert_eq!(apply("\\cite{}", 6), "\\cite{a}");
        assert_eq!(apply("\\citep[p.~3]{b}", 14), "\\citep[p.~3]{b,a}");
        assert_eq!(apply("\\cite{b}", 6), "\\cite{a,b}");
        assert_eq!(apply("\\cite{b}", 8), "\\cite{b,a}");
        assert_eq!(apply("\\textbf{b}", 10), "\\textbf{b}\\cite{a}");
        assert_eq!(apply("\\cite{b} x", 10), "\\cite{b} x\\cite{a}");
    }

    #[test]
    fn the_same_work_is_not_added_twice() {
        let mut r = parse("@article{x1, title={A & B}, year=2001, doi={10.1/AB}}").unwrap();
        let file = format!("% nota\n@book{{otro, title={{C}}}}\n\n{}", r.write());
        assert_eq!(repeated(&file, &r).as_deref(), Some("x1"));
        r.set("doi", "");
        assert_eq!(repeated(&file, &r).as_deref(), Some("x1"));
        r.set("title", "Otro");
        assert_eq!(repeated(&file, &r), None);
    }

    #[test]
    fn loose_braces_do_not_break_the_file() {
        let mut r = Reference { kind: "misc".into(), key: "a".into(), ..Default::default() };
        r.set("title", "Uno } dos {");
        assert_eq!(parse(&r.write()).unwrap().get("title"), "Uno dos");
    }
}
