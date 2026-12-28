//! La revisión antes de entregar y el aviso de versión nueva.

use std::rc::Rc;

use gpui::*;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{ActiveTheme as _, Icon, Sizable as _, h_flex};

use gpui_kit_assets::IconName;

use super::workspace::{Panel, Workspace};
use crate::core::i18n::{t, tf};
use crate::core::log::{Issue, Severity};
use crate::core::review::{Printed, review};
use crate::core::{diagnose, update};

#[derive(Default)]
pub(super) enum Review {
    #[default]
    Never,
    /// Esperando a la compilación o repasando el documento.
    Working(Option<Task<()>>),
    Done(Rc<Vec<Issue>>),
}

impl Workspace {
    /// Primero compila: el PDF que se revisa tiene que ser el de ahora.
    pub(super) fn start_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.project.is_none() {
            return;
        }
        self.review = Review::Working(None);
        self.panel = Panel::Review;
        self.compile(window, cx);
        if !self.is_compiling() {
            // Sin motor, o sin nada que compilar: se revisa lo escrito.
            self.review_now(cx);
        }
        cx.notify();
    }

    /// Ha terminado una compilación.
    pub(super) fn after_compiling(&mut self, cx: &mut Context<Self>) {
        if matches!(self.review, Review::Working(None)) {
            self.review_now(cx);
        }
    }

    fn review_now(&mut self, cx: &mut Context<Self>) {
        let Some(main) = self.main_file() else {
            self.review = Review::Never;
            self.panel = Panel::Issues;
            return;
        };
        let text = self.text_of(&main, cx).unwrap_or_default();
        let issues = self.issues().to_vec();
        let document = self.viewer.read(cx).document();
        let root = main.clone();
        let task = cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move {
                    let compiled = document.is_some();
                    let printed = document.map(|d| Printed { size: d.sizes.first().copied(), pictures: d.pictures() }).unwrap_or_default();
                    let mut found = review(&diagnose::sources(&main, &text), &issues, &printed);
                    if !compiled && found.first().is_none_or(|i| i.severity != Severity::Error) {
                        found.insert(0, Issue {
                            severity: Severity::Error,
                            file: None,
                            line: None,
                            message: t("Todavía no hay PDF: solo se ha revisado el texto.").into(),
                            hint: None,
                            fix: None,
                        });
                    }
                    found
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Puede haberse abierto otro proyecto mientras tanto.
                if this.main_file().as_ref() == Some(&root) {
                    this.review = Review::Done(Rc::new(found));
                    cx.notify();
                }
            });
        });
        self.review = Review::Working(Some(task));
    }

    pub(super) fn render_review(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let message = |icon: IconName, color: Hsla, text: String| {
            h_flex()
                .flex_1()
                .items_start()
                .px_3()
                .pt_1()
                .gap_2()
                .text_sm()
                .child(Icon::new(icon).size_4().mt(px(2.)).text_color(color))
                .child(div().flex_1().min_w_0().child(text))
                .into_any_element()
        };
        match &self.review {
            Review::Never => div().into_any_element(),
            Review::Working(_) => message(IconName::LoaderCircle, theme.primary, t("Revisando el documento…").into()),
            Review::Done(found) if found.is_empty() => {
                let text = t("Listo para entregar: no he encontrado nada que corregir. Dale tú también una última lectura.");
                message(IconName::CircleCheck, theme.success, text.into())
            }
            Review::Done(found) => self.render_issues("revision", &found.clone(), cx),
        }
    }

    /// Se pregunta como mucho una vez al día, y sin conexión no se dice nada.
    pub(super) fn look_for_update(&mut self, cx: &mut Context<Self>) {
        let today = update::today();
        if !self.settings.check_updates || self.settings.last_check == today {
            return;
        }
        cx.spawn(async move |this, cx| {
            let Some(latest) = cx.background_spawn(async { update::latest() }).await else { return };
            let _ = this.update(cx, |this, cx| {
                this.settings.last_check = today;
                this.settings.latest_version = Some(latest);
                this.settings.save();
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn toggle_update_check(&mut self, cx: &mut Context<Self>) {
        self.settings.check_updates = !self.settings.check_updates;
        self.settings.last_check = 0;
        self.settings.save();
        self.look_for_update(cx);
        cx.notify();
    }

    pub(super) fn render_update(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let latest = self.settings.latest_version.clone().filter(|v| self.settings.check_updates && update::is_newer(v, update::CURRENT))?;
        if self.settings.skipped_version.as_ref() == Some(&latest) {
            return None;
        }
        Some(
            h_flex()
                .occlude()
                .flex_none()
                .child(
                    Button::new("version-nueva")
                        .ghost()
                        .small()
                        .icon(Icon::new(IconName::CircleArrowUp).text_color(cx.theme().primary))
                        .label(tf("Versión {}", &[&latest]))
                        .tooltip(tf("Hay una versión nueva. Tienes la {}. Pulsa para verla y descargarla.", &[&update::CURRENT]))
                        .on_click(|_, _, cx| cx.open_url(update::PAGE)),
                )
                .child(Button::new("saltar-version").ghost().xsmall().icon(IconName::X).tooltip(t("No avisar de esta versión")).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.settings.skipped_version = Some(latest.clone());
                        this.settings.save();
                        cx.notify();
                    }),
                )),
        )
    }
}
