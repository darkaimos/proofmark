//! El panel para buscar y reemplazar en todo el proyecto.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState, Rope};
use gpui_component::notification::Notification;
use gpui_component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit_assets::IconName;

use super::workspace::{Panel, Workspace};
use crate::core::history::{self, History};
use crate::core::i18n::{t, tf};
use crate::core::project::{self, FileKind};
use crate::core::search::{Finder, Hit, Query, changed_part};

const ROW: Pixels = px(28.);
/// Al escribir seguido solo se busca lo último.
const PAUSE: Duration = Duration::from_millis(120);
/// Más grandes no son texto que alguien escriba.
const LARGEST: u64 = 5_000_000;

pub(super) struct Search {
    find: Entity<InputState>,
    with: Entity<InputState>,
    case: bool,
    word: bool,
    /// Lo que se buscó para dar con `hits`.
    query: Query,
    hits: Rc<Vec<Hit>>,
    selected: Option<usize>,
    scroll: UniformListScrollHandle,
    task: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl Workspace {
    pub(super) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.is_none() {
            return;
        }
        if self.search.is_none() {
            let find = cx.new(|cx| InputState::new(window, cx).placeholder(t("Buscar en todo el proyecto")));
            let with = cx.new(|cx| InputState::new(window, cx).placeholder(t("Reemplazar por")));
            let on_find = cx.subscribe_in(&find, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.look(PAUSE, cx),
                InputEvent::PressEnter { shift, .. } => this.next_hit(!shift, window, cx),
                _ => {}
            });
            let on_with = cx.subscribe_in(&with, window, |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            self.search = Some(Search {
                find,
                with,
                case: false,
                word: false,
                query: Query::default(),
                hits: Rc::default(),
                selected: None,
                scroll: UniformListScrollHandle::new(),
                task: None,
                _subscriptions: [on_find, on_with],
            });
        }
        // Lo que está seleccionado suele ser lo que se busca.
        let chosen = self.docs.get(self.active).map(|d| {
            let state = d.state.read(cx);
            state.text().slice(state.selected_range()).to_string()
        });
        self.panel = Panel::Search;
        if let Some(search) = &self.search {
            search.find.update(cx, |input, cx| {
                if let Some(text) = chosen.filter(|t| !t.trim().is_empty() && !t.contains('\n') && t.len() < 200) {
                    input.set_value(text, window, cx);
                }
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        }
        self.look(Duration::ZERO, cx);
        cx.notify();
    }

    pub(super) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = Panel::Closed;
        self.back_to_editor(window, cx);
        cx.notify();
    }

    /// El texto ha cambiado: lo encontrado puede estar en otro sitio.
    pub(super) fn search_again(&mut self, cx: &mut Context<Self>) {
        if self.panel == Panel::Search {
            self.look(Duration::from_millis(300), cx);
        }
    }

    fn look(&mut self, pause: Duration, cx: &mut Context<Self>) {
        let (Some(search), Some(project)) = (&self.search, &self.project) else { return };
        let query = Query { text: search.find.read(cx).value().to_string(), case: search.case, word: search.word };
        let root = project.root.clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause).await;
            let Ok(files) = this.update(cx, |this, cx| this.searchable(cx)) else { return };
            let wanted = query.clone();
            let hits = cx
                .background_spawn(async move {
                    let mut hits = Vec::new();
                    let Some(finder) = Finder::new(&wanted) else { return hits };
                    for (path, open) in files {
                        let text = match open {
                            Some(open) => Some(open.to_string()),
                            None => read(&path),
                        };
                        if text.is_some_and(|text| !finder.collect(&path, &text, &mut hits)) {
                            break;
                        }
                    }
                    hits
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.project.as_ref().is_none_or(|p| p.root != root) {
                    return;
                }
                if let Some(search) = &mut this.search {
                    if search.query != query {
                        search.selected = None;
                        search.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    }
                    search.selected = search.selected.filter(|ix| *ix < hits.len());
                    search.query = query;
                    search.hits = Rc::new(hits);
                    cx.notify();
                }
            });
        });
        if let Some(search) = &mut self.search {
            search.task = Some(task);
        }
    }

    /// Los archivos de texto del proyecto; los abiertos, con lo que se ve en el editor.
    pub(super) fn searchable(&self, cx: &App) -> Vec<(PathBuf, Option<Rope>)> {
        let Some(project) = &self.project else { return Vec::new() };
        let text = |path: &Path| matches!(project::kind(path), FileKind::Tex | FileKind::Bib | FileKind::Text);
        project
            .entries
            .iter()
            .filter(|e| !e.is_dir && text(&e.path))
            .map(|e| {
                let open = self.docs.iter().find(|d| d.path == e.path);
                (e.path.clone(), open.map(|d| d.state.read(cx).text().clone()))
            })
            .collect()
    }

    fn next_hit(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = &self.search else { return };
        let count = search.hits.len();
        if count == 0 {
            return;
        }
        let next = match search.selected {
            None => 0,
            Some(ix) => (ix + if forward { 1 } else { count - 1 }) % count,
        };
        search.scroll.scroll_to_item(next, ScrollStrategy::Center);
        let input = search.find.clone();
        self.show_hit(next, window, cx);
        // Pulsando Intro se recorren todos sin salir de la búsqueda.
        input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn show_hit(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else { return };
        let Some(hit) = search.hits.get(ix).cloned() else { return };
        search.selected = Some(ix);
        let finder = Finder::new(&search.query);
        self.go_to(&hit.file, hit.line, window, cx);
        if let Some(doc) = self.docs.iter().find(|d| d.path == hit.file) {
            doc.state.update(cx, |state, cx| {
                let text = state.value();
                if let Some(range) = finder.and_then(|f| f.find(&text).nth(hit.order)) {
                    state.set_selected_range(range, cx);
                }
            });
        }
        cx.notify();
    }

    /// `only`: uno de los encontrados. Si no, todos.
    fn replace_hits(&mut self, only: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = &self.search else { return };
        let Some(finder) = Finder::new(&search.query) else { return };
        let new = search.with.read(cx).value().to_string();
        let hits = search.hits.clone();
        let mut files: BTreeMap<PathBuf, (usize, Vec<usize>)> = BTreeMap::new();
        for (ix, hit) in hits.iter().enumerate() {
            let (total, orders) = files.entry(hit.file.clone()).or_default();
            *total += 1;
            if only.is_none_or(|only| only == ix) {
                orders.push(hit.order);
            }
        }
        files.retain(|_, (_, orders)| !orders.is_empty());
        let total: usize = files.values().map(|(_, orders)| orders.len()).sum();
        let paths: Vec<PathBuf> = files.keys().cloned().collect();
        let change = |path: &Path, text: &str| {
            let (total, orders) = files.get(path)?;
            finder.replace(text, orders, *total, &new)
        };
        let Some(failed) = self.change_files(&paths, change, window, cx) else { return };
        if !failed.is_empty() {
            self.error(tf("No se ha podido cambiar: {}. Busca otra vez y prueba de nuevo.", &[&failed.join(", ")]), window, cx);
        } else if only.is_none() {
            let text = tf("Cambiado en {} sitios. Si no era lo que querías, está en Versiones.", &[&total]);
            window.push_notification(Notification::success(text), cx);
        }
        self.look(Duration::ZERO, cx);
        self.compile_after_editing(window, cx);
    }

    /// Cambia varios archivos, abiertos o no, y devuelve los que no se han podido. `None`: no se ha tocado nada.
    pub(super) fn change_files(
        &mut self,
        paths: &[PathBuf],
        change: impl Fn(&Path, &str) -> Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Vec<String>> {
        // Los archivos que no están abiertos no se pueden deshacer: antes se guarda una versión de todo.
        self.save_all(cx);
        let saved = self.project.as_ref().and_then(|p| History::of(&p.root)).map(|h| h.save(history::now(), 0));
        if let Some(Err(error)) = saved {
            self.error(tf("No se pudo guardar: {}", &[&error]), window, cx);
            return None;
        }
        let mut failed = Vec::new();
        for path in paths {
            let done = match self.docs.iter().find(|d| d.path == *path) {
                Some(doc) => doc.state.update(cx, |state, cx| {
                    let text = state.value();
                    let Some(changed) = change(path, &text) else { return false };
                    let caret = state.cursor_position();
                    // Solo el trozo que cambia: al deshacer se selecciona lo que se tocó.
                    let (range, new) = changed_part(&text, &changed);
                    state.set_selected_range(range, cx);
                    state.replace(new.to_string(), window, cx);
                    state.set_cursor_position(caret, window, cx);
                    true
                }),
                None => std::fs::read_to_string(path)
                    .ok()
                    .and_then(|text| change(path, &text))
                    .is_some_and(|text| project::write_atomic(path, text.as_bytes()).is_ok()),
            };
            if !done {
                failed.push(path.file_name().unwrap_or_default().to_string_lossy().into_owned());
            }
        }
        Some(failed)
    }

    pub(super) fn found_count(&self) -> usize {
        self.search.as_ref().map_or(0, |s| s.hits.len())
    }

    pub(super) fn render_search(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(search) = &self.search else { return div().into_any_element() };
        let theme = cx.theme().clone();
        let count = search.hits.len();
        let toggle = |id: &'static str, icon: IconName, tip: &'static str, on: bool| {
            Button::new(id).ghost().xsmall().icon(icon).tooltip(tip).selected(on)
        };
        let fields = h_flex()
            .flex_none()
            .px_2()
            .pb_2()
            .gap_2()
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&search.find).small().suffix(
                        h_flex()
                            .gap_1()
                            .child(toggle("mayusculas", IconName::CaseSensitive, t("Distinguir mayúsculas"), search.case).on_click(
                                cx.listener(|this, _, _, cx| {
                                    if let Some(search) = &mut this.search {
                                        search.case = !search.case;
                                    }
                                    this.look(Duration::ZERO, cx);
                                }),
                            ))
                            .child(toggle("palabra", IconName::WholeWord, t("Solo palabras enteras"), search.word).on_click(
                                cx.listener(|this, _, _, cx| {
                                    if let Some(search) = &mut this.search {
                                        search.word = !search.word;
                                    }
                                    this.look(Duration::ZERO, cx);
                                }),
                            )),
                    ),
                ),
            )
            .child(div().flex_1().min_w_0().child(Input::new(&search.with).small()))
            .child(
                Button::new("reemplazar-todo")
                    .small()
                    .outline()
                    .label(t("Reemplazar todo"))
                    .disabled(count == 0)
                    .on_click(cx.listener(|this, _, window, cx| this.replace_hits(None, window, cx))),
            );
        let empty = search.query.text.is_empty();
        let list = if count == 0 {
            let text = if empty { t("Escribe lo que buscas. Se mira en todos los archivos de texto del proyecto.") } else { t("No aparece en ningún archivo.") };
            div().px_3().text_sm().text_color(theme.muted_foreground).child(text).into_any_element()
        } else {
            uniform_list("encontrados", count, cx.processor(|this, range: std::ops::Range<usize>, _, cx| this.render_hits(range, cx)))
                .track_scroll(&search.scroll)
                .flex_1()
                .min_h_0()
                .into_any_element()
        };
        v_flex().key_context("Busqueda").flex_1().min_h_0().child(fields).child(list).into_any_element()
    }

    fn render_hits(&mut self, range: std::ops::Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(search) = &self.search else { return Vec::new() };
        let theme = cx.theme().clone();
        let root = self.project.as_ref().map(|p| p.root.clone()).unwrap_or_default();
        let mark = HighlightStyle {
            background_color: Some(theme.primary.opacity(0.35)),
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        };
        let hits = search.hits.clone();
        let selected = search.selected;
        range
            .filter_map(|ix| Some((ix, hits.get(ix)?)))
            .map(|(ix, hit)| {
                let name = hit.file.strip_prefix(&root).unwrap_or(&hit.file).display().to_string();
                h_flex()
                    .id(("encontrado", ix))
                    .group("encontrado")
                    .w_full()
                    .h(ROW)
                    .px_3()
                    .gap_3()
                    .text_sm()
                    .cursor_pointer()
                    .when(selected == Some(ix), |this| this.bg(theme.accent))
                    .hover(|s| s.bg(theme.accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(theme.mono_font_family.clone())
                            .text_xs()
                            .child(StyledText::new(hit.shown.clone()).with_highlights([(hit.range.clone(), mark)])),
                    )
                    .child(
                        div().invisible().group_hover("encontrado", |s| s.visible()).child(
                            Button::new(("reemplazar", ix)).ghost().xsmall().icon(IconName::Replace).tooltip(t("Reemplazar solo este")).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.replace_hits(Some(ix), window, cx);
                                }),
                            ),
                        ),
                    )
                    .child(div().flex_none().text_xs().text_color(theme.muted_foreground).child(format!("{name}:{}", hit.line)))
                    .on_click(cx.listener(move |this, _, window, cx| this.show_hit(ix, window, cx)))
                    .into_any_element()
            })
            .collect()
    }
}

pub(super) fn read(path: &Path) -> Option<String> {
    std::fs::metadata(path).ok().filter(|m| m.len() <= LARGEST)?;
    std::fs::read_to_string(path).ok()
}
