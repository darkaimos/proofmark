//! El buscador de acciones: todo lo que hace la app, los archivos y las secciones, sin soltar el teclado.

use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::kbd::Kbd;
use gpui_component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit_assets::IconName;

use super::insert::{self, Snippet};
use super::workspace::Workspace;
use super::*;
use crate::core::i18n::t;
use crate::core::palette::score;
use crate::core::project::{self, FileKind};
use crate::core::settings::ThemeChoice;
use crate::core::table::Table;

type Run = Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

struct Entry {
    icon: IconName,
    label: SharedString,
    /// Otras palabras con las que alguien lo buscaría.
    extra: &'static str,
    group: &'static str,
    key: Option<Box<dyn Action>>,
    run: Run,
}

pub(super) struct Palette {
    input: Entity<InputState>,
    entries: Vec<Entry>,
    /// Los que encajan, del mejor al peor.
    found: Vec<usize>,
    selected: usize,
    scroll: ScrollHandle,
    /// A quién devolver el teclado al cerrar.
    before: Option<FocusHandle>,
    _subscription: Subscription,
}

impl Workspace {
    pub(super) fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.close_palette(window, cx);
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t("Busca una acción, un archivo o una sección")));
        let before = window.focused(cx);
        input.update(cx, |input, cx| input.focus(window, cx));
        let subscription = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => this.filter_palette(cx),
            InputEvent::PressEnter { .. } => {
                let selected = this.palette.as_ref().map_or(0, |p| p.selected);
                this.run_palette(selected, window, cx);
            }
            _ => {}
        });
        let entries = self.palette_entries(cx);
        self.palette = Some(Palette {
            input,
            entries,
            found: Vec::new(),
            selected: 0,
            scroll: ScrollHandle::new(),
            before,
            _subscription: subscription,
        });
        self.filter_palette(cx);
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(palette) = self.palette.take() {
            if let Some(before) = palette.before {
                window.focus(&before, cx);
            }
        }
        cx.notify();
    }

    fn filter_palette(&mut self, cx: &mut Context<Self>) {
        let Some(palette) = &mut self.palette else { return };
        let query = palette.input.read(cx).value();
        let mut found: Vec<(usize, usize)> = palette
            .entries
            .iter()
            .enumerate()
            .filter_map(|(ix, e)| Some((score(&e.label, &format!("{} {}", e.extra, e.group), &query)?, ix)))
            .collect();
        found.sort();
        palette.found = found.into_iter().map(|(_, ix)| ix).take(60).collect();
        palette.selected = 0;
        palette.scroll.scroll_to_item(0);
        cx.notify();
    }

    fn move_palette(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(palette) = &mut self.palette else { return };
        let count = palette.found.len().max(1);
        palette.selected = (palette.selected + if down { 1 } else { count - 1 }) % count;
        palette.scroll.scroll_to_item(palette.selected);
        cx.notify();
    }

    fn run_palette(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let run = self.palette.as_ref().and_then(|p| Some(p.entries[*p.found.get(row)?].run.clone()));
        let Some(run) = run else { return };
        self.close_palette(window, cx);
        run(self, window, cx);
    }

    fn palette_entries(&self, cx: &App) -> Vec<Entry> {
        let mut out: Vec<Entry> = Vec::new();
        let mut add = |icon, label: SharedString, extra, group, key: Option<Box<dyn Action>>, run: Run| {
            out.push(Entry { icon, label, extra, group, key, run });
        };
        let tex = self.docs.get(self.active).is_some_and(|d| project::kind(&d.path) == FileKind::Tex);
        if tex {
            let group = t("Insertar");
            let block = |text: &'static str| -> Run {
                Rc::new(move |this, window, cx| this.insert(Snippet::Block(text.into()), window, cx))
            };
            let wrap = |open: &'static str, close: &'static str| -> Run {
                Rc::new(move |this, window, cx| this.insert(Snippet::Wrap(open, close), window, cx))
            };
            let list = |name: &'static str| -> Run {
                Rc::new(move |this, window, cx| this.insert(Snippet::List(name), window, cx))
            };
            add(IconName::Heading1, t("Sección").into(), "titulo section heading", group, None, block("\\section{|}"));
            add(IconName::Heading2, t("Subsección").into(), "titulo subsection heading", group, None, block("\\subsection{|}"));
            add(IconName::Image, t("Imagen").into(), "foto figura picture", group, None, Rc::new(|this, w, cx| this.pick_image(w, cx)));
            add(IconName::Table, t("Tabla").into(), "cuadro excel", group, None, Rc::new(|this, w, cx| this.new_table(Table::new(4, 3), w, cx)));
            if self.in_table(cx) {
                add(IconName::Table, t("Editar la tabla").into(), "cambiar filas columnas", group, None, Rc::new(|this, w, cx| this.edit_table(w, cx)));
            };
            add(IconName::List, t("Lista").into(), "puntos itemize bullets", group, None, list("itemize"));
            add(IconName::ListOrdered, t("Lista numerada").into(), "enumerate", group, None, list("enumerate"));
            add(IconName::BookPlus, t("Referencia…").into(), "cita bibliografia doi isbn cite", group, None, Rc::new(|this, w, cx| this.ask_reference(w, cx)));
            add(IconName::Link, t("Enlace").into(), "web url", group, None, Rc::new(|this, w, cx| {
                this.need_package("hyperref", w, cx);
                this.insert(Snippet::Wrap("\\href{https://}{", "}"), w, cx);
            }));
            add(IconName::Superscript, t("Nota al pie").into(), "footnote", group, None, wrap("\\footnote{", "}"));
            add(IconName::StickyNote, t("Nota para ti").into(), "comentario tarea pendiente todo comment task", group, Some(Box::new(AddNote)), Rc::new(|this, w, cx| this.add_note(w, cx)));
            add(IconName::Radical, t("Fórmula en la línea").into(), "matematicas math", group, Some(Box::new(InlineMath)), wrap("$", "$"));
            add(IconName::SquareSigma, t("Ecuación centrada").into(), "formula math", group, None, block("\\begin{equation}\n  |\n\\end{equation}"));
            add(IconName::Bold, t("Negrita").into(), "bold", group, Some(Box::new(Bold)), wrap("\\textbf{", "}"));
            add(IconName::Italic, t("Cursiva").into(), "italic", group, Some(Box::new(Italic)), wrap("\\textit{", "}"));
            add(IconName::TextQuote, t("Fragmentos propios…").into(), "atajo palabra texto guardar snippet shortcut", group, None, Rc::new(|this, w, cx| this.open_fragments(w, cx)));
            for fragment in self.fragments.borrow().iter() {
                let text = fragment.text.clone();
                let label = format!("{} — {}", fragment.word, fragment.summary());
                add(IconName::TextQuote, label.into(), "fragmento snippet", group, None, Rc::new(move |this, w, cx| this.insert(Snippet::Text(text.clone()), w, cx)));
            }
            add(IconName::Code, t("Código").into(), "monospace texttt", group, None, wrap("\\texttt{", "}"));
        }
        if let Some(project) = &self.project {
            let group = t("Documento");
            add(IconName::Play, t("Compilar").into(), "build pdf", group, Some(Box::new(Compile)), Rc::new(|this, w, cx| this.compile(w, cx)));
            add(IconName::Search, t("Buscar en todo el proyecto").into(), "reemplazar encontrar find replace texto", group, Some(Box::new(SearchProject)), Rc::new(|this, w, cx| this.open_search(w, cx)));
            add(IconName::PenLine, t("Cambiar nombre de etiqueta o cita").into(), "renombrar label ref cite clave rename", group, Some(Box::new(RenameName)), Rc::new(|this, w, cx| this.rename_name(w, cx)));
            add(IconName::ListChecks, t("Revisar antes de entregar").into(), "comprobar entrega fallos check review submit", group, None, Rc::new(|this, w, cx| this.start_review(w, cx)));
            add(IconName::Download, t("Exportar PDF…").into(), "guardar descargar save", group, Some(Box::new(ExportPdf)), Rc::new(|this, w, cx| this.export(w, cx)));
            add(IconName::LayoutTemplate, t("Guardar como plantilla…").into(), "modelo reutilizar template save", group, None, Rc::new(|this, w, cx| this.save_template(w, cx)));
            add(IconName::FileOutput, t("Exportar a Word…").into(), "docx guardar documento save export", group, None, Rc::new(|this, w, cx| this.export_word(w, cx)));
            add(IconName::Target, t("Objetivo de palabras…").into(), "meta contar limite word goal count limit", group, None, Rc::new(|this, w, cx| this.ask_goal(w, cx)));
            add(IconName::ScanSearch, t("Ver esta línea en el PDF").into(), "ir saltar jump", group, Some(Box::new(ShowInPdf)), Rc::new(|this, w, cx| this.show_in_pdf(w, cx)));
            add(IconName::RotateCcwClock, t("Versiones anteriores").into(), "historial recuperar deshacer cambios marcados tutor comparar history restore changes diff", group, None, Rc::new(|this, w, cx| this.show_past(w, cx)));
            let root = project.root.clone();
            add(IconName::FilePlus, t("Archivo nuevo").into(), "capitulo crear new", group, None, Rc::new(move |this, w, cx| this.new_file(root.clone(), w, cx)));
            add(IconName::House, t("Volver al inicio").into(), "menu principal pantalla cerrar salir home start", group, None, Rc::new(|this, w, cx| this.new_document(w, cx)));
            let group = t("Ver");
            let files = if self.settings.show_files { t("Ocultar los archivos") } else { t("Mostrar los archivos") };
            add(IconName::PanelLeft, files.into(), "panel lateral sidebar", group, Some(Box::new(ToggleFiles)), Rc::new(|this, _, cx| this.toggle_files(cx)));
            let pdf = if self.settings.show_pdf { t("Ocultar el PDF") } else { t("Mostrar el PDF") };
            add(IconName::PanelRight, pdf.into(), "panel concentrarse focus", group, Some(Box::new(TogglePdf)), Rc::new(|this, _, cx| this.toggle_pdf(cx)));
            let formulas = if self.settings.show_formulas { t("Ocultar la vista previa de fórmulas") } else { t("Mostrar la vista previa de fórmulas") };
            add(IconName::Sigma, formulas.into(), "ecuacion matematicas math equation", group, None, Rc::new(|this, _, cx| this.toggle_formulas(cx)));
            for entry in project.entries.iter().filter(|e| !e.is_dir && project::kind(&e.path) != FileKind::Other) {
                let path = entry.path.clone();
                let name = path.strip_prefix(&project.root).unwrap_or(&path).display().to_string();
                add(IconName::FileText, name.into(), "abrir open", t("Archivo"), None, Rc::new(move |this, w, cx| this.open_file(&path, w, cx)));
            }
            for (file, heading) in self.outline.iter().take(2000) {
                let (file, line) = (file.clone(), heading.line + 1);
                add(IconName::Hash, heading.title.clone().into(), "ir go", t("Esquema"), None, Rc::new(move |this, w, cx| this.go_to(&file, line, w, cx)));
            }
        }
        let group = "Proofmark";
        add(IconName::FilePlus, t("Documento nuevo").into(), "crear plantilla new", group, Some(Box::new(NewDocument)), Rc::new(|this, w, cx| this.new_document(w, cx)));
        add(IconName::FolderOpen, t("Abrir una carpeta…").into(), "proyecto open", group, Some(Box::new(OpenFolder)), Rc::new(|this, w, cx| this.open_folder(w, cx)));
        add(IconName::FileArchive, t("Importar ZIP o Word…").into(), "overleaf prism abrir import docx odt documento", group, None, Rc::new(|this, w, cx| this.pick_zip(w, cx)));
        let here = self.project.as_ref().map(|p| p.root.clone());
        for path in self.settings.recent.iter().filter(|p| Some(*p) != here.as_ref()) {
            let (path, name) = (path.clone(), path.file_name().unwrap_or_default().to_string_lossy().into_owned());
            add(IconName::Folder, name.into(), "abrir proyecto open", t("Recientes"), None, Rc::new(move |this, w, cx| this.open_project(&path, w, cx)));
        }
        let group = t("Tema");
        for (label, choice) in themes() {
            add(IconName::Palette, label.into(), "color aspecto theme", group, None, Rc::new(move |this, _, cx| this.set_theme(choice, cx)));
        }
        out
    }

    pub(super) fn render_palette(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let palette = self.palette.as_ref()?;
        let theme = cx.theme().clone();
        let solid = theme::look(cx).blocks;
        let rows = palette.found.iter().enumerate().map(|(row, ix)| {
            let entry = &palette.entries[*ix];
            let on = row == palette.selected;
            let quiet = if on && solid { theme.primary_foreground } else { theme.muted_foreground };
            h_flex()
                .id(("accion", row))
                .h(px(34.))
                .flex_none()
                .px_3()
                .gap_3()
                .rounded(theme.radius)
                .cursor_pointer()
                .text_sm()
                .when(on, |this| this.bg(theme.primary.opacity(0.20)))
                .when(on && solid, |this| this.bg(theme.primary).text_color(theme.primary_foreground))
                .when(!on, |this| this.hover(|s| s.bg(theme.accent.opacity(0.5))))
                .child(Icon::new(entry.icon.clone()).size_4().flex_none().text_color(quiet))
                .child(div().flex_1().min_w_0().truncate().child(entry.label.clone()))
                .child(div().flex_none().text_xs().text_color(quiet).child(entry.group))
                .children(entry.key.as_ref().and_then(|key| {
                    // Los de formato solo existen dentro del editor.
                    Kbd::binding_for_action(key.as_ref(), None, window)
                        .or_else(|| Kbd::binding_for_action(key.as_ref(), Some("Input"), window))
                }))
                .on_click(cx.listener(move |this, _, window, cx| this.run_palette(row, window, cx)))
        });
        let list = div()
            .id("acciones")
            .max_h(px(374.))
            .overflow_y_scroll()
            .track_scroll(&palette.scroll)
            .p(px(6.))
            .flex()
            .flex_col()
            .children(rows);
        let box_ = v_flex()
            .key_context("Buscador")
            .w(px(580.))
            .max_w(relative(0.9))
            .occlude()
            .bg(theme.popover)
            .border_1()
            .border_color(if theme::look(cx).tiles { theme.primary } else { theme.input })
            .rounded(theme.radius_lg)
            .overflow_hidden()
            .shadow_lg()
            .on_action(cx.listener(|this, _: &PaletteUp, _, cx| this.move_palette(false, cx)))
            .on_action(cx.listener(|this, _: &PaletteDown, _, cx| this.move_palette(true, cx)))
            .on_action(cx.listener(|this, _: &PaletteClose, window, cx| this.close_palette(window, cx)))
            .child(
                h_flex()
                    .h(px(48.))
                    .flex_none()
                    .px_3()
                    .gap_1()
                    .border_b_1()
                    .border_color(theme.sidebar_border)
                    .child(Icon::new(IconName::Search).size_4().text_color(theme.muted_foreground))
                    .child(div().flex_1().child(Input::new(&palette.input).appearance(false))),
            )
            .child(if palette.found.is_empty() {
                div().p_4().text_sm().text_color(theme.muted_foreground).child(t("No hay nada con ese nombre.")).into_any_element()
            } else {
                list.into_any_element()
            });
        let shade = div()
            .id("fondo-buscador")
            .absolute()
            .inset_0()
            .occlude()
            .bg(theme.overlay)
            .flex()
            .flex_col()
            .items_center()
            .pt(px(84.))
            .on_click(cx.listener(|this, _, window, cx| this.close_palette(window, cx)))
            // Pulsar dentro no es pulsar fuera.
            .child(box_.id("buscador").on_click(|_, _, cx| cx.stop_propagation()));
        Some(shade.into_any_element())
    }
}

pub(super) fn themes() -> [(&'static str, ThemeChoice); 4] {
    [
        (t("Oscuro"), ThemeChoice::Dark),
        (t("Claro"), ThemeChoice::Light),
        (t("Consola"), ThemeChoice::Console),
        (t("Neón"), ThemeChoice::Neon),
    ]
}

/// Los bloques van en el cuerpo del documento aunque el cursor esté en el preámbulo o tras el final.
pub(super) fn body_place(text: &str, snippet: &Snippet, selection: std::ops::Range<usize>) -> std::ops::Range<usize> {
    if matches!(snippet, Snippet::Wrap(..) | Snippet::Above(_)) { selection } else { insert::inside_body(text, selection) }
}
