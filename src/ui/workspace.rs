//! La ventana principal: archivos, editor, compilación y problemas.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{
    Copy, CorrectSpelling, Cut, Editor, EditorState, Input, InputEvent, InputState, LearnSpelling, Paste, Position, RopeExt as _, SelectAll,
    SpellChecker, TextDecoration, TextDecorationCollection,
};
use gpui_component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_component::native_menu::NativeMenu;
use gpui_component::notification::Notification;
use gpui_component::popover::Popover;
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::spinner::Spinner;
use gpui_component::tooltip::Tooltip;
use gpui_component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _, TitleBar, WindowExt as _,
    h_flex, h_resizable, resizable_panel, v_flex, v_resizable,
};
use gpui_kit_assets::IconName;

use super::completion::{LANGUAGE, LatexCompletion, Offered, caret_after_accept};
use super::formula::Formulas;
use super::insert::{self, Snippet};
use super::review::Review;
use super::search::Search;
use super::logo;
use super::notes::Notes;
use super::palette::{self, Palette};
use super::past::{self, Past};
use super::viewer::{Viewer, ViewerEvent};
use super::welcome::Pick;
use super::word::Working;
use super::*;
use crate::core::complete::Index;
use crate::core::fragments::{self, Fragment};
use crate::core::engine::{self, Engine, EngineChoice, Output};
use crate::core::i18n::{Lang, lang, set_lang, system_lang, t, tf};
use crate::core::fixes::Fix;
use crate::core::log::{Issue, Severity};
use crate::core::names;
use crate::core::outline::{self, Heading};
use crate::core::pdf::Document;
use crate::core::project::{self, Entry, FileKind};
use crate::core::settings::{Settings, ThemeChoice, documents_dir};
use crate::core::spell::{self, SpellChoice, Speller};
use crate::core::table::{self, Table};
use crate::core::own_templates::OwnTemplates;
use crate::core::templates::TEMPLATES;
use crate::core::{import, install, synctex::SyncTex, word};

const AUTOSAVE: Duration = Duration::from_millis(500);
const SPELL: Duration = Duration::from_millis(450);
const AUTOCOMPILE: Duration = Duration::from_millis(900);
/// Cada cuánto se mira si otro programa ha tocado el proyecto.
const WATCH: Duration = Duration::from_millis(1500);

pub(super) struct Doc {
    pub(super) path: PathBuf,
    pub(super) state: Entity<EditorState>,
    dirty: bool,
    /// Alguien más ha cambiado el archivo mientras había cambios sin guardar.
    conflict: bool,
    /// Por qué falló el último guardado, si falló.
    save_error: Option<String>,
    disk_time: Option<SystemTime>,
    /// Lo último que se sabe que hay en el disco, con saltos `\n`.
    saved: SharedString,
    crlf: bool,
    /// Coincidencia en la que está la búsqueda, mientras está abierta.
    found: Option<Range<usize>>,
    /// El subrayado de las faltas de ortografía.
    misspelled: TextDecorationCollection,
    /// El de los avisos: sin tree-sitter, gpui-component los pinta transparentes.
    warned: TextDecorationCollection,
    _subscriptions: [Subscription; 2],
}

/// El corrector tal como lo pide el editor.
struct Checker {
    speller: Rc<Speller>,
    workspace: WeakEntity<Workspace>,
}

impl SpellChecker for Checker {
    fn misspelled_words(&self, text: &str, _: &App) -> Vec<Range<usize>> {
        self.speller.wrong(text)
    }

    fn guesses(&self, word: &str, _: &App) -> Vec<SharedString> {
        self.speller.guesses(word).into_iter().map(Into::into).collect()
    }

    fn learn(&self, word: &str, cx: &mut App) {
        self.speller.learn(word);
        let workspace = self.workspace.clone();
        cx.defer(move |cx| {
            let _ = workspace.update(cx, |this, cx| this.set_checker(cx));
        });
    }
}

type Stamps = HashMap<PathBuf, Option<SystemTime>>;

pub(super) struct Project {
    pub(super) root: PathBuf,
    pub(super) entries: Vec<Entry>,
    collapsed: HashSet<PathBuf>,
}

#[derive(Default)]
struct Build {
    cancel: Option<Arc<AtomicBool>>,
    downloads: Arc<AtomicUsize>,
    /// Ha habido cambios durante la compilación: hay que repetirla.
    again: bool,
    issues: Vec<Issue>,
    log: SharedString,
    /// Resultado de la última: (sin errores, duración).
    last: Option<(bool, Duration)>,
    /// El PDF en memoria: el del disco puede estar a medio escribir.
    pdf: Option<Arc<Vec<u8>>>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Panel {
    Closed,
    Issues,
    Log,
    Review,
    Search,
}

pub struct Workspace {
    pub(super) settings: Settings,
    pub(super) engine: Option<Engine>,
    pub(super) project: Option<Project>,
    /// El documento que se compila. Buscarlo lee archivos, así que se recuerda.
    pub(super) main: Option<PathBuf>,
    pub(super) docs: Vec<Doc>,
    pub(super) active: usize,
    pub(super) formulas: Formulas,
    pub(super) review: Review,
    pub(super) search: Option<Search>,
    pub(super) notes: Notes,
    /// Una descarga o conversión de Word en marcha.
    pub(super) working: Option<Working>,
    index: Rc<RefCell<Index>>,
    offered: Offered,
    pub(super) fragments: Rc<RefCell<Vec<Fragment>>>,
    build: Build,
    pub(super) panel: Panel,
    pub(super) viewer: Entity<Viewer>,
    pub(super) outline: Vec<(PathBuf, Heading)>,
    words: usize,
    installing: Option<f32>,
    pub(super) template: Pick,
    pub(super) own_templates: Vec<String>,
    pub(super) name_input: Entity<InputState>,
    pub(super) create_error: Option<SharedString>,
    table_size: (usize, usize),
    save_task: Option<Task<()>>,
    spell_task: Option<Task<()>>,
    files_scroll: UniformListScrollHandle,
    outline_scroll: UniformListScrollHandle,
    /// Fechas de los archivos del proyecto que no están abiertos, para notar cambios de otros programas.
    stamps: Stamps,
    /// Las versiones anteriores, mientras se miran.
    pub(super) past: Option<Past>,
    pub(super) palette: Option<Palette>,
    speller: Rc<Speller>,
    /// Sección del esquema en la que está el cursor.
    current_heading: Option<usize>,
    /// Hay cambios posteriores al comienzo de la última compilación.
    edited_since: bool,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(open: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = Settings::load();
        apply_language(settings.language);
        theme::apply(settings.theme(), cx);
        let viewer = cx.new(|cx| Viewer::new(window, cx));
        let name_input = cx.new(|cx| InputState::new(window, cx).placeholder(t("Mi documento")));
        let subscriptions = vec![
            cx.subscribe_in(&viewer, window, |this, _, event: &ViewerEvent, window, cx| match event {
                ViewerEvent::GoToSource { file, line } => this.go_to(file, *line, window, cx),
                ViewerEvent::Export => this.export(window, cx),
            }),
            cx.subscribe_in(&name_input, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.create_document(window, cx),
                InputEvent::Change => {
                    this.create_error = None;
                    cx.notify();
                }
                _ => {}
            }),
            cx.on_focus_lost(window, |this, window, cx| this.take_keyboard(window, cx)),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.check_disk(window, cx);
                } else {
                    this.save_all(cx);
                }
            }),
            cx.on_app_quit(|this, cx| {
                this.stop_build();
                if let Some(working) = &this.working {
                    working.cancel();
                }
                this.save_or_copy(cx);
                // Un momento para que la compilación en marcha reciba la señal y no quede suelta.
                let pause = cx.background_executor().timer(Duration::from_millis(250));
                async move { pause.await }
            }),
        ];
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.stop_build();
                if let Some(working) = &this.working {
                    working.cancel();
                }
                this.save_or_copy(cx);
            });
            true
        });

        let mut this = Self {
            engine: Engine::detect(settings.engine),
            settings,
            project: None,
            main: None,
            docs: Vec::new(),
            active: 0,
            index: Rc::default(),
            offered: Rc::default(),
            fragments: Rc::new(RefCell::new(fragments::load())),
            formulas: Formulas::default(),
            review: Review::default(),
            search: None,
            notes: Notes::default(),
            working: None,
            build: Build::default(),
            panel: Panel::Closed,
            viewer,
            outline: Vec::new(),
            words: 0,
            installing: None,
            template: Pick::BuiltIn(0),
            own_templates: OwnTemplates::of_user().map(|own| own.list()).unwrap_or_default(),
            name_input,
            create_error: None,
            table_size: (0, 0),
            save_task: None,
            spell_task: None,
            files_scroll: UniformListScrollHandle::new(),
            outline_scroll: UniformListScrollHandle::new(),
            stamps: Stamps::new(),
            past: None,
            palette: None,
            speller: Rc::default(),
            current_heading: None,
            edited_since: false,
            _subscriptions: subscriptions,
        };
        this.watch_disk(window, cx);
        this.look_for_update(cx);
        cx.defer_in(window, |this, window, cx| {
            if window.focused(cx).is_none() {
                this.take_keyboard(window, cx);
            }
        });
        if let Some(path) = open {
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) || word::readable(&path) {
                // La ventana todavía se está creando.
                cx.defer_in(window, move |this, window, cx| {
                    this.import_file(&path, window, cx);
                });
            } else {
                this.open_project(&path, window, cx);
            }
        }
        this
    }

    // ---------------------------------------------------------------- Proyecto

    /// Acepta una carpeta o un `.tex` suelto.
    pub(super) fn open_project(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = project::full_path(path) else {
            self.error(tf("No encuentro {}", &[&path.display()]), window, cx);
            return;
        };
        let (root, file) = if path.is_dir() {
            (path, None)
        } else {
            // Un capítulo suelto se abre dentro de su proyecto.
            let main = project::owner(&path);
            let near = main.as_deref().unwrap_or(&path).parent().unwrap_or(&path);
            let root = if path.starts_with(near) { near } else { path.parent().unwrap_or(&path) };
            (root.to_path_buf(), Some(path.clone()))
        };
        self.close_project(cx);
        let entries = project::scan(&root);
        *self.index.borrow_mut() = Index::build(&root, &entries);
        let first = file.or_else(|| project::main_file(&root, None, &entries)).or_else(|| {
            entries.iter().find(|e| !e.is_dir && project::kind(&e.path) == FileKind::Tex).map(|e| e.path.clone())
        });
        let name = root.file_name().unwrap_or_default().to_string_lossy().into_owned();
        window.set_window_title(&format!("{name} — Proofmark"));
        self.settings.remember(&root);
        self.settings.save();
        self.project = Some(Project { root, entries, collapsed: HashSet::new() });
        if let Some(first) = first {
            self.open_file(&first, window, cx);
            self.compile(window, cx);
        }
        self.remember_version(0, cx);
        cx.notify();
    }

    fn close_project(&mut self, cx: &mut Context<Self>) {
        self.stop_build();
        self.save_or_copy(cx);
        self.save_task = None;
        self.hide_formula(cx);
        self.review = Review::Never;
        self.search = None;
        self.notes = Notes::default();
        self.docs.clear();
        self.active = 0;
        self.project = None;
        self.main = None;
        // Una compilación en marcha conserva su señal hasta que acaba.
        self.build = Build { cancel: self.build.cancel.take(), ..Build::default() };
        self.panel = Panel::Closed;
        self.past = None;
        self.outline.clear();
        self.stamps.clear();
        self.words = 0;
        self.viewer.update(cx, |v, cx| v.clear(cx));
        cx.notify();
    }

    pub(super) fn create_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.name_input.read(cx).value();
        let name = if typed.trim().is_empty() { t("Mi documento") } else { typed.trim() };
        let result = project::valid_name(name).map_err(|e| e.to_string()).and_then(|name| {
            let folder = documents_dir().join(name);
            let made = match (&self.template, OwnTemplates::of_user()) {
                (Pick::Own(name), Some(own)) => own.create(name, &folder),
                (Pick::Own(_), None) => Err(std::io::ErrorKind::NotFound.into()),
                (Pick::BuiltIn(ix), _) => TEMPLATES[*ix].create(&folder, lang()).map(|_| ()),
            };
            made.map(|_| folder).map_err(|e| match e.kind() {
                std::io::ErrorKind::AlreadyExists => tf("Ya hay un documento llamado «{}».", &[&name]),
                _ => tf("No se pudo crear: {}", &[&e]),
            })
        });
        match result {
            Ok(folder) => {
                self.name_input.update(cx, |input, cx| input.set_value("", window, cx));
                self.create_error = None;
                self.open_project(&folder, window, cx);
            }
            Err(error) => {
                self.create_error = Some(error.into());
                cx.notify();
            }
        }
    }

    pub(super) fn open_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            // En Windows, el diálogo ya trae sus botones en el idioma del sistema.
            prompt: (!cfg!(windows)).then(|| t("Abrir").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.first() {
                        this.open_project(path, window, cx);
                    }
                }
                Ok(Err(error)) => this.error(tf("No se pudo abrir el selector: {}", &[&error]), window, cx),
                _ => {}
            });
        })
        .detach();
    }

    pub(super) fn pick_zip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: (!cfg!(windows)).then(|| t("Importar").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = answer.await {
                if let Some(path) = paths.first() {
                    let _ = this.update_in(cx, |this, window, cx| {
                        if !this.import_file(path, window, cx) {
                            this.error(t("Se pueden importar proyectos en ZIP y documentos de Word (.docx) o LibreOffice (.odt)."), window, cx);
                        }
                    });
                }
            }
        })
        .detach();
    }

    /// Lo descomprime en Documentos/Proofmark y abre el proyecto; si traía varios, el resto queda en «Recientes».
    pub(super) fn import_zip(&mut self, file: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let (file, folder) = (file.to_path_buf(), documents_dir());
        window.push_notification(Notification::info(t("Importando el ZIP…")), cx);
        let work = cx.background_executor().spawn(async move { import::unzip(&file, &folder) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(folders) => {
                    for folder in folders.iter().skip(1).rev() {
                        this.settings.remember(folder);
                    }
                    if let Some(first) = folders.first() {
                        this.open_project(first, window, cx);
                    }
                    let text = match folders.len() {
                        1 => t("Importado. Está en tu carpeta de Proofmark.").to_string(),
                        n => tf("Importados {} proyectos. Los tienes en «Recientes».", &[&n]),
                    };
                    window.push_notification(Notification::success(text), cx);
                }
                Err(error) => this.error(error.to_string(), window, cx),
            });
        })
        .detach();
    }

    /// Recoge lo que cambien otros programas sin tener que salir y volver a la ventana.
    fn watch_disk(&self, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(WATCH).await;
                let Ok(root) = this.update(cx, |this, _| this.project.as_ref().map(|p| p.root.clone())) else { break };
                let Some(root) = root else { continue };
                let look = root.clone();
                // En otro hilo: en una carpeta de red puede tardar.
                let (entries, stamps) = cx
                    .background_executor()
                    .spawn(async move {
                        let entries = project::scan(&look);
                        let stamps: Stamps =
                            entries.iter().filter(|e| !e.is_dir).map(|e| (e.path.clone(), disk_time(&e.path))).collect();
                        (entries, stamps)
                    })
                    .await;
                let going = this.update_in(cx, |this, window, cx| {
                    if this.project.as_ref().is_some_and(|p| p.root == root) {
                        this.seen_on_disk(entries, stamps, window, cx);
                    }
                });
                if going.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn seen_on_disk(&mut self, entries: Vec<Entry>, mut stamps: Stamps, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.stamps.is_empty();
        let docs_changed = self.docs.iter().any(|d| {
            let now = disk_time(&d.path);
            if d.conflict { !d.dirty && now.is_some() } else { now != d.disk_time }
        });
        // Los abiertos se vigilan aparte: su fecha cambia cada vez que se guardan.
        stamps.retain(|path, _| !self.docs.iter().any(|d| d.path == *path));
        let matters = |path: &PathBuf| project::kind(path) != FileKind::Other;
        let others_changed = !first
            && (stamps.iter().any(|(path, time)| matters(path) && self.stamps.get(path).is_some_and(|old| old != time))
                || self.stamps.keys().any(|path| matters(path) && !stamps.contains_key(path) && !path.exists()));
        let list_changed = self.project.as_ref().is_some_and(|p| p.entries != entries);
        self.stamps = stamps;
        if docs_changed {
            self.check_disk(window, cx);
        } else if others_changed || list_changed {
            self.rescan(cx);
            self.refresh_outline(cx);
        }
        // Una lista distinta también cuenta: puede ser la imagen o el capítulo que faltaba.
        if (docs_changed || others_changed || (list_changed && self.count(Severity::Error) > 0)) && self.settings.auto_compile {
            self.compile(window, cx);
        }
    }

    pub(super) fn rescan(&mut self, cx: &mut Context<Self>) {
        if let Some(project) = &mut self.project {
            project.entries = project::scan(&project.root);
            *self.index.borrow_mut() = Index::build(&project.root, &project.entries);
            self.main = self.find_main();
            cx.notify();
        }
    }

    // ---------------------------------------------------------------- Archivos

    pub(super) fn open_file(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.docs.iter().position(|d| d.path == path) {
            self.activate(ix, window, cx);
            return;
        }
        let kind = project::kind(path);
        if matches!(kind, FileKind::Image | FileKind::Pdf) {
            cx.open_with_system(path);
            return;
        }
        // Nunca se «abre» un archivo desconocido: en un proyecto ajeno podría ser un programa.
        const MAX: u64 = 5_000_000;
        let readable = std::fs::metadata(path).is_ok_and(|m| m.len() <= MAX)
            && (kind != FileKind::Other
                || std::fs::read(path).is_ok_and(|b| !b.contains(&0) && std::str::from_utf8(&b).is_ok()));
        if !readable {
            cx.reveal_path(path);
            return;
        }
        let text = match std::fs::read(path).map(String::from_utf8) {
            Ok(Ok(text)) => text,
            Ok(Err(_)) => {
                self.offer_conversion(path, window, cx);
                return;
            }
            Err(error) => {
                self.error(tf("No se pudo leer: {}", &[&error]), window, cx);
                return;
            }
        };
        let crlf = text.contains("\r\n");
        let text: SharedString = normalized(&text).into();
        let saved = text.clone();
        let provider = Rc::new(LatexCompletion { index: self.index.clone(), offered: self.offered.clone(), fragments: self.fragments.clone() });
        let wrap = self.settings.soft_wrap;
        let is_tex = !matches!(kind, FileKind::Text | FileKind::Other) || path.extension().is_some_and(|e| e == "sty" || e == "cls");
        let state = cx.new(|cx| {
            let language = if kind == FileKind::Bib { "bib" } else if is_tex { LANGUAGE } else { "text" };
            let mut state =
                EditorState::new(window, cx).language(language).line_number(true).soft_wrap(wrap).default_value(text);
            if is_tex {
                state.lsp_mut().completion_provider = Some(provider);
            }
            state
        });
        let changes = cx.subscribe_in(&state, window, |this, state, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.edited(state, window, cx);
            }
        });
        // Al cerrar la búsqueda, el cursor se queda en lo encontrado.
        let found = cx.observe(&state, |this, state, cx| {
            this.follow_formula(&state, false, cx);
            let Some(doc) = this.docs.iter_mut().find(|d| d.state == state) else { return };
            let session = state.read(cx).search_session();
            if session.open {
                let matcher = &session.matcher;
                doc.found = matcher.current().and_then(|ix| matcher.matched_ranges().get(ix).cloned());
            } else if let Some(range) = doc.found.take() {
                state.update(cx, |state, cx| {
                    if range.end <= state.text().len() {
                        state.set_selected_range(range, cx);
                    }
                });
            }
        });
        // Si coinciden, manda la primera.
        let mut layer = || state.update(cx, |state, cx| state.create_decorations_collection(Vec::new(), cx));
        let (misspelled, warned) = (layer(), layer());
        self.docs.push(Doc {
            path: path.to_path_buf(),
            state,
            dirty: false,
            conflict: false,
            save_error: None,
            disk_time: disk_time(path),
            saved,
            crlf,
            found: None,
            misspelled,
            warned,
            _subscriptions: [changes, found],
        });
        self.show_diagnostics(cx);
        self.set_checker(cx);
        self.activate(self.docs.len() - 1, window, cx);
    }

    /// Los documentos antiguos de Windows suelen venir en Latin-1.
    fn offer_conversion(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let (weak, path) = (cx.entity().downgrade(), path.to_path_buf());
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        window.defer(cx, move |window, cx| {
            window.open_alert_dialog(cx, move |alert, _, _| {
                let (weak, path) = (weak.clone(), path.clone());
                alert
                    .title(tf("«{}» usa una codificación antigua", &[&name]))
                    .description(t("Hay que pasarlo a UTF-8 para editarlo. Se guarda una copia del original al lado, terminada en «.original»."))
                    .confirm()
                    .ok_text(t("Convertir y abrir"))
                    .cancel_text(t("Cancelar"))
                    .on_ok(move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| this.convert(&path, window, cx));
                        true
                    })
            });
        });
    }

    fn convert(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let backup = path.with_file_name(format!("{}.original", path.file_name().unwrap_or_default().to_string_lossy()));
        let result = std::fs::read(path).and_then(|bytes| {
            if !backup.exists() {
                std::fs::write(&backup, &bytes)?;
            }
            project::write_atomic(path, project::from_legacy(&bytes).as_bytes())
        });
        if let Err(error) = result {
            self.error(tf("No se pudo guardar: {}", &[&error]), window, cx);
            return;
        }
        self.rescan(cx);
        self.open_file(path, window, cx);
        self.compile(window, cx);
    }

    fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active = ix;
        if let Some(doc) = self.docs.get(ix) {
            doc.state.update(cx, |state, cx| state.focus(window, cx));
        }
        self.main = self.find_main();
        self.refresh_outline(cx);
        self.refresh_formula(cx);
        cx.notify();
    }

    fn close_doc(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.docs.len() {
            return;
        }
        self.save_doc(ix, false, cx);
        if self.docs[ix].conflict && self.docs[ix].dirty {
            self.activate(ix, window, cx);
            self.error(t("Antes de cerrarlo, elige arriba qué hacer con este archivo."), window, cx);
            return;
        }
        if self.docs[ix].dirty {
            self.error(t("No se ha cerrado porque sus cambios no se pudieron guardar."), window, cx);
            return;
        }
        self.drop_doc(ix, window, cx);
    }

    fn drop_doc(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.docs.remove(ix);
        let next = if self.active > ix || self.active >= self.docs.len() { self.active.saturating_sub(1) } else { self.active };
        self.activate(next, window, cx);
    }

    fn edited(&mut self, state: &Entity<EditorState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.iter_mut().find(|d| d.state == *state) else { return };
        doc.dirty = true;
        self.edited_since = true;
        let caret = {
            let state = state.read(cx);
            caret_after_accept(state.text(), state.cursor(), &self.offered)
        };
        if let Some(caret) = caret {
            state.update(cx, |state, cx| state.set_selected_range(caret..caret, cx));
        }
        self.spell_task = Some(cx.spawn(async move |this, cx| {
            // Con una pausa, para no subrayar palabras a medio escribir.
            cx.background_executor().timer(SPELL).await;
            let _ = this.update(cx, |this, cx| {
                // Todos: recuperar una versión o arreglar problemas cambia varios a la vez.
                this.underline_all(cx);
            });
        }));
        self.follow_formula(state, true, cx);
        self.search_again(cx);
        self.save_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(AUTOSAVE).await;
            let auto = this.update_in(cx, |this, _, cx| {
                this.save_all(cx);
                this.refresh_outline(cx);
                this.settings.auto_compile
            });
            if auto.unwrap_or(false) {
                cx.background_executor().timer(AUTOCOMPILE).await;
                let _ = this.update_in(cx, |this, window, cx| this.compile(window, cx));
            }
        }));
        cx.notify();
    }

    fn save_doc(&mut self, ix: usize, force: bool, cx: &mut Context<Self>) {
        let doc = &mut self.docs[ix];
        if !doc.dirty && !force {
            return;
        }
        // Si otro programa lo ha tocado, no se pisa sin preguntar.
        // La fecha sola no basta: OneDrive y los antivirus la cambian sin tocar el texto.
        if !force && disk_time(&doc.path) != doc.disk_time {
            if read_normalized(&doc.path).as_deref() != Some(doc.saved.as_ref()) {
                doc.conflict = true;
                cx.notify();
                return;
            }
            doc.disk_time = disk_time(&doc.path);
        }
        // Lo pegado desde Windows puede traer sus propios saltos de línea.
        let clean = doc.state.read(cx).value().replace("\r\n", "\n");
        let mut text = clean.clone();
        if doc.crlf {
            text = text.replace('\n', "\r\n");
        }
        match project::write_atomic(&doc.path, text.as_bytes()) {
            Ok(()) => {
                doc.dirty = false;
                doc.conflict = false;
                doc.save_error = None;
                doc.saved = clean.into();
                doc.disk_time = disk_time(&doc.path);
            }
            Err(error) => doc.save_error = Some(error.to_string()),
        }
        cx.notify();
    }

    pub(super) fn save_all(&mut self, cx: &mut Context<Self>) {
        for ix in 0..self.docs.len() {
            self.save_doc(ix, false, cx);
        }
    }

    /// Antes de cerrar: lo que no se puede guardar en su sitio se deja en una copia al lado.
    fn save_or_copy(&mut self, cx: &mut Context<Self>) {
        self.save_all(cx);
        for doc in self.docs.iter_mut().filter(|d| d.dirty) {
            let stem = doc.path.file_stem().unwrap_or_default().to_string_lossy();
            let ext = doc.path.extension().unwrap_or_default().to_string_lossy();
            let text = doc.state.read(cx).value();
            let written = [doc.path.parent().map(Path::to_path_buf), Some(documents_dir())]
                .into_iter()
                .flatten()
                .flat_map(|dir| {
                    let (stem, ext) = (stem.to_string(), ext.to_string());
                    (1..100).map(move |n| dir.join(tf("{} (copia sin guardar {}).{}", &[&stem, &n, &ext])))
                })
                .filter(|copy| !copy.exists())
                .take(100)
                .any(|copy| project::write_atomic(&copy, text.as_bytes()).is_ok());
            doc.dirty = !written;
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(self.active) else { return };
        if doc.conflict {
            self.error(t("El archivo ha cambiado fuera de Proofmark. Elige arriba con qué versión te quedas."), window, cx);
            return;
        }
        self.save_all(cx);
        if self.docs.iter().any(|d| d.dirty && !d.conflict) {
            self.error(t("No se pudo guardar. Comprueba los permisos y el espacio en disco."), window, cx);
        }
        self.rescan(cx);
        self.compile(window, cx);
    }

    /// Al volver a la ventana se recogen los cambios hechos por otros programas.
    pub(super) fn check_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for ix in 0..self.docs.len() {
            let doc = &self.docs[ix];
            let now = disk_time(&doc.path);
            if now == doc.disk_time && !doc.conflict {
                continue;
            }
            if now.is_none() {
                // Borrado o movido desde fuera: lo escrito no se pierde, se pregunta.
                self.docs[ix].conflict = true;
                continue;
            }
            // Ha vuelto (algunos programas borran y crean al guardar) y no había nada escrito que perder.
            if doc.conflict && !doc.dirty {
                self.reload(ix, window, cx);
                continue;
            }
            if read_normalized(&doc.path).as_deref() == Some(doc.saved.as_ref()) {
                self.docs[ix].disk_time = now;
                continue;
            }
            if doc.dirty {
                self.docs[ix].conflict = true;
            } else {
                self.reload(ix, window, cx);
            }
        }
        self.rescan(cx);
    }

    fn reload(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(text) = std::fs::read_to_string(&self.docs[ix].path) else { return };
        let doc = &mut self.docs[ix];
        doc.crlf = text.contains("\r\n");
        doc.disk_time = disk_time(&doc.path);
        let text = normalized(&text);
        doc.saved = text.clone().into();
        let state = doc.state.clone();
        let cursor = state.read(cx).cursor_position();
        state.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            state.set_cursor_position(cursor, window, cx);
        });
        doc.dirty = false;
        doc.conflict = false;
        doc.save_error = None;
        self.underline_all(cx);
        self.refresh_outline(cx);
        cx.notify();
    }

    /// En el documento principal, el esquema y las palabras son los de todo el proyecto.
    pub(super) fn refresh_outline(&mut self, cx: &mut Context<Self>) {
        let (outline, words) = match self.docs.get(self.active) {
            Some(doc) => {
                let read = |path: &Path| match self.docs.iter().find(|d| d.path == path) {
                    Some(open) => Some(open.state.read(cx).value().to_string()),
                    None => std::fs::read_to_string(path).ok(),
                };
                outline::project(&doc.path, &read)
            }
            None => (Vec::new(), 0),
        };
        self.outline = outline;
        self.words = words;
        self.refresh_spelling(cx);
        self.refresh_notes(cx);
        cx.notify();
    }

    /// Al cerrarse un diálogo, el teclado vuelve al texto y no al último botón.
    pub(super) fn back_to_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.docs.get(self.active).map(|d| d.state.clone()) else { return };
        window.defer(cx, move |window, cx| {
            window.defer(cx, move |window, cx| state.update(cx, |state, cx| state.focus(window, cx)));
        });
    }

    /// Los atajos solo llegan si algo tiene el teclado: cuando se queda sin dueño, vuelve a lo que se está escribiendo.
    fn take_keyboard(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.docs.get(self.active) {
            Some(doc) => doc.state.update(cx, |state, cx| state.focus(window, cx)),
            None => self.name_input.update(cx, |input, cx| input.focus(window, cx)),
        }
    }

    pub(super) fn text_of(&self, path: &Path, cx: &App) -> Option<String> {
        match self.docs.iter().find(|d| d.path == path) {
            Some(open) => Some(open.state.read(cx).value().to_string()),
            None => read_normalized(path),
        }
    }

    /// El idioma del corrector sigue al del documento; el diccionario se carga en otro hilo.
    fn refresh_spelling(&mut self, cx: &mut Context<Self>) {
        let wanted = match self.settings.spelling {
            SpellChoice::Off => None,
            SpellChoice::Es => Some(Lang::Es),
            SpellChoice::En => Some(Lang::En),
            SpellChoice::Auto => {
                let main = self.main.clone().and_then(|main| self.text_of(&main, cx));
                Some(main.and_then(|text| spell::document_lang(&text)).unwrap_or_else(lang))
            }
        };
        if wanted == self.speller.lang {
            return;
        }
        self.speller = Rc::new(Speller::new(wanted));
        self.set_checker(cx);
        let Some(language) = wanted else { return };
        let work = cx.background_executor().spawn(async move { spell::load(language) });
        cx.spawn(async move |this, cx| {
            work.await;
            let _ = this.update(cx, |this, cx| this.set_checker(cx));
        })
        .detach();
    }

    /// El editor de código no subraya por su cuenta lo que dice el corrector.
    fn underline(&self, doc: &Doc, cx: &mut Context<Self>) {
        let wrong = self.speller.wrong(&doc.state.read(cx).value());
        let line = UnderlineStyle { thickness: px(1.), color: Some(cx.theme().info), wavy: true };
        let style = HighlightStyle { underline: Some(line), ..Default::default() };
        doc.misspelled.set(wrong.into_iter().map(|range| TextDecoration::new(range, style)).collect(), cx);
    }

    pub(super) fn underline_all(&self, cx: &mut Context<Self>) {
        for doc in self.docs.iter().filter(|d| project::kind(&d.path) == FileKind::Tex) {
            self.underline(doc, cx);
        }
    }

    fn set_checker(&self, cx: &mut Context<Self>) {
        let on = self.speller.lang.is_some();
        for doc in self.docs.iter().filter(|d| project::kind(&d.path) == FileKind::Tex) {
            let checker = Checker { speller: self.speller.clone(), workspace: cx.entity().downgrade() };
            doc.state.update(cx, |state, cx| {
                state.set_spell_checker(on.then(|| Rc::new(checker) as Rc<dyn SpellChecker>), cx);
            });
            self.underline(doc, cx);
        }
    }

    pub(super) fn ask_name(
        &mut self,
        title: &'static str,
        initial: &str,
        valid: fn(&str) -> Result<&str, &'static str>,
        accept: impl Fn(&mut Self, &str, &mut Window, &mut Context<Self>) -> Result<(), String> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(initial.to_string()));
        // Se escribe encima del nombre, sin tocar la extensión.
        let stem = initial.rfind('.').filter(|i| *i > 0).unwrap_or(initial.len());
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.set_selected_range(0..stem, cx);
        });
        let error: Rc<RefCell<Option<String>>> = Rc::default();
        let weak = cx.entity().downgrade();
        let confirm = {
            let (input, error) = (input.clone(), error.clone());
            Rc::new(move |window: &mut Window, cx: &mut App| -> bool {
                let name = input.read(cx).value();
                let result = valid(&name).map_err(str::to_string).and_then(|name| {
                    weak.update(cx, |this, cx| accept(this, name, window, cx)).unwrap_or(Ok(()))
                });
                *error.borrow_mut() = result.err();
                window.refresh();
                error.borrow().is_none()
            })
        };
        window.open_dialog(cx, move |dialog, _, cx| {
            let (on_enter, on_click) = (confirm.clone(), confirm.clone());
            dialog
                .title(title)
                .w(px(420.))
                .on_ok(move |_, window, cx| on_enter(window, cx))
                .child(
                    v_flex().gap_2().child(Input::new(&input)).when_some(error.borrow().clone(), |this, error| {
                        this.child(div().text_sm().text_color(cx.theme().danger).child(error))
                    }),
                )
                .footer(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(Button::new("cancelar").outline().label(t("Cancelar")).on_click(|_, window, cx| window.close_dialog(cx)))
                        .child(Button::new("aceptar").primary().label(t("Aceptar")).on_click(move |_, window, cx| {
                            if on_click(window, cx) {
                                window.close_dialog(cx);
                            }
                        })),
                )
        });
    }

    pub(super) fn new_file(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_name(
            t("Archivo nuevo"),
            t("capitulo.tex"),
            project::valid_name,
            move |this, name, window, cx| {
                let name = if name.contains('.') { name.to_string() } else { format!("{name}.tex") };
                let path = folder.join(&name);
                std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| match e.kind() {
                    std::io::ErrorKind::AlreadyExists => tf("Ya existe «{}».", &[&name]),
                    _ => tf("No se pudo crear: {}", &[&e]),
                })?;
                this.rescan(cx);
                this.open_file(&path, window, cx);
                Ok(())
            },
            window,
            cx,
        );
    }

    fn rename(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let current = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.ask_name(
            t("Cambiar nombre"),
            &current,
            project::valid_name,
            move |this, name, window, cx| {
                let target = path.with_file_name(name);
                if target == path {
                    return Ok(());
                }
                // Cambiar solo mayúsculas en Windows es el mismo archivo, no un choque.
                let same = target.canonicalize().ok().is_some_and(|t| path.canonicalize().ok() == Some(t));
                if target.exists() && !same {
                    return Err(tf("Ya existe «{}».", &[&name]));
                }
                this.save_all(cx);
                if this.docs.iter().any(|d| d.dirty && d.path.starts_with(&path)) {
                    return Err(t("Hay cambios sin guardar en ese archivo.").into());
                }
                std::fs::rename(&path, &target).map_err(|e| tf("No se pudo cambiar: {}", &[&e]))?;
                for doc in &mut this.docs {
                    if let Ok(rest) = doc.path.strip_prefix(&path) {
                        doc.path = if rest.as_os_str().is_empty() { target.clone() } else { target.join(rest) };
                    }
                }
                let base = this.main.as_deref().and_then(Path::parent).map(Path::to_path_buf);
                this.rescan(cx);
                if let Some(base) = base {
                    this.update_mentions(&base, &path, &target, window, cx);
                }
                Ok(())
            },
            window,
            cx,
        );
    }

    /// Que el documento siga encontrando un archivo al que se le cambia el nombre.
    fn update_mentions(&mut self, base: &Path, from: &Path, to: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = &self.project else { return };
        let files: Vec<PathBuf> =
            project.entries.iter().filter(|e| !e.is_dir && project::kind(&e.path) == FileKind::Tex).map(|e| e.path.clone()).collect();
        let mut changed = 0;
        for file in files {
            if let Some(doc) = self.docs.iter().find(|d| d.path == file) {
                let text = doc.state.read(cx).value();
                if let Some(new) = project::rename_mentions(&text, base, &file, from, to) {
                    changed += 1;
                    doc.state.update(cx, |state, cx| {
                        let caret = state.cursor_position();
                        state.set_selected_range(0..text.len(), cx);
                        state.replace(new, window, cx);
                        state.set_cursor_position(caret, window, cx);
                    });
                }
            } else if let Some(new) =
                std::fs::read_to_string(&file).ok().and_then(|text| project::rename_mentions(&text, base, &file, from, to))
            {
                if project::write_atomic(&file, new.as_bytes()).is_ok() {
                    changed += 1;
                }
            }
        }
        if changed > 0 {
            window.push_notification(Notification::info(t("También se ha cambiado el nombre donde se usaba en el documento.")), cx);
        }
        self.compile(window, cx);
    }

    fn delete(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (weak, path) = (weak.clone(), path.clone());
            alert
                .title(tf("¿Mover «{}» a la papelera?", &[&name]))
                .description(t("Podrás recuperarlo desde la papelera del sistema."))
                .confirm()
                .ok_text(t("Mover a la papelera"))
                .cancel_text(t("Cancelar"))
                .on_ok(move |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        // Lo último escrito también se va a la papelera, por si se recupera.
                        this.save_all(cx);
                        if let Err(error) = trash::delete(&path) {
                            this.error(tf("No se pudo mover a la papelera: {}", &[&error]), window, cx);
                            return;
                        }
                        let current = this.docs.get(this.active).map(|d| d.path.clone());
                        this.docs.retain(|d| !d.path.starts_with(&path));
                        let next = current.and_then(|p| this.docs.iter().position(|d| d.path == p)).unwrap_or(0);
                        this.rescan(cx);
                        this.activate(next, window, cx);
                    });
                    true
                })
        });
    }

    pub(super) fn error(&mut self, text: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.into();
        // `push_notification` toca la raíz de la ventana, que ahora puede estar en uso.
        window.defer(cx, move |window, cx| window.push_notification(Notification::error(text), cx));
    }

    // -------------------------------------------------------------- Compilación

    pub(super) fn main_file(&self) -> Option<PathBuf> {
        self.main.clone().filter(|m| m.is_file())
    }

    /// Los artículos, cartas y presentaciones no admiten capítulos.
    fn has_chapters(&self, cx: &App) -> bool {
        let Some(main) = &self.main else { return true };
        let open = self.docs.iter().find(|d| d.path == *main).map(|d| d.state.read(cx).value().to_string());
        let text = open.or_else(|| std::fs::read_to_string(main).ok()).unwrap_or_default();
        !["{article}", "{letter}", "{beamer}", "{scrartcl}", "{standalone}"].iter().any(|class| {
            text.lines().map(outline::strip_comment).any(|l| l.contains("\\documentclass") && l.contains(class))
        })
    }

    fn find_main(&self) -> Option<PathBuf> {
        let project = self.project.as_ref()?;
        let active = self.docs.get(self.active).map(|d| d.path.as_path());
        project::main_file(&project.root, active, &project.entries)
    }

    fn stop_build(&mut self) {
        self.build.again = false;
        if let Some(cancel) = &self.build.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn compile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_all(cx);
        self.main = self.find_main();
        let Some(engine) = self.engine.clone() else { return };
        let Some(main) = self.main_file() else {
            if self.project.is_some() {
                self.build.issues = vec![Issue {
                    severity: Severity::Error,
                    file: None,
                    line: None,
                    message: t("No hay nada que compilar").into(),
                    hint: Some(t("Ningún archivo .tex del proyecto tiene \\documentclass.").into()),
                    fix: None,
                }];
                self.build.last = Some((false, Duration::ZERO));
                self.panel = Panel::Issues;
                cx.notify();
            }
            return;
        };
        if let Some(cancel) = &self.build.cancel {
            // Dos compilaciones a la vez se pisarían los archivos auxiliares.
            cancel.store(true, Ordering::Relaxed);
            self.build.again = true;
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.build.cancel = Some(cancel.clone());
        self.build.again = false;
        self.edited_since = false;
        let downloads = Arc::new(AtomicUsize::new(0));
        self.build.downloads = downloads.clone();
        self.watch_downloads(downloads.clone(), cx);
        let target = main.clone();
        let work = cx.background_executor().spawn(async move {
            let mut output = engine::compile(&engine, &target, &cancel, &downloads)?;
            let document = match output.pdf.take() {
                Some(bytes) => Some((Document::open(bytes.clone())?, Arc::new(bytes))),
                None => None,
            };
            anyhow::Ok((output, document))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| this.compiled(main, result, window, cx));
        })
        .detach();
        cx.notify();
    }

    /// Refresca la cuenta de paquetes descargados mientras dura esta compilación.
    fn watch_downloads(&self, downloads: Arc<AtomicUsize>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut shown = 0;
            loop {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                let going = this.update(cx, |this, cx| {
                    let now = downloads.load(Ordering::Relaxed);
                    if now != shown {
                        shown = now;
                        cx.notify();
                    }
                    this.build.cancel.is_some() && Arc::ptr_eq(&this.build.downloads, &downloads)
                });
                if !going.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_fix(&mut self, issue: &Issue, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_with_fix(issue, window, cx);
        self.compile_after_editing(window, cx);
    }

    /// El editor avisa de sus cambios al acabar este ciclo: antes, se compilaría lo que había.
    pub(super) fn compile_after_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.defer_in(window, |this, window, cx| {
            if this.panel == Panel::Review {
                this.start_review(window, cx);
            } else {
                this.compile(window, cx);
            }
        });
    }

    pub(super) fn is_compiling(&self) -> bool {
        self.build.cancel.is_some()
    }

    pub(super) fn issues(&self) -> &[Issue] {
        &self.build.issues
    }

    fn apply_all_fixes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut issues: Vec<Issue> = self.build.issues.iter().filter(|i| i.fix.is_some()).cloned().collect();
        // De abajo arriba, y el preámbulo al final: así ningún cambio mueve las líneas siguientes.
        issues.sort_by_key(|i| (i.fix.as_ref().is_some_and(Fix::in_main), std::cmp::Reverse(i.line)));
        for issue in &issues {
            self.edit_with_fix(issue, window, cx);
        }
        self.compile_after_editing(window, cx);
    }

    fn edit_with_fix(&mut self, issue: &Issue, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fix) = &issue.fix else { return };
        let file = if fix.in_main() { self.main_file() } else { issue.file.clone() };
        let Some(file) = file else { return };
        self.open_file(&file, window, cx);
        let Some(doc) = self.docs.iter().find(|d| d.path == file) else { return };
        doc.state.update(cx, |state, cx| {
            if let Some((range, new)) = fix.edit(&state.value(), issue.line) {
                state.set_selected_range(range, cx);
                state.replace(new, window, cx);
            }
        });
    }

    fn set_language(&mut self, language: Option<Lang>, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.language = language;
        self.settings.save();
        apply_language(language);
        self.review = Review::Never;
        if self.panel == Panel::Review {
            self.panel = Panel::Closed;
        }
        self.refresh_spelling(cx);
        self.name_input.update(cx, |input, cx| input.set_placeholder(t("Mi documento"), window, cx));
        // Las explicaciones de los problemas se escriben al compilar.
        self.compile(window, cx);
        cx.refresh_windows();
    }

    fn compiled(
        &mut self,
        main: PathBuf,
        result: anyhow::Result<(Output, Option<(Arc<Document>, Arc<Vec<u8>>)>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.build.cancel = None;
        if self.build.again {
            self.compile(window, cx);
            return;
        }
        // Puede llegar tarde, con otro proyecto ya abierto.
        if self.project.as_ref().is_none_or(|p| !main.starts_with(&p.root)) {
            return;
        }
        match result {
            Ok((output, _)) if output.cancelled => {}
            Ok((output, document)) => {
                self.build.last = Some((output.ok, output.elapsed));
                self.build.issues = output.issues;
                self.build.log = output.log.into();
                if let Some((document, bytes)) = document {
                    self.build.pdf = Some(bytes);
                    let sync: Option<SyncTex> = output.sync;
                    self.viewer.update(cx, |viewer, cx| viewer.show(document, sync, cx));
                }
            }
            Err(error) => {
                self.build.last = Some((false, Duration::ZERO));
                self.build.log = format!("{error:?}").into();
                self.build.issues = vec![Issue {
                    severity: Severity::Error,
                    file: None,
                    line: None,
                    message: format!("{error:#}"),
                    hint: None,
                    fix: None,
                }];
            }
        }
        let errors = self.count(Severity::Error);
        let encoding = self.build.issues.iter().any(|i| matches!(i.fix, Some(Fix::Encoding | Fix::Fonts)));
        if (errors > 0 || encoding) && self.panel == Panel::Closed {
            self.panel = Panel::Issues;
        } else if errors == 0 && !encoding && self.panel == Panel::Issues {
            self.panel = Panel::Closed;
        }
        self.show_diagnostics(cx);
        self.after_compiling(cx);
        self.remember_version(past::EVERY, cx);
        cx.notify();
    }

    fn count(&self, severity: Severity) -> usize {
        self.build.issues.iter().filter(|i| i.severity == severity).count()
    }

    /// Subraya en el editor las líneas con problemas.
    fn show_diagnostics(&mut self, cx: &mut Context<Self>) {
        use gpui_component::highlighter::{Diagnostic, DiagnosticSeverity};
        for doc in &self.docs {
            let text = doc.state.read(cx).value();
            let lines: Vec<&str> = text.lines().collect();
            let found: Vec<Diagnostic> = self
                .build
                .issues
                .iter()
                .filter(|i| i.severity != Severity::Layout && i.file.as_ref() == Some(&doc.path))
                .filter_map(|issue| {
                    let row = issue.line?.saturating_sub(1);
                    let line = *lines.get(row as usize)?;
                    let column = |byte: usize| line[..byte].chars().count() as u32;
                    // Si se sabe qué orden falla se marca solo esa; si no, la línea entera.
                    // La línea entera taparía además las faltas de ortografía que tenga.
                    let quoted = || issue.message.split_once('`').and_then(|(_, rest)| rest.split_once('\'')).map(|(name, _)| name);
                    let culprit =
                        issue.message.strip_prefix("Undefined control sequence: ").or_else(quoted).filter(|c| !c.is_empty());
                    let (from, to) = match culprit.and_then(|c| line.find(c).map(|at| (at, at + c.len()))) {
                        Some((from, to)) => (column(from), column(to)),
                        None => (column(line.len() - line.trim_start().len()), column(line.len())),
                    };
                    let severity = match issue.severity {
                        Severity::Error => DiagnosticSeverity::Error,
                        _ => DiagnosticSeverity::Warning,
                    };
                    let message = issue.hint.clone().unwrap_or_else(|| issue.message.clone());
                    Some(Diagnostic::new(Position::new(row, from)..Position::new(row, to), message).with_severity(severity))
                })
                .collect();
            let (errors, warnings): (Vec<_>, Vec<_>) =
                found.into_iter().partition(|d| d.severity == DiagnosticSeverity::Error);
            let line = UnderlineStyle { thickness: px(1.), color: Some(cx.theme().warning), wavy: true };
            let style = HighlightStyle { underline: Some(line), ..Default::default() };
            let ranges = doc.state.update(cx, |state, cx| {
                let text = state.text().clone();
                if let Some(set) = state.diagnostics_mut() {
                    set.reset(&text);
                    set.extend(errors);
                }
                cx.notify();
                let offset = |at: &Position| text.position_to_offset(at);
                warnings.iter().map(|d| offset(&d.range.start)..offset(&d.range.end)).collect::<Vec<_>>()
            });
            doc.warned.set(ranges.into_iter().map(|range| TextDecoration::new(range, style)).collect(), cx);
        }
    }

    pub(super) fn go_to(&mut self, file: &Path, line: u32, window: &mut Window, cx: &mut Context<Self>) {
        let inside = self.project.as_ref().is_some_and(|p| file.starts_with(&p.root));
        if !inside || !file.is_file() {
            return;
        }
        self.open_file(file, window, cx);
        self.go_to_line(line.saturating_sub(1), window, cx);
    }

    fn go_to_line(&mut self, row: u32, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = self.docs.get(self.active) {
            doc.state.update(cx, |state, cx| {
                state.set_cursor_position(Position::new(row, 0), window, cx);
                state.focus(window, cx);
            });
        }
    }

    pub(super) fn show_in_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(self.active) else { return };
        let (path, line) = (doc.path.clone(), doc.state.read(cx).cursor_position().line + 1);
        self.past = None;
        if !self.settings.show_pdf {
            self.toggle_pdf(cx);
        }
        cx.notify();
        if !self.viewer.update(cx, |v, cx| v.reveal(&path, line, cx)) {
            window.push_notification(Notification::info(t("Esta parte todavía no está en el PDF. Compila y prueba otra vez.")), cx);
        }
    }

    pub(super) fn export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(pdf), Some(project)) = (self.build.pdf.clone(), &self.project) else { return };
        let old = self.edited_since || self.build.last.is_some_and(|(ok, _)| !ok);
        let name = project.root.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let folder = dirs::document_dir().unwrap_or_else(|| project.root.clone());
        let answer = cx.prompt_for_new_path(&folder, Some(&format!("{name}.pdf")));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(mut target))) => {
                    if target.extension().is_none() {
                        target.set_extension("pdf");
                    }
                    match std::fs::write(&target, pdf.as_slice()) {
                        Ok(()) => {
                            let shown = target.clone();
                            window.push_notification(
                                if old {
                                    Notification::warning(t("PDF guardado, pero no tiene los últimos cambios: aún no han compilado bien."))
                                } else {
                                    Notification::success(t("PDF guardado. Pulsa aquí para abrirlo."))
                                }
                                    .on_click(move |_, _, cx| cx.open_with_system(&shown)),
                                cx,
                            );
                        }
                        // En Windows, Acrobat y otros visores bloquean el PDF que tienen abierto.
                        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied || error.raw_os_error() == Some(32) => {
                            this.error(t("No se pudo guardar. Si tienes ese PDF abierto en otro programa, ciérralo y prueba otra vez."), window, cx)
                        }
                        Err(error) => this.error(tf("No se pudo guardar el PDF: {}", &[&error]), window, cx),
                    }
                }
                Ok(Err(error)) => this.error(tf("No se pudo abrir el selector: {}", &[&error]), window, cx),
                _ => {}
            });
        })
        .detach();
    }

    fn install_engine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.installing.is_some() {
            return;
        }
        self.installing = Some(0.0);
        let shared = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let progress = shared.clone();
        let work = cx.background_executor().spawn(async move {
            install::TECTONIC.install(|value| progress.store((value * 1000.0) as u32, Ordering::Relaxed))
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                let value = shared.load(Ordering::Relaxed) as f32 / 1000.0;
                let going = this.update(cx, |this, cx| {
                    let going = this.installing.is_some();
                    if going {
                        this.installing = Some(value);
                        cx.notify();
                    }
                    going
                });
                if !going.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.installing = None;
                match result {
                    Ok(_) => {
                        this.engine = Engine::detect(this.settings.engine);
                        this.compile(window, cx);
                    }
                    Err(error) => this.error(tf("No se pudo instalar el motor: {}", &[&format!("{error:#}")]), window, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn choose_engine(&mut self, choice: EngineChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.engine = choice;
        self.settings.save();
        self.engine = Engine::detect(choice);
        self.compile(window, cx);
        cx.notify();
    }

    // ---------------------------------------------------------------- Insertar

    pub(super) fn insert(&mut self, snippet: Snippet, window: &mut Window, cx: &mut Context<Self>) {
        // Los atajos también llegan aquí con una nota o una bibliografía delante.
        let Some(doc) = self.docs.get(self.active).filter(|d| project::kind(&d.path) == FileKind::Tex) else { return };
        doc.state.update(cx, |state, cx| {
            let text = state.value();
            let (range, new, selection): (Range<usize>, String, Range<usize>) =
                insert::apply(&text, palette::body_place(&text, &snippet, state.selected_range()), &snippet);
            state.set_selected_range(range, cx);
            state.replace(new, window, cx);
            state.set_selected_range(selection, cx);
            state.focus(window, cx);
        });
    }

    fn insert_symbol(&mut self, code: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(self.active) else { return };
        doc.state.update(cx, |state, cx| {
            let text = state.value();
            let at = state.selected_range();
            let math = insert::in_math(&text[..at.start]);
            // «\alpha» seguido de una letra sería otra orden.
            let space = code.ends_with(|c: char| c.is_ascii_alphabetic())
                && text[at.end..].starts_with(|c: char| c.is_ascii_alphabetic());
            let new = match (math, space) {
                (true, true) => format!("{code} "),
                (true, false) => code.to_string(),
                (false, _) => format!("${code}$"),
            };
            state.replace(new, window, cx);
            state.focus(window, cx);
        });
    }

    /// Los botones no deben provocar un error por un paquete que falta.
    pub(super) fn need_package(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(main) = self.main_file() else { return };
        let line = |text: &str| project::package_insertion(text, name).into_iter().collect();
        if let Err(error) = self.insert_at(&main, line, window, cx) {
            self.error(tf("No se pudo añadir el paquete {}: {}", &[&name, &error]), window, cx);
        }
    }

    /// Añade textos a un archivo, esté abierto o no, sin mover el cursor. `places` van de abajo arriba.
    pub(super) fn insert_at(
        &mut self,
        file: &Path,
        places: impl Fn(&str) -> Vec<(usize, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if let Some(doc) = self.docs.iter().find(|d| d.path == file) {
            doc.state.update(cx, |state, cx| {
                for (at, new) in places(&state.value()) {
                    let selection = state.selected_range();
                    let shift = |i: usize| if i >= at { i + new.len() } else { i };
                    let selection = shift(selection.start)..shift(selection.end);
                    state.set_selected_range(at..at, cx);
                    state.insert(new, window, cx);
                    state.set_selected_range(selection, cx);
                }
            });
            return Ok(());
        }
        let old = match std::fs::read_to_string(file) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            other => other.map_err(|e| e.to_string())?,
        };
        let mut text = normalized(&old);
        let places = places(&text);
        if places.is_empty() {
            return Ok(());
        }
        places.into_iter().for_each(|(at, new)| text.insert_str(at, &new));
        if old.contains("\r\n") {
            text = text.replace('\n', "\r\n");
        }
        project::write_atomic(file, text.as_bytes()).map_err(|e| e.to_string())
    }

    pub(super) fn pick_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: (!cfg!(windows)).then(|| t("Insertar").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = answer.await {
                let _ = this.update_in(cx, |this, window, cx| this.insert_images(&paths, window, cx));
            }
        })
        .detach();
    }

    fn insert_images(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let Some(main_dir) = self.main_file().and_then(|m| m.parent().map(Path::to_path_buf)) else { return };
        if !self.docs.get(self.active).is_some_and(|d| project::kind(&d.path) == FileKind::Tex) {
            self.error(t("Abre primero el archivo .tex donde va la imagen."), window, cx);
            return;
        }
        for path in paths {
            if !is_picture(path) {
                self.error(t("Ese archivo no es una imagen que se pueda usar (PNG, JPG, PDF, BMP, GIF, WebP o TIFF)."), window, cx);
                continue;
            }
            match project::import_image(&main_dir, path) {
                Ok(relative) => self.place_image(&relative, window, cx),
                Err(error) => self.error(tf("No se pudo copiar la imagen: {}", &[&error]), window, cx),
            }
        }
    }

    fn place_image(&mut self, relative: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.need_package("graphicx", window, cx);
        self.insert(Snippet::Block(insert::figure(relative)), window, cx);
        self.rescan(cx);
    }

    /// Pegar una captura de pantalla la guarda en el proyecto y la coloca.
    fn paste(&mut self, item: &ClipboardItem, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Excel copia las celdas como texto y además como foto: interesa la tabla.
        let tex = self.docs.get(self.active).is_some_and(|d| project::kind(&d.path) == FileKind::Tex);
        if let Some(text) = item.text().filter(|text| tex && table::looks_like_sheet(text)) {
            let mut table = Table::new(1, 1);
            table.fill(0, 0, &table::from_sheet(&text));
            self.new_table(table, window, cx);
            return true;
        }
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => {
                    // Las capturas de Windows llegan como BMP; se guardan como PNG.
                    let ext = match image.format {
                        ImageFormat::Png => "png",
                        ImageFormat::Jpeg => "jpg",
                        ImageFormat::Svg => continue,
                        _ => "otro",
                    };
                    let Some(dir) = self.main_file().and_then(|m| m.parent().map(Path::to_path_buf)) else { return false };
                    if !self.docs.get(self.active).is_some_and(|d| project::kind(&d.path) == FileKind::Tex) {
                        return false;
                    }
                    match project::import_image_bytes(&dir, t("captura"), ext, image.bytes.clone()) {
                        Ok(relative) => self.place_image(&relative, window, cx),
                        Err(error) => self.error(tf("No se pudo pegar la imagen: {}", &[&error]), window, cx),
                    }
                    return true;
                }
                ClipboardEntry::ExternalPaths(paths)
                    if paths.paths().iter().all(|p| is_picture(p)) =>
                {
                    let paths = paths.paths().to_vec();
                    self.insert_images(&paths, window, cx);
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    // ---------------------------------------------------------------- Interfaz

    fn menu_action(
        cx: &Context<Self>,
        f: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let weak = cx.entity().downgrade();
        move |_, window, cx| {
            let _ = weak.update(cx, |this, cx| f(this, window, cx));
        }
    }

    fn render_title(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.entity().downgrade();
        let name = self.project.as_ref().map(|p| p.root.file_name().unwrap_or_default().to_string_lossy().into_owned());
        let saved = (!self.docs.is_empty()).then(|| {
            if self.docs.iter().any(|d| d.conflict || d.save_error.is_some()) {
                t("Sin guardar")
            } else if self.docs.iter().any(|d| d.dirty) {
                t("Guardando…")
            } else {
                t("Guardado")
            }
        });
        let close = cx.entity().downgrade();

        TitleBar::new()
            .h(px(42.))
            .on_close_window(move |_, window, cx| {
                let _ = close.update(cx, |this, cx| {
                    this.stop_build();
                    this.save_or_copy(cx);
                });
                window.remove_window();
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        // En Windows, lo que no tape la barra se toma como un sitio para mover la ventana
                        // y los botones no reciben los clics.
                        h_flex()
                            .occlude()
                            .flex_none()
                            .gap_1()
                            .child(
                                div()
                                    .id("inicio")
                                    .mr_1()
                                    .rounded(cx.theme().radius)
                                    .cursor_pointer()
                                    .hover(|s| s.opacity(0.8))
                                    .child(logo::view(24., window, cx))
                                    .tooltip(|window, cx| Tooltip::new(t("Volver al inicio")).build(window, cx))
                                    .on_click(cx.listener(|this, _, window, cx| this.new_document(window, cx))),
                            )
                            .child(
                                Button::new("menu").ghost().small().icon(IconName::Menu).tooltip(t("Menú")).dropdown_menu(
                                    move |menu, window, cx| match weak.upgrade() {
                                        Some(this) => this.update(cx, |this, cx| this.main_menu(cx)).fill(menu, window, cx),
                                        None => menu,
                                    },
                                ),
                            )
                            .when(self.project.is_some(), |this| {
                                let (icon, tip) = if self.settings.show_files {
                                    (IconName::PanelLeftClose, t("Ocultar los archivos"))
                                } else {
                                    (IconName::PanelLeftOpen, t("Mostrar los archivos"))
                                };
                                this.child(
                                    Button::new("ver-archivos")
                                        .ghost()
                                        .small()
                                        .icon(icon)
                                        .tooltip_with_action(tip, &ToggleFiles, None)
                                        .on_click(cx.listener(|this, _, _, cx| this.toggle_files(cx))),
                                )
                            }),
                    )
                    .child({
                        let name = name.unwrap_or_else(|| "Proofmark".into());
                        let theme = cx.theme();
                        let blocks = theme::look(cx).blocks;
                        div()
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .when(blocks, |this| {
                                this.px_2()
                                    .bg(theme.primary)
                                    .text_color(theme.primary_foreground)
                                    .font_family(theme.mono_font_family.clone())
                            })
                            .child(if blocks { name.to_uppercase() } else { name })
                    })
                    .children(saved.map(|text| {
                        div().flex_none().text_xs().text_color(cx.theme().muted_foreground).child(text)
                    })),
            )
            .child(
                div().occlude().flex_none().px_2().child(
                    Button::new("buscador")
                        .outline()
                        .small()
                        .w(px(230.))
                        .child(
                            h_flex()
                                .w(px(206.))
                                .gap_2()
                                .text_color(cx.theme().muted_foreground)
                                .child(Icon::new(IconName::Search).size_3p5())
                                .child(div().flex_1().text_left().child(t("Buscar o hacer…")))
                                .child(div().text_xs().child(if cfg!(target_os = "macos") { "⌘K" } else { "Ctrl+K" })),
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_palette(window, cx))),
                ),
            )
            .when(self.project.is_none(), |this| this.child(div().flex_1()).children(self.render_update(cx)))
            .when(self.project.is_some(), |this| {
                this.child(
                    h_flex()
                        .occlude()
                        .flex_1()
                        .justify_end()
                        .gap_2()
                        .pr_3()
                        .children(self.render_update(cx))
                        .child(self.compile_control(cx))
                        .child({
                            let (icon, tip) = if self.pdf_visible() {
                                (IconName::PanelRightClose, t("Ocultar el PDF"))
                            } else {
                                (IconName::PanelRightOpen, t("Mostrar el PDF"))
                            };
                            Button::new("mostrar-pdf")
                                .ghost()
                                .small()
                                .icon(icon)
                                .disabled(self.engine.is_none())
                                .tooltip_with_action(tip, &TogglePdf, None)
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_pdf(cx)))
                        }),
                )
            })
    }

    /// Compilar o parar, y al lado si se hace solo. Con el modo automático casi no hace falta, y destaca menos.
    fn compile_control(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (auto, running) = (self.settings.auto_compile, self.build.cancel.is_some());
        let ready = self.engine.is_some() && self.project.is_some();
        let weak = cx.entity().downgrade();
        let main = if running {
            Button::new("parar")
                .icon(IconName::Square)
                .label(t("Parar"))
                .on_click(cx.listener(|this, _, _, _| this.stop_build()))
        } else {
            Button::new("compilar")
                .icon(IconName::Play)
                .label(t("Compilar"))
                .disabled(!ready)
                .tooltip_with_action(t("Compilar"), &Compile, None)
                .on_click(cx.listener(|this, _, window, cx| this.compile(window, cx)))
        };
        // Mismo ancho siempre: en automático cambia a menudo y lo de al lado bailaría.
        let main = main.small().w(px(104.));
        let more = Button::new("cuando").small().icon(IconName::ChevronDown).tooltip(t("Cuándo compilar"));
        let (main, more) =
            if auto || running { (main.outline(), more.outline()) } else { (main.primary(), more.primary()) };
        h_flex().gap(px(2.)).child(main).child(more.dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            [(t("Al dejar de escribir"), true), (t("Solo cuando yo lo pida"), false)].into_iter().fold(
                menu,
                |menu, (label, choice)| {
                    let weak = weak.clone();
                    menu.item(PopupMenuItem::new(label).checked(choice == auto).on_click(move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.settings.auto_compile = choice;
                            this.settings.save();
                            if choice {
                                this.compile(window, cx);
                            }
                            cx.notify();
                        });
                    }))
                },
            )
        }))
    }

    fn main_menu(&self, cx: &Context<Self>) -> MainMenu {
        let act = |f: fn(&mut Self, &mut Window, &mut Context<Self>)| -> Click { Rc::new(Self::menu_action(cx, f)) };
        let choose = |choice: EngineChoice| -> Click {
            Rc::new(Self::menu_action(cx, move |this, window, cx| this.choose_engine(choice, window, cx)))
        };
        let speak = |language: Option<Lang>| -> Click {
            Rc::new(Self::menu_action(cx, move |this, window, cx| this.set_language(language, window, cx)))
        };
        MainMenu {
            new: act(|this, window, cx| this.new_document(window, cx)),
            open: act(|this, window, cx| this.open_folder(window, cx)),
            import: act(|this, window, cx| this.pick_zip(window, cx)),
            review: self.project.is_some().then(|| act(|this, window, cx| this.start_review(window, cx))),
            export: self.build.pdf.is_some().then(|| act(|this, window, cx| this.export(window, cx))),
            template: self.project.is_some().then(|| act(|this, window, cx| this.save_template(window, cx))),
            word: self.project.is_some().then(|| act(|this, window, cx| this.export_word(window, cx))),
            reveal: self.project.is_some().then(|| {
                act(|this, _, cx| {
                    if let Some(project) = &this.project {
                        cx.reveal_path(&project.root);
                    }
                })
            }),
            theme: self.settings.theme(),
            themes: palette::themes().map(|(label, choice)| {
                let click: Click = Rc::new(Self::menu_action(cx, move |this, _, cx| this.set_theme(choice, cx)));
                (label, choice, click)
            }),
            wrap: (
                self.settings.soft_wrap,
                act(|this, window, cx| {
                    this.settings.soft_wrap = !this.settings.soft_wrap;
                    this.settings.save();
                    let wrap = this.settings.soft_wrap;
                    for doc in &this.docs {
                        doc.state.update(cx, |state, cx| state.set_soft_wrap(wrap, window, cx));
                    }
                }),
            ),
            updates: (self.settings.check_updates, act(|this, _, cx| this.toggle_update_check(cx))),
            formulas: (self.settings.show_formulas, act(|this, _, cx| this.toggle_formulas(cx))),
            language: self.settings.language,
            languages: [
                (t("Igual que el sistema"), None, speak(None)),
                ("Español", Some(Lang::Es), speak(Some(Lang::Es))),
                ("English", Some(Lang::En), speak(Some(Lang::En))),
            ],
            engine: self.settings.engine,
            engines: [
                (t("Elegir automáticamente"), EngineChoice::Auto, choose(EngineChoice::Auto)),
                ("Tectonic", EngineChoice::Tectonic, choose(EngineChoice::Tectonic)),
                (t("LaTeX del sistema (TeX Live, MiKTeX)"), EngineChoice::System, choose(EngineChoice::System)),
            ],
        }
    }

    pub(super) fn set_theme(&mut self, choice: ThemeChoice, cx: &mut Context<Self>) {
        self.settings.theme = Some(choice);
        self.settings.save();
        theme::apply(choice, cx);
        // Los subrayados llevan el color puesto.
        self.underline_all(cx);
        self.show_diagnostics(cx);
        self.refresh_formula(cx);
        cx.refresh_windows();
    }

    pub(super) fn new_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_project(cx);
        if self.docs.is_empty() {
            window.set_window_title("Proofmark");
            self.name_input.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    fn render_toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let editable = self.docs.get(self.active).is_some_and(|d| project::kind(&d.path) == FileKind::Tex);
        let weak = cx.entity().downgrade();
        let button = |id: &'static str, icon: IconName, tip: &'static str| {
            Button::new(id).ghost().small().icon(icon).tooltip(tip).disabled(!editable)
        };
        let line = || div().w(px(1.)).h(px(18.)).mx_1().bg(theme.sidebar_border);

        let headings = {
            let weak = weak.clone();
            Button::new("titulos").ghost().small().label(t("Título")).dropdown_caret(true).disabled(!editable).dropdown_menu(
                move |menu, _, cx| {
                    let chapters = weak.update(cx, |this, cx| this.has_chapters(cx)).unwrap_or(true);
                    let levels = [
                        (t("Capítulo (solo en report y book)"), "\\chapter{"),
                        (t("Sección"), "\\section{"),
                        (t("Subsección"), "\\subsection{"),
                        (t("Apartado"), "\\subsubsection{"),
                    ];
                    levels.into_iter().fold(menu, |menu, (label, open)| {
                        let weak = weak.clone();
                        let off = open == "\\chapter{" && !chapters;
                        menu.item(PopupMenuItem::new(label).disabled(off).on_click(move |_, window, cx| {
                            let snippet = Snippet::Block(format!("{open}|}}"));
                            let _ = weak.update(cx, |this, cx| this.insert(snippet, window, cx));
                        }))
                    })
                },
            )
        };

        let (hover_rows, hover_columns) = self.table_size;
        let tables = {
            let weak = weak.clone();
            Popover::new(t("tabla")).trigger(button("tabla-boton", IconName::Table, t("Tabla"))).content(move |_, _, cx| {
                let theme = cx.theme().clone();
                let popover = cx.entity();
                let text = if hover_rows == 0 {
                    t("Elige filas y columnas").to_string()
                } else {
                    tf("{} filas × {} columnas", &[&hover_rows, &hover_columns])
                };
                let here = weak.upgrade().is_some_and(|this| this.read(cx).in_table(cx));
                let (edit, close) = (weak.clone(), popover.clone());
                v_flex()
                    .gap_2()
                    .when(here, |this| {
                        this.child(Button::new("editar-tabla").small().primary().label(t("Editar la tabla")).on_click(
                            move |_, window, cx| {
                                close.update(cx, |popover, cx| popover.dismiss(window, cx));
                                let _ = edit.update(cx, |this, cx| this.edit_table(window, cx));
                            },
                        ))
                    })
                    .child(div().text_sm().child(text))
                    .child(v_flex().gap_1().children((1..=6usize).map(|row| {
                        let (weak, theme, popover) = (weak.clone(), theme.clone(), popover.clone());
                        h_flex().gap_1().children((1..=6usize).map(move |column| {
                            let on = row <= hover_rows && column <= hover_columns;
                            let (enter, click, popover) = (weak.clone(), weak.clone(), popover.clone());
                            div()
                                .id(("celda", row * 10 + column))
                                .size(px(22.))
                                .rounded(theme.radius)
                                .border_1()
                                .border_color(if on { theme.primary } else { theme.border })
                                .bg(if on { theme.primary.opacity(0.3) } else { theme.background })
                                .on_mouse_move(move |_, _, cx| {
                                    let _ = enter.update(cx, |this, cx| {
                                        if this.table_size != (row, column) {
                                            this.table_size = (row, column);
                                            cx.notify();
                                        }
                                    });
                                })
                                .on_click(move |_, window, cx| {
                                    popover.update(cx, |popover, cx| popover.dismiss(window, cx));
                                    let _ = click.update(cx, |this, cx| {
                                        this.table_size = (0, 0);
                                        this.new_table(Table::new(row, column), window, cx);
                                    });
                                })
                        }))
                    })))
            })
        };

        let symbols = {
            let weak = weak.clone();
            Popover::new("simbolos").trigger(button("simbolos-boton", IconName::Omega, t("Símbolos"))).content(
                move |_, _, cx| {
                    let theme = cx.theme().clone();
                    h_flex().w(px(330.)).flex_wrap().gap_1().children(insert::SYMBOLS.iter().enumerate().map(
                        |(ix, (shown, code, name))| {
                            let weak = weak.clone();
                            Button::new(("simbolo", ix))
                                .ghost()
                                .w(px(29.))
                                .h(px(30.))
                                .px_0()
                                .tooltip(format!("{}  {code}", t(name)))
                                .child(div().text_color(theme.foreground).child(*shown))
                                .on_click(move |_, window, cx| {
                                    let _ = weak.update(cx, |this, cx| this.insert_symbol(code, window, cx));
                                })
                        },
                    ))
                },
            )
        };

        // Lo que se usa menos va con su nombre en un menú.
        let more = Button::new("insertar")
            .ghost()
            .small()
            .label(t("Insertar"))
            .dropdown_caret(true)
            .disabled(!editable)
            .dropdown_menu(move |menu, _, _| {
                let item = |label: &'static str, icon: IconName, f: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                    let weak = weak.clone();
                    PopupMenuItem::new(label).icon(icon).on_click(move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| f(this, window, cx));
                    })
                };
                menu.item(item(t("Referencia…"), IconName::BookPlus, |this, window, cx| this.ask_reference(window, cx)))
                    .item(item(t("Enlace"), IconName::Link, |this, window, cx| {
                        this.need_package("hyperref", window, cx);
                        this.insert(Snippet::Wrap("\\href{https://}{", "}"), window, cx);
                    }))
                    .item(item(t("Nota al pie"), IconName::Superscript, |this, window, cx| {
                        this.insert(Snippet::Wrap("\\footnote{", "}"), window, cx)
                    }))
                    .item(item(t("Nota para ti (Ctrl+Shift+N)"), IconName::StickyNote, |this, window, cx| this.add_note(window, cx)))
                    .separator()
                    .item(item(t("Lista numerada"), IconName::ListOrdered, |this, window, cx| {
                        this.insert(Snippet::List("enumerate"), window, cx)
                    }))
                    .item(item(t("Ecuación centrada"), IconName::SquareSigma, |this, window, cx| {
                        this.insert(Snippet::Block("\\begin{equation}\n  |\n\\end{equation}".into()), window, cx)
                    }))
                    .item(item(t("Código"), IconName::Code, |this, window, cx| {
                        this.insert(Snippet::Wrap("\\texttt{", "}"), window, cx)
                    }))
                    .separator()
                    .item(item(t("Fragmentos propios…"), IconName::TextQuote, |this, window, cx| this.open_fragments(window, cx)))
            });

        let insert = |snippet: Snippet| {
            cx.listener(move |this, _: &ClickEvent, window, cx| this.insert(snippet.clone(), window, cx))
        };
        // En ventanas estrechas los botones pasan a otra fila en vez de quedar cortados.
        h_flex()
            .min_h(px(38.))
            .py(px(4.))
            .flex_wrap()
            .flex_none()
            .w_full()
            .px_2()
            .gap(px(2.))
            .border_b_1()
            .border_color(theme.sidebar_border)
            .bg(theme.sidebar)
            .child(headings)
            .child(line())
            .child(
                button(t("negrita"), IconName::Bold, t("Negrita (Ctrl+B)")).on_click(insert(Snippet::Wrap("\\textbf{", "}"))),
            )
            .child(
                button(t("cursiva"), IconName::Italic, t("Cursiva (Ctrl+I)")).on_click(insert(Snippet::Wrap("\\textit{", "}"))),
            )
            .child(line())
            .child(button("lista", IconName::List, t("Lista")).on_click(insert(Snippet::List("itemize"))))
            .child(tables)
            .child(
                button(t("imagen"), IconName::Image, t("Imagen (también puedes arrastrarla o pegarla)"))
                    .on_click(cx.listener(|this, _, window, cx| this.pick_image(window, cx))),
            )
            .child(line())
            .child(
                button("formula", IconName::Radical, t("Fórmula en la línea (Ctrl+M)"))
                    .on_click(insert(Snippet::Wrap("$", "$"))),
            )
            .child(symbols)
            .child(line())
            .child(more)
            .child(div().flex_1())
            .child(
                button("ver-pdf", IconName::ScanSearch, t("Ver esta línea en el PDF (Ctrl+J)"))
                    .on_click(cx.listener(|this, _, window, cx| this.show_in_pdf(window, cx))),
            )
    }

    fn file_row(&self, row: usize, ix: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let project = self.project.as_ref()?;
        let entry = project.entries.get(ix)?;
        let folded = project.collapsed.contains(&entry.path);
        let active = self.docs.get(self.active).map(|d| &d.path);
        let main = self.main.as_ref();
        let weak = cx.entity().downgrade();
        let kind = project::kind(&entry.path);
        let icon = match (entry.is_dir, kind) {
            (true, _) if folded => IconName::ChevronRight,
            (true, _) => IconName::ChevronDown,
            (_, FileKind::Tex) => IconName::FileText,
            (_, FileKind::Bib) => IconName::BookMarked,
            (_, FileKind::Image) => IconName::Image,
            _ => IconName::File,
        };
        let selected = active == Some(&entry.path);
        let solid = selected && theme::look(cx).blocks;
        let quiet = if solid { theme.primary_foreground } else { theme.muted_foreground };
        let is_main = main == Some(&entry.path);
        let (path, is_dir) = (entry.path.clone(), entry.is_dir);
        let (weak, menu_path) = (weak.clone(), entry.path.clone());
        h_flex()
            .id(("archivo", row))
            .w_full()
            .h(px(28.))
            .px(px(6.))
            .child(
        h_flex()
            .size_full()
            .rounded(theme.radius)
            .pl(px(8. + 14. * entry.depth as f32))
            .pr_2()
            .gap_2()
            .cursor_pointer()
            .text_sm()
            .when(selected, |this| this.bg(theme.accent).font_medium())
            .when(solid, |this| this.bg(theme.primary).text_color(theme.primary_foreground))
            .when(!selected, |this| this.hover(|s| s.bg(theme.accent.opacity(0.5))))
            .child(Icon::new(icon).size_4().flex_none().text_color(quiet))
            .child(div().flex_1().min_w_0().truncate().child(entry.name.clone()))
            .when(is_main, |this| {
                this.child(div().flex_none().text_xs().text_color(quiet).child(t("principal")))
            })
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if is_dir {
                    if let Some(project) = &mut this.project {
                        if !project.collapsed.remove(&path) {
                            project.collapsed.insert(path.clone());
                        }
                    }
                    cx.notify();
                } else {
                    this.open_file(&path, window, cx);
                }
            }))
            .context_menu(move |menu, _, _| {
                let item = |label: &'static str, icon: IconName, f: fn(&mut Self, PathBuf, &mut Window, &mut Context<Self>)| {
                    let (weak, path) = (weak.clone(), menu_path.clone());
                    PopupMenuItem::new(label).icon(icon).on_click(move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| f(this, path.clone(), window, cx));
                    })
                };
                menu.when(is_dir, |menu| {
                    menu.item(item(t("Archivo nuevo aquí"), IconName::FilePlus, |this, path, window, cx| {
                        this.new_file(path, window, cx)
                    }))
                })
                .item(item(t("Cambiar nombre"), IconName::Pencil, |this, path, window, cx| this.rename(path, window, cx)))
                .item(item(t("Mostrar en su carpeta"), IconName::FolderOpen, |_, path, _, cx| cx.reveal_path(&path)))
                .separator()
                .item(item(t("Mover a la papelera"), IconName::Trash, |this, path, window, cx| {
                    this.delete(path, window, cx)
                }))
            })
            .into_any_element()
            .into()
    }

    fn heading_row(&self, ix: usize, current: bool, cx: &Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let (file, heading) = self.outline.get(ix)?;
        let (file, line) = (file.clone(), heading.line + 1);
        div()
            .id(("titulo", ix))
            .w_full()
            .h(px(26.))
            .px(px(6.))
            .child(
                h_flex()
                    .size_full()
                    .rounded(theme.radius)
                    .pl(px(8. + 12. * heading.level as f32))
                    .pr_2()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(if current { theme.primary } else { theme.foreground })
                    .when(current, |this| this.font_medium())
                    .hover(|s| s.bg(theme.accent.opacity(0.5)))
                    .child(div().min_w_0().truncate().child(heading.title.clone())),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.go_to(&file, line, window, cx)))
            .into_any_element()
            .into()
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let Some(project) = &self.project else { return div().into_any_element() };
        let root = project.root.as_path();
        // Se dibujan solo las filas a la vista: un proyecto puede tener miles.
        let visible: Vec<usize> = (0..project.entries.len())
            .filter(|&ix| {
                let above = project.entries[ix].path.ancestors().skip(1).take_while(|a| *a != root);
                project.collapsed.is_empty() || !above.into_iter().any(|a| project.collapsed.contains(a))
            })
            .collect();
        let (shown, total) = (visible.len(), self.outline.len());
        let current = self.docs.get(self.active).and_then(|doc| {
            let line = doc.state.read(cx).cursor_position().line;
            self.outline.iter().rposition(|(file, h)| *file == doc.path && h.line <= line)
        });
        if current != self.current_heading {
            self.current_heading = current;
            if let Some(ix) = current {
                self.outline_scroll.scroll_to_item(ix, ScrollStrategy::Center);
            }
        }
        let files = uniform_list(
            "archivos",
            shown,
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range.filter_map(|row| this.file_row(row, *visible.get(row)?, cx)).collect::<Vec<_>>()
            }),
        )
        .size_full()
        .track_scroll(&self.files_scroll);
        let headings = uniform_list(
            "esquema",
            total,
            cx.processor(|this, range: Range<usize>, _, cx| {
                let current = this.current_heading;
                range.filter_map(|ix| this.heading_row(ix, current == Some(ix), cx)).collect::<Vec<_>>()
            }),
        )
        .size_full()
        .track_scroll(&self.outline_scroll);

        let noted = self.notes.found.len();
        let notes = uniform_list(
            "notas",
            noted,
            cx.processor(|this, range: Range<usize>, _, cx| range.filter_map(|ix| this.note_row(ix, cx)).collect::<Vec<_>>()),
        )
        .size_full()
        .track_scroll(&self.notes.scroll);

        let title = |text: &'static str| theme::heading(text, cx);
        let files = v_flex()
            .size_full()
            .child(
                h_flex().h(px(38.)).flex_none().pl(px(14.)).pr_2().justify_between().child(title(t("Archivos"))).child(
                    Button::new("archivo-nuevo").ghost().small().icon(IconName::FilePlus).tooltip(t("Archivo nuevo")).on_click(
                        cx.listener(|this, _, window, cx| {
                            if let Some(root) = this.project.as_ref().map(|p| p.root.clone()) {
                                this.new_file(root, window, cx);
                            }
                        }),
                    ),
                ),
            )
            .child(div().relative().flex_1().min_h_0().child(files).vertical_scrollbar(&self.files_scroll));
        let headings = v_flex()
            .size_full()
            .child({
                let tab = |id: &'static str, text: String, on: bool| {
                    let color = if on { theme.foreground } else { theme.muted_foreground };
                    theme::heading(&text, cx).id(id).cursor_pointer().text_color(color).hover(|s| s.text_color(theme.foreground))
                };
                let name = if noted == 0 { t("Notas").to_string() } else { format!("{} ({noted})", t("Notas")) };
                h_flex()
                    .h(px(38.))
                    .flex_none()
                    .pl(px(14.))
                    .pr_2()
                    .gap_4()
                    .child(tab("ver-esquema", t("Esquema").to_string(), !self.notes.shown).on_click(cx.listener(|this, _, _, cx| {
                        this.notes.shown = false;
                        cx.notify();
                    })))
                    .child(tab("ver-notas", name, self.notes.shown).on_click(cx.listener(|this, _, _, cx| {
                        this.notes.shown = true;
                        cx.notify();
                    })))
                    .when(self.notes.shown, |this| {
                        this.child(div().flex_1()).child(
                            Button::new("nota-nueva")
                                .ghost()
                                .small()
                                .icon(IconName::Plus)
                                .tooltip(t("Nota para ti (Ctrl+Shift+N)"))
                                .disabled(self.active_kind() != Some(FileKind::Tex))
                                .on_click(cx.listener(|this, _, window, cx| this.add_note(window, cx))),
                        )
                    })
            })
            .child(div().relative().flex_1().min_h_0().map(|this| {
                if self.notes.shown && noted > 0 {
                    this.child(notes).vertical_scrollbar(&self.notes.scroll)
                } else if self.notes.shown {
                    let text = t("Apunta lo que te falta por hacer. Queda en el texto, pero no sale en el PDF.");
                    this.child(div().px(px(14.)).text_sm().text_color(theme.muted_foreground).child(text))
                } else if self.outline.is_empty() {
                    this.child(
                        div()
                            .px(px(14.))
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(t("Las secciones aparecerán aquí.")),
                    )
                } else {
                    this.child(headings).vertical_scrollbar(&self.outline_scroll)
                }
            }));
        // Los archivos ocupan lo que necesitan y el resto es para el esquema; se puede arrastrar.
        let frame = if theme::look(cx).tiles { 12. } else { 0. };
        let wanted = px((46. + frame + 28. * shown as f32).clamp(150., 320.));
        div()
            .size_full()
            .bg(theme.sidebar)
            .child(
                v_resizable("lateral")
                    .child(resizable_panel().size(wanted).size_range(px(90.)..Pixels::MAX).child(theme::tile(files, false, cx)))
                    .child(resizable_panel().size_range(px(90.)..Pixels::MAX).child(theme::tile(headings, false, cx))),
            )
            .into_any_element()
    }

    fn render_editor(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let toolbar = self.render_toolbar(cx).into_any_element();
        let panel = (self.panel != Panel::Closed).then(|| self.render_panel(cx).into_any_element());
        let tabs = self.docs.iter().enumerate().map(|(ix, doc)| {
            let selected = ix == self.active;
            let name = doc.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            h_flex()
                .id(("pestana", ix))
                .group("pestana")
                .h_full()
                .pl_3()
                .pr_1()
                .gap_1()
                .flex_none()
                .text_sm()
                .cursor_pointer()
                .border_r_1()
                .border_color(theme.sidebar_border)
                .text_color(if selected { theme.foreground } else { theme.muted_foreground })
                .when(selected, |this| this.bg(theme.background))
                .child(name)
                .child(if doc.dirty {
                    div()
                        .size(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().size(px(7.)).rounded_full().bg(theme.primary))
                        .into_any_element()
                } else {
                    Button::new(("cerrar", ix))
                        .ghost()
                        .xsmall()
                        .icon(IconName::X)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_doc(ix, window, cx);
                        }))
                        .into_any_element()
                })
                .on_click(cx.listener(move |this, _, window, cx| this.activate(ix, window, cx)))
        });

        let body = match self.docs.get(self.active) {
            Some(doc) => {
                let weak = cx.entity().downgrade();
                div()
                    .id("editor")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .drag_over::<ExternalPaths>(|style, _, _, cx| style.bg(cx.theme().drop_target))
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        let paths = paths.paths().to_vec();
                        this.insert_images(&paths, window, cx);
                    }))
                    // Sin el PDF al lado, líneas de una anchura cómoda y en el centro.
                    .when(!self.pdf_visible(), |this| this.w_full().max_w(px(1000.)).mx_auto())
                    .child(
                        Editor::new(&doc.state)
                            .h(relative(1.))
                            .appearance(false)
                            .bordered(false)
                            .text_size(px(self.settings.font_size))
                            .context_menu({
                                let state = doc.state.clone();
                                let bib = project::kind(&doc.path) == FileKind::Bib;
                                move |menu, _, cx| editor_menu(menu, &state, bib, cx)
                            })
                            .on_paste(move |item, window, cx| {
                                weak.update(cx, |this, cx| this.paste(item, window, cx)).unwrap_or(false)
                            }),
                    )
                    .children(self.render_formula(&doc.state))
                    .into_any_element()
            }
            None => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_color(theme.muted_foreground)
                .child(t("Elige un archivo de la izquierda."))
                .into_any_element(),
        };

        let conflict = self.docs.get(self.active).filter(|d| d.conflict).map(|doc| {
            let gone = !doc.path.exists();
            let (text, mine, other) = if gone {
                (t("Este archivo ya no está en el disco."), t("Guardarlo otra vez"), t("Cerrarlo"))
            } else {
                (t("Otro programa ha cambiado este archivo. ¿Con qué versión te quedas?"), t("La mía"), t("La del disco"))
            };
            h_flex()
                .w_full()
                .flex_none()
                .px_3()
                .py_2()
                .gap_2()
                .bg(theme.warning.opacity(0.15))
                .child(div().flex_1().min_w_0().text_sm().child(text))
                .child(Button::new("la-mia").flex_none().small().outline().label(mine).on_click(cx.listener(|this, _, _, cx| {
                    this.save_doc(this.active, true, cx);
                })))
                .child(Button::new("la-otra").flex_none().small().outline().label(other).on_click(cx.listener(
                    move |this, _, window, cx| {
                        if gone { this.drop_doc(this.active, window, cx) } else { this.reload(this.active, window, cx) }
                    },
                )))
        });

        v_flex()
            .size_full()
            .bg(theme.background)
            .child(toolbar)
            .when(self.docs.len() > 1, |this| {
                this.child(
                    h_flex()
                        .id("pestanas")
                        .h(px(34.))
                        .flex_none()
                        .overflow_x_scroll()
                        .bg(theme.tab_bar)
                        .border_b_1()
                        .border_color(theme.sidebar_border)
                        .children(tabs),
                )
            })
            .children(conflict)
            .children(self.docs.get(self.active).and_then(|d| d.save_error.clone()).map(|error| {
                div()
                    .w_full()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .text_sm()
                    .bg(theme.danger.opacity(0.15))
                    .child(tf("No se está guardando este archivo: {}", &[&error]))
            }))
            .child(body)
            .children(panel)
    }

    fn render_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let tab = |id: &'static str, label: String, panel: Panel, this: &Self| {
            Button::new(id).ghost().small().label(label).selected(this.panel == panel).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.panel = panel;
                    this.search_again(cx);
                    cx.notify();
                },
            ))
        };
        let fixable = self.build.issues.iter().filter(|i| i.fix.is_some()).count();
        let header = h_flex()
            .h(px(36.))
            .flex_none()
            .px_2()
            .gap_1()
            .child(tab("problemas", tf("Problemas ({})", &[&self.build.issues.len()]), Panel::Issues, self))
            .child(tab("registro", t("Registro completo").into(), Panel::Log, self))
            .when(!matches!(self.review, Review::Never), |this| {
                let label = match &self.review {
                    Review::Done(found) => tf("Revisión ({})", &[&found.len()]),
                    _ => t("Revisión").to_string(),
                };
                this.child(tab("revision", label, Panel::Review, self))
            })
            .when(self.search.is_some(), |this| {
                this.child(tab("busqueda", tf("Buscar ({})", &[&self.found_count()]), Panel::Search, self))
            })
            .child(div().flex_1())
            .when(self.panel == Panel::Issues && fixable > 1, |this| {
                this.child(
                    Button::new("arreglar-todo")
                        .small()
                        .outline()
                        .label(tf("Arreglar todo ({})", &[&fixable]))
                        .on_click(cx.listener(|this, _, window, cx| this.apply_all_fixes(window, cx))),
                )
            })
            .when(self.panel == Panel::Review && matches!(self.review, Review::Done(_)), |this| {
                this.child(
                    Button::new("revisar-otra-vez")
                        .small()
                        .outline()
                        .label(t("Revisar otra vez"))
                        .on_click(cx.listener(|this, _, window, cx| this.start_review(window, cx))),
                )
            })
            .when(self.panel == Panel::Log && !self.build.log.is_empty(), |this| {
                this.child(Button::new("copiar-registro").small().outline().label(t("Copiar todo")).on_click(cx.listener(
                    |this, _, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(this.build.log.to_string())),
                )))
            })
            .child(
                Button::new("cerrar-panel").ghost().small().icon(IconName::X).tooltip(t("Cerrar")).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.panel = Panel::Closed;
                        cx.notify();
                    },
                )),
            );

        let body = if self.panel == Panel::Log {
            // Lo último es lo que importa, y un registro entero son miles de líneas.
            let lines: Vec<&str> = self.build.log.lines().collect();
            let tail = lines[lines.len().saturating_sub(400)..].join("\n");
            div()
                .id("texto-registro")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(div().px_3().pb_3().text_xs().font_family(theme.mono_font_family.clone()).child(tail))
                .into_any_element()
        } else if self.panel == Panel::Review {
            self.render_review(cx)
        } else if self.panel == Panel::Search {
            self.render_search(cx)
        } else if self.build.issues.is_empty() {
            div()
                .flex_1()
                .px_3()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t("Sin problemas."))
                .into_any_element()
        } else {
            self.render_issues("problema", &self.build.issues.clone(), cx)
        };

        v_flex()
            .h(px(if matches!(self.panel, Panel::Review | Panel::Search) { 290. } else { 210. }))
            .flex_none()
            .border_t_1()
            .border_color(theme.sidebar_border)
            .bg(theme.sidebar)
            .child(header)
            .child(body)
    }

    /// Una lista de problemas en la que se puede pulsar.
    pub(super) fn render_issues(&self, id: &'static str, issues: &[Issue], cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let root = self.project.as_ref().map(|p| p.root.clone()).unwrap_or_default();
        let rows = issues.iter().take(200).enumerate().map(|(ix, issue)| {
            let (icon, color) = match issue.severity {
                Severity::Error => (IconName::CircleX, theme.danger),
                Severity::Warning => (IconName::TriangleAlert, theme.warning),
                Severity::Layout => (IconName::Info, theme.muted_foreground),
            };
            let place = match (&issue.file, issue.line) {
                (Some(file), Some(line)) => {
                    let name = file.strip_prefix(&root).unwrap_or(file).display().to_string();
                    Some(tf("{}, línea {}", &[&name, &line]))
                }
                (None, Some(line)) => Some(tf("línea {}", &[&line])),
                (Some(file), None) => Some(file.strip_prefix(&root).unwrap_or(file).display().to_string()),
                _ => None,
            };
            let target = issue.file.clone().zip(issue.line);
            let (main, detail) = match &issue.hint {
                Some(hint) => (hint.clone(), Some(issue.message.clone())),
                None => (issue.message.clone(), None),
            };
            h_flex()
                .id((id, ix))
                .items_start()
                .px_3()
                .py(px(7.))
                .gap_2()
                .when(target.is_some(), |this| this.cursor_pointer())
                .hover(|s| s.bg(theme.accent))
                .child(Icon::new(icon).size_4().mt(px(2.)).flex_none().text_color(color))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .child(main)
                        .when_some(detail, |this, detail| {
                            this.child(div().text_xs().text_color(theme.muted_foreground).child(detail))
                        }),
                )
                .when_some(issue.fix.clone(), |this, fix| {
                    let issue = issue.clone();
                    this.child(
                        Button::new(("arreglar", ix)).flex_none().small().primary().label(fix.label()).on_click(
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.apply_fix(&issue, window, cx);
                            }),
                        ),
                    )
                })
                .when_some(place, |this, place| {
                    this.child(div().flex_none().text_xs().mt(px(2.)).text_color(theme.muted_foreground).child(place))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some((file, line)) = &target {
                        this.go_to(file, *line, window, cx);
                    }
                }))
        });
        div().id((id, usize::MAX)).flex_1().min_h_0().overflow_y_scrollbar().children(rows).into_any_element()
    }

    fn render_preview(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(past) = &self.past {
            return self.render_past(past, cx);
        }
        let theme = cx.theme().clone();
        if self.viewer.read(cx).has_document() {
            return self.viewer.clone().into_any_element();
        }
        let message = v_flex().w(px(340.)).gap_3().items_center().text_center();
        let muted = |text: String| div().text_sm().text_color(theme.muted_foreground).child(text);
        let content = if let Some(progress) = self.installing {
            message
                .child(div().font_semibold().child(t("Descargando el motor de LaTeX")))
                .child(
                    div().w(px(260.)).h(px(6.)).rounded_full().bg(theme.sidebar_border).child(
                        div().h_full().rounded_full().bg(theme.primary).w(relative(progress.max(0.02))),
                    ),
                )
                .child(muted(format!("{} %", (progress * 100.0) as u32)))
        } else if self.engine.is_none() {
            let message = message.child(div().font_semibold().child(t("Falta el motor de LaTeX")));
            match install::TECTONIC.download_size_mb() {
                Some(size) if self.settings.engine != EngineChoice::System => message
                    .child(muted(
                        t("Proofmark usa Tectonic, que es libre y gratuito, para convertir tu texto en PDF. Solo se descarga una vez.").into(),
                    ))
                    .child(
                        Button::new("instalar")
                            .primary()
                            .label(tf("Descargar ({} MB)", &[&size]))
                            .on_click(cx.listener(|this, _, window, cx| this.install_engine(window, cx))),
                    ),
                _ => message.child(muted(
                    t("No encuentro latexmk y pdflatex. Instala TeX Live, o MiKTeX con Perl, y vuelve a abrir Proofmark.").into(),
                )),
            }
        } else if self.build.cancel.is_some() {
            let note = match self.engine {
                Some(Engine::Tectonic(_)) => t("La primera vez se descargan los paquetes que usa el documento, y puede tardar un poco."),
                _ => t("Esto solo tarda la primera vez."),
            };
            let count = self.build.downloads.load(Ordering::Relaxed);
            message
                .child(Spinner::new().color(theme.primary))
                .child(div().font_semibold().child(t("Preparando el PDF")))
                .child(muted(note.into()))
                .when(count > 0, |this| this.child(muted(tf("{} archivos descargados", &[&count]))))
        } else if self.count(Severity::Error) > 0 {
            message
                .child(div().font_semibold().child(t("El PDF no ha salido")))
                .child(muted(t("Mira la lista de problemas bajo el editor.").into()))
        } else {
            message.child(muted(t("Aquí verás el PDF.").into()))
        };
        v_flex().size_full().items_center().justify_center().bg(theme.muted).child(content).into_any_element()
    }

    /// El idioma del corrector, a la vista y a un clic.
    /// Las palabras escritas y, si se ha puesto un objetivo, cuánto falta.
    fn word_count(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let goal = self.docs.get(self.active).and_then(|d| self.settings.goals.get(&d.path)).copied();
        let (label, hint) = match goal {
            None => (plural(self.words, "{} palabra", "{} palabras"), t("Poner un objetivo de palabras").to_string()),
            Some(goal) => {
                let hint = match goal.cmp(&self.words) {
                    std::cmp::Ordering::Greater => plural(goal - self.words, "Falta {} palabra", "Faltan {} palabras"),
                    std::cmp::Ordering::Equal => t("Objetivo cumplido").to_string(),
                    std::cmp::Ordering::Less => plural(self.words - goal, "Te pasas en {} palabra", "Te pasas en {} palabras"),
                };
                (tf("{} de {} palabras", &[&self.words, &goal]), hint)
            }
        };
        h_flex()
            .id("palabras")
            .px_1()
            .gap_2()
            .rounded(theme.radius)
            .cursor_pointer()
            .hover(|s| s.bg(theme.accent))
            .when_some(goal, |this, goal| {
                let done = (self.words as f32 / goal as f32).min(1.0);
                let color = if self.words >= goal { theme.success } else { theme.primary };
                this.child(div().w(px(56.)).h(px(4.)).rounded_full().bg(theme.border).child(div().h_full().w(relative(done)).rounded_full().bg(color)))
            })
            .child(label)
            .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
            .on_click(cx.listener(|this, _, window, cx| this.ask_goal(window, cx)))
    }

    pub(super) fn ask_goal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.docs.get(self.active).map(|d| d.path.clone()) else { return };
        let current = self.settings.goals.get(&path).map(usize::to_string).unwrap_or_default();
        self.ask_name(
            t("¿Cuántas palabras quieres escribir? (en blanco, sin objetivo)"),
            &current,
            |text| if parse_goal(text).is_some() { Ok(text) } else { Err(t("Escribe un número, por ejemplo 3000.")) },
            move |this, text, _, cx| {
                match parse_goal(text) {
                    Some(goal) if goal > 0 => this.settings.goals.insert(path.clone(), goal),
                    _ => this.settings.goals.remove(&path),
                };
                this.settings.save();
                cx.notify();
                Ok(())
            },
            window,
            cx,
        );
    }

    fn spelling_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let weak = cx.entity().downgrade();
        let current = self.settings.spelling;
        let label = match self.speller.lang {
            Some(Lang::Es) => "Español",
            Some(Lang::En) => "English",
            None => t("Sin revisar"),
        };
        Button::new("ortografia")
            .ghost()
            .xsmall()
            .icon(IconName::SpellCheck)
            .label(label)
            .tooltip(t("Idioma de la ortografía"))
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                let choices = [
                    (t("El idioma del documento"), SpellChoice::Auto),
                    ("Español", SpellChoice::Es),
                    ("English", SpellChoice::En),
                    (t("No revisar"), SpellChoice::Off),
                ];
                choices.into_iter().fold(menu, |menu, (label, choice)| {
                    let weak = weak.clone();
                    menu.item(PopupMenuItem::new(label).checked(choice == current).on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.settings.spelling = choice;
                            this.settings.save();
                            this.refresh_spelling(cx);
                            cx.notify();
                        });
                    }))
                })
            })
    }

    pub(super) fn toggle_files(&mut self, cx: &mut Context<Self>) {
        self.settings.show_files = !self.settings.show_files;
        self.settings.save();
        cx.notify();
    }

    pub(super) fn toggle_pdf(&mut self, cx: &mut Context<Self>) {
        // Con las versiones abiertas en su sitio, el botón vuelve a lo que haya detrás.
        if self.past.take().is_none() {
            self.settings.show_pdf = !self.settings.show_pdf;
            self.settings.save();
        }
        cx.notify();
    }

    /// Sin motor hace falta ese lado, que es donde se ofrece descargarlo.
    fn pdf_visible(&self) -> bool {
        self.settings.show_pdf || self.past.is_some() || self.engine.is_none()
    }

    fn render_status(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let (errors, warnings) = (self.count(Severity::Error), self.count(Severity::Warning));
        let (icon, color, text) = if self.engine.is_none() {
            (IconName::CircleAlert, theme.warning, t("Falta el motor de LaTeX").to_string())
        } else if self.build.cancel.is_some() {
            (IconName::LoaderCircle, theme.primary, match self.build.downloads.load(Ordering::Relaxed) {
                0 => t("Compilando…").to_string(),
                n => tf("Compilando… ({} archivos descargados)", &[&n]),
            })
        } else {
            match self.build.last {
                None => (IconName::Circle, theme.muted_foreground, t("Sin compilar").to_string()),
                Some((false, _)) => {
                    (IconName::CircleX, theme.danger, plural(errors.max(1), "{} error", "{} errores"))
                }
                Some((true, time)) => {
                    let seconds = format!("{:.1} s", time.as_secs_f32()).replace('.', if lang() == Lang::Es { "," } else { "." });
                    let extra = if warnings > 0 { format!(", {}", plural(warnings, "{} aviso", "{} avisos")) } else { String::new() };
                    (IconName::CircleCheck, theme.success, format!("{}{extra}", tf("Compilado en {}", &[&seconds])))
                }
            }
        };
        let cursor = self.docs.get(self.active).map(|d| d.state.read(cx).cursor_position());
        h_flex()
            .h(px(28.))
            .flex_none()
            .px_2()
            .gap_4()
            .text_xs()
            .border_t_1()
            .border_color(if theme::look(cx).tiles { theme.title_bar } else { theme.sidebar_border })
            .bg(theme.status_bar)
            .text_color(theme.muted_foreground)
            .child(
                h_flex()
                    .id("estado")
                    .px_1()
                    .gap_1()
                    .rounded(theme.radius)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.accent))
                    .child(Icon::new(icon).size_3p5().text_color(color))
                    .child(div().text_color(theme.foreground).child(text))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.panel = if this.panel == Panel::Closed { Panel::Issues } else { Panel::Closed };
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(
                Button::new("versiones-anteriores")
                    .ghost()
                    .xsmall()
                    .icon(IconName::RotateCcwClock)
                    .label(t("Versiones"))
                    .tooltip(t("Ver y recuperar versiones anteriores"))
                    .selected(self.past.is_some())
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.past.take().is_none() {
                            this.show_past(window, cx);
                        }
                        cx.notify();
                    })),
            )
            .child(self.spelling_menu(cx))
            .child(self.word_count(cx))
            .when_some(cursor, |this, c| this.child(tf("Línea {}, columna {}", &[&(c.line + 1), &(c.character + 1)])))
    }
}

fn apply_language(language: Option<Lang>) {
    let language = language.unwrap_or_else(system_lang);
    set_lang(language);
    gpui_component::set_locale(if language == Lang::Es { "es" } else { "en" });
}

type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

struct MainMenu {
    new: Click,
    open: Click,
    import: Click,
    export: Option<Click>,
    word: Option<Click>,
    template: Option<Click>,
    review: Option<Click>,
    updates: (bool, Click),
    reveal: Option<Click>,
    theme: ThemeChoice,
    themes: [(&'static str, ThemeChoice, Click); 4],
    wrap: (bool, Click),
    formulas: (bool, Click),
    language: Option<Lang>,
    languages: [(&'static str, Option<Lang>, Click); 3],
    engine: EngineChoice,
    engines: [(&'static str, EngineChoice, Click); 3],
}

impl MainMenu {
    fn fill(self, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
        let item = |label: &'static str, click: Click| {
            PopupMenuItem::new(label).on_click(move |event, window, cx| click(event, window, cx))
        };
        let (theme, themes) = (self.theme, self.themes);
        let (engine, engines) = (self.engine, self.engines);
        let (language, languages) = (self.language, self.languages);
        let (export_off, reveal_off, review_off) = (self.export.is_none(), self.reveal.is_none(), self.review.is_none());
        let nothing: Click = Rc::new(|_, _, _| {});
        menu.item(item(t("Documento nuevo"), self.new).icon(IconName::FilePlus).action(Box::new(NewDocument)))
            .item(item(t("Abrir una carpeta…"), self.open).icon(IconName::FolderOpen).action(Box::new(OpenFolder)))
            .item(item(t("Importar ZIP o Word…"), self.import).icon(IconName::FileArchive))
            .item(item(t("Mostrar la carpeta"), self.reveal.unwrap_or_else(|| nothing.clone())).disabled(reveal_off))
            .separator()
            .item(item(t("Revisar antes de entregar"), self.review.unwrap_or_else(|| nothing.clone())).icon(IconName::ListChecks).disabled(review_off))
            .item(item(t("Exportar PDF…"), self.export.unwrap_or_else(|| nothing.clone())).icon(IconName::Download).action(Box::new(ExportPdf)).disabled(export_off))
            .item(item(t("Exportar a Word…"), self.word.unwrap_or_else(|| nothing.clone())).icon(IconName::FileOutput).disabled(review_off))
            .item(item(t("Guardar como plantilla…"), self.template.unwrap_or(nothing)).icon(IconName::LayoutTemplate).disabled(review_off))
            .separator()
            .item(item(t("Ajustar líneas largas"), self.wrap.1).checked(self.wrap.0))
            .item(item(t("Vista previa de fórmulas"), self.formulas.1).checked(self.formulas.0))
            .item(item(t("Avisar de versiones nuevas"), self.updates.1).checked(self.updates.0))
            .submenu(t("Tema"), window, cx, move |menu, _, _| {
                themes.iter().fold(menu, |menu, (label, choice, click)| {
                    let click = click.clone();
                    menu.item(
                        PopupMenuItem::new(*label)
                            .checked(*choice == theme)
                            .on_click(move |event, window, cx| click(event, window, cx)),
                    )
                })
            })
            // En los dos idiomas, para encontrarlo aunque no se entienda el actual.
            .submenu("Idioma / Language", window, cx, move |menu, _, _| {
                languages.iter().fold(menu, |menu, (label, choice, click)| {
                    let click = click.clone();
                    menu.item(
                        PopupMenuItem::new(*label)
                            .checked(*choice == language)
                            .on_click(move |event, window, cx| click(event, window, cx)),
                    )
                })
            })
            .submenu(t("Motor de LaTeX"), window, cx, move |menu, _, _| {
                engines.iter().fold(menu, |menu, (label, choice, click)| {
                    let click = click.clone();
                    menu.item(
                        PopupMenuItem::new(*label)
                            .checked(*choice == engine)
                            .on_click(move |event, window, cx| click(event, window, cx)),
                    )
                })
            })
    }
}

/// El menú del botón derecho: primero, cómo se escribe la palabra que está mal.
fn editor_menu(mut menu: NativeMenu, state: &Entity<EditorState>, bib: bool, cx: &App) -> NativeMenu {
    let state = state.read(cx);
    if let Some(wrong) = state.context_menu_misspelling(cx) {
        if wrong.guesses.is_empty() {
            menu = menu.menu_with_disabled(t("Sin sugerencias"), true, Box::new(LearnSpelling));
        }
        for guess in wrong.guesses {
            menu = menu.menu(guess.clone(), Box::new(CorrectSpelling { replacement: guess }));
        }
        menu = menu.separator().menu(t("Añadir al diccionario"), Box::new(LearnSpelling)).separator();
    }
    let (text, place) = (state.value(), state.context_menu_offset().unwrap_or(state.cursor()));
    if table::at(&text, place).is_some() {
        menu = menu.menu(t("Editar la tabla"), Box::new(EditTable)).separator();
    }
    if names::at(&text, place, bib).is_some() {
        menu = menu.menu(t("Cambiar nombre en todo el proyecto…"), Box::new(RenameName)).separator();
    }
    let nothing = state.selected_range().is_empty();
    menu.menu_with_disabled(t("Cortar"), nothing, Box::new(Cut))
        .menu_with_disabled(t("Copiar"), nothing, Box::new(Copy))
        .menu(t("Pegar"), Box::new(Paste))
        .separator()
        .menu_with_disabled(t("Guardar como fragmento…"), nothing || bib, Box::new(SaveFragment))
        .separator()
        .menu(t("Seleccionar todo"), Box::new(SelectAll))
}

// Para la prueba de traducciones: t("{} error") t("{} errores") t("{} aviso") t("{} avisos")
// t("{} palabra") t("{} palabras") t("Falta {} palabra") t("Faltan {} palabras")
// t("Te pasas en {} palabra") t("Te pasas en {} palabras")
fn plural(n: usize, one: &'static str, many: &'static str) -> String {
    tf(if n == 1 { one } else { many }, &[&n])
}

/// «3.000», «3,000» y «3 000» son lo mismo; en blanco es cero.
fn parse_goal(text: &str) -> Option<usize> {
    let digits: String = text.chars().filter(|c| !c.is_whitespace() && !matches!(c, '.' | ',')).collect();
    if digits.is_empty() { Some(0) } else { digits.parse().ok().filter(|n| *n < 10_000_000) }
}

fn normalized(text: &str) -> String {
    text.trim_start_matches('\u{feff}').replace("\r\n", "\n")
}

fn read_normalized(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|t| normalized(&t))
}

fn is_picture(path: &Path) -> bool {
    matches!(project::kind(path), FileKind::Image | FileKind::Pdf) || project::convertible(path)
}

fn disk_time(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        logo::taskbar(window, self.settings.theme());
        let title = self.render_title(window, cx).into_any_element();
        let body = if self.project.is_none() {
            self.render_welcome(window, cx).into_any_element()
        } else {
            let (files, pdf) = (self.settings.show_files, self.pdf_visible());
            let sidebar = files.then(|| self.render_sidebar(cx).into_any_element());
            // En mosaico se marca el panel en el que se escribe, como hace el escritorio.
            let writing = self.docs.get(self.active).is_some_and(|d| d.state.focus_handle(cx).is_focused(window));
            let editor = self.render_editor(cx).into_any_element();
            let editor = theme::tile(editor, writing, cx);
            let preview = pdf.then(|| {
                let preview = self.render_preview(cx).into_any_element();
                theme::tile(preview, false, cx)
            });
            // Un nombre para cada combinación: los tamaños se recuerdan por posición.
            let id = match (files, pdf) {
                (true, true) => "paneles",
                (true, false) => "paneles-sin-pdf",
                (false, true) => "paneles-sin-archivos",
                (false, false) => "paneles-solo-texto",
            };
            v_flex()
                .flex_1()
                .min_h_0()
                .child(
                    div().flex_1().min_h_0().child(
                        h_resizable(id)
                            .when_some(sidebar, |this, sidebar| {
                                this.child(resizable_panel().size(px(220.)).size_range(px(150.)..px(400.)).child(sidebar))
                            })
                            .child(resizable_panel().size_range(px(320.)..Pixels::MAX).child(editor))
                            .when_some(preview, |this, preview| {
                                this.child(resizable_panel().size_range(px(280.)..Pixels::MAX).child(preview))
                            }),
                    ),
                )
                .child(self.render_status(cx))
                .into_any_element()
        };
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &Compile, window, cx| this.compile(window, cx)))
            .on_action(cx.listener(|this, _: &Save, window, cx| this.save(window, cx)))
            .on_action(cx.listener(|this, _: &NewDocument, window, cx| this.new_document(window, cx)))
            .on_action(cx.listener(|this, _: &OpenFolder, window, cx| this.open_folder(window, cx)))
            .on_action(cx.listener(|this, _: &ExportPdf, window, cx| this.export(window, cx)))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| this.close_doc(this.active, window, cx)))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                if !this.docs.is_empty() {
                    this.activate((this.active + 1) % this.docs.len(), window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &EditTable, window, cx| this.edit_table(window, cx)))
            .on_action(cx.listener(|this, _: &AddNote, window, cx| this.add_note(window, cx)))
            // Tab también acepta la sugerencia, como en otros editores.
            .capture_action(cx.listener(|this, _: &gpui_component::input::IndentInline, window, cx| {
                let Some(state) = this.docs.get(this.active).map(|d| d.state.clone()) else { return };
                let enter = Box::new(gpui_component::input::Enter { secondary: false, shift: false });
                if state.focus_handle(cx).is_focused(window) && state.update(cx, |state, cx| state.route_overlay_action(enter, window, cx)) {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &SaveFragment, window, cx| this.open_fragments(window, cx)))
            .on_action(cx.listener(|this, _: &RenameName, window, cx| this.rename_name(window, cx)))
            .on_action(cx.listener(|this, _: &FindAction, window, cx| this.toggle_palette(window, cx)))
            .on_action(cx.listener(|this, _: &SearchProject, window, cx| this.open_search(window, cx)))
            .on_action(cx.listener(|this, _: &SearchClose, window, cx| this.close_search(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleFiles, _, cx| this.toggle_files(cx)))
            .on_action(cx.listener(|this, _: &TogglePdf, _, cx| this.toggle_pdf(cx)))
            .on_action(cx.listener(|this, _: &ShowInPdf, window, cx| this.show_in_pdf(window, cx)))
            .on_action(cx.listener(|this, _: &Bold, window, cx| this.insert(Snippet::Wrap("\\textbf{", "}"), window, cx)))
            .on_action(cx.listener(|this, _: &Italic, window, cx| this.insert(Snippet::Wrap("\\textit{", "}"), window, cx)))
            .on_action(cx.listener(|this, _: &InlineMath, window, cx| this.insert(Snippet::Wrap("$", "$"), window, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| {
                this.settings.font_size = (this.settings.font_size + 1.0).min(32.0);
                this.settings.save();
                this.refresh_formula(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| {
                this.settings.font_size = (this.settings.font_size - 1.0).max(9.0);
                this.settings.save();
                this.refresh_formula(cx);
                cx.notify();
            }))
            .relative()
            .child(title)
            .child(body)
            .children(self.render_working(cx))
            .children(self.render_palette(window, cx))
    }
}
