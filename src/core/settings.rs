//! Preferencias que se recuerdan entre sesiones.

use std::collections::BTreeMap;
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
    /// La vista previa de la fórmula que se está escribiendo.
    pub show_formulas: bool,
    /// Preguntar una vez al día si hay una versión nueva.
    pub check_updates: bool,
    pub last_check: u64,
    pub latest_version: Option<String>,
    pub skipped_version: Option<String>,
    pub recent: Vec<PathBuf>,
    /// Cuántas palabras se quieren escribir en cada documento.
    pub goals: BTreeMap<PathBuf, usize>,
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
            show_formulas: true,
            check_updates: true,
            last_check: 0,
            latest_version: None,
            skipped_version: None,
            recent: Vec::new(),
            goals: BTreeMap::new(),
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
        settings.goals.retain(|p, _| p.is_file());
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

/// Carpeta donde se crean los documentos nuevos.
pub fn documents_dir() -> PathBuf {
    dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from(".")).join("Proofmark")
}
