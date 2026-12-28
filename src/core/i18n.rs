//! Idiomas de la interfaz.
//!
//! El texto en español es la clave: `t("Compilar")` devuelve su traducción. Para añadir otro
//! idioma basta con un archivo como `en.tsv` y una variante más en [`Lang`].

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lang {
    Es,
    En,
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

static ENGLISH: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    include_str!("en.tsv").lines().filter(|l| !l.starts_with("# ")).filter_map(|l| l.split_once('\t')).collect()
});

pub fn set_lang(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    if CURRENT.load(Ordering::Relaxed) == Lang::En as u8 { Lang::En } else { Lang::Es }
}

/// Español si el sistema está en español; inglés en cualquier otro caso.
pub fn system_lang() -> Lang {
    let spanish = sys_locale::get_locale().is_some_and(|l| l.to_lowercase().starts_with("es"));
    if spanish { Lang::Es } else { Lang::En }
}

pub fn translate(text: &'static str, lang: Lang) -> &'static str {
    match lang {
        Lang::Es => text,
        Lang::En => ENGLISH.get(text).copied().unwrap_or(text),
    }
}

pub fn t(text: &'static str) -> &'static str {
    translate(text, lang())
}

/// Como `t`, sustituyendo cada `{}` por su valor, en orden.
pub fn tf(text: &'static str, values: &[&dyn Display]) -> String {
    let mut rest = t(text);
    let mut out = String::new();
    for value in values {
        let Some((before, after)) = rest.split_once("{}") else { break };
        out.push_str(before);
        out.push_str(&value.to_string());
        rest = after;
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Todo lo que se ve tiene que estar traducido, y con los mismos huecos.
    #[test]
    fn nothing_is_left_untranslated() {
        let call = regex::Regex::new(r#"(?s)\b(?:t[fn]?|say)\(\s*"((?:[^"\\]|\\.)*)""#).unwrap();
        let plain = regex::Regex::new(r#"\.(?:label|title|child|tooltip|placeholder|ok_text|cancel_text|description)\("([^"]*[A-Za-z]{3}[^"]*)"\)"#).unwrap();
        let mut seen: Vec<String> = Vec::new();
        for file in ["src/ui", "src/core", "src/core/word"] {
            for entry in std::fs::read_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_none_or(|e| e != "rs") || path.ends_with("i18n.rs") {
                    continue;
                }
                let text = std::fs::read_to_string(path).unwrap();
                let loose: Vec<_> = plain.captures_iter(&text).map(|c| c[1].to_string()).filter(|s| s != "Proofmark").collect();
                assert!(loose.is_empty(), "sin pasar por t(): {loose:?}");
                seen.extend(call.captures_iter(&text).map(|c| c[1].replace("\\\\", "\\").replace("\\\"", "\"")));
            }
        }
        assert!(seen.len() > 120, "solo {}", seen.len());
        seen.extend(crate::core::complete::visible_texts().map(String::from));
        seen.extend(crate::core::templates::TEMPLATES.iter().flat_map(|t| [t.name, t.description]).map(String::from));
        seen.extend(crate::ui::symbol_names().map(String::from));
        let missing: std::collections::BTreeSet<_> =
            seen.iter().filter(|s| s.chars().count() > 1 && !ENGLISH.contains_key(s.as_str())).collect();
        assert!(missing.is_empty(), "{missing:#?}");
        let unused: Vec<_> = ENGLISH.keys().filter(|es| !seen.iter().any(|s| s == *es)).collect();
        assert!(unused.is_empty(), "sobran: {unused:#?}");
        for (es, en) in ENGLISH.iter() {
            assert_eq!(es.matches("{}").count(), en.matches("{}").count(), "{es}");
        }
    }
}
