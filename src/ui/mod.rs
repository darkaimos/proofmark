//! Interfaz con GPUI.

mod completion;
mod formula;
mod fragments;
mod insert;
mod logo;
mod notes;
mod palette;
mod past;
mod references;
mod review;
mod search;
mod table_editor;
mod theme;
mod viewer;
mod welcome;
mod word;
mod workspace;

use gpui::*;
use gpui_component::{Root, TitleBar};
use crate::core::i18n::tf;

pub use workspace::Workspace;

pub fn symbol_names() -> impl Iterator<Item = &'static str> {
    insert::SYMBOLS.iter().map(|(.., name)| *name)
}

actions!(
    proofmark,
    [
        Compile, Save, NewDocument, OpenFolder, ExportPdf, CloseTab, NextTab, ShowInPdf, ToggleFiles, TogglePdf, FindAction, SearchProject, SearchClose,
        TableAccept, TableNext, TablePrevious, TableUp, TableDown, TablePaste, EditTable, PaletteUp, PaletteDown, PaletteClose, Bold, Italic, InlineMath,
        ZoomIn, ZoomOut, Quit, AddNote, RenameName, SaveFragment
    ]
);

pub fn run(open: Option<std::path::PathBuf>) {
    record_failures();
    let app = gpui_platform::application().with_assets(gpui_kit_assets::AllAssets);
    app.run(move |cx| {
        gpui_component::init(cx);
        theme::init(cx);
        completion::init(cx);
        bind_keys(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, initial_size(cx), cx)),
            window_min_size: Some(size(px(860.), px(520.))),
            app_id: Some("proofmark".into()),
            ..TitleBar::window_options()
        };
        let window = cx.open_window(options, move |window, cx| {
            window.set_window_title("Proofmark");
            let workspace = cx.new(|cx| Workspace::new(open, window, cx));
            cx.new(|cx| Root::new(workspace, window, cx))
        });
        cx.spawn(async move |cx| {
            if let Err(error) = window.await {
                note_failure(&tf("No se pudo abrir la ventana: {}", &[&format!("{error:#}")]));
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
}

/// Que quepa en portátiles con la pantalla ampliada.
fn initial_size(cx: &App) -> Size<Pixels> {
    let screen = cx.primary_display().map_or(size(px(1440.), px(900.)), |d| d.bounds().size);
    size(px(1360.).min(screen.width * 0.94), px(860.).min(screen.height * 0.9))
}

/// En Windows la app no tiene consola: los fallos graves se anotan en un archivo.
fn note_failure(text: &str) {
    use std::io::Write as _;
    eprintln!("{text}");
    let Some(dir) = dirs::data_local_dir().map(|d| d.join("Proofmark")) else { return };
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("fallos.txt")) {
        let _ = writeln!(file, "Proofmark {} — {text}\n", env!("CARGO_PKG_VERSION"));
    }
}

fn record_failures() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        note_failure(&format!("{info}\n{}", std::backtrace::Backtrace::force_capture()));
        default(info);
    }));
}

/// Ctrl en Windows y Linux, Cmd en macOS.
macro_rules! main {
    ($key:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-", $key) } else { concat!("ctrl-", $key) }
    };
}

fn bind_keys(cx: &mut App) {
    // Dentro del editor hacen falta en el contexto «Input» para ganar a sus propios atajos.
    let input = Some("Input");
    cx.bind_keys([
        KeyBinding::new(main!("enter"), Compile, None),
        KeyBinding::new(main!("enter"), Compile, input),
        KeyBinding::new("f5", Compile, None),
        KeyBinding::new(main!("s"), Save, None),
        KeyBinding::new(main!("n"), NewDocument, None),
        KeyBinding::new(main!("o"), OpenFolder, None),
        KeyBinding::new(main!("e"), ExportPdf, None),
        KeyBinding::new(main!("w"), CloseTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new(main!("j"), ShowInPdf, None),
        KeyBinding::new(main!("k"), FindAction, None),
        KeyBinding::new(main!("k"), FindAction, input),
        KeyBinding::new(main!("shift-f"), SearchProject, None),
        KeyBinding::new(main!("shift-f"), SearchProject, input),
        KeyBinding::new(main!("shift-n"), AddNote, None),
        KeyBinding::new(main!("shift-n"), AddNote, input),
        KeyBinding::new("f2", RenameName, None),
        KeyBinding::new("escape", SearchClose, Some("Busqueda > Input")),
        KeyBinding::new(main!("enter"), TableAccept, Some("Tabla > Input")),
        KeyBinding::new("tab", TableNext, Some("Tabla > Input")),
        KeyBinding::new("shift-tab", TablePrevious, Some("Tabla > Input")),
        KeyBinding::new("up", TableUp, Some("Tabla > Input")),
        KeyBinding::new("down", TableDown, Some("Tabla > Input")),
        KeyBinding::new(main!("v"), TablePaste, Some("Tabla > Input")),
        KeyBinding::new("shift-insert", TablePaste, Some("Tabla > Input")),
        KeyBinding::new("up", PaletteUp, Some("Buscador > Input")),
        KeyBinding::new("down", PaletteDown, Some("Buscador > Input")),
        KeyBinding::new("escape", PaletteClose, Some("Buscador > Input")),
        KeyBinding::new(main!("shift-a"), ToggleFiles, None),
        KeyBinding::new(main!("shift-a"), ToggleFiles, input),
        KeyBinding::new(main!("shift-p"), TogglePdf, None),
        KeyBinding::new(main!("shift-p"), TogglePdf, input),
        KeyBinding::new(main!("b"), Bold, input),
        KeyBinding::new(main!("i"), Italic, input),
        KeyBinding::new(main!("m"), InlineMath, input),
        KeyBinding::new(main!("="), ZoomIn, None),
        KeyBinding::new(main!("+"), ZoomIn, None),
        KeyBinding::new(main!("-"), ZoomOut, None),
        KeyBinding::new(main!("q"), Quit, None),
        KeyBinding::new("ctrl-space", gpui_component::input::ShowCompletions, input),
    ]);
}
