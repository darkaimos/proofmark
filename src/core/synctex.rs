//! SyncTeX: relaciona cada punto del PDF con su línea del código, y al revés.
//!
//! Tectonic no trae la utilidad `synctex`, así que el archivo se lee aquí.

use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use super::i18n::tf;

/// Puntos TeX escalados que hay en un punto PDF (1/72 de pulgada).
const SP_PER_BP: f64 = 65781.76;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    /// Empieza en 0.
    pub page: usize,
    /// En puntos PDF desde la esquina superior izquierda.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy)]
struct Node {
    page: u32,
    tag: u32,
    line: u32,
    x: f32,
    y: f32,
    /// Índice de la caja horizontal que lo contiene.
    parent: u32,
}

#[derive(Clone, Copy)]
struct HBox {
    page: u32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    depth: f32,
    /// Caja horizontal que contiene a esta, si la hay.
    parent: Option<u32>,
}

/// Una caja más alta que esto ya no es una línea, sino una página o una columna.
const MAX_LINE: f32 = 60.0;

#[derive(Default)]
pub struct SyncTex {
    files: Vec<(u32, PathBuf)>,
    boxes: Vec<HBox>,
    nodes: Vec<Node>,
}

impl SyncTex {
    /// `root` resuelve las rutas relativas: es la carpeta desde la que se compiló.
    pub fn load(path: &Path, root: &Path) -> Result<Self> {
        let raw = std::fs::read(path).with_context(|| tf("no se pudo leer {}", &[&path.display()]))?;
        let mut bytes = Vec::new();
        if raw.starts_with(&[0x1f, 0x8b]) {
            flate2::read::GzDecoder::new(raw.as_slice()).read_to_end(&mut bytes)?;
        } else {
            bytes = raw;
        }
        Ok(Self::parse(&String::from_utf8_lossy(&bytes), root))
    }

    fn parse(text: &str, root: &Path) -> Self {
        let mut out = Self::default();
        let (mut unit, mut mag, mut off_x, mut off_y) = (1.0f64, 1000.0f64, 0.0f64, 0.0f64);
        let mut page = 0u32;
        let mut last_y = 0i64;
        // `None` = caja vertical, `Some(i)` = caja horizontal i.
        let mut stack: Vec<Option<u32>> = Vec::new();

        for line in text.lines() {
            let Some(kind) = line.chars().next() else { continue };
            match kind {
                'I' if line.starts_with("Input:") => {
                    if let Some((tag, name)) = line[6..].split_once(':') {
                        if let Ok(tag) = tag.parse() {
                            out.files.push((tag, normalize(root, name)));
                        }
                    }
                }
                'M' | 'U' | 'X' | 'Y' => {
                    let number = |prefix: &str| line.strip_prefix(prefix).and_then(|v| v.trim().parse::<f64>().ok());
                    if let Some(v) = number("Magnification:") {
                        mag = v;
                    } else if let Some(v) = number("Unit:") {
                        unit = v;
                    } else if let Some(v) = number("X Offset:") {
                        off_x = v;
                    } else if let Some(v) = number("Y Offset:") {
                        off_y = v;
                    }
                }
                '{' => {
                    page = line[1..].trim().parse().unwrap_or(page + 1);
                    stack.clear();
                }
                '[' => stack.push(None),
                ']' | ')' => {
                    stack.pop();
                }
                '(' | 'h' | 'x' | 'k' | 'g' | '$' | 'r' => {
                    let Some(record) = Record::parse(&line[1..], &mut last_y) else {
                        if kind == '(' {
                            stack.push(None);
                        }
                        continue;
                    };
                    let scale = unit * mag / 1000.0;
                    let x = ((record.x as f64 * scale + off_x) / SP_PER_BP) as f32;
                    let y = ((record.y as f64 * scale + off_y) / SP_PER_BP) as f32;
                    let len = |v: i64| (v as f64 * scale / SP_PER_BP) as f32;
                    let page = page.saturating_sub(1);
                    if kind == '(' {
                        let (w, h, d) = record.size.unwrap_or_default();
                        let parent = stack.iter().rev().find_map(|b| *b);
                        stack.push(Some(out.boxes.len() as u32));
                        out.boxes.push(HBox {
                            page,
                            x,
                            y,
                            width: len(w),
                            height: len(h),
                            depth: len(d),
                            parent,
                        });
                    } else if let Some(parent) = stack.iter().rev().find_map(|b| *b) {
                        out.nodes.push(Node { page, tag: record.tag, line: record.line, x, y, parent });
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Del PDF al código: archivo y línea (desde 1) en ese punto.
    pub fn source_at(&self, page: usize, x: f32, y: f32) -> Option<(&Path, u32)> {
        let page = page as u32;
        // Primero el elemento más próximo dentro de cajas que contienen el punto;
        // si se pulsó en un hueco, el más cercano de la página.
        let inside = |b: &HBox| {
            let slack = 1.5;
            x >= b.x - slack
                && x <= b.x + b.width + slack
                && y >= b.y - b.height - slack
                && y <= b.y + b.depth + slack
        };
        let best = |only_inside: bool| {
            self.nodes
                .iter()
                .filter(|n| n.page == page && self.file(n.tag).is_some_and(is_source))
                .filter(|n| !only_inside || inside(&self.boxes[n.parent as usize]))
                .min_by(|a, b| {
                    let score = |n: &Node| {
                        let owner = &self.boxes[n.parent as usize];
                        let top = owner.y - owner.height;
                        let bottom = owner.y + owner.depth;
                        let dy = if y < top { top - y } else { (y - bottom).max(0.0) };
                        // Entre líneas cuenta mucho más la distancia vertical.
                        dy * 8.0 + (n.x - x).abs() + owner.height * 0.05
                    };
                    score(a).total_cmp(&score(b))
                })
        };
        let node = best(true).or_else(|| best(false))?;
        Some((self.file(node.tag)?, node.line))
    }

    /// Del código al PDF: dónde acaba una línea (desde 1) del archivo.
    pub fn area_of(&self, file: &Path, line: u32) -> Option<Area> {
        let file = clean(file);
        let tags: Vec<u32> = self.files.iter().filter(|(_, f)| same_file(f, &file)).map(|(t, _)| *t).collect();
        // La línea exacta o, si no imprime nada, la más próxima.
        let node = self
            .nodes
            .iter()
            .filter(|n| tags.contains(&n.tag))
            .min_by_key(|n| (n.line.abs_diff(line), n.line < line, n.page, (n.y * 10.0) as i64))?;
        // De una fórmula o una palabra se sube hasta la línea completa.
        let mut owner = &self.boxes[node.parent as usize];
        while let Some(outer) = owner.parent.map(|p| &self.boxes[p as usize]) {
            if outer.height + outer.depth > MAX_LINE {
                break;
            }
            owner = outer;
        }
        Some(Area {
            page: owner.page as usize,
            x: owner.x,
            y: owner.y - owner.height,
            width: owner.width,
            height: (owner.height + owner.depth).max(6.0),
        })
    }

    fn file(&self, tag: u32) -> Option<&Path> {
        self.files.iter().find(|(t, _)| *t == tag).map(|(_, f)| f.as_path())
    }
}

struct Record {
    tag: u32,
    line: u32,
    x: i64,
    y: i64,
    size: Option<(i64, i64, i64)>,
}

impl Record {
    /// `etiqueta,línea[,columna]:x,y[:ancho,alto,profundo]`. Una `y` igual a `=` repite la anterior.
    fn parse(text: &str, last_y: &mut i64) -> Option<Self> {
        let mut parts = text.split(':');
        let mut link = parts.next()?.split(',');
        let tag = link.next()?.trim().parse().ok()?;
        let line = link.next()?.trim().parse().ok()?;
        let (x, y) = parts.next()?.split_once(',')?;
        let x = x.trim().parse().ok()?;
        let y = if y.trim() == "=" { *last_y } else { y.trim().parse().ok()? };
        *last_y = y;
        let size = parts.next().and_then(|s| {
            let mut n = s.split(',').map(|v| v.trim().parse::<i64>().ok());
            Some((n.next()??, n.next()??, n.next()??))
        });
        Some(Self { tag, line, x, y, size })
    }
}

fn normalize(root: &Path, name: &str) -> PathBuf {
    let path = Path::new(name);
    if path.is_absolute() { clean(path) } else { clean(&root.join(path)) }
}

/// Elimina `.` y `..` sin tocar el disco.
fn clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn same_file(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().replace('\\', "/").eq_ignore_ascii_case(&b.to_string_lossy().replace('\\', "/"))
    } else {
        a == b
    }
}

fn is_source(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tex") || e.eq_ignore_ascii_case("ltx"))
}
