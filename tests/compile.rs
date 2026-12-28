//! Compila las plantillas de verdad. Necesita LaTeX instalado:
//! `cargo test --test compile -- --ignored`
//! Con `PROOFMARK_TECTONIC=/ruta/a/tectonic` usa Tectonic en vez del LaTeX del sistema.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use proofmark::core::engine::{Engine, EngineChoice, Output, compile};
use proofmark::core::i18n::Lang;
use proofmark::core::log::Severity;
use proofmark::core::pdf::Document;
use proofmark::core::project::full_path;
use proofmark::core::templates::TEMPLATES;

fn engine() -> Engine {
    if let Some(path) = std::env::var_os("PROOFMARK_TECTONIC") {
        return Engine::Tectonic(path.into());
    }
    Engine::detect(EngineChoice::System).expect("hace falta latexmk")
}

/// Sin punto inicial: así se parece a una carpeta normal.
fn temp() -> tempfile::TempDir {
    tempfile::Builder::new().prefix("proofmark").tempdir().unwrap()
}

fn build(folder: &std::path::Path) -> Output {
    compile(&engine(), &folder.join("main.tex"), &Arc::default(), &Arc::default()).unwrap()
}

#[test]
#[ignore]
fn every_template_compiles_cleanly() {
    let dir = temp();
    for (template, lang) in TEMPLATES.iter().flat_map(|t| [(t, Lang::Es), (t, Lang::En)]) {
        // Espacios y acentos: lo normal en «Documentos».
        let folder = dir.path().join(format!("Mi {} ñ {lang:?}", template.name));
        let main = template.create(&folder, lang).unwrap();
        let out = build(&folder);
        assert!(out.ok, "{}: {:#?}\n{}", template.id, out.issues, out.log);
        let bad: Vec<_> = out.issues.iter().filter(|i| i.severity != Severity::Layout).collect();
        assert!(bad.is_empty(), "{}: {bad:#?}", template.id);
        let document = Document::open(out.pdf.unwrap()).unwrap();
        let page = document.render(0, 1.0).unwrap();
        let ink = page.bgra.chunks(4).filter(|p| p[0] < 128).count();
        assert!(ink > 10, "{}: la página sale en blanco", template.id);
        println!("{:13} {} páginas, {:?}, {} avisos", template.id, document.sizes.len(), out.elapsed, out.issues.len());
        let sync = out.sync.expect("sin synctex");
        let any = (1..200).find_map(|l| sync.area_of(&main, l));
        assert!(any.is_some(), "{}: synctex vacío", template.id);
    }
}

/// Comprueba las letras del PDF con `pdftotext`, si está instalado.
#[test]
#[ignore]
fn spanish_signs_survive() {
    let signs = "¿Qué? ¡Sí! «comillas» “dobles” 5 € – raya — ñ ü º ª ß";
    let dir = temp();
    for (template, lang) in TEMPLATES.iter().flat_map(|t| [(t, Lang::Es), (t, Lang::En)]) {
        let folder = dir.path().join(format!("{}{lang:?}", template.id));
        let main = template.create(&folder, lang).unwrap();
        let text = std::fs::read_to_string(&main).unwrap();
        let place = match template.id {
            "presentacion" => "\\centering",
            "poster" => "\\begin{frame}[t]",
            _ => "\\end{document}",
        };
        std::fs::write(&main, text.replacen(place, &format!("{place_a}\n\n{signs}\n\n{place_b}", place_a = if place.contains("end") { "" } else { place }, place_b = if place.contains("end") { place } else { "" }), 1)).unwrap();
        let out = build(&folder);
        assert!(out.ok, "{}: {:#?}", template.id, out.issues);
        let pdf = folder.join("salida.pdf");
        std::fs::write(&pdf, out.pdf.unwrap()).unwrap();
        let Ok(shown) = std::process::Command::new("pdftotext").arg(&pdf).arg("-").output() else { return };
        let shown = String::from_utf8_lossy(&shown.stdout).split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(shown.contains(signs), "{}: {shown}", template.id);
        if template.id == "memoria" && lang == Lang::Es {
            assert!(shown.contains("Implantación"), "{shown}");
        }
    }
}

#[test]
#[ignore]
fn synctex_round_trip() {
    let dir = temp();
    let main = full_path(dir.path()).unwrap().join("main.tex");
    std::fs::write(&main, "\\documentclass{article}\n\\begin{document}\n\\section{Uno}\nPrimer párrafo con texto suficiente.\n\nSegundo párrafo, con $x^2$ dentro.\n\\newpage\nOtra página.\n\\end{document}\n").unwrap();
    for program in ["pdflatex", "xelatex"] {
        let text = std::fs::read_to_string(&main).unwrap();
        let body = text.trim_start_matches(|c| c != '\\');
        std::fs::write(&main, format!("% !TeX program = {program}\n{body}")).unwrap();
        let out = compile(&engine(), &main, &Arc::default(), &Arc::default()).unwrap();
        let sync = out.sync.unwrap();
        for (line, page) in [(4u32, 0usize), (5, 0), (7, 0), (9, 1)] {
            let area = sync.area_of(&main, line).unwrap();
            assert_eq!(area.page, page, "{program} línea {line}");
            assert!(area.x > 50.0 && area.x < 200.0 && area.y > 50.0 && area.y < 400.0, "{program} {area:?}");
            let (file, back) = sync.source_at(page, area.x + 20.0, area.y + area.height / 2.0).unwrap();
            assert_eq!(file, main);
            // TeX anota los párrafos en la línea en que terminan.
            assert!(back.abs_diff(line) <= 1, "{program}: {line} → {back}");
        }
    }
}

#[test]
#[ignore]
fn errors_point_to_the_right_file_and_line() {
    let dir = temp();
    let root = full_path(dir.path()).unwrap();
    std::fs::create_dir(root.join("cap")).unwrap();
    std::fs::write(root.join("main.tex"), "\\documentclass{article}\n\\begin{document}\n\\include{cap/uno}\nVer \\ref{nada}.\n\\end{document}\n").unwrap();
    std::fs::write(root.join("cap/uno.tex"), "Hola\n\n\\negrta{mundo}\n").unwrap();
    let out = build(&root);
    assert!(!out.ok, "{}", out.log);
    let first = &out.issues[0];
    assert_eq!((first.severity, first.line), (Severity::Error, Some(3)));
    assert_eq!(first.file.as_deref(), Some(root.join("cap/uno.tex").as_path()));
    assert!(first.hint.as_ref().unwrap().contains("\\negrta"));
    let warning = out.issues.iter().find(|i| i.severity == Severity::Warning).unwrap();
    assert_eq!((warning.file.as_deref(), warning.line), (Some(root.join("main.tex").as_path()), Some(4)));

    // Tras corregirlo tiene que salir a la primera.
    std::fs::write(root.join("cap/uno.tex"), "Hola\n\n\\textbf{mundo}\n").unwrap();
    assert!(build(&root).ok);
}

#[test]
#[ignore]
fn an_endless_document_can_be_stopped() {
    let dir = temp();
    let main = dir.path().join("main.tex");
    std::fs::write(&main, "\\documentclass{article}\n\\begin{document}\n\\def\\x{\\x}\\x\n\\end{document}\n").unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(2));
        signal.store(true, Ordering::Relaxed);
    });
    let started = Instant::now();
    let out = compile(&engine(), &main, &cancel, &Arc::default()).unwrap();
    assert!(out.cancelled);
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[test]
#[ignore]
fn a_foreign_project_cannot_run_commands() {
    let dir = temp();
    let proof = dir.path().join("prueba");
    // Con `/`: dentro de LaTeX, `\` empieza una orden también en las rutas de Windows.
    let target = proof.to_string_lossy().replace('\\', "/");
    std::fs::write(dir.path().join(".latexmkrc"), format!("system('touch {target}');")).unwrap();
    std::fs::write(
        dir.path().join("main.tex"),
        format!("\\documentclass{{article}}\n\\begin{{document}}\n\\immediate\\write18{{touch {target}}}\nHola\n\\end{{document}}\n"),
    )
    .unwrap();
    assert!(build(dir.path()).ok);
    assert!(!proof.exists());
}

#[test]
#[ignore]
fn the_encoding_fix_keeps_the_fonts() {
    let dir = temp();
    let main = dir.path().join("main.tex");
    let mut text = "\\documentclass{article}\n\\usepackage[T1]{fontenc}\n\\usepackage[scaled=0.95]{helvet}\n\\renewcommand{\\familydefault}{\\sfdefault}\n\\begin{document}\n¿Qué? \\textbf{negrita} 5 €\n\\end{document}\n".to_string();
    let (range, new) = proofmark::core::engine::encoding_fix(&text).unwrap();
    text.replace_range(range, &new);
    std::fs::write(&main, &text).unwrap();
    let out = build(dir.path());
    assert!(out.ok && out.issues.is_empty(), "{:#?}\n{text}", out.issues);
    let pdf = dir.path().join("salida.pdf");
    std::fs::write(&pdf, out.pdf.unwrap()).unwrap();
    let Ok(fonts) = std::process::Command::new("pdffonts").arg(&pdf).output() else { return };
    let fonts = String::from_utf8_lossy(&fonts.stdout).to_lowercase();
    assert!(fonts.contains("bold") && !fonts.contains("lmroman"), "{fonts}");
}

/// Cada despiste habitual sale una vez, con su línea y una explicación.
#[test]
#[ignore]
fn common_mistakes_are_explained() {
    for case in include_str!("errores.txt").split("=====\n") {
        let (name, text) = case.split_once('\n').unwrap();
        let text = match text.strip_prefix("CRUDO\n") {
            Some(raw) => raw.to_string(),
            None if text.contains("\\documentclass") => text.to_string(),
            None => format!("\\documentclass{{article}}\n\\begin{{document}}\n{text}\\end{{document}}\n"),
        };
        let dir = temp();
        std::fs::write(dir.path().join("main.tex"), &text).unwrap();
        let out = build(dir.path());
        assert!(!out.issues.is_empty(), "{name}: sin avisos");
        for issue in &out.issues {
            assert!(issue.hint.is_some() && issue.line.is_some(), "{name}: {issue:#?}");
            assert!(issue.file.as_ref().is_some_and(|f| f.ends_with("main.tex")), "{name}: {issue:#?}");
        }
        assert!(out.issues.iter().filter(|i| i.severity == Severity::Error).count() <= 1, "{name}: {:#?}", out.issues);
        // Un arreglo ofrecido tiene que arreglar.
        if let Some((range, new)) = out.issues[0].fix.as_ref().and_then(|f| f.edit(&text, out.issues[0].line)) {
            let mut fixed = text.clone();
            fixed.replace_range(range, &new);
            std::fs::write(dir.path().join("main.tex"), &fixed).unwrap();
            let again = build(dir.path());
            assert!(again.issues.is_empty(), "{name}: {fixed}\n{:#?}", again.issues);
        }
    }
}

/// El índice, las citas y las direcciones se pueden pulsar, y una referencia añadida por la app compila.
#[test]
#[ignore]
fn links_and_references_work() {
    use proofmark::core::bib::{declaration, parse};
    use proofmark::core::pdf::Target;
    let dir = temp();
    let folder = dir.path().join("enlaces");
    std::fs::create_dir_all(&folder).unwrap();
    for package in ["", "\\usepackage{biblatex}\n"] {
        let mut text = format!(
            "\\documentclass{{article}}\n\\usepackage{{hyperref}}\n{package}\\begin{{document}}\n\\tableofcontents\n\\newpage\n\
             \\section{{Uno}}\nVer \\cite{{web2020}} y \\href{{https://example.org/a}}{{esto}}.\\newpage\n\\section{{Dos}}\nFin.\n\\end{{document}}\n"
        );
        for (at, new) in declaration(&text, "refs") {
            text.insert_str(at, &new);
        }
        let mut web = parse("@misc{web2020, title={Uno & dos_tres 100%}, year={2020}, howpublished={Casa}}").unwrap();
        web.set("note", "\\url{https://example.org/b_c?d=1&e=%20}");
        std::fs::write(folder.join("refs.bib"), web.write()).unwrap();
        std::fs::write(folder.join("main.tex"), &text).unwrap();
        let out = build(&folder);
        if out.log.contains("`biblatex.sty' not found") {
            continue;
        }
        assert!(out.ok, "{package}: {:#?}\n{}", out.issues, out.log);
        let document = Document::open(out.pdf.unwrap()).unwrap();
        let first = document.links(0);
        let pages: Vec<usize> =
            first.iter().filter_map(|l| if let Target::Place { page, .. } = l.target { Some(page) } else { None }).collect();
        assert!(pages.contains(&1) && pages.contains(&2), "{package}: {first:?}");
        assert!(document.links(1).iter().any(|l| l.target == Target::Web("https://example.org/a".into())));
        let (_, height) = document.sizes[0];
        assert!(first.iter().all(|l| l.y > 0.0 && l.y + l.height < height && l.width > 5.0), "{first:?}");
        let last = document.links(2);
        assert!(last.iter().any(|l| l.target == Target::Web("https://example.org/b_c?d=1&e=%20".into())), "{package}: {last:?}");
    }
}

/// Todas las formas de tabla del editor compilan sin avisos, con cualquier cosa escrita en las celdas.
#[test]
#[ignore]
fn edited_tables_compile() {
    use proofmark::core::project::package_insertion;
    use proofmark::core::table::{Style, Table};
    let dir = temp();
    let folder = dir.path().join("tablas");
    std::fs::create_dir_all(&folder).unwrap();
    let mut body = String::new();
    for style in [Style::Book, Style::Grid, Style::Plain] {
        for long in ["l", "X"] {
            let mut table = Table::new(3, 3);
            let long_text = "Un texto bastante largo que no cabe en una sola línea de la página si no se reparte entre varias.";
            let cells = [["Nombre & más", "50 %", "a_b"], ["$x^2$ y 5 $", "{", "\\textbf{sí}"], [long_text, "fin\\", "C:\\\\x ^ ~"]];
            for (r, row) in cells.iter().enumerate() {
                for (c, cell) in row.iter().enumerate() {
                    table.cells[r][c] = if long == "l" && *cell == long_text { "corto".into() } else { cell.to_string() };
                }
            }
            table.cells[1][0] = "$x^2$ y 5 \\$".into();
            table.aligns[0] = long.into();
            table.style = style;
            body += &format!("{}\n\n", table.write_float("Ventas & gastos 100 %"));
        }
    }
    let mut text = format!("\\documentclass{{article}}\n\\begin{{document}}\n{body}\\end{{document}}\n");
    for package in ["booktabs", "tabularx", "caption"] {
        let (at, line) = package_insertion(&text, package).unwrap();
        text.insert_str(at, &line);
    }
    // Las seis comparten título, y con él la etiqueta.
    let mut n = 0;
    while let Some(at) = text.find("tab:ventas") {
        n += 1;
        text.replace_range(at..at + 10, &format!("tab:{n}"));
    }
    std::fs::write(folder.join("main.tex"), &text).unwrap();
    let out = build(&folder);
    assert!(out.ok && out.issues.is_empty(), "{:#?}\n{text}", out.issues);
}

/// La densidad de una imagen sale del PDF: 300 píxeles en 3 pulgadas son 100 por pulgada.
#[test]
#[ignore]
fn pictures_are_measured_in_the_pdf() {
    use proofmark::core::log::Severity;
    use proofmark::core::review::{Printed, review};
    use std::io::Write as _;
    let dir = temp();
    let (width, height) = (300u32, 150u32);
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    for row in 0..height {
        packed.write_all(&[0]).unwrap();
        packed.write_all(&(0..width).flat_map(|x| [x as u8, row as u8, 9]).collect::<Vec<u8>>()).unwrap();
    }
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let header = [width.to_be_bytes().as_slice(), &height.to_be_bytes(), &[8, 2, 0, 0, 0]].concat();
    for (kind, data) in [(b"IHDR", header), (b"IDAT", packed.finish().unwrap()), (b"IEND", vec![])] {
        png.extend((data.len() as u32).to_be_bytes());
        let body = [kind.as_slice(), &data].concat();
        let mut crc = flate2::Crc::new();
        crc.update(&body);
        png.extend(&body);
        png.extend(crc.sum().to_be_bytes());
    }
    std::fs::write(dir.path().join("foto.png"), png).unwrap();
    let text = "\\documentclass[a4paper]{article}\n\\usepackage{graphicx}\n\\begin{document}\nHola\n\\newpage\n\\includegraphics[width=3in]{foto}\n\n\\includegraphics[width=1in]{foto}\n\n\\includegraphics[width=3in,angle=30]{foto}\n\\end{document}\n";
    std::fs::write(dir.path().join("main.tex"), text).unwrap();
    let out = build(dir.path());
    assert!(out.ok, "{:#?}", out.issues);
    let document = Document::open(out.pdf.unwrap()).unwrap();
    let pictures = document.pictures();
    let found: Vec<_> = pictures.iter().map(|p| (p.page, p.pixels, p.density.round(), p.width.round(), p.height.round())).collect();
    let big = (1, (300, 150), 100.0, 216.0, 108.0);
    assert_eq!(found, [big, (1, (300, 150), 300.0, 72.0, 36.0), big]);
    let files = [(dir.path().join("main.tex"), text.to_string())];
    let found = review(&files, &out.issues, &Printed { size: document.sizes.first().copied(), pictures });
    let found: Vec<_> = found.iter().filter(|i| i.severity == Severity::Warning).map(|i| (i.line, i.message.as_str())).collect();
    assert_eq!(found, [(Some(6), "foto (300 × 150)")]);
}
