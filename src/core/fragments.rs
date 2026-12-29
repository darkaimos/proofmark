//! Trozos de texto propios que se escriben con una palabra corta.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::complete::Suggestion;
use super::project::write_atomic;

/// Dónde queda el cursor. `|` no vale: las tablas la usan.
pub const CARET: &str = "@@";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fragment {
    pub word: String,
    pub text: String,
}

impl Fragment {
    /// La primera línea con algo, para reconocerlo en una lista.
    pub fn summary(&self) -> String {
        let line = self.text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").replace(CARET, "");
        let short: String = line.chars().take(48).collect();
        if short.len() < line.len() { format!("{short}…") } else { short }
    }
}

fn file() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("Proofmark").join("fragmentos.json"))
}

pub fn load() -> Vec<Fragment> {
    file().map(|f| load_from(&f)).unwrap_or_default()
}

pub fn save(all: &[Fragment]) -> std::io::Result<()> {
    let file = file().ok_or(std::io::ErrorKind::NotFound)?;
    write_atomic(&file, &serde_json::to_vec_pretty(all)?)
}

fn load_from(file: &Path) -> Vec<Fragment> {
    let Ok(bytes) = std::fs::read(file) else { return Vec::new() };
    serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        // Estropeado: se aparta para no escribir encima.
        let _ = std::fs::rename(file, file.with_extension("json.bak"));
        Vec::new()
    })
}

/// Una sola palabra, para que se pueda reconocer al escribirla.
pub fn valid_word(word: &str) -> bool {
    word.chars().count() >= 2 && word.chars().all(char::is_alphanumeric)
}

/// Lo que se inserta y cuánto hay que retroceder el cursor, con la sangría de la línea donde cae.
pub fn expand(text: &str, indent: &str) -> (String, usize) {
    let text = text.replace("\r\n", "\n").replace('\n', &format!("\n{indent}"));
    match text.split_once(CARET) {
        Some((head, tail)) => {
            let tail = tail.replace(CARET, "");
            (format!("{head}{tail}"), tail.len())
        }
        None => (text, 0),
    }
}

/// Solo con la palabra entera: a medias, un Intro al final de una frase metería el fragmento sin querer.
pub fn suggest(text: &str, offset: usize, all: &[Fragment]) -> Option<(usize, Vec<Suggestion>)> {
    let line = &text[text[..offset].rfind('\n').map_or(0, |i| i + 1)..offset];
    let word = &line[line.trim_end_matches(char::is_alphanumeric).len()..];
    let before = &line[..line.len() - word.len()];
    if word.is_empty() || before.ends_with('\\') || text[offset..].starts_with(char::is_alphanumeric) {
        return None;
    }
    let found = all.iter().find(|f| f.word == word).or_else(|| all.iter().find(|f| f.word.to_lowercase() == word.to_lowercase()))?;
    let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let (insert, caret_back) = expand(&found.text, &indent);
    Some((offset - word.len(), vec![Suggestion { label: found.word.clone(), detail: found.summary(), insert, caret_back }]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(word: &str, text: &str) -> Vec<Fragment> {
        vec![Fragment { word: word.into(), text: text.into() }]
    }

    #[test]
    fn a_whole_word_brings_its_text() {
        let all = one("firma", "Un saludo,\n@@\nAna");
        let text = "  Hola firma";
        let (start, found) = suggest(text, text.len(), &all).unwrap();
        assert_eq!((start, found[0].insert.as_str(), found[0].caret_back), (7, "Un saludo,\n  \n  Ana", 6));
        assert!(suggest("Firma", 5, &all).is_some());
        for (text, at) in [("firm", 4), ("\\firma", 6), ("firmas", 5), ("firmas", 6), ("confirma", 8), ("", 0)] {
            assert!(suggest(text, at, &all).is_none(), "{text}");
        }
        assert!(suggest("añofirma", "añofirma".len(), &all).is_none());
        assert!(suggest("(firma", 6, &all).is_some());
    }

    #[test]
    fn a_broken_file_is_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("fragmentos.json");
        write_atomic(&file, &serde_json::to_vec(&one("a1", "x")).unwrap()).unwrap();
        assert_eq!(load_from(&file), one("a1", "x"));
        std::fs::write(&file, "{").unwrap();
        assert!(load_from(&file).is_empty() && file.with_extension("json.bak").exists());
        assert!(valid_word("año2") && !valid_word("a") && !valid_word("a b") && !valid_word("\\ab"));
        assert_eq!(one("a", "\n  \\begin{x}@@\n").first().unwrap().summary(), "\\begin{x}");
    }
}
