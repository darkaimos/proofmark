//! La fórmula en la que está el cursor, dibujada al momento sin pasar por LaTeX.
//!
//! La dibuja RaTeX, que entiende las órdenes habituales pero no las del documento:
//! esas (`\newcommand`, `\DeclareMathOperator`…) se sustituyen antes.

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;

/// Entornos de fórmula y cómo se le dan a RaTeX. Vacío: solo lo de dentro.
const ENVIRONMENTS: &[(&str, &str)] = &[
    ("equation", ""),
    ("displaymath", ""),
    ("math", ""),
    ("align", "align*"),
    ("flalign", "align*"),
    ("alignat", "alignat*"),
    ("gather", "gather*"),
    ("multline", "gather*"),
    ("eqnarray", "array"),
];
const LITERAL: &[&str] = &["verbatim", "lstlisting", "minted", "comment"];
/// Más larga no se lee en una vista previa.
const LONGEST: usize = 6000;

#[derive(Clone, Debug, PartialEq)]
pub struct Formula {
    /// En el texto, con los signos que la abren y la cierran.
    pub range: Range<usize>,
    body: String,
    /// El cursor, dentro de `body`.
    caret: usize,
    /// El entorno, si lo es, sin asterisco.
    environment: Option<&'static str>,
    inline: bool,
}

#[derive(Debug)]
pub struct Drawing {
    pub svg: String,
    pub width: f32,
    pub height: f32,
}

/// La fórmula que rodea al cursor. No hay fórmulas con líneas en blanco, así que basta con mirar su párrafo.
pub fn at(text: &str, cursor: usize) -> Option<Formula> {
    if !text.is_char_boundary(cursor) || in_literal(&text[..cursor]) {
        return None;
    }
    let (from, to) = (paragraph_start(text, cursor), paragraph_end(text, cursor));
    let mut i = from;
    while i < cursor {
        let rest = &text[i..to];
        let (open, close, environment) = if rest.starts_with('%') {
            i = line_end(text, i);
            continue;
        } else if rest.starts_with("$$") {
            (2, "$$".to_string(), None)
        } else if rest.starts_with('$') {
            (1, "$".to_string(), None)
        } else if rest.starts_with("\\(") {
            (2, "\\)".to_string(), None)
        } else if rest.starts_with("\\[") {
            (2, "\\]".to_string(), None)
        } else if let Some((name, written)) = rest.strip_prefix("\\begin{").and_then(environment) {
            ("\\begin{}".len() + written.len(), format!("\\end{{{written}}}"), Some(name))
        } else if let Some(name) = LITERAL.iter().find(|n| rest.strip_prefix("\\begin{").is_some_and(|r| r.starts_with(**n))) {
            i = rest.find(&format!("\\end{{{name}")).map_or(to, |n| i + n + 1);
            continue;
        } else if rest.starts_with('\\') {
            i += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
            continue;
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        };
        let inner = i + open;
        let end = find_close(&text[..to], inner, &close);
        let (body, stop) = match end {
            Some(end) => (inner..end, end + close.len()),
            // A medio escribir: lo que hay hasta el cursor.
            None => (inner..cursor.max(inner), to),
        };
        if cursor < stop || end.is_none() {
            if cursor < inner || body.len() > LONGEST {
                return None;
            }
            return Some(Formula {
                range: i..if end.is_some() { stop } else { cursor },
                caret: cursor.min(body.end) - body.start,
                body: text[body].to_string(),
                environment,
                inline: close == "$" || close == "\\)",
            });
        }
        i = stop;
    }
    None
}

fn environment(rest: &str) -> Option<(&'static str, &str)> {
    let written = &rest[..rest.find('}')?];
    let name = written.strip_suffix('*').unwrap_or(written);
    ENVIRONMENTS.iter().find(|(n, _)| *n == name).map(|(n, _)| (*n, written))
}

/// ¿El texto acaba dentro de un trozo de código?
fn in_literal(before: &str) -> bool {
    LITERAL.iter().any(|name| {
        let open = before.rfind(&format!("\\begin{{{name}"));
        open.is_some() && open > before.rfind(&format!("\\end{{{name}"))
    })
}

fn paragraph_start(text: &str, cursor: usize) -> usize {
    let mut start = text[..cursor].rfind('\n').map_or(0, |n| n + 1);
    while start > 0 {
        let before = text[..start - 1].rfind('\n').map_or(0, |n| n + 1);
        if text[before..start].trim().is_empty() {
            break;
        }
        start = before;
    }
    start
}

fn paragraph_end(text: &str, cursor: usize) -> usize {
    let mut end = line_end(text, cursor);
    while end < text.len() {
        let next = line_end(text, end);
        if text[end..next].trim().is_empty() {
            break;
        }
        end = next;
    }
    end
}

fn line_end(text: &str, i: usize) -> usize {
    text[i..].find('\n').map_or(text.len(), |n| i + n + 1)
}

/// Dónde empieza el cierre. Un `$` entre llaves es de un `\text{…}`, salvo que no haya otro.
fn find_close(text: &str, start: usize, close: &str) -> Option<usize> {
    let (mut i, mut depth, mut nested) = (start, 0i32, None);
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with(close) {
            if depth <= 0 {
                return Some(i);
            }
            nested.get_or_insert(i);
        }
        let c = rest.chars().next()?;
        match c {
            '%' => {
                i = line_end(text, i);
                continue;
            }
            '\\' => {
                i += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
                continue;
            }
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        i += c.len_utf8();
    }
    nested
}

/// Órdenes de paquetes comunes que RaTeX no conoce: nombre, argumentos y equivalente.
const PACKAGES: &[(&str, usize, &str)] = &[
    ("mathds", 1, "\\mathbb{#1}"),
    ("ensuremath", 1, "#1"),
    ("xspace", 0, ""),
    // physics
    ("dd", 0, "\\mathrm{d}"),
    ("dv", 2, "\\frac{\\mathrm{d}#1}{\\mathrm{d}#2}"),
    ("pdv", 2, "\\frac{\\partial #1}{\\partial #2}"),
    ("fdv", 2, "\\frac{\\delta #1}{\\delta #2}"),
    ("abs", 1, "\\left\\lvert #1 \\right\\rvert"),
    ("norm", 1, "\\left\\lVert #1 \\right\\rVert"),
    ("eval", 1, "\\left. #1 \\right\\rvert"),
    ("comm", 2, "\\left[ #1, #2 \\right]"),
    ("acomm", 2, "\\left\\{ #1, #2 \\right\\}"),
    ("expval", 1, "\\left\\langle #1 \\right\\rangle"),
    ("ev", 1, "\\left\\langle #1 \\right\\rangle"),
    ("mel", 3, "\\left\\langle #1 \\middle| #2 \\middle| #3 \\right\\rangle"),
    ("vb", 1, "\\mathbf{#1}"),
    ("va", 1, "\\vec{\\mathbf{#1}}"),
    ("vu", 1, "\\hat{\\mathbf{#1}}"),
    ("grad", 0, "\\boldsymbol{\\nabla}"),
    ("curl", 0, "\\boldsymbol{\\nabla}\\times"),
    ("laplacian", 0, "\\nabla^2"),
    ("order", 1, "\\mathcal{O}\\left( #1 \\right)"),
];

/// Prefijos y unidades de siunitx.
const UNITS: &[(&str, &str)] = &[
    ("nano", "n"), ("micro", "\\mu "), ("milli", "m"), ("centi", "c"), ("deci", "d"), ("hecto", "h"), ("kilo", "k"),
    ("mega", "M"), ("giga", "G"), ("tera", "T"), ("pico", "p"), ("femto", "f"), ("peta", "P"),
    ("metre", "m"), ("meter", "m"), ("gram", "g"), ("kilogram", "kg"), ("second", "s"), ("minute", "min"),
    ("hour", "h"), ("day", "d"), ("ampere", "A"), ("kelvin", "K"), ("mole", "mol"), ("candela", "cd"),
    ("newton", "N"), ("joule", "J"), ("watt", "W"), ("pascal", "Pa"), ("bar", "bar"), ("hertz", "Hz"),
    ("volt", "V"), ("ohm", "\\Omega "), ("coulomb", "C"), ("farad", "F"), ("henry", "H"), ("siemens", "S"),
    ("tesla", "T"), ("weber", "Wb"), ("lumen", "lm"), ("lux", "lx"), ("becquerel", "Bq"), ("gray", "Gy"),
    ("sievert", "Sv"), ("radian", "rad"), ("steradian", "sr"), ("electronvolt", "eV"), ("litre", "L"),
    ("liter", "L"), ("tonne", "t"), ("decibel", "dB"), ("bit", "bit"), ("byte", "B"), ("percent", "\\%"),
    ("celsius", "{{}^\\circ}C"), ("degreeCelsius", "{{}^\\circ}C"), ("degree", "{{}^\\circ}"), ("angstrom", "\\text{Å}"),
];

/// `\qty{5}{\metre}`, `\unit{\metre}`, `\num{5e3}`, `\ang{30}` y los nombres antiguos.
fn siunitx(word: &str, text: &str, i: usize) -> Option<(String, usize)> {
    let i = group(text, i, '[').map_or(i, |(_, end)| end);
    let (first, end) = group(text, i, '{')?;
    Some(match word {
        "num" => (number(first), end),
        "ang" => (format!("{}^{{\\circ}}", number(first)), end),
        "unit" | "si" => (unit(first), end),
        "qty" | "SI" => {
            let (second, end) = group(text, end, '{')?;
            (format!("{}\\,{}", number(first), unit(second)), end)
        }
        _ => return None,
    })
}

fn number(text: &str) -> String {
    let text = text.trim();
    match text.split_once(['e', 'E']) {
        Some((base, power)) if power.trim().parse::<i32>().is_ok() => {
            let times = if base.trim().is_empty() { "" } else { "\\times " };
            format!("{}{times}10^{{{}}}", number(base), power.trim())
        }
        _ => text.replace("+-", "\\pm ").replace(',', "{,}"),
    }
}

fn unit(text: &str) -> String {
    // «m/s» y «m.s^{-1}», escritas a mano.
    if !text.contains('\\') {
        return format!("\\mathrm{{{}}}", text.replace(['.', '~'], "\\,"));
    }
    let mut out = String::new();
    let (mut power, mut below, mut joined) = (String::new(), false, false);
    let mut i = 0;
    while let Some(at) = text[i..].find('\\').map(|n| i + n) {
        let word = letters(&text[at + 1..]);
        i = at + 1 + word.len();
        match word {
            "per" => below = true,
            "square" => power = "2".into(),
            "cubic" => power = "3".into(),
            // Van detrás de su unidad, que ya está puesta.
            "squared" | "cubed" | "tothe" => {
                let value = match word {
                    "squared" => "2".to_string(),
                    "cubed" => "3".to_string(),
                    _ => group(text, i, '{').map_or(String::new(), |(v, end)| {
                        i = end;
                        v.to_string()
                    }),
                };
                match out.strip_suffix("^{-1}").map(str::len) {
                    Some(len) => {
                        out.truncate(len);
                        out.push_str(&format!("^{{-{value}}}"));
                    }
                    None => out.push_str(&format!("^{{{value}}}")),
                }
            }
            _ => {
                let symbol = UNITS.iter().find(|(name, _)| *name == word).map_or(word, |(_, symbol)| symbol);
                if !joined && !out.is_empty() {
                    out.push_str("\\,");
                }
                out.push_str(symbol);
                // Tras un prefijo, la unidad va pegada y lleva ella la potencia.
                joined = UNITS.iter().take(13).any(|(name, _)| *name == word);
                if !joined {
                    let value = std::mem::take(&mut power);
                    match (std::mem::take(&mut below), value.is_empty()) {
                        (true, true) => out.push_str("^{-1}"),
                        (true, false) => out.push_str(&format!("^{{-{value}}}")),
                        (false, false) => out.push_str(&format!("^{{{value}}}")),
                        (false, true) => {}
                    }
                }
            }
        }
    }
    format!("\\mathrm{{{out}}}")
}

/// Los `.sty` del propio proyecto que carga alguno de estos textos.
pub fn own_packages(folder: &Path, texts: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for text in texts {
        let text = without_comments(text);
        for part in text.split("\\usepackage").skip(1) {
            let i = group(part, 0, '[').map_or(0, |(_, end)| end);
            let Some((names, _)) = group(part, i, '{') else { continue };
            for name in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                found.extend(std::fs::read_to_string(folder.join(format!("{name}.sty"))));
            }
        }
    }
    found
}

/// Una orden definida en el documento.
#[derive(Clone, Debug, PartialEq)]
struct Macro {
    params: usize,
    /// Valor del primer argumento, si es opcional.
    default: Option<String>,
    body: String,
    /// Admite asterisco, que aquí no cambia nada.
    star: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Macros(HashMap<String, Macro>);

impl Macros {
    /// Las definiciones de estos textos. La última gana, como en LaTeX.
    pub fn read<'a>(texts: impl IntoIterator<Item = &'a str>) -> Self {
        let mut all = Self::default();
        for (name, params, body) in PACKAGES {
            all.add(name, *params, None, body.to_string(), true);
        }
        for text in texts {
            all.collect(&without_comments(definitions(text)));
        }
        all
    }

    fn add(&mut self, name: &str, params: usize, default: Option<String>, body: String, star: bool) {
        self.0.insert(name.to_string(), Macro { params, default, body, star });
    }

    fn collect(&mut self, text: &str) {
        let mut i = 0;
        while let Some(found) = text[i..].find('\\') {
            let start = i + found + 1;
            let word = letters(&text[start..]);
            // Tras la barra siempre hay un carácter, salvo al final del texto.
            i = start + if word.is_empty() { text[start..].chars().next().map_or(0, char::len_utf8) } else { word.len() };
            let read = match word {
                "newcommand" | "renewcommand" | "providecommand" | "DeclareRobustCommand" => self.newcommand(text, i),
                "NewDocumentCommand" | "RenewDocumentCommand" | "DeclareDocumentCommand" => self.document_command(text, i),
                "def" => self.def(text, i),
                "DeclareMathOperator" => self.operator(text, i),
                "DeclarePairedDelimiter" => self.delimiter(text, i),
                _ => continue,
            };
            i = read.unwrap_or(i);
        }
    }

    /// `\newcommand{\x}[2][a]{…}`, con las llaves del nombre o sin ellas.
    fn newcommand(&mut self, text: &str, i: usize) -> Option<usize> {
        let (name, mut i) = name(text, skip_star(text, i))?;
        let mut params = 0;
        let mut default = None;
        if let Some((n, next)) = group(text, i, '[') {
            params = n.trim().parse().ok().filter(|n| *n <= 9)?;
            i = next;
            if let Some((value, next)) = group(text, i, '[') {
                default = Some(value.to_string());
                i = next;
            }
        }
        let (body, end) = group(text, i, '{')?;
        self.add(name, params, default, body.into(), false);
        Some(end)
    }

    /// `\NewDocumentCommand{\x}{O{a} m}{…}`, solo con argumentos sencillos.
    fn document_command(&mut self, text: &str, i: usize) -> Option<usize> {
        let (name, i) = name(text, i)?;
        let (spec, i) = group(text, i, '{')?;
        let (body, end) = group(text, i, '{')?;
        let mut spec = spec.trim();
        let mut default = None;
        if let Some(rest) = spec.strip_prefix('O') {
            let (value, next) = group(rest, 0, '{')?;
            default = Some(value.to_string());
            spec = &rest[next..];
        }
        let plain = spec.chars().all(|c| c == 'm' || c.is_whitespace());
        let params = spec.matches('m').count() + default.is_some() as usize;
        (plain && params <= 9).then(|| self.add(name, params, default, body.into(), false))?;
        Some(end)
    }

    /// `\def\x#1#2{…}`, sin separadores entre los argumentos.
    fn def(&mut self, text: &str, i: usize) -> Option<usize> {
        let (name, i) = name(text, i)?;
        let open = i + text[i..].find('{')?;
        let params = text[i..open].trim();
        let count = params.matches('#').count();
        let expected: String = (1..=count).map(|n| format!("#{n}")).collect();
        let (body, end) = group(text, open, '{')?;
        (params == expected && count <= 9).then(|| self.add(name, count, None, body.into(), false))?;
        Some(end)
    }

    fn operator(&mut self, text: &str, i: usize) -> Option<usize> {
        let after = skip_star(text, i);
        let star = if after > i { "*" } else { "" };
        let (name, i) = name(text, after)?;
        let (body, end) = group(text, i, '{')?;
        self.add(name, 0, None, format!("\\operatorname{star}{{{body}}}"), false);
        Some(end)
    }

    fn delimiter(&mut self, text: &str, i: usize) -> Option<usize> {
        let (name, i) = name(text, i)?;
        let (left, i) = group(text, i, '{')?;
        let (right, end) = group(text, i, '{')?;
        self.add(name, 1, None, format!("\\left{left} #1 \\right{right}"), true);
        Some(end)
    }

    /// Cambia las órdenes del documento por su contenido. `None` si no se acaba nunca.
    fn expand(&self, text: &str) -> Option<String> {
        // Lo pendiente, con el final delante: así lo sustituido se vuelve a mirar.
        let mut pending = text.to_string();
        let mut out = String::with_capacity(text.len());
        let mut left = 2000;
        loop {
            let Some(at) = pending.find('\\') else {
                out.push_str(&pending);
                return Some(out);
            };
            out.push_str(&pending[..at]);
            let word = letters(&pending[at + 1..]);
            let after = at + 1 + word.len();
            let Some(found) = self.0.get(word).filter(|_| !word.is_empty()) else {
                if let Some((drawn, end)) = siunitx(word, &pending, after) {
                    out.push_str(&drawn);
                    pending = pending[end..].to_string();
                    continue;
                }
                // `\\`, `\{`… van con su carácter.
                let extra = if word.is_empty() { pending[after..].chars().next().map_or(0, char::len_utf8) } else { 0 };
                out.push_str(&pending[at..after + extra]);
                pending = pending[after + extra..].to_string();
                continue;
            };
            left -= 1;
            if left == 0 || pending.len() > 20 * LONGEST {
                return None;
            }
            let mut i = if found.star { skip_star(&pending, after) } else { after };
            let mut values = Vec::new();
            if let Some(default) = &found.default {
                match group(&pending, i, '[') {
                    Some((value, next)) => {
                        values.push(value.to_string());
                        i = next;
                    }
                    None => values.push(default.clone()),
                }
            }
            while values.len() < found.params {
                let (value, next) = argument(&pending, i)?;
                values.push(value.to_string());
                i = next;
            }
            let mut body = String::new();
            let mut chars = found.body.chars().peekable();
            while let Some(c) = chars.next() {
                match chars.peek().and_then(|n| n.to_digit(10)).filter(|n| c == '#' && *n > 0) {
                    Some(n) => {
                        chars.next();
                        body.push_str(values.get(n as usize - 1).map_or("", |v| v));
                    }
                    None => body.push(c),
                }
            }
            let rest = if found.params == 0 { pending[i..].trim_start() } else { &pending[i..] };
            // `\eps x` con `\eps` = `\varepsilon` no puede acabar en `\varepsilonx`.
            let gap = if body.ends_with(|c: char| c.is_ascii_alphabetic()) { " " } else { "" };
            pending = format!("{body}{gap}{rest}");
        }
    }
}

/// El trozo donde están las definiciones: casi siempre, el principio de un documento largo.
fn definitions(text: &str) -> &str {
    let words = ["\\newcommand", "\\renewcommand", "\\providecommand", "\\def", "\\Declare", "DocumentCommand"];
    let Some(first) = words.iter().filter_map(|w| text.find(w)).min() else { return "" };
    let last = words.iter().filter_map(|w| text.rfind(w)).max().unwrap_or(first);
    // Desde el principio de la línea, por si está comentada.
    &text[text[..first].rfind('\n').map_or(0, |n| n + 1)..paragraph_end(text, last)]
}

fn letters(text: &str) -> &str {
    &text[..text.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(text.len())]
}

fn skip_space(text: &str, i: usize) -> usize {
    text.len() - text[i..].trim_start().len()
}

fn skip_star(text: &str, i: usize) -> usize {
    let at = skip_space(text, i);
    if text[at..].starts_with('*') { at + 1 } else { i }
}

/// El nombre de la orden que se define, sin barra: `{\x}` o `\x`.
fn name(text: &str, i: usize) -> Option<(&str, usize)> {
    let (inside, end) = match group(text, i, '{') {
        Some((inside, end)) => (inside.trim().strip_prefix('\\')?, Some(end)),
        None => (text[skip_space(text, i)..].strip_prefix('\\')?, None),
    };
    let name = letters(inside);
    (!name.is_empty()).then(|| (name, end.unwrap_or(skip_space(text, i) + 1 + name.len())))
}

/// Lo que hay dentro de unas llaves o corchetes, y la posición de detrás.
fn group(text: &str, i: usize, open: char) -> Option<(&str, usize)> {
    let start = skip_space(text, i);
    if !text[start..].starts_with(open) {
        return None;
    }
    let close = if open == '[' { ']' } else { '}' };
    let (mut depth, mut escaped) = (0, false);
    for (at, c) in text[start + 1..].char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            c if c == close && depth == 0 => return Some((&text[start + 1..start + 1 + at], start + 2 + at)),
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Un argumento: un grupo, una orden o un solo carácter.
fn argument(text: &str, i: usize) -> Option<(&str, usize)> {
    if let Some(found) = group(text, i, '{') {
        return Some(found);
    }
    let start = skip_space(text, i);
    let c = text[start..].chars().next().filter(|c| *c != '}')?;
    let len = if c == '\\' { 1 + letters(&text[start + 1..]).len().max(1) } else { c.len_utf8() };
    Some((text.get(start..start + len)?, start + len))
}

fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let mut escaped = false;
        let cut = line.char_indices().find(|(_, c)| {
            let hit = *c == '%' && !escaped;
            escaped = *c == '\\' && !escaped;
            hit
        });
        match cut {
            // El comentario se lleva también el salto de línea.
            Some((at, _)) => out.push_str(&line[..at]),
            None => out.push_str(line),
        }
    }
    out
}

impl Formula {
    /// ¿Dice algo que no se vea ya en el código? `$x$` o `$n = 3$` no.
    pub fn is_worth_drawing(&self) -> bool {
        self.body.contains(['\\', '^', '_'])
    }

    /// `size`: píxeles de una eme. `color`: rojo, verde y azul de 0 a 1.
    pub fn draw(&self, macros: &Macros, size: f32, color: [f32; 3]) -> Option<Drawing> {
        self.attempts().iter().find_map(|body| draw(&self.source(body, macros)?, self.inline, size, color))
    }

    /// El texto tal cual y, como mientras se escribe suele faltar algo, completado donde está el cursor.
    fn attempts(&self) -> Vec<String> {
        let (before, after) = self.body.split_at(self.caret);
        let mut all = vec![self.body.clone()];
        // `\alp` aún no es ninguna orden: también se prueba sin ella.
        let word = before.rfind('\\').filter(|at| before[at + 1..].chars().all(|c| c.is_ascii_alphabetic()));
        for before in [Some(before), word.map(|at| &before[..at])].into_iter().flatten() {
            let missing = missing(&format!("{before}{after}"));
            // `\frac{a` necesita además el segundo argumento, y `x^`, algo que elevar.
            let filled = missing.replace('}', "}{}");
            for end in [missing.clone(), filled.clone(), format!("{{}}{missing}"), format!("{{}}{filled}")] {
                all.push(format!("{before}{end}{after}"));
            }
        }
        all.dedup();
        all
    }

    /// Lo que se le da a RaTeX.
    fn source(&self, body: &str, macros: &Macros) -> Option<String> {
        let body = macros.expand(&without_comments(body))?;
        let body = clean(&body);
        if body.trim().is_empty() {
            return None;
        }
        let shown = self.environment.and_then(|name| ENVIRONMENTS.iter().find(|(n, _)| *n == name)).map_or("", |(_, s)| s);
        Some(match shown {
            "" => body,
            "array" => format!("\\begin{{array}}{{rcl}}{body}\\end{{array}}"),
            shown => format!("\\begin{{{shown}}}{body}\\end{{{shown}}}"),
        })
    }
}

/// Quita lo que no se ve en la fórmula y pone un hueco donde irá el número de una referencia.
fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while let Some(at) = text[i..].find('\\').map(|n| i + n) {
        out.push_str(&text[i..at]);
        let word = letters(&text[at + 1..]);
        let after = at + 1 + word.len();
        i = match word {
            "" => {
                let next = after + text[after..].chars().next().map_or(0, char::len_utf8);
                out.push_str(&text[at..next]);
                next
            }
            "nonumber" | "notag" | "displaybreak" | "allowdisplaybreaks" => after,
            "label" => group(text, after, '{').map_or(after, |(_, end)| end),
            "ref" | "cref" | "Cref" | "pageref" | "cite" | "eqref" => {
                out.push_str(if word == "eqref" { "\\text{(?)}" } else { "\\text{?}" });
                group(text, after, '{').map_or(after, |(_, end)| end)
            }
            _ => {
                out.push_str(&text[at..after]);
                after
            }
        };
    }
    out.push_str(&text[i..]);
    out
}

/// Lo que cierra las llaves y los `\left` que se han quedado abiertos.
fn missing(text: &str) -> String {
    let mut open = Vec::new();
    let mut i = 0;
    while let Some(c) = text[i..].chars().next() {
        if c == '\\' {
            let word = letters(&text[i + 1..]);
            match word {
                "left" => open.push("\\right."),
                "right" if open.last() == Some(&"\\right.") => {
                    open.pop();
                }
                _ => {}
            }
            i += 1 + if word.is_empty() { text[i + 1..].chars().next().map_or(0, char::len_utf8) } else { word.len() };
            continue;
        }
        match c {
            '{' => open.push("}"),
            '}' if open.last() == Some(&"}") => {
                open.pop();
            }
            _ => {}
        }
        i += c.len_utf8();
    }
    open.reverse();
    open.concat()
}

fn draw(source: &str, inline: bool, size: f32, [r, g, b]: [f32; 3]) -> Option<Drawing> {
    use ratex_types::{color::Color, math_style::MathStyle};
    // Un fallo de RaTeX no puede cerrar el editor.
    let list = std::panic::catch_unwind(|| {
        let nodes = ratex_parser::parser::parse(source).ok()?;
        let options = ratex_layout::LayoutOptions::default()
            .with_style(if inline { MathStyle::Text } else { MathStyle::Display })
            .with_color(Color { r, g, b, a: 1.0 });
        Some(ratex_layout::to_display_list(&ratex_layout::layout(&nodes, &options)))
    })
    .ok()??;
    let options = ratex_svg::SvgOptions {
        font_size: size.into(),
        // Algunas letras sobresalen un poco de su caja.
        padding: (size * 0.1).into(),
        stroke_width: (size * 0.04).into(),
        embed_glyphs: true,
        ..Default::default()
    };
    let around = |em: f64| (em * options.font_size + 2.0 * options.padding) as f32;
    let (width, height) = (around(list.width), around(list.total_height()));
    if list.items.is_empty() || !(1.0..20000.0).contains(&width) || !(1.0..20000.0).contains(&height) {
        return None;
    }
    let svg = ratex_svg::render_to_svg_with_color_syntax(&list, &options, ratex_svg::SvgColorSyntax::Rgb);
    // El tamaño va en puntos, que se agrandarían al dibujar.
    Some(Drawing { svg: svg.replacen("pt\"", "\"", 2), width, height })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El cursor va donde está la barra vertical `¦`.
    fn find(text: &str) -> Option<Formula> {
        let cursor = text.find('¦').unwrap();
        at(&text.replace('¦', ""), cursor)
    }

    fn body(text: &str) -> Option<String> {
        find(text).map(|f| f.body)
    }

    #[test]
    fn the_formula_around_the_cursor_is_found() {
        let some = |s: &str| Some(s.to_string());
        assert_eq!(body("sea $x^2¦$ y $y$"), some("x^2"));
        assert_eq!(body("sea $x^2$ y¦ $y$"), None);
        assert_eq!(body("sea $x^2$ y $y_1¦$"), some("y_1"));
        assert_eq!(body("sea $x$¦"), None);
        assert_eq!(body("cuesta 5\\$ y $a¦$"), some("a"));
        assert_eq!(body("% un $ suelto\n$a¦$"), some("a"));
        assert_eq!(body("un $ suelto\n\nY $a¦$ bien"), some("a"));
        assert_eq!(body("$$a\n+b¦$$"), some("a\n+b"));
        assert_eq!(body("\\[ a¦ \\] b"), some(" a "));
        assert_eq!(body("\\(á¦\\)"), some("á"));
        assert_eq!(body("$x \\text{ si $y$¦ } z$"), some("x \\text{ si $y$ } z"));
        // Sin cerrar, hasta el cursor.
        assert_eq!(body("sea $\\frac{a}{b¦ y más texto"), some("\\frac{a}{b"));
        assert_eq!(body("\\begin{align*}\na &= b¦\\\\\n\\end{align*}"), some("\na &= b\\\\\n"));
        assert_eq!(body("\\begin{equation}\n\\begin{split}a¦\\end{split}\n\\end{equation}"), some("\n\\begin{split}a\\end{split}\n"));
        assert_eq!(body("\\begin{itemize}\n\\item $a¦$\n\\end{itemize}"), some("a"));
        assert_eq!(body("\\begin{lstlisting}\necho $a_1¦ $b\n\\end{lstlisting}"), None);
        assert_eq!(body("\\begin{lstlisting}\n$a\n\\end{lstlisting}\n$b¦$"), None.or(some("b")));
    }

    #[test]
    fn it_knows_where_it_starts_and_ends() {
        let f = find("ño $x^2¦$ y").unwrap();
        assert_eq!(f.range, 4..9);
        assert!(f.is_worth_drawing());
        assert!(!find("$n = 3¦$").unwrap().is_worth_drawing());
    }

    #[test]
    fn own_commands_are_expanded() {
        let macros = Macros::read([r"
            \newcommand{\R}{\mathbb{R}}
            \newcommand\eps{\varepsilon} % \newcommand{\R}{mal}
            \newcommand*{\pd}[2][x]{\frac{\partial #2}{\partial #1}}
            \renewcommand{\vec}[1]{\mathbf{#1}}
            \def\pair#1#2{\langle #1, #2\rangle}
            \DeclareMathOperator*{\argmax}{arg\,max}
            \DeclarePairedDelimiter{\abs}{\lvert}{\rvert}
            \NewDocumentCommand{\der}{O{t} m}{\dot{#2}_{#1}}
            \newcommand{\deep}{\pd{\vec{f}}}
            \newcommand{\loop}{\loop}
        "]);
        let expand = |s| macros.expand(s).unwrap();
        assert_eq!(expand(r"x\in\R^n"), r"x\in\mathbb{R}^n");
        assert_eq!(expand(r"\eps x"), r"\varepsilon x");
        assert_eq!(expand(r"\pd{f} \pd[y]{g}"), r"\frac{\partial f}{\partial x} \frac{\partial g}{\partial y}");
        assert_eq!(expand(r"\vec v"), r"\mathbf{v}");
        assert_eq!(expand(r"\pair ab"), r"\langle a, b\rangle ");
        assert_eq!(expand(r"\argmax_x"), r"\operatorname*{arg\,max}_x");
        assert_eq!(expand(r"\abs*{x}"), r"\left\lvert x \right\rvert ");
        assert_eq!(expand(r"\der{q}\der[s]{q}"), r"\dot{q}_{t}\dot{q}_{s}");
        assert_eq!(expand(r"\deep"), r"\frac{\partial \mathbf{f}}{\partial x}");
        assert_eq!(expand(r"a \\ b \% ñ"), r"a \\ b \% ñ");
        assert_eq!(macros.expand(r"\loop"), None);
        assert_eq!(macros.expand(r"\pd"), None);
    }

    #[test]
    fn common_packages_are_understood() {
        let macros = Macros::read([r"\newcommand{\abs}[1]{<#1>}"]);
        let expand = |s| macros.expand(s).unwrap();
        assert_eq!(expand(r"\qty{5,5e3}{\kilo\metre\per\second\squared}"), r"5{,}5\times 10^{3}\,\mathrm{km\,s^{-2}}");
        assert_eq!(expand(r"\SI[a=b]{3}{m/s} x"), r"3\,\mathrm{m/s} x");
        assert_eq!(expand(r"\unit{\per\square\centi\metre}"), r"\mathrm{cm^{-2}}");
        assert_eq!(expand(r"\unit{\metre\tothe{4}}\ang{30}\num{1+-0.1}"), r"\mathrm{m^{4}}30^{\circ}1\pm 0.1");
        assert_eq!(expand(r"\dv{f}{x}"), r"\frac{\mathrm{d}f}{\mathrm{d}x}");
        // Manda la del documento.
        assert_eq!(expand(r"\abs{x}"), "<x>");
        for (name, params, _) in PACKAGES {
            let f = format!("${name}{}¦$", "{x}".repeat(*params)).replacen('$', "$\\", 1);
            assert!(name == &"xspace" || find(&f).unwrap().draw(&Macros::read([""]), 20.0, [0.0; 3]).is_some(), "{f}");
        }
        for (name, _) in UNITS {
            let f = format!("$\\qty{{2}}{{\\per\\{name}}}¦$");
            assert!(find(&f).unwrap().draw(&macros, 20.0, [0.0; 3]).is_some(), "{f}");
        }
    }

    #[test]
    fn the_projects_own_packages_are_read() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("mio.sty"), r"\newcommand{\R}{\mathbb{R}}").unwrap();
        let found = own_packages(folder.path(), &["% \\usepackage{no}\n\\usepackage[x]{amsmath, mio}", "\\usepackage"]);
        assert_eq!(found, [r"\newcommand{\R}{\mathbb{R}}"]);
    }

    #[test]
    fn only_the_definitions_are_read() {
        let text = "Hola\n% \\newcommand{\\a}{1}\n\\newcommand{\\b}[1]{\n  #1\n}\n\nAdiós $x$\n";
        assert_eq!(definitions(text), "% \\newcommand{\\a}{1}\n\\newcommand{\\b}[1]{\n  #1\n}\n");
        assert_eq!(definitions("Hola"), "");
        let macros = Macros::read([text]);
        assert_eq!(macros.expand("\\b{x}\\a").unwrap(), "\n  x\n\\a");
    }

    #[test]
    fn formulas_are_drawn() {
        let macros = Macros::read([r"\newcommand{\norm}[1]{\left\lVert #1\right\rVert}"]);
        let draws = |text: &str| find(text).unwrap().draw(&macros, 20.0, [1.0, 1.0, 1.0]);
        for text in [
            r"$\norm{x}¦$",
            r"\begin{align}¦ a &= b \label{eq:a} \\ &= c \nonumber \end{align}",
            r"\begin{eqnarray}¦ a &=& b \\ c &=& d \end{eqnarray}",
            r"\begin{multline*}¦ a \\ b \end{multline*}",
            r"\begin{alignat}{2}¦ a &= b &\quad c &= d \end{alignat}",
            r"\begin{flalign}¦ a &= b \end{flalign}",
            r"\begin{equation}¦ \begin{pmatrix}1&2\\3&4\end{pmatrix} \end{equation}",
            r"$\text{por \eqref{eq:a}, función}¦$",
            r"$\ce{2H2 + O2 -> 2H2O}¦$",
            // A medias.
            r"sea $\frac{a¦",
            r"sea $\left( \sqrt{x¦",
            r"sea $\norm{\frac{x_1¦$ y más",
            r"sea $\norm{\frac{x_1}{\al¦$ y más",
            r"\begin{align} a &= \frac{b¦ \\ &= \norm{c} \end{align}",
            r"$a^¦$",
            r"$\frac{a}{x^¦$",
        ] {
            let drawing = draws(text).unwrap_or_else(|| panic!("{text}"));
            assert!(drawing.svg.contains("<path") && !drawing.svg.contains("<text"), "{text}");
            assert!(drawing.width > 10.0 && drawing.height > 10.0);
        }
        // Lo que no se sabe dibujar no molesta.
        for text in [r"$\noexiste{x}¦$", r"$ ¦ $", r"$\frac¦$", r"$}{\right)¦$"] {
            assert!(draws(text).is_none(), "{text}");
        }
        let tall = |t: &str| draws(t).unwrap().height;
        assert!(tall(r"$\frac ab¦$") < tall(r"$$\frac ab¦$$"));
    }

    /// Escribir letra a letra, con el cursor en cualquier parte, no puede cerrar el editor.
    #[test]
    fn half_written_formulas_never_panic() {
        let text = "Año $\\frac{a}{\\sqrt{ñ}}$ y\n\\begin{align}\n x_1 &= \\left(\\text{sí}\\right) \\\\\n % € $\n\\end{align}\n\\newcommand{\\a}[1]{#1}\\def\\b#1{ñ}\\";
        for end in (0..=text.len()).filter(|i| text.is_char_boundary(*i)) {
            let part = &text[..end];
            let macros = Macros::read([part]);
            for cursor in (0..=end).filter(|i| part.is_char_boundary(*i)) {
                if let Some(f) = at(part, cursor) {
                    assert!(f.range.end <= end && part.is_char_boundary(f.range.end));
                    if end == text.len() || cursor == end {
                        f.draw(&macros, 20.0, [0.0; 3]);
                    }
                }
            }
        }
    }
}
