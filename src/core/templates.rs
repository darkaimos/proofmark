//! Plantillas incluidas en el ejecutable.

use std::io;
use std::path::{Path, PathBuf};

use super::i18n::Lang;

pub struct Template {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub(super) es: &'static [(&'static str, &'static str)],
    pub(super) en: &'static [(&'static str, &'static str)],
}

pub const TEMPLATES: &[Template] = &[
    Template {
        id: "articulo",
        name: "Artículo",
        description: "Trabajo corto con resumen, tabla y bibliografía",
        es: &[
            ("main.tex", include_str!("../../templates/es/articulo.tex")),
            ("bibliografia.bib", include_str!("../../templates/es/bibliografia.bib")),
        ],
        en: &[("main.tex", include_str!("../../templates/en/article.tex")), ("references.bib", include_str!("../../templates/en/references.bib"))],
    },
    Template {
        id: "tfg",
        name: "TFG o TFM",
        description: "Portada, resumen, capítulos, bibliografía y anexos",
        es: &[
            ("main.tex", include_str!("../../templates/es/tfg/main.tex")),
            ("capitulos/introduccion.tex", include_str!("../../templates/es/tfg/introduccion.tex")),
            ("capitulos/estado.tex", include_str!("../../templates/es/tfg/estado.tex")),
            ("capitulos/metodologia.tex", include_str!("../../templates/es/tfg/metodologia.tex")),
            ("capitulos/resultados.tex", include_str!("../../templates/es/tfg/resultados.tex")),
            ("capitulos/conclusiones.tex", include_str!("../../templates/es/tfg/conclusiones.tex")),
            ("capitulos/anexo.tex", include_str!("../../templates/es/tfg/anexo.tex")),
            ("bibliografia.bib", include_str!("../../templates/es/bibliografia.bib")),
        ],
        en: &[
            ("main.tex", include_str!("../../templates/en/thesis/main.tex")),
            ("chapters/introduction.tex", include_str!("../../templates/en/thesis/introduction.tex")),
            ("chapters/background.tex", include_str!("../../templates/en/thesis/background.tex")),
            ("chapters/methods.tex", include_str!("../../templates/en/thesis/methods.tex")),
            ("chapters/results.tex", include_str!("../../templates/en/thesis/results.tex")),
            ("chapters/conclusions.tex", include_str!("../../templates/en/thesis/conclusions.tex")),
            ("chapters/appendix.tex", include_str!("../../templates/en/thesis/appendix.tex")),
            ("references.bib", include_str!("../../templates/en/references.bib")),
        ],
    },
    Template {
        id: "memoria",
        name: "Memoria de proyecto",
        description: "Portada, índice y capítulos en archivos separados",
        es: &[
            ("main.tex", include_str!("../../templates/es/memoria.tex")),
            ("capitulos/introduccion.tex", include_str!("../../templates/es/introduccion.tex")),
            ("capitulos/desarrollo.tex", include_str!("../../templates/es/desarrollo.tex")),
            ("capitulos/conclusiones.tex", include_str!("../../templates/es/conclusiones.tex")),
        ],
        en: &[("main.tex", include_str!("../../templates/en/report.tex")), ("chapters/introduction.tex", include_str!("../../templates/en/introduction.tex")), ("chapters/development.tex", include_str!("../../templates/en/development.tex")), ("chapters/conclusions.tex", include_str!("../../templates/en/conclusions.tex"))],
    },
    Template {
        id: "laboratorio",
        name: "Práctica o informe",
        description: "Objetivos, material, procedimiento y resultados",
        es: &[("main.tex", include_str!("../../templates/es/laboratorio.tex"))],
        en: &[("main.tex", include_str!("../../templates/en/lab.tex"))],
    },
    Template {
        id: "examen",
        name: "Examen o ejercicios",
        description: "Preguntas con puntos y soluciones que se ocultan",
        es: &[("main.tex", include_str!("../../templates/es/examen.tex"))],
        en: &[("main.tex", include_str!("../../templates/en/exam.tex"))],
    },
    Template {
        id: "apuntes",
        name: "Apuntes",
        description: "Definiciones, teoremas y ejemplos numerados",
        es: &[("main.tex", include_str!("../../templates/es/apuntes.tex"))],
        en: &[("main.tex", include_str!("../../templates/en/notes.tex"))],
    },
    Template {
        id: "presentacion",
        name: "Presentación",
        description: "Diapositivas 16:9 con Beamer",
        es: &[("main.tex", include_str!("../../templates/es/presentacion.tex"))],
        en: &[("main.tex", include_str!("../../templates/en/presentation.tex"))],
    },
    Template {
        id: "poster",
        name: "Póster",
        description: "Tamaño A0 en dos columnas, para congresos o clase",
        es: &[("main.tex", include_str!("../../templates/es/poster.tex"))],
        en: &[("main.tex", include_str!("../../templates/en/poster.tex"))],
    },
    Template {
        id: "cv",
        name: "Currículum",
        description: "Una página, limpio y fácil de rellenar",
        es: &[("main.tex", include_str!("../../templates/es/cv.tex"))],
        en: &[("main.tex", include_str!("../../templates/en/cv.tex"))],
    },
    Template {
        id: "carta",
        name: "Carta",
        description: "Carta formal con remitente y asunto",
        es: &[("main.tex", include_str!("../../templates/es/carta.tex"))],
        en: &[("main.tex", include_str!("../../templates/en/letter.tex"))],
    },
    Template {
        id: "vacio",
        name: "En blanco",
        description: "Lo mínimo para empezar a escribir",
        es: &[("main.tex", include_str!("../../templates/es/vacio.tex"))],
        en: &[("main.tex", include_str!("../../templates/en/blank.tex"))],
    },
];

impl Template {
    /// Crea la carpeta con sus archivos. Nunca escribe en una carpeta que ya exista.
    pub fn create(&self, folder: &Path, lang: Lang) -> io::Result<PathBuf> {
        if let Some(parent) = folder.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::create_dir(folder)?;
        for (name, content) in if lang == Lang::En { self.en } else { self.es } {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap())?;
            std::fs::write(path, content)?;
        }
        Ok(folder.join("main.tex"))
    }
}
