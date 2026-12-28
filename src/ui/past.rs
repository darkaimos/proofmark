//! Versiones anteriores: qué ha cambiado desde cada una y cómo recuperarla.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::notification::Notification;
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit_assets::IconName;

use super::word::Working;
use super::workspace::Workspace;
use crate::core::history::{self, History, Mark, Version};
use crate::core::i18n::{t, tf};
use crate::core::{marked, project};

/// Entre dos versiones guardadas mientras se escribe.
pub(super) const EVERY: u64 = 5 * 60;
/// Líneas de diferencias que se dibujan.
const MAX_LINES: usize = 1500;

pub(super) struct Past {
    history: History,
    /// De la más reciente a la más antigua, con lo que cambió en cada una.
    versions: Vec<(Version, String)>,
    selected: usize,
    /// Archivos que ahora son distintos.
    changed: Vec<String>,
    file: usize,
    lines: Vec<(Mark, String)>,
}

fn label(time: u64) -> String {
    let months = [
        t("ene"), t("feb"), t("mar"), t("abr"), t("may"), t("jun"), t("jul"), t("ago"), t("sep"), t("oct"), t("nov"), t("dic"),
    ];
    let (date, hour) = history::when(time);
    let today = history::today();
    if date == today {
        tf("Hoy, {}", &[&hour])
    } else if Some(date) == today.yesterday().ok() {
        tf("Ayer, {}", &[&hour])
    } else {
        format!("{} {}, {hour}", date.day(), months[(date.month() - 1) as usize])
    }
}

/// Los archivos que cambiaron respecto a la versión anterior.
fn summary(version: &Version, before: Option<&Version>) -> String {
    let Some(before) = before else { return t("La primera que se guardó").into() };
    let names = version.files.keys().chain(before.files.keys());
    let mut names: Vec<&str> =
        names.filter(|n| version.files.get(*n) != before.files.get(*n)).map(|n| n.rsplit('/').next().unwrap_or(n)).collect();
    names.sort();
    names.dedup();
    match names.len() {
        0..=3 => names.join(", "),
        n => tf("{} y {} más", &[&names[..2].join(", "), &(n - 2)]),
    }
}

impl Workspace {
    /// En otro hilo, porque lee todos los textos del proyecto.
    pub(super) fn remember_version(&self, every: u64, cx: &Context<Self>) {
        let Some(history) = self.project.as_ref().and_then(|p| History::of(&p.root)) else { return };
        cx.background_executor()
            .spawn(async move {
                let _ = history.save(history::now(), every);
            })
            .detach();
    }

    pub(super) fn show_past(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_all(cx);
        let Some(history) = self.project.as_ref().and_then(|p| History::of(&p.root)) else { return };
        if let Err(error) = history.save(history::now(), 0) {
            self.error(tf("No se pudo guardar: {}", &[&error]), window, cx);
        }
        let all = history.versions();
        let mut versions: Vec<(Version, String)> =
            all.iter().enumerate().map(|(i, v)| (v.clone(), summary(v, i.checked_sub(1).map(|p| &all[p])))).collect();
        versions.reverse();
        // La primera de la lista es el estado actual, así que interesa la siguiente.
        let selected = 1.min(versions.len().saturating_sub(1));
        self.past = Some(Past { history, versions, selected, changed: Vec::new(), file: 0, lines: Vec::new() });
        self.look_at_version(selected, cx);
    }

    /// Lo escrito mientras se mira no está en la lista: se compara con lo que hay ahora.
    fn look_at_version(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.save_all(cx);
        if let Some(past) = &mut self.past {
            past.selected = ix;
            past.changed = past.versions.get(ix).map(|(v, _)| past.history.changed(v)).unwrap_or_default();
        }
        self.look_at_file(0, cx);
    }

    fn look_at_file(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(past) = &mut self.past {
            past.file = ix;
            past.lines.clear();
            if let (Some(name), Some((version, _))) = (past.changed.get(ix), past.versions.get(past.selected)) {
                let old = past.history.text(version, name).unwrap_or_default();
                let now = std::fs::read(past.history.path(name)).unwrap_or_default();
                past.lines = history::differences(&old, &String::from_utf8_lossy(&now).replace("\r\n", "\n"));
            }
        }
        cx.notify();
    }

    /// Un PDF con lo que ha cambiado desde la versión elegida.
    fn mark_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_all(cx);
        let (Some(main), Some(past), Some(project)) = (self.main_file(), &self.past, &self.project) else {
            self.error(t("Ningún archivo .tex del proyecto tiene \\documentclass."), window, cx);
            return;
        };
        let Some(engine) = self.engine.clone() else {
            self.error(t("Para esto hace falta el motor de LaTeX. Pulsa «Compilar» y te ayudará a instalarlo."), window, cx);
            return;
        };
        let (Some((version, _)), Some(history)) = (past.versions.get(past.selected).cloned(), History::of(&project.root)) else { return };
        let name = project.root.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let folder = dirs::document_dir().unwrap_or_else(|| project.root.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        self.working = Some(Working::cancellable(t("Marcando los cambios…"), &cancel));
        let work = cx.background_executor().spawn(async move { marked::marked(&engine, &history, &version, &main, &cancel) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let asked = this.update_in(cx, |this, window, cx| {
                this.working = None;
                cx.notify();
                match result {
                    Ok(None) => None,
                    Ok(Some(done)) => Some((cx.prompt_for_new_path(&folder, Some(&format!("{name} - {}.pdf", t("cambios")))), done)),
                    Err(error) => {
                        this.error(format!("{error:#}"), window, cx);
                        None
                    }
                }
            });
            let Ok(Some((answer, done))) = asked else { return };
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(mut target))) => {
                    if target.extension().is_none() {
                        target.set_extension("pdf");
                    }
                    match project::write_atomic(&target, &done.pdf) {
                        Ok(()) => {
                            let text = tf("Guardado. Palabras añadidas: {}. Quitadas: {}. Pulsa aquí para abrirlo.", &[&done.added, &done.removed]);
                            window.push_notification(Notification::success(text).on_click(move |_, _, cx| cx.open_with_system(&target)), cx);
                        }
                        Err(error) => this.error(tf("No se pudo guardar: {}", &[&error]), window, cx),
                    }
                }
                Ok(Err(error)) => this.error(tf("No se pudo abrir el selector: {}", &[&error]), window, cx),
                _ => {}
            });
        })
        .detach();
        cx.notify();
    }

    fn recover(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.save_all(cx);
        let Some(past) = &self.past else { return };
        // Lo de ahora también queda guardado: recuperar nunca pierde nada.
        if let Err(error) = past.history.save(history::now(), 0) {
            self.error(tf("No se pudo guardar: {}", &[&error]), window, cx);
            return;
        }
        let Some((version, _)) = past.versions.get(past.selected) else { return };
        let names: Vec<&String> = if all { past.changed.iter().collect() } else { past.changed.get(past.file).into_iter().collect() };
        let files: Vec<_> =
            names.into_iter().filter_map(|n| Some((past.history.path(n), past.history.bytes(version, n)?))).collect();
        for (path, bytes) in files {
            if let Some(doc) = self.docs.iter().find(|d| d.path == path && path.exists()) {
                let new = String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').replace("\r\n", "\n");
                doc.state.update(cx, |state, cx| {
                    let caret = state.cursor_position();
                    state.set_selected_range(0..state.text().len(), cx);
                    state.replace(new, window, cx);
                    state.set_cursor_position(caret, window, cx);
                });
                continue;
            }
            let result = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| project::write_atomic(&path, &bytes));
            if let Err(error) = result {
                self.error(tf("No se pudo guardar: {}", &[&error]), window, cx);
                return;
            }
        }
        self.underline_all(cx);
        self.check_disk(window, cx);
        self.past = None;
        self.compile(window, cx);
        self.refresh_outline(cx);
        let text = t("Recuperado. Lo que había antes sigue en la lista de versiones.");
        window.push_notification(Notification::success(text), cx);
    }

    pub(super) fn render_past(&self, past: &Past, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let muted = |text: SharedString| div().px_3().py_2().text_sm().text_color(theme.muted_foreground).child(text);
        let rows = past.versions.iter().enumerate().map(|(ix, (version, summary))| {
            h_flex()
                .id(("version", ix))
                .px_3()
                .py(px(6.))
                .gap_3()
                .cursor_pointer()
                .text_sm()
                .when(ix == past.selected, |this| this.bg(theme.accent).font_medium())
                .hover(|s| s.bg(theme.accent))
                .child(div().w(px(120.)).flex_none().child(label(version.time)))
                .child(div().flex_1().min_w_0().truncate().text_color(theme.muted_foreground).child(summary.clone()))
                .on_click(cx.listener(move |this, _, _, cx| this.look_at_version(ix, cx)))
        });
        let files = past.changed.iter().enumerate().map(|(ix, name)| {
            Button::new(("cambiado", ix))
                .ghost()
                .small()
                .label(name.clone())
                .selected(ix == past.file)
                .on_click(cx.listener(move |this, _, _, cx| this.look_at_file(ix, cx)))
        });
        let lines = past.lines.iter().take(MAX_LINES).map(|(mark, text)| {
            let (sign, color) = match mark {
                Mark::Added => ("+", Some(theme.success)),
                Mark::Removed => ("−", Some(theme.danger)),
                Mark::Gap => ("⋯", None),
                Mark::Same => ("", None),
            };
            h_flex()
                .items_start()
                .px_3()
                .gap_2()
                .when_some(color, |this, color| this.bg(color.opacity(0.13)))
                .child(div().w(px(12.)).flex_none().text_color(color.unwrap_or(theme.muted_foreground)).child(sign))
                .child(div().flex_1().min_w_0().child(text.clone()))
        });
        let several = past.changed.len() > 1;
        v_flex()
            .size_full()
            .bg(theme.background)
            .child(
                h_flex()
                    .h(px(38.))
                    .flex_none()
                    .pl_3()
                    .pr_2()
                    .border_b_1()
                    .border_color(theme.sidebar_border)
                    .bg(theme.sidebar)
                    .child(super::theme::heading(t("Versiones anteriores"), cx).flex_1())
                    .child(Button::new("cerrar-versiones").ghost().small().icon(IconName::X).tooltip(t("Volver al PDF")).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.past = None;
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div().id("versiones").h(relative(0.35)).flex_none().overflow_y_scrollbar().child(v_flex().children(rows)),
            )
            .child(
                h_flex()
                    .flex_none()
                    .flex_wrap()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_b_1()
                    .border_color(theme.sidebar_border)
                    .bg(theme.sidebar)
                    .child(div().flex_1().text_sm().child(t("Cambios desde entonces")))
                    .child(
                        Button::new("marcar")
                            .small()
                            .outline()
                            .label(t("PDF con los cambios"))
                            .tooltip(t("Lo añadido en azul y lo quitado tachado en rojo, para enseñárselo a quien te revisa"))
                            .disabled(past.changed.is_empty() || self.working.is_some())
                            .on_click(cx.listener(|this, _, window, cx| this.mark_changes(window, cx))),
                    )
                    .when(several, |this| {
                        this.child(Button::new("recuperar-uno").small().outline().label(t("Recuperar este archivo")).on_click(
                            cx.listener(|this, _, window, cx| this.recover(false, window, cx)),
                        ))
                    })
                    .child(
                        Button::new("recuperar")
                            .small()
                            .primary()
                            .label(if several { t("Recuperar todo") } else { t("Recuperar esta versión") })
                            .disabled(past.changed.is_empty())
                            .on_click(cx.listener(|this, _, window, cx| this.recover(true, window, cx))),
                    ),
            )
            .when(several, |this| this.child(h_flex().flex_none().flex_wrap().gap_1().px_2().py_1().children(files)))
            .child(if past.changed.is_empty() {
                let text = if past.versions.len() < 2 {
                    t("Proofmark guarda una versión cada pocos minutos mientras trabajas. Irán apareciendo aquí.")
                } else {
                    t("Es igual que lo que tienes ahora.")
                };
                muted(text.into()).flex_1().into_any_element()
            } else {
                div()
                    .id("diferencias")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(
                        v_flex()
                            .py_2()
                            .text_xs()
                            .font_family(theme.mono_font_family.clone())
                            .children(lines)
                            .when(past.lines.len() > MAX_LINES, |this| {
                                this.child(muted(tf("Y {} líneas más.", &[&(past.lines.len() - MAX_LINES)]).into()))
                            }),
                    )
                    .into_any_element()
            })
            .into_any_element()
    }
}
