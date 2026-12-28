//! Compila con Tectonic (motor propio, un solo archivo) o con el LaTeX del sistema.

use std::io::{BufRead as _, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow};
use serde::{Deserialize, Serialize};

use super::i18n::{t, tf};
use super::log::{self, Issue, Severity};
use super::project::{BUILD_DIR, magic};
use super::synctex::SyncTex;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EngineChoice {
    #[default]
    Auto,
    Tectonic,
    System,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Engine {
    Tectonic(PathBuf),
    /// TeX Live o MiKTeX, a través de latexmk.
    Latexmk(PathBuf),
}

impl Engine {
    pub fn name(&self) -> &'static str {
        match self {
            Engine::Tectonic(_) => "Tectonic",
            Engine::Latexmk(_) => t("LaTeX del sistema"),
        }
    }

    pub fn detect(choice: EngineChoice) -> Option<Self> {
        let tectonic = || {
            super::install::TECTONIC.installed().or_else(|| find_in_path("tectonic")).map(Engine::Tectonic)
        };
        let system = || {
            let latexmk = find_in_path("latexmk")?;
            find_in_path("pdflatex")?;
            // latexmk es un script de Perl, y Windows no lo trae.
            if cfg!(windows) && find_in_path("perl").is_none() {
                return None;
            }
            Some(Engine::Latexmk(latexmk))
        };
        match choice {
            EngineChoice::Auto => tectonic().or_else(system),
            EngineChoice::Tectonic => tectonic(),
            EngineChoice::System => system(),
        }
    }
}

pub struct Output {
    /// `false` si hubo errores, aunque exista un PDF a medias.
    pub ok: bool,
    pub cancelled: bool,
    pub pdf: Option<Vec<u8>>,
    pub sync: Option<SyncTex>,
    pub issues: Vec<Issue>,
    pub log: String,
    pub elapsed: Duration,
}

/// Como `compile`, pero se rinde al pasar `limit`: algunos errores dejan a LaTeX dando vueltas para siempre.
pub fn compile_within(engine: &Engine, main: &Path, limit: Duration, cancel: &Arc<AtomicBool>) -> Result<Output> {
    let stop = Arc::new(AtomicBool::new(false));
    let (done, finished) = std::sync::mpsc::channel::<()>();
    let (outer, inner) = (cancel.clone(), stop.clone());
    std::thread::spawn(move || {
        let started = Instant::now();
        // Se despierta solo si aún no ha acabado.
        while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = finished.recv_timeout(Duration::from_millis(100)) {
            if outer.load(Ordering::Relaxed) || started.elapsed() > limit {
                inner.store(true, Ordering::Relaxed);
                break;
            }
        }
    });
    let out = compile(engine, main, &stop, &Arc::default());
    drop(done);
    out
}

/// Bloquea hasta terminar: hay que llamarla desde un hilo de trabajo.
///
/// `downloads` cuenta los archivos que Tectonic va bajando.
pub fn compile(
    engine: &Engine,
    main: &Path,
    cancel: &Arc<AtomicBool>,
    downloads: &Arc<AtomicUsize>,
) -> Result<Output> {
    let started = Instant::now();
    let dir = main.parent().context(t("el documento no está en ninguna carpeta"))?;
    let file = main.file_name().context(t("nombre de archivo no válido"))?;
    let stem = main.file_stem().context(t("nombre de archivo no válido"))?.to_string_lossy().into_owned();
    let source = std::fs::read_to_string(main).with_context(|| tf("no se pudo leer {}", &[&main.display()]))?;
    let build = dir.join(BUILD_DIR);
    if !build.is_dir() {
        std::fs::create_dir_all(&build).context(t("no se pudo crear la carpeta de compilación"))?;
        hide(&build);
    }
    let pdf_path = build.join(format!("{stem}.pdf"));
    let previous = modified(&pdf_path);

    let mut command = match engine {
        Engine::Tectonic(exe) => {
            let mut c = Command::new(exe);
            c.args(["-X", "compile", "--synctex", "--keep-logs", "--untrusted", "--outdir", BUILD_DIR]);
            // Como el resto de motores: un error no impide ver el resto del documento.
            c.args(["-Z", "continue-on-errors"]);
            // Sin esto, los documentos que no usan `geometry` salen en tamaño carta.
            let paper = if source.contains("letterpaper") { "letter" } else { "a4" };
            c.arg("-Z").arg(format!("paper-size={paper}"));
            c
        }
        Engine::Latexmk(exe) => {
            mirror_folders(dir, &build);
            let mut c = Command::new(exe);
            // -norc: un .latexmkrc dentro de un proyecto ajeno podría ejecutar cualquier cosa.
            c.args(["-norc", "-interaction=nonstopmode", "-file-line-error", "-synctex=1"]);
            c.arg("-latexoption=-no-shell-escape");
            c.arg(format!("-outdir={BUILD_DIR}"));
            c.arg(match program(&source) {
                Program::Pdf => "-pdf",
                Program::Xe => "-xelatex",
                Program::Lua => "-lualatex",
            });
            // Un fallo anterior no debe impedir reintentarlo.
            c.arg("-g");
            c
        }
    };
    // Con `./`, un archivo llamado «-algo.tex» no se confunde con una opción.
    command
        .arg(Path::new(".").join(file).to_string_lossy().replace('\\', "/"))
        .current_dir(dir)
        .env("max_print_line", "1000")
        .env("error_line", "254")
        .env("half_error_line", "238")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    own_process_group(&mut command);

    let mut child = command.spawn().with_context(|| tf("no se pudo iniciar {}", &[&engine.name()]))?;
    let stdout = drain(child.stdout.take(), downloads.clone());
    let stderr = drain(child.stderr.take(), downloads.clone());

    let mut cancelled = false;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            kill_tree(&mut child);
            break child.wait()?;
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    if cancelled {
        // Sin esperar a los lectores: un proceso rezagado podría mantener abierta la salida.
        return Ok(Output {
            ok: false,
            cancelled: true,
            pdf: None,
            sync: None,
            issues: Vec::new(),
            log: String::new(),
            elapsed: started.elapsed(),
        });
    }
    let console = format!("{}{}", stdout.join().unwrap_or_default(), stderr.join().unwrap_or_default());

    let log_file = std::fs::read(build.join(format!("{stem}.log")))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let (text, mut issues) = match engine {
        Engine::Tectonic(_) => {
            // La consola dice en qué archivo está cada error; los avisos solo van al registro.
            let mut issues = log::parse(&last_run(&console, &log_file), dir);
            for issue in log::parse(&log_file, dir) {
                if issue.severity != Severity::Error && !issues.contains(&issue) {
                    issues.push(issue);
                }
            }
            if let Some(line) = encoding_trouble(&source, dir) {
                issues.push(log::encoding_issue(main, line));
            }
            issues.sort_by_key(|i| i.severity);
            (format!("{console}\n{log_file}"), issues)
        }
        Engine::Latexmk(_) => {
            let text = if log_file.is_empty() { console } else { log_file };
            let issues = log::parse(&text, dir);
            (text, issues)
        }
    };

    super::diagnose::refine(&mut issues, main, &super::diagnose::sources(main, &source));
    super::fixes::assign(&mut issues, &source, |file| std::fs::read_to_string(file).ok());

    // Tectonic termina «bien» aunque haya seguido adelante tras un error.
    let ok = status.success() && !issues.iter().any(|i| i.severity == Severity::Error);
    if !ok && !issues.iter().any(|i| i.severity == Severity::Error) {
        issues.insert(0, unknown_failure(&text));
        super::diagnose::refine(&mut issues, main, &super::diagnose::sources(main, &source));
    }
    if !ok {
        // Tras un error no se llega a leer la bibliografía: esas citas seguramente están bien.
        issues.retain(|i| i.severity == Severity::Error || !(i.message.contains("undefined") && i.message.contains("Citation")));
    }
    let fresh = modified(&pdf_path).is_some_and(|m| Some(m) != previous) || ok;
    let pdf = fresh.then(|| std::fs::read(&pdf_path).ok()).flatten().filter(|b| b.starts_with(b"%PDF"));
    if ok && pdf.is_none() {
        return Err(anyhow!(t("la compilación terminó, pero no apareció el PDF")));
    }
    let sync = pdf.as_ref().and_then(|_| SyncTex::load(&build.join(format!("{stem}.synctex.gz")), dir).ok());

    Ok(Output { ok, cancelled: false, pdf, sync, issues, log: text, elapsed: started.elapsed() })
}

fn unknown_failure(text: &str) -> Issue {
    let offline = ["couldn't get it from the internet", "error sending request", "failed to lookup address"]
        .iter()
        .any(|t| text.contains(t));
    Issue {
        severity: Severity::Error,
        file: None,
        line: None,
        message: if offline { t("No se pudieron descargar los paquetes") } else { t("La compilación ha fallado") }.into(),
        hint: Some(
            if offline {
                t("La primera vez que usas un paquete hace falta Internet. Conéctate y vuelve a compilar.")
            } else {
                t("No se ha identificado la causa. Abre el registro completo para ver los detalles.")
            }
            .into(),
        ),
        fix: None,
    }
}

/// Se queda con los mensajes de la última pasada, porque cada una los repite, y añade
/// a cada error el contexto «l.N …» que solo está en el registro.
fn last_run(console: &str, log_file: &str) -> String {
    let lines: Vec<&str> = console.lines().collect();
    let last = lines.iter().rposition(|l| l.contains("unning TeX ")).unwrap_or(0);
    let in_source = |line: &str| line.contains(".tex:");
    let mut marks = log_file
        .lines()
        .filter(|l| l.starts_with("l.") && l[2..].starts_with(|c: char| c.is_ascii_digit()))
        .peekable();
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        let error = line.starts_with("error: ");
        // Los avisos sobre el texto ya se leen, más completos, del registro.
        if in_source(line) && (i < last || !error) {
            continue;
        }
        out.push_str(line);
        out.push('\n');
        if error && in_source(line) {
            let number = |mark: &&str| mark[2..].split(' ').next().is_some_and(|n| line.contains(&format!(":{n}: ")));
            if let Some(mark) = marks.next_if(number) {
                out.push_str(mark);
                out.push('\n');
            }
        }
    }
    out
}

#[derive(Debug, PartialEq, Eq)]
enum Program {
    Pdf,
    Xe,
    Lua,
}

/// Respeta `% !TeX program = …`; si no, usa XeLaTeX cuando el documento lo necesita.
fn program(source: &str) -> Program {
    match magic(source, "program").or_else(|| magic(source, "ts-program")).map(|p| p.to_lowercase()).as_deref() {
        Some("xelatex") => return Program::Xe,
        Some("lualatex") => return Program::Lua,
        Some("pdflatex") => return Program::Pdf,
        _ => {}
    }
    // Un documento preparado para todos los motores va bien, y más rápido, con pdfLaTeX.
    if source.contains("\\ifpdftex") || source.contains("\\ifPDFTeX") {
        return Program::Pdf;
    }
    let needs_unicode = source.lines().take_while(|l| !l.contains("\\begin{document}")).any(|l| {
        let l = super::outline::strip_comment(l);
        l.contains("{fontspec}") || l.contains("{unicode-math}") || l.contains("\\setmainfont")
    });
    if needs_unicode { Program::Xe } else { Program::Pdf }
}

const T1: &str = "\\usepackage[T1]{fontenc}";

/// Tectonic es XeTeX: con T1 lee cada carácter como si fuera su número en esa tabla, y
/// «¿» sale como «£». Devuelve la línea culpable si el proyecto usa signos afectados.
fn encoding_trouble(source: &str, dir: &Path) -> Option<u32> {
    if source.contains("\\ifpdftex") || source.contains("\\ifPDFTeX") || source.contains("{fontspec}") {
        return None;
    }
    let line = source.lines().position(|l| super::outline::strip_comment(l).replace(' ', "").contains(T1))? as u32 + 1;
    // Las letras de À a ÿ coinciden en ambas tablas, salvo ß y ÿ.
    let broken = |c: char| !c.is_ascii() && (!('À'..='þ').contains(&c) || "×ß÷".contains(c));
    let affected = |text: &str| text.lines().any(|l| super::outline::strip_comment(l).contains(broken));
    let used = affected(source)
        || super::project::scan(dir)
            .iter()
            .filter(|e| !e.is_dir && super::project::kind(&e.path) == super::project::FileKind::Tex)
            .any(|e| std::fs::read_to_string(&e.path).is_ok_and(|t| affected(&t)));
    used.then_some(line)
}

/// Sustituye esa línea por una que elige según el motor: (rango, texto nuevo).
pub fn encoding_fix(source: &str) -> Option<(std::ops::Range<usize>, String)> {
    let mut offset = 0;
    for raw in source.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\n', '\r']);
        if super::outline::strip_comment(line).replace(' ', "").contains(T1) {
            let fonts = matching_fonts(source);
            let new = format!(
                "\\usepackage{{iftex}}\n\\ifpdftex\n  {}\n\\else\n  \\usepackage{{fontspec}}\n{fonts}\\fi",
                line.trim()
            );
            return Some((offset..offset + line.len(), new));
        }
        offset += raw.len();
    }
    None
}

/// Los paquetes clásicos de letra no sirven con fontspec: se usa su equivalente moderno.
fn matching_fonts(source: &str) -> String {
    const FONTS: &[(&str, &str, &str)] = &[
        ("helvet", "\\setsansfont", "texgyreheros"),
        ("mathptmx", "\\setmainfont", "texgyretermes"),
        ("times", "\\setmainfont", "texgyretermes"),
        ("mathpazo", "\\setmainfont", "texgyrepagella"),
        ("palatino", "\\setmainfont", "texgyrepagella"),
        ("courier", "\\setmonofont", "texgyrecursor"),
    ];
    let loaded: Vec<&str> = source
        .lines()
        .map(super::outline::strip_comment)
        .filter(|l| l.contains("\\usepackage"))
        .flat_map(|l| l.rsplit('{').next().unwrap_or("").trim_end().trim_end_matches('}').split(','))
        .map(str::trim)
        .collect();
    let mut out = String::new();
    for (_, order, font) in FONTS.iter().filter(|(p, ..)| loaded.contains(p)) {
        out.push_str(&format!(
            "    {order}{{{font}}}[Extension=.otf, UprightFont=*-regular, BoldFont=*-bold,\n      ItalicFont=*-italic, BoldItalicFont=*-bolditalic]\n"
        ));
    }
    if out.is_empty() {
        out
    } else {
        // Justo antes de empezar el documento, para que mande sobre los paquetes que se cargan después.
        format!("  \\AddToHook{{begindocument/before}}{{%\n{out}  }}\n")
    }
}

/// Para documentos que ya cargan fontspec pero siguen pidiendo letras clásicas.
pub fn fonts_fix(source: &str) -> Option<(std::ops::Range<usize>, String)> {
    let fonts = matching_fonts(source);
    if fonts.is_empty() || source.contains("texgyre") {
        return None;
    }
    let mut offset = 0;
    for raw in source.split_inclusive('\n') {
        offset += raw.len();
        if super::outline::strip_comment(raw).contains("{fontspec}") {
            let new = if raw.ends_with('\n') { fonts } else { format!("\n{fonts}") };
            return Some((offset..offset, new));
        }
    }
    None
}

/// `\include{cap/uno}` escribe `cap/uno.aux`, así que la carpeta debe existir en destino.
fn mirror_folders(dir: &Path, build: &Path) {
    for entry in super::project::scan(dir).into_iter().filter(|e| e.is_dir) {
        if let Ok(relative) = entry.path.strip_prefix(dir) {
            let _ = std::fs::create_dir_all(build.join(relative));
        }
    }
}

fn modified(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

fn drain(pipe: Option<impl Read + Send + 'static>, downloads: Arc<AtomicUsize>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = pipe {
            let mut lines = BufReader::new(pipe);
            let mut start = 0;
            while lines.read_until(b'\n', &mut bytes).is_ok_and(|n| n > 0) {
                if bytes[start..].starts_with(b"note: downloading ") {
                    downloads.fetch_add(1, Ordering::Relaxed);
                }
                start = bytes.len();
            }
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

#[cfg(unix)]
pub(super) fn own_process_group(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(windows)]
pub(super) fn own_process_group(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

/// En Windows el punto inicial no oculta la carpeta.
fn hide(_folder: &Path) {
    #[cfg(windows)]
    {
        let mut command = Command::new("attrib");
        command.arg("+H").arg(_folder).stdout(Stdio::null()).stderr(Stdio::null());
        own_process_group(&mut command);
        let _ = command.status();
    }
}

/// latexmk lanza otros procesos: hay que parar el árbol entero.
fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    // SAFETY: el grupo se creó con el propio proceso, que aún no se ha recogido con `wait`.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        let mut command = Command::new("taskkill");
        command.args(["/T", "/F", "/PID", &child.id().to_string()]).stdout(Stdio::null()).stderr(Stdio::null());
        own_process_group(&mut command);
        let _ = command.status();
    }
    let _ = child.kill();
}

pub fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    // Una app abierta desde el Finder no hereda el PATH de la terminal.
    if cfg!(target_os = "macos") {
        dirs.extend(["/Library/TeX/texbin", "/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    let names: Vec<String> = if cfg!(windows) {
        ["exe", "cmd", "bat"].iter().map(|e| format!("{name}.{e}")).collect()
    } else {
        vec![name.to_string()]
    };
    dirs.iter().filter(|d| d.is_absolute()).flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_is_detected_and_fixed() {
        let dir = tempfile::tempdir().unwrap();
        let doc = |body: &str| format!("\\documentclass{{article}}\n\\usepackage[T1]{{fontenc}} % x\n\\begin{{document}}\n{body}\n\\end{{document}}\n");
        assert_eq!(encoding_trouble(&doc("Año, canción, Ñu"), dir.path()), None);
        assert_eq!(encoding_trouble(&doc("¿Qué?"), dir.path()), Some(2));
        std::fs::write(dir.path().join("cap.tex"), "Cuesta 5 €").unwrap();
        assert_eq!(encoding_trouble(&doc("hola"), dir.path()), Some(2));
        let mut text = doc("¿Qué?");
        let (range, new) = encoding_fix(&text).unwrap();
        text.replace_range(range, &new);
        assert!(text.contains("\\fi\n\\begin{document}"), "{text}");
        assert_eq!(encoding_trouble(&text, dir.path()), None);
        assert_eq!(program(&text), Program::Pdf);
    }

    #[test]
    fn repeated_runs_count_once() {
        let console = "note: Running TeX ...\nerror: a.tex:3: Undefined control sequence\nnote: Rerunning TeX because x\nerror: a.tex:3: Undefined control sequence\nwarning: a.tex:9: Overfull \\hbox\n";
        let text = last_run(console, "! Undefined control sequence.\nl.3 \\negrta\n");
        assert_eq!(text.matches("error:").count(), 1);
        assert!(text.contains("l.3 \\negrta"));
        assert!(!text.contains("Overfull"));
    }

    #[test]
    fn chooses_the_program() {
        assert_eq!(program("\\documentclass{article}"), Program::Pdf);
        assert_eq!(program("% !TeX program = lualatex\n"), Program::Lua);
        assert_eq!(program("\\usepackage{fontspec}\n\\begin{document}"), Program::Xe);
        assert_eq!(program("%\\usepackage{fontspec}\n\\begin{document}"), Program::Pdf);
    }
}
