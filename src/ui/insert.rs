//! Lo que insertan los botones de la barra: calcula el texto y dónde queda el cursor.

use std::ops::Range;

use crate::core::fragments::{CARET, expand};
use crate::core::outline::strip_comment;

#[derive(Clone, Debug)]
pub enum Snippet {
    /// Rodea la selección. Si ya estaba rodeada, lo quita.
    Wrap(&'static str, &'static str),
    /// Va en sus propias líneas. `|` es el cursor y recibe la selección.
    Block(String),
    /// Una línea propia encima de la del cursor, con la misma sangría.
    Above(&'static str),
    /// Un fragmento propio, donde está el cursor. `@@` es el cursor y recibe la selección.
    Text(String),
    /// Una línea de lista por cada línea seleccionada.
    List(&'static str),
}

/// Si la selección queda fuera del cuerpo del documento, el final de este. Los capítulos no tienen «fuera».
pub fn inside_body(text: &str, selection: Range<usize>) -> Range<usize> {
    let find = |needle: &str| -> Option<usize> {
        let mut at = 0;
        text.split_inclusive('\n').find_map(|line| {
            let here = strip_comment(line).find(needle).map(|i| at + i);
            at += line.len();
            here
        })
    };
    let begin = find("\\begin{document}").map_or(0, |i| i + "\\begin{document}".len());
    let end = find("\\end{document}").unwrap_or(text.len());
    if selection.start >= begin && selection.end <= end || end < begin {
        return selection;
    }
    // Lo último del cuerpo suele ser la bibliografía, y nada va detrás.
    let last = ["\\bibliographystyle{", "\\bibliography{", "\\printbibliography"].into_iter().filter_map(find);
    let place = last.filter(|i| (begin..end).contains(i)).min().unwrap_or(end);
    place..place
}

/// Devuelve qué trozo del texto sustituir, por qué, y la selección resultante.
pub fn apply(text: &str, selection: Range<usize>, snippet: &Snippet) -> (Range<usize>, String, Range<usize>) {
    let selected = &text[selection.clone()];
    match snippet {
        Snippet::Wrap(open, close) => {
            // Los espacios y saltos de los extremos se quedan fuera de las llaves.
            let lead = selected.len() - selected.trim_start().len();
            let selection = if selected.trim().is_empty() {
                selection
            } else {
                selection.start + lead..selection.start + selected.trim_end().len()
            };
            let selected = &text[selection.clone()];
            // LaTeX no admite un párrafo nuevo dentro de `\\textbf{…}`: se rodea cada uno.
            if selected.lines().any(|l| l.trim().is_empty()) && !selected.is_empty() {
                let mut out = String::new();
                let mut block = String::new();
                for line in selected.split_inclusive('\n').chain(["\n"]) {
                    if !line.trim().is_empty() {
                        block.push_str(line);
                        continue;
                    }
                    let body = block.trim_end();
                    if !body.is_empty() {
                        out.push_str(&format!("{open}{body}{}{close}{}", after_comment(body), &block[body.len()..]));
                    }
                    block.clear();
                    out.push_str(line);
                }
                out.pop();
                let end = selection.start + out.len();
                return (selection.clone(), out, selection.start..end);
            }
            if let Some(inner) = selected.strip_prefix(open).and_then(|s| s.strip_suffix(close)) {
                let end = selection.start + inner.len();
                return (selection.clone(), inner.to_string(), selection.start..end);
            }
            let outer = selection.start.checked_sub(open.len())..Some(selection.end + close.len());
            if let (Some(start), Some(end)) = (outer.start, outer.end) {
                if !selected.is_empty()
                    && text.get(start..selection.start) == Some(*open)
                    && text.get(selection.end..end) == Some(*close)
                {
                    return (start..end, selected.to_string(), start..start + selected.len());
                }
            }
            let start = selection.start + open.len();
            (selection.clone(), format!("{open}{selected}{}{close}", after_comment(selected)), start..start + selected.len())
        }
        Snippet::Above(start) => {
            let line = text[..selection.start].rfind('\n').map_or(0, |i| i + 1);
            let indent: String = text[line..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            let caret = line + indent.len() + start.len();
            (line..line, format!("{indent}{start}\n"), caret..caret)
        }
        Snippet::Text(body) => {
            let line = text[..selection.start].rfind('\n').map_or(0, |i| i + 1);
            let indent: String = text[line..selection.start].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            let (mut out, back) = expand(body, &indent);
            let at = out.len() - back;
            let kept = if body.contains(CARET) { selected } else { "" };
            out.insert_str(at, kept);
            let start = selection.start + at;
            (selection, out, start..start + kept.len())
        }
        Snippet::Block(body) => block(text, selection.clone(), body, selected),
        Snippet::List(environment) => {
            let items: Vec<String> =
                selected.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| format!("\\item {l}")).collect();
            let items = if items.is_empty() { "\\item ".to_string() } else { items.join("\n  ") };
            block(text, selection, &format!("\\begin{{{environment}}}\n  {items}|\n\\end{{{environment}}}"), "")
        }
    }
}

/// Tras un comentario, la llave de cierre tiene que ir en otra línea o quedaría comentada.
fn after_comment(text: &str) -> &'static str {
    let last = text.lines().last().unwrap_or("");
    if strip_comment(last).len() < last.len() { "\n" } else { "" }
}

fn block(text: &str, selection: Range<usize>, body: &str, selected: &str) -> (Range<usize>, String, Range<usize>) {
    let line_start = text[..selection.start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[selection.end..].find('\n').map_or(text.len(), |i| selection.end + i);
    let before = &text[line_start..selection.start];
    let after = &text[selection.end..line_end];
    let indent: String = before.chars().take_while(|c| *c == ' ' || *c == '\t').collect();

    let mut out = String::new();
    if !before.trim().is_empty() {
        out.push('\n');
        out.push_str(&indent);
    }
    let body = body.replace('\n', &format!("\n{indent}"));
    let (head, tail) = body.split_once('|').unwrap_or((&body, ""));
    out.push_str(head);
    let start = selection.start + out.len();
    out.push_str(selected);
    let end = selection.start + out.len();
    out.push_str(tail);
    if !after.trim().is_empty() {
        out.push('\n');
        out.push_str(&indent);
    }
    (selection, out, start..end)
}

pub fn figure(path: &str) -> String {
    let label = path.rsplit('/').next().unwrap_or(path).split('.').next().unwrap_or("");
    format!(
        "\\begin{{figure}}[htbp]\n  \\centering\n  \\includegraphics[width=0.8\\textwidth]{{{path}}}\n  \\caption{{|}}\n  \\label{{fig:{label}}}\n\\end{{figure}}"
    )
}

/// (se ve, se escribe, nombre)
pub const SYMBOLS: &[(&str, &str, &str)] = &[
    ("α", "\\alpha", "alfa"),
    ("β", "\\beta", "beta"),
    ("γ", "\\gamma", "gamma"),
    ("δ", "\\delta", "delta"),
    ("ε", "\\varepsilon", "épsilon"),
    ("θ", "\\theta", "zeta"),
    ("λ", "\\lambda", "lambda"),
    ("μ", "\\mu", "mu"),
    ("π", "\\pi", "pi"),
    ("ρ", "\\rho", "ro"),
    ("σ", "\\sigma", "sigma"),
    ("τ", "\\tau", "tau"),
    ("φ", "\\varphi", "fi"),
    ("ω", "\\omega", "omega"),
    ("Δ", "\\Delta", "delta mayúscula"),
    ("Σ", "\\Sigma", "sigma mayúscula"),
    ("Ω", "\\Omega", "omega mayúscula"),
    ("∑", "\\sum_{i=1}^{n}", "sumatorio"),
    ("∏", "\\prod_{i=1}^{n}", "productorio"),
    ("∫", "\\int_{a}^{b}", "integral"),
    ("√", "\\sqrt{x}", "raíz"),
    ("½", "\\frac{a}{b}", "fracción"),
    ("∂", "\\partial", "derivada parcial"),
    ("∇", "\\nabla", "nabla"),
    ("∞", "\\infty", "infinito"),
    ("×", "\\times", "por"),
    ("·", "\\cdot", "punto"),
    ("±", "\\pm", "más menos"),
    ("≤", "\\leq", "menor o igual"),
    ("≥", "\\geq", "mayor o igual"),
    ("≠", "\\neq", "distinto"),
    ("≈", "\\approx", "aproximado"),
    ("∈", "\\in", "pertenece"),
    ("⊂", "\\subset", "subconjunto"),
    ("∪", "\\cup", "unión"),
    ("∩", "\\cap", "intersección"),
    ("∀", "\\forall", "para todo"),
    ("∃", "\\exists", "existe"),
    ("→", "\\to", "flecha"),
    ("⇒", "\\Rightarrow", "implica"),
];

/// ¿Está el cursor dentro de una fórmula? Si no, los símbolos necesitan `$…$`.
pub fn in_math(before: &str) -> bool {
    const BLOCKS: &[&str] = &["equation", "align", "gather", "multline", "math", "displaymath"];
    // Una línea en blanco cierra cualquier fórmula en línea.
    let paragraph = before.rsplit("\n\n").next().unwrap_or(before);
    // Los de un comentario no cuentan.
    let paragraph = &paragraph.lines().map(strip_comment).collect::<Vec<_>>().join("\n");
    let clean = paragraph.replace("\\\\", "").replace("\\$", "");
    if clean.matches("$$").count() % 2 == 1 || clean.replace("$$", "").matches('$').count() % 2 == 1 {
        return true;
    }
    let open = |a: &str, b: &str| paragraph.rfind(a).is_some_and(|i| paragraph.rfind(b).is_none_or(|j| j < i));
    if open("\\[", "\\]") || open("\\(", "\\)") {
        return true;
    }
    BLOCKS.iter().any(|name| {
        ["", "*"].iter().any(|star| {
            let begin = before.rfind(&format!("\\begin{{{name}{star}}}"));
            let end = before.rfind(&format!("\\end{{{name}{star}}}"));
            begin.is_some_and(|b| end.is_none_or(|e| e < b))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `<…>` marca la selección, antes y después.
    fn run(marked: &str, snippet: Snippet) -> String {
        let start = marked.find('<').unwrap();
        let end = marked.find('>').unwrap() - 1;
        let text = marked.replacen(['<', '>'], "", 2);
        let (range, new, selection) = apply(&text, start..end, &snippet);
        let mut out = format!("{}{new}{}", &text[..range.start], &text[range.end..]);
        out.insert(selection.end, '>');
        out.insert(selection.start, '<');
        out
    }

    const BOLD: Snippet = Snippet::Wrap("\\textbf{", "}");

    #[test]
    fn bold_toggles() {
        assert_eq!(run("a <b> c", BOLD), "a \\textbf{<b>} c");
        assert_eq!(run("a \\textbf{<b>} c", BOLD), "a <b> c");
        assert_eq!(run("a <\\textbf{b}> c", BOLD), "a <b> c");
        assert_eq!(run("ñ<>", BOLD), "ñ\\textbf{<>}");
        assert_eq!(run("<uno % dos>\n", BOLD), "\\textbf{<uno % dos>\n}\n");
        assert_eq!(run("a< b\n>c", BOLD), "a \\textbf{<b>}\nc");
        assert_eq!(run("<uno\ndos\n\ntres\n>fin", BOLD), "<\\textbf{uno\ndos}\n\n\\textbf{tres}>\nfin");
    }

    #[test]
    fn blocks_get_their_own_lines() {
        let eq = || Snippet::Block("\\begin{x}\n  |\n\\end{x}".into());
        assert_eq!(run("  hola <>mundo", eq()), "  hola \n  \\begin{x}\n    <>\n  \\end{x}\n  mundo");
        assert_eq!(run("<>\n", eq()), "\\begin{x}\n  <>\n\\end{x}\n");
        assert_eq!(run("<uno\n dos>", Snippet::List("itemize")), "\\begin{itemize}\n  \\item uno\n  \\item dos<>\n\\end{itemize}");
    }

    #[test]
    fn own_fragments_go_where_the_caret_is() {
        assert_eq!(run("  ho<x>la", Snippet::Text("a{@@}\nb".into())), "  hoa{<x>}\n  bla");
        assert_eq!(run("ho<x>la", Snippet::Text("ab".into())), "hoab<>la");
    }

    #[test]
    fn detects_formulas() {
        assert!(in_math("sea $x + "));
        assert!(!in_math("sea $x$ y cuesta 5\\$ "));
        assert!(in_math("\\begin{align*}\n a &= "));
        assert!(!in_math("\\begin{equation}\nx\n\\end{equation}\nluego "));
        assert!(in_math("\\[ a"));
        assert!(!in_math("\\[ a \\] y"));
        assert!(in_math("$$\nx = "));
        assert!(!in_math("$$\nx\n$$\nfuera "));
        assert!(!in_math("Coste % vale $5\naquí"));
    }

    #[test]
    fn blocks_go_inside_the_document() {
        let text = "\\documentclass{article}\n\\begin{document}\nHola\n% \\end{document}\n\\end{document}\n";
        let end = text.rfind("\\end{document}").unwrap();
        assert_eq!(inside_body(text, 0..0), end..end);
        assert_eq!(inside_body(text, text.len()..text.len()), end..end);
        let hello = text.find("Hola").unwrap();
        assert_eq!(inside_body(text, hello..hello + 4), hello..hello + 4);
        assert_eq!(inside_body("\\chapter{a}\n", 0..0), 0..0);
        let text = "\\begin{document}\nHola\n\\bibliographystyle{plain}\n\\bibliography{a}\n\\end{document}\n";
        assert_eq!(inside_body(text, 0..0).start, text.find("\\bibliographystyle").unwrap());
    }
}
