//! Tablas: leer un `tabular` del documento, editarlo como una hoja de cálculo y volver a escribirlo.
//! Lo que no se sabe representar sin perder nada no se toca.

use std::ops::Range;

use super::i18n::t;
use super::outline::strip_comment;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    /// Tres líneas finas, como en los libros (`booktabs`).
    #[default]
    Book,
    Grid,
    Plain,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    /// Texto tal como se ve; se escapa al escribirlo.
    pub cells: Vec<Vec<String>>,
    /// Una por columna: `l`, `c`, `r`, `X` o lo que trajera, como `p{3cm}`.
    pub aligns: Vec<String>,
    pub style: Style,
    /// Con una línea debajo de la primera fila.
    pub header: bool,
}

impl Table {
    pub fn new(rows: usize, columns: usize) -> Self {
        let (rows, columns) = (rows.max(1), columns.max(1));
        let aligns = (0..columns).map(|_| "l".to_string()).collect();
        Self { cells: vec![vec![String::new(); columns]; rows], aligns, style: Style::Book, header: true }
    }

    pub fn rows(&self) -> usize {
        self.cells.len()
    }

    pub fn columns(&self) -> usize {
        self.aligns.len()
    }

    pub fn insert_row(&mut self, at: usize) {
        let columns = self.columns();
        self.cells.insert(at.min(self.rows()), vec![String::new(); columns]);
    }

    pub fn insert_column(&mut self, at: usize) {
        let at = at.min(self.columns());
        self.cells.iter_mut().for_each(|row| row.insert(at, String::new()));
        self.aligns.insert(at, "l".into());
    }

    pub fn remove_row(&mut self, at: usize) {
        if self.rows() > 1 && at < self.rows() {
            self.cells.remove(at);
        }
    }

    pub fn remove_column(&mut self, at: usize) {
        if self.columns() > 1 && at < self.columns() {
            self.cells.iter_mut().for_each(|row| drop(row.remove(at)));
            self.aligns.remove(at);
        }
    }

    /// Coloca un bloque pegado desde esa celda, agrandando la tabla si no cabe.
    pub fn fill(&mut self, row: usize, column: usize, block: &[Vec<String>]) {
        let blank = self.cells.iter().flatten().all(String::is_empty);
        let wide = block.iter().map(Vec::len).max().unwrap_or(0);
        while self.columns() < column + wide {
            self.insert_column(self.columns());
        }
        while self.rows() < row + block.len() {
            self.insert_row(self.rows());
        }
        if blank && row == 0 && column == 0 {
            // Una tabla vacía toma la forma de lo pegado.
            self.cells.truncate(block.len().max(1));
            while self.columns() > wide.max(1) {
                self.remove_column(self.columns() - 1);
            }
        }
        for (r, line) in block.iter().enumerate() {
            for (c, cell) in line.iter().enumerate() {
                self.cells[row + r][column + c] = cell.clone();
            }
        }
        // Las cifras se comparan mejor a la derecha.
        for c in column..column + wide {
            if self.aligns[c] == "l" && self.is_numeric(c) {
                self.aligns[c] = "r".into();
            }
        }
    }

    fn is_numeric(&self, column: usize) -> bool {
        let first = usize::from(self.header && self.rows() > 1);
        let mut values = self.cells[first..].iter().map(|row| row[column].trim()).filter(|v| !v.is_empty()).peekable();
        values.peek().is_some()
            && values.all(|v| {
                v.chars().any(|c| c.is_ascii_digit())
                    && v.chars().all(|c| c.is_ascii_digit() || c.is_whitespace() || ".,-+%€$−".contains(c))
            })
    }

    pub fn packages(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.style == Style::Book {
            out.push("booktabs");
        }
        if self.fits_page() {
            out.push("tabularx");
        }
        out
    }

    /// Alguna columna reparte su texto en varias líneas para que la tabla quepa en la página.
    fn fits_page(&self) -> bool {
        self.aligns.iter().any(|a| a == "X")
    }

    pub fn write(&self, indent: &str) -> String {
        let spec = if self.style == Style::Grid {
            format!("|{}|", self.aligns.join("|"))
        } else {
            self.aligns.concat()
        };
        let (name, width) = if self.fits_page() { ("tabularx", "{\\textwidth}") } else { ("tabular", "") };
        let cells: Vec<Vec<String>> = self.cells.iter().map(|row| row.iter().map(|c| escape(c)).collect()).collect();
        // En el código, las columnas también quedan alineadas.
        let widths: Vec<usize> = (0..self.columns())
            .map(|c| cells.iter().map(|row| row[c].chars().count()).filter(|n| *n <= 30).max().unwrap_or(0))
            .collect();
        let mut out = format!("\\begin{{{name}}}{width}{{{spec}}}\n");
        let rule = |out: &mut String, name: &str| out.push_str(&format!("{indent}  \\{name}\n"));
        match self.style {
            Style::Book => rule(&mut out, "toprule"),
            Style::Grid => rule(&mut out, "hline"),
            Style::Plain => {}
        }
        for (r, row) in cells.iter().enumerate() {
            let line: Vec<String> = row.iter().zip(&widths).map(|(cell, w)| format!("{cell:w$}", w = *w)).collect();
            out.push_str(&format!("{indent}  {} \\\\\n", line.join(" & ").trim_end()));
            match self.style {
                Style::Grid => rule(&mut out, "hline"),
                Style::Book if r == 0 && self.header && self.rows() > 1 => rule(&mut out, "midrule"),
                Style::Plain if r == 0 && self.header && self.rows() > 1 => rule(&mut out, "hline"),
                _ => {}
            }
        }
        if self.style == Style::Book {
            rule(&mut out, "bottomrule");
        }
        out.push_str(&format!("{indent}\\end{{{name}}}"));
        out
    }

    /// Con su título y su etiqueta, para ponerla en el documento.
    pub fn write_float(&self, caption: &str) -> String {
        let caption = caption.trim();
        let label = super::project::slug(caption);
        let label: String = label.chars().take(40).collect();
        format!(
            "\\begin{{table}}[htbp]\n  \\centering\n  \\caption{{{}}}\n  \\label{{tab:{}}}\n  {}\n\\end{{table}}",
            escape(caption),
            label.trim_end_matches('-'),
            self.write("  ")
        )
    }
}

/// Lo que se escribe en una celda puede llevar órdenes y fórmulas, pero no romper la tabla.
fn escape(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut previous = ' ';
    let dollars = text
        .chars()
        .filter(|c| {
            let hit = *c == '$' && previous != '\\';
            previous = *c;
            hit
        })
        .count();
    let (mut out, mut math, mut before) = (String::with_capacity(text.len()), false, ' ');
    for c in text.chars() {
        let escaped = before == '\\';
        match c {
            _ if escaped => out.push(c),
            '$' if dollars % 2 == 1 => out.push_str("\\$"),
            '$' => {
                math = !math;
                out.push(c);
            }
            '&' | '%' | '#' => {
                out.push('\\');
                out.push(c);
            }
            '_' if !math => out.push_str("\\_"),
            '^' if !math => out.push_str("\\textasciicircum{}"),
            _ => out.push(c),
        }
        // «\\» son dos: la segunda no escapa lo siguiente.
        before = if escaped && c == '\\' { ' ' } else { c };
    }
    if before == '\\' {
        out.push(' ');
    }
    let mut depth = 0i32;
    let balanced = out.chars().all(|c| {
        depth += (c == '{') as i32 - (c == '}') as i32;
        depth >= 0
    }) && depth == 0;
    // Dos barras acabarían la fila antes de tiempo.
    let out = out.replace("\\\\", "\\newline ");
    if balanced { out } else { out.replace('{', "\\{").replace('}', "\\}") }
}

fn unescape(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    text.replace("\\&", "&").replace("\\%", "%").replace("\\#", "#").replace("\\_", "_").replace("\\textasciicircum{}", "^")
}

/// La tabla en la que está el cursor: qué trozo ocupa y su contenido, o por qué no se puede editar aquí.
pub fn at(text: &str, cursor: usize) -> Option<(Range<usize>, Result<Table, &'static str>)> {
    // También vale estar en el título o la etiqueta, si solo hay una.
    let around = environment(text, cursor, &["table", "table*"]);
    let range = environment(text, cursor, &["tabular", "tabularx", "tabular*", "longtable"]).or_else(|| {
        let outer = around?;
        let inner = &text[outer.clone()];
        let mut found = inner.match_indices("\\begin{tabular").map(|(i, _)| outer.start + i + 1);
        let first = found.next()?;
        if found.next().is_some() {
            return None;
        }
        environment(text, first, &["tabular", "tabularx", "tabular*"])
    })?;
    Some((range.clone(), read(&text[range])))
}

/// El entorno más interior de esos nombres que contiene la posición.
fn environment(text: &str, cursor: usize, names: &[&str]) -> Option<Range<usize>> {
    let mut open: Vec<(usize, &str)> = Vec::new();
    let mut best: Option<Range<usize>> = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let code = strip_comment(line);
        let mut from = 0;
        while let Some(i) = code[from..].find('\\').map(|i| from + i) {
            from = i + 1;
            for (word, begins) in [("\\begin{", true), ("\\end{", false)] {
                let Some(rest) = code[i..].strip_prefix(word) else { continue };
                let Some(name) = rest.split_once('}').and_then(|(n, _)| names.iter().find(|x| **x == n)) else { continue };
                if begins {
                    open.push((offset + i, name));
                } else if let Some(at) = open.iter().rposition(|(_, n)| n == name) {
                    let range = open[at].0..offset + i + word.len() + name.len() + 1;
                    open.truncate(at);
                    let smaller = best.as_ref().is_none_or(|b| range.len() < b.len());
                    if range.start <= cursor && cursor <= range.end && smaller {
                        best = Some(range);
                    }
                }
            }
            if code[from..].starts_with('\\') {
                from += 1;
            }
        }
        offset += line.len();
    }
    best
}

/// Desde una `{`, lo de dentro y lo que sigue a su pareja.
fn group(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start();
    let mut depth = 0;
    let mut skip = false;
    if !text.starts_with('{') {
        return None;
    }
    for (i, c) in text.char_indices() {
        match c {
            _ if skip => skip = false,
            '\\' => skip = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&text[1..i], &text[i + 1..]));
                }
            }
            _ => {}
        }
    }
    None
}

fn read(source: &str) -> Result<Table, &'static str> {
    let special = || t("Esta tabla usa opciones que el editor no conoce (celdas combinadas, líneas sueltas, comentarios…). Edítala en el código para no perderlas.");
    if source.lines().any(|l| strip_comment(l).trim_end_matches(['\n', '\r']) != l.trim_end_matches(['\n', '\r'])) {
        return Err(special());
    }
    let (name, rest) = group(source.strip_prefix("\\begin").ok_or_else(special)?).ok_or_else(special)?;
    let rest = match name {
        "tabular" => rest,
        "tabularx" => match group(rest) {
            Some(("\\textwidth" | "\\linewidth", rest)) => rest,
            _ => return Err(special()),
        },
        _ => return Err(special()),
    };
    let (spec, rest) = group(rest).ok_or_else(special)?;
    let end = format!("\\end{{{name}}}");
    let body = rest.strip_suffix(end.as_str()).ok_or_else(special)?;

    let (mut aligns, mut pipes, mut left) = (Vec::new(), 0, spec);
    loop {
        left = left.trim_start();
        let Some(c) = left.chars().next() else { break };
        left = &left[c.len_utf8()..];
        match c {
            '|' => pipes += 1,
            'l' | 'c' | 'r' | 'X' => aligns.push(c.to_string()),
            'p' | 'm' | 'b' => {
                let (width, after) = group(left).ok_or_else(special)?;
                aligns.push(format!("{c}{{{width}}}"));
                left = after;
            }
            _ => return Err(special()),
        }
    }
    if aligns.is_empty() || pipes != 0 && pipes != aligns.len() + 1 {
        return Err(special());
    }

    // Se recorre una vez: las líneas horizontales solo cuentan al principio de una fila.
    let (mut cells, mut row, mut cell) = (Vec::new(), Vec::new(), String::new());
    let mut rules: Vec<(usize, &str)> = Vec::new();
    let (mut depth, mut left) = (0, body);
    while let Some(c) = left.chars().next() {
        if row.is_empty() && cell.trim().is_empty() {
            let start = left.trim_start();
            if let Some(rule) = ["\\toprule", "\\midrule", "\\bottomrule", "\\hline"].into_iter().find(|r| {
                start.strip_prefix(r).is_some_and(|after| !after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '['))
            }) {
                rules.push((cells.len(), rule));
                left = &start[rule.len()..];
                continue;
            }
        }
        if c == '\\' {
            if let Some(after) = left.strip_prefix("\\\\") {
                if depth > 0 || after.starts_with('*') || after.trim_start().starts_with('[') {
                    return Err(special());
                }
                row.push(std::mem::take(&mut cell));
                cells.push(std::mem::take(&mut row));
                left = after;
                continue;
            }
            let word: String = left[1..].chars().take_while(|c| c.is_ascii_alphabetic()).collect();
            let unknown = ["multicolumn", "multirow", "cline", "cmidrule", "begin", "end", "tabularnewline", "hline", "midrule",
                "toprule", "bottomrule", "addlinespace", "rowcolor", "cellcolor", "noalign", "hhline", "arrayrulecolor", "verb"];
            if unknown.contains(&word.as_str()) {
                return Err(special());
            }
            let take = 1 + left[1..].chars().next().map_or(0, char::len_utf8);
            cell.push_str(&left[..take]);
            left = &left[take..];
            continue;
        }
        match c {
            '&' if depth == 0 => row.push(std::mem::take(&mut cell)),
            _ => {
                depth += (c == '{') as i32 - (c == '}') as i32;
                cell.push(c);
            }
        }
        left = &left[c.len_utf8()..];
    }
    if !row.is_empty() || !cell.trim().is_empty() {
        row.push(cell);
        cells.push(row);
    }
    if cells.is_empty() || cells.iter().any(|row| row.len() > aligns.len()) {
        return Err(special());
    }

    let rows = cells.len();
    let has = |at: usize, name: &str| rules.contains(&(at, name));
    let (style, header) = match rules.len() {
        0 if pipes == 0 => (Style::Plain, false),
        1 if pipes == 0 && has(1, "\\hline") && rows > 1 => (Style::Plain, true),
        2 if pipes == 0 && has(0, "\\toprule") && has(rows, "\\bottomrule") => (Style::Book, false),
        3 if pipes == 0 && has(0, "\\toprule") && has(1, "\\midrule") && rows > 1 && has(rows, "\\bottomrule") => (Style::Book, true),
        n if pipes > 0 && n == rows + 1 && (0..=rows).all(|r| has(r, "\\hline")) => (Style::Grid, false),
        _ => return Err(special()),
    };
    let columns = aligns.len();
    let cells = cells
        .into_iter()
        .map(|mut row| {
            row.resize(columns, String::new());
            row.iter().map(|c| unescape(c)).collect()
        })
        .collect();
    Ok(Table { cells, aligns, style, header })
}

/// Un bloque copiado de una hoja de cálculo: celdas separadas por tabuladores, con comillas si llevan saltos.
pub fn from_sheet(text: &str) -> Vec<Vec<String>> {
    let text = text.replace("\r\n", "\n");
    let (mut rows, mut row, mut cell) = (Vec::new(), Vec::new(), String::new());
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() && closes(chars.clone()) => quoted = true,
            '\t' if !quoted => row.push(std::mem::take(&mut cell)),
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            '\n' => cell.push(' '),
            _ => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    let wide = rows.iter().map(Vec::len).max().unwrap_or(0);
    for row in &mut rows {
        row.resize(wide, String::new());
        row.iter_mut().for_each(|c| *c = c.trim().to_string());
    }
    rows
}

/// Unas comillas que abren celda se cierran justo antes de un tabulador, un salto o el final.
fn closes(mut rest: std::iter::Peekable<std::str::Chars>) -> bool {
    while let Some(c) = rest.next() {
        if c == '"' {
            match rest.peek() {
                Some('"') => drop(rest.next()),
                None | Some('\t' | '\n') => return true,
                _ => return false,
            }
        }
    }
    false
}

/// Lo que se pega en el editor, ¿viene de una hoja de cálculo? El código con sangría no cuenta.
pub fn looks_like_sheet(text: &str) -> bool {
    let text = text.trim_end_matches(['\n', '\r']);
    if !text.contains('\t') || !text.contains('\n') || text.len() > 200_000 || text.contains(['\\', '{', '}']) {
        return false;
    }
    let tabs = |line: &str| line.matches('\t').count();
    let rows = from_sheet(text);
    let same = text.contains('"') || text.lines().all(|l| tabs(l) == tabs(text.lines().next().unwrap_or("")));
    same && rows.len() > 1 && rows[0].len() > 1 && rows.iter().any(|r| !r[0].is_empty()) && rows.iter().any(|r| r.iter().filter(|c| !c.is_empty()).count() > 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(rows: &[&[&str]]) -> Vec<Vec<String>> {
        rows.iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect()
    }

    #[test]
    fn every_style_survives_a_round_trip() {
        for style in [Style::Book, Style::Grid, Style::Plain] {
            for header in [true, false] {
                let mut table = Table::new(3, 3);
                table.fill(0, 0, &cells(&[&["Cosa & más", "Precio", "x_1"], &["100 %", "2,50", "$a_1$"], &["\\textbf{Fin}", "", "#3"]]));
                table.aligns = vec!["l".into(), "r".into(), "p{3cm}".into()];
                (table.style, table.header) = (style, header && style != Style::Grid);
                let text = format!("Hola\n\\begin{{table}}\n  \\caption{{a}}\n  {}\n\\end{{table}}\n", table.write("  "));
                let (range, found) = at(&text, text.find("caption").unwrap()).unwrap();
                assert_eq!(found.unwrap(), table, "{text}");
                assert!(text[range.clone()].starts_with("\\begin{tabular}") && text[range].ends_with("\\end{tabular}"));
            }
        }
    }

    #[test]
    fn long_text_fits_the_page() {
        let mut table = Table::new(2, 2);
        table.aligns[1] = "X".into();
        let text = table.write("");
        assert!(text.starts_with("\\begin{tabularx}{\\textwidth}{lX}"), "{text}");
        assert_eq!(table.packages(), ["booktabs", "tabularx"]);
        assert_eq!(at(&text, 3).unwrap().1.unwrap(), table);
    }

    #[test]
    fn special_tables_are_left_alone() {
        for body in ["\\multicolumn{2}{c}{a} \\\\", "a & b \\\\[2pt]", "a & b \\\\ % nota", "a & b \\\\ c & d \\\\ \\hline e & f \\\\", "a & b & c \\\\"] {
            let text = format!("\\begin{{tabular}}{{ll}}\n{body}\n\\end{{tabular}}");
            assert!(at(&text, 5).unwrap().1.is_err(), "{body}");
        }
        assert!(at("\\begin{tabular}{l@{ }r}a&b\\\\\\end{tabular}", 5).unwrap().1.is_err());
        assert!(at("% \\begin{tabular}{l}\na\n% \\end{tabular}", 21).is_none());
        assert!(at("Hola", 2).is_none());
    }

    #[test]
    fn cells_cannot_break_the_table() {
        for (typed, written) in [
            ("5 $", "5 \\$"),
            ("a & b", "a \\& b"),
            ("a \\& b", "a \\& b"),
            ("$x^2$ y^2", "$x^2$ y\\textasciicircum{}2"),
            ("a } b", "a \\} b"),
            ("a\nb", "a b"),
            ("fin\\", "fin\\ "),
            ("\\alpha", "\\alpha"),
            ("a \\\\ b", "a \\newline  b"),
        ] {
            assert_eq!(escape(typed), written, "{typed}");
        }
    }

    #[test]
    fn spreadsheets_are_pasted() {
        let text = "Producto\tPrecio\r\n\"Dos\nlíneas\"\t1,5\r\nPantalla 24\"\t\"dice \"\"hola\"\"\"\r\n";
        assert_eq!(from_sheet(text), cells(&[&["Producto", "Precio"], &["Dos líneas", "1,5"], &["Pantalla 24\"", "dice \"hola\""]]));
        assert!(looks_like_sheet(text) && looks_like_sheet("a\tb\n1\t2"));
        assert!(!looks_like_sheet("\tif x:\n\t\treturn") && !looks_like_sheet("\ta\n\tb") && !looks_like_sheet("a\tb"));
        assert!(!looks_like_sheet("\\begin{x}\ta\n\\end\tb"));

        let mut table = Table::new(3, 3);
        table.fill(0, 0, &from_sheet("Mes\tVentas\nEnero\t1.200,50 €\nFebrero\t−3"));
        assert_eq!((table.rows(), table.columns(), table.aligns.concat()), (3, 2, "lr".into()));
        table.fill(2, 1, &from_sheet("a\tb\nc\td"));
        assert_eq!((table.rows(), table.columns()), (4, 3));
        assert_eq!(table.cells[3], ["", "c", "d"]);
    }

    #[test]
    fn new_tables_get_a_label() {
        let text = Table::new(2, 2).write_float("Ventas de 2026 & más");
        assert!(text.contains("\\caption{Ventas de 2026 \\& más}") && text.contains("\\label{tab:ventas-de-2026-mas}"), "{text}");
    }

    #[test]
    fn unfinished_text_never_panics() {
        let text = "\\begin{table}\\begin{tabular}{l|ñ}\\\\ á & \\ñ {\\end{tabular}\\end{table}\\begin{tabularx}{\\textwidth}{X}a\\end{tabularx}";
        for (end, _) in text.char_indices() {
            for (start, _) in text[..end].char_indices().step_by(3) {
                for cursor in [0, (end - start) / 2] {
                    let _ = at(&text[start..end], cursor);
                }
            }
        }
    }
}
