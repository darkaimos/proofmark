//! Las notas del documento, y cambiar el nombre de etiquetas y citas en todos los archivos.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::*;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::notification::Notification;
use gpui_component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex};
use gpui_kit_assets::IconName;

use super::insert::Snippet;
use super::search::read;
use super::workspace::Workspace;
use crate::core::i18n::{t, tf};
use crate::core::names::{self, NameKind};
use crate::core::notes::{self, Note};
use crate::core::project::{self, FileKind};

/// Lo que se ve bajo los archivos.
#[derive(Default)]
pub(super) struct Notes {
    pub(super) found: Rc<Vec<(PathBuf, Note)>>,
    /// Se ven las notas en vez del esquema.
    pub(super) shown: bool,
    pub(super) scroll: UniformListScrollHandle,
    task: Option<Task<()>>,
}

impl Workspace {
    /// Busca las notas de todo el proyecto en otro hilo.
    pub(super) fn refresh_notes(&mut self, cx: &mut Context<Self>) {
        let files = self.searchable(cx);
        let root = self.project.as_ref().map(|p| p.root.clone());
        self.notes.task = Some(cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move {
                    let mut found = Vec::new();
                    for (path, open) in files.into_iter().filter(|(path, _)| project::kind(path) == FileKind::Tex) {
                        let Some(text) = open.map(|o| o.to_string()).or_else(|| read(&path)) else { continue };
                        found.extend(notes::find(&text).into_iter().map(|note| (path.clone(), note)));
                    }
                    found
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.project.as_ref().map(|p| &p.root) == root.as_ref() && *this.notes.found != found {
                    this.notes.found = Rc::new(found);
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn add_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_kind() != Some(FileKind::Tex) {
            return;
        }
        self.insert(Snippet::Above("% TODO: "), window, cx);
        self.notes.shown = true;
        cx.notify();
    }

    fn finish_note(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, note)) = self.notes.found.get(ix).cloned() else { return };
        self.open_file(&path, window, cx);
        let Some(doc) = self.docs.iter().find(|d| d.path == path) else { return };
        doc.state.update(cx, |state, cx| {
            if let Some(range) = notes::removal(&state.value(), &note) {
                state.set_selected_range(range, cx);
                state.replace("", window, cx);
            }
        });
        self.refresh_notes(cx);
    }

    pub(super) fn note_row(&self, ix: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let (file, note) = self.notes.found.get(ix)?.clone();
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let text = if note.text.is_empty() { t("(sin texto)").to_string() } else { note.text.clone() };
        let whole = text.clone();
        let line = note.line;
        div()
            .id(("nota", ix))
            .group("nota")
            .w_full()
            .h(px(44.))
            .px(px(6.))
            .child(
                h_flex()
                    .size_full()
                    .rounded(theme.radius)
                    .pl(px(8.))
                    .pr_1()
                    .gap_1()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.accent.opacity(0.5)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_sm().child(text))
                            .child(div().truncate().text_xs().text_color(theme.muted_foreground).child(format!("{name}:{line}"))),
                    )
                    .child(
                        Button::new(("hecha", ix)).ghost().xsmall().icon(IconName::Check).tooltip(t("Hecho: quitar la nota")).on_click(
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.finish_note(ix, window, cx);
                            }),
                        ),
                    ),
            )
            .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(whole.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| this.go_to(&file, line, window, cx)))
            .into_any_element()
            .into()
    }

    pub(super) fn active_kind(&self) -> Option<FileKind> {
        self.docs.get(self.active).map(|d| project::kind(&d.path))
    }

    /// La etiqueta o la cita en la que está el cursor.
    pub(super) fn name_here(&self, cx: &App) -> Option<(NameKind, String)> {
        let doc = self.docs.get(self.active)?;
        let state = doc.state.read(cx);
        let text = state.value();
        let name = names::at(&text, state.cursor(), project::kind(&doc.path) == FileKind::Bib)?;
        Some((name.kind, text[name.range].to_string()))
    }

    pub(super) fn rename_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((kind, old)) = self.name_here(cx) else {
            self.error(t("Pon el cursor en una etiqueta o en una cita para cambiarle el nombre."), window, cx);
            return;
        };
        let title = match kind {
            NameKind::Label => t("Cambiar el nombre de la etiqueta"),
            NameKind::Citation => t("Cambiar la clave de la cita"),
        };
        let initial = old.clone();
        self.ask_name(
            title,
            &initial,
            names::valid,
            move |this, new, window, cx| if new == old { Ok(()) } else { this.rename_everywhere(kind, &old, new, window, cx) },
            window,
            cx,
        );
    }

    fn rename_everywhere(&mut self, kind: NameKind, old: &str, new: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let bib = |path: &Path| project::kind(path) == FileKind::Bib;
        let (mut paths, mut count) = (Vec::new(), 0);
        for (path, open) in self.searchable(cx) {
            if !matches!(project::kind(&path), FileKind::Tex | FileKind::Bib) {
                continue;
            }
            let Some(text) = open.map(|o| o.to_string()).or_else(|| read(&path)) else { continue };
            // Dos con el mismo nombre no se podrían volver a separar.
            if names::all(&text, bib(&path)).iter().any(|n| n.kind == kind && n.definition && &text[n.range.clone()] == new) {
                return Err(tf("Ya existe «{}».", &[&new]));
            }
            if let Some((_, found)) = names::rename(&text, bib(&path), kind, old, new) {
                count += found;
                paths.push(path);
            }
        }
        let change = |path: &Path, text: &str| names::rename(text, bib(path), kind, old, new).map(|(text, _)| text);
        let Some(failed) = self.change_files(&paths, change, window, cx) else { return Ok(()) };
        if failed.is_empty() {
            window.push_notification(Notification::success(tf("Cambiado en {} sitios.", &[&count])), cx);
        } else {
            self.error(tf("No se pudo cambiar: {}", &[&failed.join(", ")]), window, cx);
        }
        self.compile_after_editing(window, cx);
        Ok(())
    }
}
