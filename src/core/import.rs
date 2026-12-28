//! Abrir proyectos que vienen en un ZIP, como los que exportan Overleaf y Prism.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use super::i18n::t;
use super::outline::strip_comment;

const MAX_FILES: usize = 20_000;
const MAX_BYTES: u64 = 2_000_000_000;

/// Saca los proyectos del ZIP a carpetas nuevas dentro de `folder` y devuelve dónde han quedado.
pub fn unzip(file: &Path, folder: &Path) -> Result<Vec<PathBuf>> {
    let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    std::fs::create_dir_all(folder)?;
    // Se prepara aparte: si algo falla a medias, no queda un proyecto roto.
    let work = tempfile::Builder::new().prefix(".importando-").tempdir_in(folder)?;
    let archive = File::open(file).with_context(|| t("No se pudo abrir el ZIP."))?;
    let mut left = (MAX_FILES, MAX_BYTES);
    extract(archive, work.path(), &mut left)?;

    let mut found = Vec::new();
    let top = only_folder(work.path());
    if has_main(&top) {
        found.push((top, name.clone()));
    } else {
        // «Exportar todo»: una carpeta o un ZIP por proyecto.
        let mut entries: Vec<PathBuf> = std::fs::read_dir(&top)?.flatten().map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            if path.is_dir() {
                let inner = only_folder(&path);
                if has_main(&inner) {
                    found.push((inner, path.file_name().unwrap_or_default().to_string_lossy().into_owned()));
                }
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
                let target = path.with_file_name(format!("{name}.proyecto"));
                extract(File::open(&path)?, &target, &mut left)?;
                let inner = only_folder(&target);
                if has_main(&inner) {
                    found.push((inner, name));
                }
            }
        }
    }
    if found.is_empty() {
        bail!(t("En ese ZIP no hay ningún documento de LaTeX."));
    }
    found.into_iter().map(|(from, name)| {
        let to = free_name(folder, &clean(&name));
        std::fs::rename(&from, &to)?;
        Ok(to)
    }).collect()
}

fn extract(archive: impl Read + Seek, target: &Path, left: &mut (usize, u64)) -> Result<()> {
    let mut zip = zip::ZipArchive::new(archive).with_context(|| t("No se pudo abrir el ZIP."))?;
    std::fs::create_dir_all(target)?;
    for ix in 0..zip.len() {
        let entry = zip.by_index(ix).with_context(|| t("El ZIP está dañado o tiene contraseña."))?;
        // Descarta rutas que se salgan de la carpeta, y los enlaces.
        let Some(inside) = entry.enclosed_name() else { continue };
        if entry.is_symlink() || inside.components().any(|c| c.as_os_str() == "__MACOSX" || c.as_os_str() == ".DS_Store") {
            continue;
        }
        let path = inside.components().fold(target.to_path_buf(), |path, part| match part {
            Component::Normal(name) => path.join(clean(&name.to_string_lossy())),
            _ => path,
        });
        if entry.is_dir() {
            std::fs::create_dir_all(&path)?;
            continue;
        }
        if left.0 == 0 {
            bail!(t("El ZIP es demasiado grande."));
        }
        left.0 -= 1;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // El tamaño que declara puede ser mentira: se cuenta lo que sale.
        let written = std::io::copy(&mut entry.take(left.1 + 1), &mut File::create(&path)?)
            .with_context(|| t("El ZIP está dañado o tiene contraseña."))?;
        if written > left.1 {
            bail!(t("El ZIP es demasiado grande."));
        }
        left.1 -= written;
    }
    Ok(())
}

/// Nombres que Windows admite.
pub(super) fn clean(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    let name = name.trim().trim_end_matches('.');
    if name.is_empty() { "_".into() } else if super::project::valid_name(name).is_err() && !name.starts_with('.') { format!("_{name}") } else { name.into() }
}

/// Muchos ZIP llevan todo dentro de una sola carpeta.
fn only_folder(folder: &Path) -> PathBuf {
    let mut folder = folder.to_path_buf();
    for _ in 0..5 {
        let entries: Vec<PathBuf> = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
        match entries.as_slice() {
            [one] if one.is_dir() => folder = one.clone(),
            _ => break,
        }
    }
    folder
}

/// Hay un `.tex` con `\documentclass` en la carpeta, no en las de dentro.
fn has_main(folder: &Path) -> bool {
    std::fs::read_dir(folder).into_iter().flatten().flatten().any(|entry| {
        let path = entry.path();
        path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tex"))
            && std::fs::read(&path)
                .is_ok_and(|b| String::from_utf8_lossy(&b).lines().any(|l| strip_comment(l).contains("\\documentclass")))
    })
}

pub(super) fn free_name(folder: &Path, name: &str) -> PathBuf {
    let taken: BTreeSet<String> =
        std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()).collect();
    let name = std::iter::once(name.to_string())
        .chain((2..).map(|n| format!("{name} ({n})")))
        .find(|n| !taken.contains(&n.to_lowercase()))
        .unwrap_or_default();
    folder.join(name)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, bytes) in files {
            out.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            out.write_all(bytes).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    const DOC: &[u8] = b"\\documentclass{article}\n\\begin{document}a\\end{document}";

    #[test]
    fn projects_come_out_of_the_zip() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Mi tesis.zip");
        let out = dir.path().join("Proofmark");
        let names = |found: Vec<PathBuf>| found.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();

        std::fs::write(&file, zip(&[("main.tex", DOC), ("img/a.png", b"x"), ("../fuera.tex", b"x"), ("__MACOSX/b", b"x")])).unwrap();
        assert_eq!(names(unzip(&file, &out).unwrap()), ["Mi tesis"]);
        assert!(out.join("Mi tesis/img/a.png").is_file() && !dir.path().join("fuera.tex").exists());
        assert!(!out.join("fuera.tex").exists() && !out.join("Mi tesis/__MACOSX").exists());
        assert_eq!(names(unzip(&file, &out).unwrap()), ["Mi tesis (2)"], "nunca se pisa nada");

        std::fs::write(&file, zip(&[("todo/uno/main.tex", DOC), ("todo/dos/x.tex", DOC), ("todo/leeme.txt", b"x")])).unwrap();
        assert_eq!(names(unzip(&file, &out).unwrap()), ["dos", "uno"]);

        let inner = zip(&[("main.tex", DOC)]);
        std::fs::write(&file, zip(&[("Carta: año.zip", &inner), ("b.zip", &inner)])).unwrap();
        assert_eq!(names(unzip(&file, &out).unwrap()), ["Carta_ año", "b"]);

        std::fs::write(&file, zip(&[("foto.png", b"x")])).unwrap();
        assert!(unzip(&file, &out).is_err());
        std::fs::write(&file, b"no es un zip").unwrap();
        assert!(unzip(&file, &out).is_err());
        assert!(!std::fs::read_dir(&out).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(".importando")));
    }
}
