//! Plantillas del usuario: proyectos guardados para empezar otros a partir de ellos.

use std::io;
use std::path::{Path, PathBuf};

use super::project;

/// Una plantilla con vídeos o datos enormes haría lento cada documento nuevo.
pub const MAX_MB: u64 = 200;

pub struct OwnTemplates {
    dir: PathBuf,
}

impl OwnTemplates {
    pub fn of_user() -> Option<Self> {
        Some(Self::at(dirs::data_local_dir()?.join("Proofmark").join("plantillas")))
    }

    pub fn at(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Por orden alfabético.
    pub fn list(&self) -> Vec<String> {
        let folders = std::fs::read_dir(&self.dir).into_iter().flatten().flatten().filter(|e| e.path().is_dir());
        // Las que empiezan por punto están a medio copiar.
        let mut names: Vec<String> = folders.map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect();
        names.sort_by_key(|n| n.to_lowercase());
        names
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// `AlreadyExists` si ya hay una con ese nombre, y `FileTooLarge` si el proyecto no cabe.
    pub fn save(&self, root: &Path, name: &str) -> io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        copy(root, &self.path(name))
    }

    /// La que había con ese nombre va a la papelera.
    pub fn replace(&self, root: &Path, name: &str) -> anyhow::Result<()> {
        trash::delete(self.path(name))?;
        Ok(self.save(root, name)?)
    }

    pub fn create(&self, name: &str, folder: &Path) -> io::Result<()> {
        if let Some(parent) = folder.parent() {
            std::fs::create_dir_all(parent)?;
        }
        copy(&self.path(name), folder)
    }
}

/// Entera o nada: se copia aparte y al final se le pone su nombre.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    if !from.is_dir() {
        return Err(io::ErrorKind::NotFound.into());
    }
    let files: Vec<_> = project::scan(from).into_iter().collect();
    let size: u64 = files.iter().filter(|e| !e.is_dir).filter_map(|e| std::fs::metadata(&e.path).ok()).map(|m| m.len()).sum();
    if size > MAX_MB * 1_000_000 {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let work = tempfile::Builder::new().prefix(".copiando-").tempdir_in(to.parent().unwrap_or(Path::new(".")))?;
    for entry in files {
        let Ok(inside) = entry.path.strip_prefix(from) else { continue };
        let target = work.path().join(inside);
        if entry.is_dir {
            std::fs::create_dir_all(&target)?;
        } else {
            target.parent().map(std::fs::create_dir_all).transpose()?;
            std::fs::copy(&entry.path, &target)?;
        }
    }
    std::fs::rename(work.path(), to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_becomes_a_template_and_back() {
        let dir = tempfile::tempdir().unwrap();
        let (root, own) = (dir.path().join("proyecto"), OwnTemplates::at(dir.path().join("plantillas")));
        assert!(own.list().is_empty());
        std::fs::create_dir_all(root.join("imagenes")).unwrap();
        std::fs::create_dir_all(root.join(".proofmark")).unwrap();
        std::fs::write(root.join("main.tex"), "\\documentclass{uni}").unwrap();
        std::fs::write(root.join("uni.cls"), "clase").unwrap();
        std::fs::write(root.join("imagenes/logo ñ.png"), [0, 159, 146]).unwrap();
        std::fs::write(root.join(".proofmark/main.pdf"), "x").unwrap();

        own.save(&root, "Mi facultad").unwrap();
        assert_eq!(own.save(&root, "Mi facultad").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        own.save(&root, "acta").unwrap();
        assert_eq!(own.list(), ["acta", "Mi facultad"]);

        let new = dir.path().join("docs/Trabajo");
        own.create("Mi facultad", &new).unwrap();
        assert_eq!(std::fs::read(new.join("imagenes/logo ñ.png")).unwrap(), [0, 159, 146]);
        assert!(new.join("uni.cls").is_file() && !new.join(".proofmark").exists());
        assert_eq!(own.create("Mi facultad", &new).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(own.create("no está", &dir.path().join("otro")).unwrap_err().kind(), io::ErrorKind::NotFound);
        // No quedan restos.
        assert_eq!(std::fs::read_dir(dir.path().join("docs")).unwrap().count(), 1);
    }
}
