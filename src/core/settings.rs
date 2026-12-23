//! Preferencias que se recuerdan entre sesiones.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::engine::EngineChoice;
use super::i18n::Lang;
use super::spell::SpellChoice;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeChoice {
    Dark,
    Light,
    Console,
    Neon,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `None`: el del sistema.
    pub language: Option<Lang>,
    /// De cuando solo había dos temas; vale mientras no se elija otro.
    pub dark: bool,
    pub theme: Option<ThemeChoice>,
    pub auto_compile: bool,
    pub engine: EngineChoice,
    pub font_size: f32,
    pub soft_wrap: bool,
    pub spelling: SpellChoice,
    pub show_files: bool,
    pub show_pdf: bool,
    pub recent: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: None,
            dark: true,
            theme: None,
            auto_compile: true,
            engine: EngineChoice::Auto,
            font_size: 14.0,
            soft_wrap: true,
            spelling: SpellChoice::Auto,
            show_files: true,
            show_pdf: true,
            recent: Vec::new(),
        }
    }
}

impl Settings {
    pub fn theme(&self) -> ThemeChoice {
        self.theme.unwrap_or(if self.dark { ThemeChoice::Dark } else { ThemeChoice::Light })
    }

    fn file() -> Option<PathBuf> {
        Some(dirs::config_dir()?.join("Proofmark").join("ajustes.json"))
    }

    pub fn load() -> Self {
        let mut settings: Self = Self::file()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        settings.font_size = settings.font_size.clamp(9.0, 32.0);
        settings.recent.retain(|p| p.is_dir());
        settings
    }

    pub fn save(&self) {
        let Some(file) = Self::file() else { return };
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let _ = super::project::write_atomic(&file, &json);
        }
    }

    pub fn remember(&mut self, folder: &Path) {
        self.recent.retain(|p| p != folder);
        self.recent.insert(0, folder.to_path_buf());
        self.recent.truncate(8);
    }
}

/// La app se llamaba Tinta: se conservan los ajustes y el motor de LaTeX ya descargado.
pub fn adopt_old_name() {
    for base in [dirs::config_dir(), dirs::data_local_dir()].into_iter().flatten() {
        adopt(&base.join("Tinta"), &base.join("Proofmark"));
    }
}

/// Cambia el nombre de una carpeta, salvo que la nueva ya exista.
pub fn adopt(old: &Path, new: &Path) {
    if old.is_dir() && !new.exists() {
        let _ = std::fs::rename(old, new);
    }
}

/// Carpeta donde se crean los documentos nuevos.
pub fn documents_dir() -> PathBuf {
    dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from(".")).join("Proofmark")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_folder_is_kept_only_once() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("Tinta"), dir.path().join("Proofmark"));
        adopt(&old, &new);
        assert!(!new.exists());
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join("ajustes.json"), "uno").unwrap();
        adopt(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("ajustes.json")).unwrap(), "uno");
        std::fs::create_dir(&old).unwrap();
        adopt(&old, &new);
        assert!(old.exists());
    }
}
