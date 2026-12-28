//! El PDF con los cambios marcados. Necesita un motor de LaTeX:
//!   cargo test --test marked -- --ignored
//! Con PROOFMARK_SALIDA=carpeta se quedan ahí los PDF, para mirarlos.

use std::path::Path;
use std::sync::Arc;

use proofmark::core::engine::{Engine, EngineChoice};
use proofmark::core::history::History;
use proofmark::core::i18n::Lang;
use proofmark::core::marked::marked;
use proofmark::core::project;
use proofmark::core::templates::TEMPLATES;

fn engine() -> Engine {
    match std::env::var_os("PROOFMARK_TECTONIC") {
        Some(path) => Engine::Tectonic(path.into()),
        None => Engine::detect(EngineChoice::System).expect("hace falta un motor de LaTeX"),
    }
}

/// Cambia un poco de todo: palabras, renglones enteros, fórmulas y puntos de listas.
fn edit(text: &str) -> String {
    let (head, body) = text.split_once("\\begin{document}").map_or(("", text), |(a, b)| (a, b));
    let mut out = String::from(head);
    if !head.is_empty() {
        out.push_str("\\begin{document}");
    }
    let mut count = 0;
    for line in body.split_inclusive('\n') {
        let plain = line.trim();
        // Solo renglones de texto: tocar una orden o una fórmula daría un documento roto.
        let words = plain.strip_prefix("\\item ").unwrap_or(plain);
        let written = words.len() > 20 && words.starts_with(char::is_alphabetic) && !plain.contains('&') && !plain.contains("\\h") && !plain.contains("\\frac");
        count += written as usize;
        match (written, count % 4) {
            (true, 1) => out.push_str(&line.replacen(" de ", " según ", 1).replacen(" the ", " that ", 1).replacen(". ", " y algo más. ", 1).replacen("a", "áé", 1)),
            (true, 2) if plain.starts_with("\\item ") => {}
            (true, 3) => {
                out.push_str(line);
                if !plain.starts_with("\\section") {
                    out.push_str("Un renglón nuevo, con $a^2$ y un 50\\,\\% más. ");
                }
            }
            _ => out.push_str(&line.replace("\\frac", "\\dfrac").replace("12,4", "13,5").replace("12.4", "13.5")),
        }
    }
    out
}

#[test]
#[ignore]
fn every_template_can_be_marked_both_ways() {
    let engine = engine();
    let mut bad = Vec::new();
    for template in TEMPLATES.iter().filter(|t| t.id != "vacio") {
        for lang in [Lang::Es, Lang::En] {
            let dir = tempfile::Builder::new().prefix("proofmark").tempdir().unwrap();
            let root = dir.path().join("doc ñ");
            template.create(&root, lang).unwrap();
            let history = History::at(&root, &dir.path().join("historial"));
            history.save(1000, 0).unwrap();
            for entry in project::scan(&root).iter().filter(|e| project::kind(&e.path) == project::FileKind::Tex) {
                std::fs::write(&entry.path, edit(&std::fs::read_to_string(&entry.path).unwrap())).unwrap();
            }
            history.save(2000, 0).unwrap();
            let versions = history.versions();
            let main = root.join("main.tex");
            let out = marked(&engine, &history, &versions[0], &main, &Arc::default()).unwrap().unwrap();
            if !out.clean { bad.push(format!("{} {lang:?}", template.id)); }
            assert!(out.added > 0, "{} {lang:?}", template.id);
            save(&format!("{}-{lang:?}", template.id), &out.pdf);

            // Al revés: ahora está lo de antes.
            for (name, _) in &versions[0].files {
                std::fs::write(history.path(name), history.bytes(&versions[0], name).unwrap()).unwrap();
            }
            let back = marked(&engine, &history, &versions[1], &main, &Arc::default()).unwrap().unwrap();
            if !back.clean { bad.push(format!("{} {lang:?} al revés", template.id)); }
            assert!(marked(&engine, &history, &versions[0], &main, &Arc::default()).is_err(), "no hay cambios");
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

fn save(name: &str, pdf: &[u8]) {
    if let Some(out) = std::env::var_os("PROOFMARK_SALIDA") {
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(Path::new(&out).join(format!("{name}.pdf")), pdf).unwrap();
    }
}

#[test]
#[ignore]
fn a_document_that_never_ends_is_given_up() {
    let dir = tempfile::Builder::new().prefix("proofmark").tempdir().unwrap();
    let main = dir.path().join("main.tex");
    std::fs::write(&main, "\\documentclass{article}\\begin{document}\\def\\x{\\x}\\x\\end{document}").unwrap();
    let start = std::time::Instant::now();
    let out = proofmark::core::engine::compile_within(&engine(), &main, std::time::Duration::from_secs(4), &Arc::default()).unwrap();
    assert!(out.cancelled && start.elapsed().as_secs() < 15);
}
