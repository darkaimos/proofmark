//! Documentos de Word: abrirlos como un proyecto de LaTeX y guardar un proyecto como `.docx`.
//! El trabajo gordo lo hace Pandoc; aquí se prepara lo que entra y se arregla lo que sale.

mod export;
mod import;
mod numbers;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, bail};

pub use export::{Exported, export};
pub use import::{Imported, import};
pub(super) use numbers::flatten;

use super::i18n::{t, tf};
use super::{engine, install};

/// Pandoc, si ya está en el equipo.
pub fn pandoc() -> Option<PathBuf> {
    // Para las pruebas. El del sistema puede ser demasiado antiguo para los filtros.
    if let Some(path) = std::env::var_os("PROOFMARK_PANDOC") {
        return Some(path.into());
    }
    install::PANDOC.installed()
}

/// Documentos que se saben abrir.
pub fn readable(path: &Path) -> bool {
    path.extension().is_some_and(|e| ["docx", "odt", "doc"].iter().any(|known| e.eq_ignore_ascii_case(known)))
}

fn run(command: &mut Command) -> Result<String> {
    engine::own_process_group(command);
    let output = command
        .stdin(Stdio::null())
        .output()
        .with_context(|| tf("no se pudo iniciar {}", &[&"Pandoc"]))?;
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    if !output.status.success() {
        let why = said.lines().rfind(|l| !l.trim().is_empty() && !l.starts_with('[')).unwrap_or(t("no ha dicho por qué"));
        bail!("{why}");
    }
    Ok(said)
}
