//! Abrir y guardar documentos de Word.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::notification::Notification;
use gpui_component::spinner::Spinner;
use gpui_component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};

use super::workspace::Workspace;
use crate::core::i18n::{t, tf};
use crate::core::settings::documents_dir;
use crate::core::{install, word};

/// Lo que se está haciendo, para enseñarlo mientras tanto.
pub(super) struct Working {
    text: &'static str,
    /// De 0 a 1, si se sabe.
    progress: Option<f32>,
    /// Para dejarlo a medias.
    cancel: Option<Arc<AtomicBool>>,
}

impl Working {
    pub(super) fn cancellable(text: &'static str, cancel: &Arc<AtomicBool>) -> Self {
        Self { text, progress: None, cancel: Some(cancel.clone()) }
    }

    pub(super) fn cancel(&self) {
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn on(text: &'static str) -> Self {
        Self { text, progress: None, cancel: None }
    }
}

#[derive(Clone)]
enum Job {
    Import(PathBuf),
    Export(PathBuf),
}

impl Workspace {
    /// Un ZIP de otro editor o un documento de Word. Devuelve `false` si no es ninguno.
    pub(super) fn import_file(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            self.import_zip(path, window, cx);
        } else if word::readable(path) {
            self.word_job(Job::Import(path.to_path_buf()), window, cx);
        } else {
            return false;
        }
        true
    }

    pub(super) fn export_word(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(main) = self.main_file() else {
            self.error(t("Ningún archivo .tex del proyecto tiene \\documentclass."), window, cx);
            return;
        };
        self.word_job(Job::Export(main), window, cx);
    }

    /// Hace el trabajo; antes, si falta Pandoc, propone descargarlo.
    fn word_job(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        if self.working.is_some() {
            return;
        }
        if let Some(pandoc) = word::pandoc() {
            match job {
                Job::Import(file) => self.import_word(pandoc, file, window, cx),
                Job::Export(main) => self.ask_target(pandoc, main, window, cx),
            }
            return;
        }
        let Some(size) = install::PANDOC.download_size_mb() else {
            self.error(t("no hay versión para este sistema"), window, cx);
            return;
        };
        let weak = cx.entity().downgrade();
        // Al abrir la app con un documento, la ventana todavía se está creando.
        window.defer(cx, move |window, cx| {
            window.open_alert_dialog(cx, move |alert, _, _| {
                let (weak, job) = (weak.clone(), job.clone());
                alert
                    .title(t("Falta una pieza para trabajar con Word"))
                    .description(tf("Proofmark usa Pandoc, que es libre y gratuito, para leer y escribir documentos de Word. Son {} MB y solo se descarga una vez.", &[&size]))
                    .confirm()
                    .ok_text(t("Descargar"))
                    .cancel_text(t("Cancelar"))
                    .on_ok(move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| this.install_pandoc(job.clone(), window, cx));
                        true
                    })
            });
        });
    }

    fn install_pandoc(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        if self.working.is_some() {
            return;
        }
        self.working = Some(Working { text: t("Descargando Pandoc…"), progress: Some(0.0), cancel: None });
        let shared = Arc::new(AtomicU32::new(0));
        let progress = shared.clone();
        let work = cx.background_executor().spawn(async move {
            install::PANDOC.install(|value| progress.store((value * 1000.0) as u32, Ordering::Relaxed))
        });
        let watch = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                let value = shared.load(Ordering::Relaxed) as f32 / 1000.0;
                let alive = this.update(cx, |this, cx| {
                    if let Some(working) = &mut this.working {
                        working.progress = Some(value);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            drop(watch);
            let _ = this.update_in(cx, |this, window, cx| {
                this.working = None;
                match result {
                    Ok(_) => this.word_job(job, window, cx),
                    Err(error) => this.error(tf("No se pudo instalar Pandoc: {}", &[&format!("{error:#}")]), window, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn import_word(&mut self, pandoc: PathBuf, file: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.working = Some(Working::on(t("Pasando el documento a LaTeX…")));
        let work = cx.background_executor().spawn(async move { word::import(&pandoc, &file, &documents_dir()) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.working = None;
                match result {
                    Ok(done) => {
                        this.open_project(&done.folder, window, cx);
                        let note = match done.missing {
                            0 => Notification::success(t("Importado. Está en tu carpeta de Proofmark; el documento de Word sigue como estaba.")),
                            n => Notification::warning(tf("Importado, pero faltan {} imágenes: están en un formato que LaTeX no admite. Verás un recuadro en su sitio.", &[&n])),
                        };
                        window.push_notification(note, cx);
                    }
                    Err(error) => this.error(error.to_string(), window, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn ask_target(&mut self, pandoc: PathBuf, main: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = &self.project else { return };
        let name = project.root.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let folder = dirs::document_dir().unwrap_or_else(|| project.root.clone());
        let answer = cx.prompt_for_new_path(&folder, Some(&format!("{name}.docx")));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(mut target))) => {
                    if target.extension().is_none() {
                        target.set_extension("docx");
                    }
                    this.write_word(pandoc, main, target, window, cx);
                }
                Ok(Err(error)) => this.error(tf("No se pudo abrir el selector: {}", &[&error]), window, cx),
                _ => {}
            });
        })
        .detach();
    }

    fn write_word(&mut self, pandoc: PathBuf, main: PathBuf, target: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.save_all(cx);
        let cancel = Arc::new(AtomicBool::new(false));
        // Al cerrar la app: los dibujos se compilan aparte.
        self.working = Some(Working::cancellable(t("Pasando el documento a Word…"), &cancel));
        let (engine, to) = (self.engine.clone(), target.clone());
        let work = cx.background_executor().spawn(async move { word::export(&pandoc, engine.as_ref(), &main, &to, &cancel) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.working = None;
                match result {
                    Ok(done) => {
                        let note = match done.missing {
                            0 if !done.unknown.is_empty() => Notification::warning(tf(
                                "Documento de Word guardado, pero falta el texto de estas órdenes: {}. Pulsa aquí para abrirlo.",
                                &[&done.unknown.join(", ")],
                            )),
                            0 => Notification::success(t("Documento de Word guardado. Pulsa aquí para abrirlo.")),
                            n => Notification::warning(tf("Documento de Word guardado, pero {} imágenes no han pasado. Está marcado dónde van. Pulsa aquí para abrirlo.", &[&n])),
                        };
                        window.push_notification(note.on_click(move |_, _, cx| cx.open_with_system(&target)), cx);
                    }
                    Err(error) => {
                        // Word bloquea el documento que tiene abierto.
                        let busy = error.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(32));
                        let text = if busy {
                            t("No se pudo guardar. Si tienes ese documento abierto en Word, ciérralo y prueba otra vez.").to_string()
                        } else {
                            tf("No se pudo pasar a Word: {}", &[&format!("{error:#}")])
                        };
                        this.error(text, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Una tarjeta abajo, en el centro, mientras dura.
    pub(super) fn render_working(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let working = self.working.as_ref()?;
        let theme = cx.theme();
        let marking = self.past.is_some() && working.cancel.is_some();
        let bar = working.progress.map(|value| {
            h_flex()
                .gap_3()
                .child(
                    div().w(px(220.)).h(px(6.)).rounded_full().bg(theme.sidebar_border).child(
                        div().h_full().rounded_full().bg(theme.primary).w(relative(value.max(0.02))),
                    ),
                )
                .child(div().w(px(40.)).text_xs().text_color(theme.muted_foreground).child(format!("{} %", (value * 100.0) as u32)))
        });
        let card = v_flex()
            .gap_2()
            .px_4()
            .py_3()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow_lg()
            .child(h_flex().gap_3().child(Spinner::new().color(theme.primary)).child(div().text_sm().child(working.text)).when(marking, |this| {
                this.child(Button::new("dejarlo").ghost().small().label(t("Cancelar")).on_click(cx.listener(|this, _, _, cx| {
                    if let Some(working) = &this.working {
                        working.cancel();
                    }
                    cx.notify();
                })))
            }))
            .children(bar);
        Some(div().absolute().bottom(px(48.)).left_0().right_0().flex().justify_center().child(card).into_any_element())
    }
}
