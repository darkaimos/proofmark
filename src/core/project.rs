//! El proyecto es una carpeta normal: Tinta no inventa ningún formato.

use std::io;
use std::path::{Path, PathBuf};

use super::i18n::t;
use super::outline::strip_comment;

/// Aquí van el PDF y los archivos auxiliares, para no ensuciar la carpeta.
pub const BUILD_DIR: &str = ".tinta";

const MAX_ENTRIES: usize = 2000;
const MAX_DEPTH: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Tex,
    Bib,
    /// Otros archivos de texto que se pueden editar.
    Text,
    Image,
    Pdf,
    Other,
}

pub fn kind(path: &Path) -> FileKind {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "tex" | "ltx" => FileKind::Tex,
        "bib" => FileKind::Bib,
        "sty" | "cls" | "bst" | "txt" | "md" | "csv" | "dat" | "tikz" => FileKind::Text,
        "png" | "jpg" | "jpeg" => FileKind::Image,
        "pdf" => FileKind::Pdf,
        _ => FileKind::Other,
    }
}

/// Carpetas primero y en orden alfabético. No sigue enlaces simbólicos ni muestra ocultos.
pub fn scan(root: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    walk(root, 0, &mut out);
    out
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<Entry>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut items: Vec<(bool, String, PathBuf)> = read
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let file_type = e.file_type().ok()?;
            (!name.starts_with('.') && !file_type.is_symlink()).then(|| (!file_type.is_dir(), name, e.path()))
        })
        .collect();
    items.sort_by(|a, b| (a.0, a.1.to_lowercase()).cmp(&(b.0, b.1.to_lowercase())));
    for (is_file, name, path) in items {
        if out.len() >= MAX_ENTRIES {
            return;
        }
        out.push(Entry { path: path.clone(), name, depth, is_dir: !is_file });
        if !is_file && depth + 1 < MAX_DEPTH {
            walk(&path, depth + 1, out);
        }
    }
}

fn is_main(text: &str) -> bool {
    text.lines().any(|l| strip_comment(l).contains("\\documentclass"))
}

/// Comentario mágico `% !TeX clave = valor` en las primeras líneas.
pub fn magic(text: &str, key: &str) -> Option<String> {
    text.lines().take(12).find_map(|line| {
        let rest = line.trim_start().strip_prefix('%')?.trim_start();
        let rest = rest.get(..5).filter(|p| p.eq_ignore_ascii_case("!tex ")).map(|_| &rest[5..])?;
        let (k, v) = rest.split_once('=')?;
        k.trim().eq_ignore_ascii_case(key).then(|| v.trim().to_string())
    })
}

/// Qué archivo hay que compilar cuando se está editando `active`.
pub fn main_file(root: &Path, active: Option<&Path>, entries: &[Entry]) -> Option<PathBuf> {
    if let Some(active) = active.filter(|a| kind(a) == FileKind::Tex) {
        if let Ok(text) = std::fs::read_to_string(active) {
            if let Some(target) = magic(&text, "root") {
                let path = active.parent()?.join(target);
                if path.is_file() {
                    return full_path(&path).filter(|p| p.starts_with(root));
                }
            }
            if is_main(&text) {
                return Some(active.to_path_buf());
            }
        }
    }
    let candidates = || entries.iter().filter(|e| !e.is_dir && kind(&e.path) == FileKind::Tex);
    let reads_as_main = |e: &&Entry| std::fs::read_to_string(&e.path).is_ok_and(|t| is_main(&t));
    candidates()
        .filter(|e| e.name.eq_ignore_ascii_case("main.tex"))
        .find(reads_as_main)
        .or_else(|| candidates().filter(|e| e.depth == 0).find(reads_as_main))
        .or_else(|| candidates().find(reads_as_main))
        .map(|e| e.path.clone())
}

/// Ruta completa que LaTeX entienda, o `None` si no existe.
pub fn full_path(path: &Path) -> Option<PathBuf> {
    if !path.exists() {
        return None;
    }
    // En Windows `canonicalize` convierte `Z:\doc` en `\\?\UNC\servidor\…`, que rompe LaTeX.
    if cfg!(windows) { std::path::absolute(path).ok() } else { path.canonicalize().ok() }
}

/// Escribe en un temporal y lo renombra: un corte de luz no deja el archivo a medias.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // A través de un enlace simbólico se escribe en su destino, sin sustituir el enlace.
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = target.parent().ok_or_else(|| io::Error::other("ruta sin carpeta"))?;
    std::fs::create_dir_all(dir)?;
    let name = target.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let temp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| {
        std::fs::write(&temp, bytes)?;
        if let Ok(meta) = std::fs::metadata(&target) {
            std::fs::set_permissions(&temp, meta.permissions())?;
        }
        replace(&temp, &target)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// En Windows, OneDrive o el antivirus pueden tener abierto el archivo un instante.
pub(super) fn replace(from: &Path, to: &Path) -> io::Result<()> {
    let mut wait = 20;
    loop {
        match std::fs::rename(from, to) {
            Err(e) if cfg!(windows) && e.kind() == io::ErrorKind::PermissionDenied && wait <= 160 => {
                std::thread::sleep(std::time::Duration::from_millis(wait));
                wait *= 2;
            }
            result => return result,
        }
    }
}

/// Nombre válido en Windows, macOS y Linux.
pub fn valid_name(name: &str) -> Result<&str, &'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Err(t("Escribe un nombre."));
    }
    if name.starts_with('.') || name.ends_with('.') {
        return Err(t("El nombre no puede empezar ni terminar en punto."));
    }
    if name.chars().any(|c| c.is_control() || r#"/\:*?"<>|"#.contains(c)) {
        return Err(t("El nombre no puede llevar / \\ : * ? \" < > |"));
    }
    let stem = name.split('.').next().unwrap_or("").to_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    if reserved {
        return Err(t("Windows reserva ese nombre; elige otro."));
    }
    Ok(name)
}

/// Imágenes que LaTeX no admite pero se pueden pasar a PNG.
pub fn convertible(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    ["bmp", "gif", "webp", "tif", "tiff"].contains(&ext.as_str())
}

/// Copia un archivo a la carpeta `imagenes` y devuelve su ruta relativa al proyecto, con `/`.
pub fn import_image(root: &Path, source: &Path) -> io::Result<String> {
    let name = source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = source.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    import_image_bytes(root, &name, &ext, std::fs::read(source)?)
}

/// Igual, con la imagen ya en memoria. El nombre se adapta a lo que LaTeX acepta.
pub fn import_image_bytes(root: &Path, name: &str, ext: &str, bytes: Vec<u8>) -> io::Result<String> {
    let (ext, bytes) = if ["png", "jpg", "jpeg", "pdf"].contains(&ext) {
        (ext, bytes)
    } else {
        let picture = image::load_from_memory(&bytes).map_err(io::Error::other)?;
        let mut png = Vec::new();
        picture
            .write_to(&mut io::Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(io::Error::other)?;
        ("png", png)
    };
    // Se respeta la carpeta que ya use el proyecto, aunque se haya cambiado de idioma.
    let existing = ["imagenes", "images"].into_iter().find(|name| root.join(name).is_dir());
    let folder = existing.unwrap_or(t("imagenes"));
    let dir = root.join(folder);
    std::fs::create_dir_all(&dir)?;
    let stem = slug(name);
    let stem = if stem.is_empty() { t("imagen").to_string() } else { stem };
    for n in 1.. {
        let name = if n == 1 { format!("{stem}.{ext}") } else { format!("{stem}-{n}.{ext}") };
        let target = dir.join(&name);
        // La misma imagen dos veces no se duplica.
        if target.exists() && std::fs::read(&target)? != bytes {
            continue;
        }
        if !target.exists() {
            std::fs::write(&target, &bytes)?;
        }
        return Ok(format!("{folder}/{name}"));
    }
    unreachable!()
}

/// Minúsculas, sin acentos ni espacios.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c if c.is_ascii_alphanumeric() => c,
            _ => '-',
        };
        if c != '-' || !(out.is_empty() || out.ends_with('-')) {
            out.push(c);
        }
    }
    out.trim_end_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_file_to_compile() {
        let dir = tempfile::tempdir().unwrap();
        let root = full_path(dir.path()).unwrap();
        std::fs::create_dir(root.join("cap")).unwrap();
        std::fs::write(root.join("a.tex"), "% \\documentclass{x}\nsuelto").unwrap();
        std::fs::write(root.join("tesis.tex"), "\\documentclass{book}").unwrap();
        std::fs::write(root.join("cap/uno.tex"), "% !TeX root = ../tesis.tex\nhola").unwrap();
        std::fs::write(root.join("cap/dos.tex"), "sin pista").unwrap();
        let entries = scan(&root);
        let tesis = Some(root.join("tesis.tex"));
        for active in ["cap/uno.tex", "cap/dos.tex", "a.tex", "tesis.tex"] {
            assert_eq!(main_file(&root, Some(&root.join(active)), &entries), tesis, "{active}");
        }
    }

    #[test]
    fn names_and_slugs() {
        assert!(valid_name("Informe técnico 2").is_ok());
        for bad in ["", " ", "a/b", "nul.tex", "COM1", "x.", "a:b"] {
            assert!(valid_name(bad).is_err(), "{bad}");
        }
        assert_eq!(slug("Captura de España (1)"), "captura-de-espana-1");
    }

    #[test]
    fn a_windows_screenshot_becomes_png() {
        let dir = tempfile::tempdir().unwrap();
        let mut bmp = Vec::new();
        image::RgbImage::from_pixel(4, 3, image::Rgb([250, 10, 20]))
            .write_to(&mut io::Cursor::new(&mut bmp), image::ImageFormat::Bmp)
            .unwrap();
        assert_eq!(import_image_bytes(dir.path(), "captura", "bmp", bmp).unwrap(), "imagenes/captura.png");
        let saved = image::open(dir.path().join("imagenes/captura.png")).unwrap().to_rgb8();
        assert_eq!((saved.dimensions(), saved.get_pixel(1, 1).0), ((4, 3), [250, 10, 20]));
    }

    #[test]
    fn imports_images_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("Mi foto.PNG"), dir.path().join("sub"));
        std::fs::create_dir(&b).unwrap();
        std::fs::write(&a, b"uno").unwrap();
        std::fs::write(b.join("Mi foto.png"), b"otra").unwrap();
        assert_eq!(import_image(dir.path(), &a).unwrap(), "imagenes/mi-foto.png");
        assert_eq!(import_image(dir.path(), &a).unwrap(), "imagenes/mi-foto.png");
        assert_eq!(import_image(dir.path(), &b.join("Mi foto.png")).unwrap(), "imagenes/mi-foto-2.png");
    }
}

/// Añade `\usepackage{name}` antes de `\begin{document}` si falta.
/// Devuelve dónde insertar y qué, para que quien edita conserve el historial de deshacer.
pub fn package_insertion(text: &str, name: &str) -> Option<(usize, String)> {
    let begin = text.find("\\begin{document}")?;
    let preamble = &text[..begin];
    let mut after_last = None;
    let mut after_class = None;
    let mut offset = 0;
    for raw in preamble.split_inclusive('\n') {
        let line = strip_comment(raw);
        if line.contains("\\usepackage") {
            let loaded = line.rsplit('{').next().unwrap_or("").split('}').next().unwrap_or("");
            if loaded.split(',').any(|p| p.trim() == name) {
                return None;
            }
            if line.contains('}') {
                after_last = Some(offset + raw.len());
            }
        } else if line.contains("\\documentclass") && line.contains('}') {
            after_class = Some(offset + raw.len());
        }
        offset += raw.len();
    }
    let at = after_last.or(after_class).unwrap_or(begin);
    Some((at, format!("\\usepackage{{{name}}}\n")))
}

#[cfg(test)]
mod package_tests {
    use super::package_insertion;

    #[test]
    fn adds_missing_packages_once() {
        let text = "\\documentclass{article}\n\\usepackage{amsmath,graphicx}\n\\begin{document}\n";
        assert!(package_insertion(text, "graphicx").is_none());
        let (at, what) = package_insertion(text, "booktabs").unwrap();
        assert_eq!(&text[at..at + 6], "\\begin");
        assert_eq!(what, "\\usepackage{booktabs}\n");
        assert!(package_insertion("un capítulo suelto", "x").is_none());
    }
}
