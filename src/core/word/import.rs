use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use anyhow::{Result, bail};
use regex::{Captures, Regex};

use super::super::i18n::t;
use super::super::{import, project};
use super::run;

const FILTER: &str = include_str!("../../../assets/word/importar.lua");
const TEMPLATE: &str = include_str!("../../../assets/word/documento.tex");

pub struct Imported {
    pub folder: PathBuf,
    /// Imágenes en un formato que LaTeX no admite. En su sitio queda un recuadro.
    pub missing: usize,
}

/// Crea dentro de `folder` un proyecto nuevo con el documento.
pub fn import(pandoc: &Path, file: &Path, folder: &Path) -> Result<Imported> {
    let extension = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let format = match extension.as_str() {
        "docx" => "docx+styles",
        "odt" => "odt",
        _ => bail!(t("Es un documento de Word antiguo. Ábrelo en Word y guárdalo como .docx.")),
    };
    std::fs::create_dir_all(folder)?;
    let work = tempfile::Builder::new().prefix(".importando-").tempdir_in(folder)?;
    let temp = tempfile::tempdir()?;
    let write = |name: &str, text: &str| -> Result<PathBuf> {
        let path = temp.path().join(name);
        std::fs::write(&path, text)?;
        Ok(path)
    };
    let out = temp.path().join("main.tex");
    let mut command = Command::new(pandoc);
    command.current_dir(temp.path()).arg("-f").arg(format).args(["-t", "latex-smart", "--wrap=preserve", "--extract-media=."]);
    if format != "odt" {
        command.arg("--track-changes=all");
    }
    command.arg("--lua-filter").arg(write("filtro.lua", FILTER)?).arg("--template").arg(write("plantilla.tex", TEMPLATE)?);
    command.arg("-o").arg(&out).arg(std::path::absolute(file)?);
    run(&mut command).map_err(|error| error.context(t("No se ha podido leer el documento. Puede estar dañado o tener contraseña.")))?;

    let mut missing = 0;
    let text = pictures(&tidy(&std::fs::read_to_string(&out)?), temp.path(), work.path(), &mut missing);
    std::fs::write(work.path().join("main.tex"), text)?;

    let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let to = import::free_name(folder, &import::clean(&name));
    std::fs::rename(work.path(), &to)?;
    Ok(Imported { folder: to, missing })
}

/// Quita las rarezas de lo que escribe Pandoc.
fn tidy(text: &str) -> String {
    static ITEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^( *)\\item\n +(\S)").unwrap());
    static LABEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^ *\\def\\labelenumi+\{\\arabic\{enumi+\}\.\}\n").unwrap());
    static BLANKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n{3,}").unwrap());
    let text = text.replace("\r\n", "\n").replace("\\tightlist\n", "");
    let text = LABEL.replace_all(&text, "");
    let text = ITEM.replace_all(&text, "$1\\item $2");
    let text = text
        .replace("\\begin{figure}\n\\centering\n", "\\begin{figure}[htbp]\n\\centering\n")
        .replace("\\linewidth,height=\\textheight,keepaspectratio]", "\\linewidth]")
        .replace("\\noalign{}", "");
    let text = BLANKS.replace_all(&text, "\n\n");
    // Los corchetes van entre llaves por si siguen a una orden; casi nunca es el caso.
    static BRACKET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\\\\\s*|\\[a-zA-Z]+\s*)?\{([\[\]])\}").unwrap());
    BRACKET.replace_all(&text, |c: &Captures| if c.get(1).is_some() { c[0].to_string() } else { c[2].to_string() }).into_owned()
}

/// Lleva las imágenes a la carpeta del proyecto, en un formato que LaTeX admita.
fn pictures(text: &str, from: &Path, to: &Path, missing: &mut usize) -> String {
    static PICTURE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:\\pandocbounded\{)?\\includegraphics(\[[^\]]*\])?\{([^{}]+)\}(\})?").unwrap()
    });
    let mut count = 0;
    PICTURE
        .replace_all(text, |c: &Captures| {
            count += 1;
            let path = from.join(&c[2]);
            let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
            let name = format!("{}{count}", t("imagen"));
            let bounded = c[0].starts_with("\\pandocbounded");
            // La llave final solo es suya si también se ha quitado la primera.
            let rest = if bounded { "" } else { c.get(3).map_or("", |m| m.as_str()) };
            let saved = std::fs::read(&path).ok().and_then(|bytes| project::import_image_bytes(to, &name, &extension, bytes).ok());
            match saved {
                Some(new) => {
                    let options = c.get(1).map(|m| m.as_str()).filter(|o| !o.contains("keepaspectratio")).unwrap_or(if bounded { "[width=\\linewidth]" } else { "" });
                    format!("\\includegraphics{options}{{{new}}}{rest}")
                }
                None => {
                    *missing += 1;
                    format!("\\fbox{{{} {count}}}{rest}", t("Falta la imagen"))
                }
            }
        })
        .into_owned()
}
