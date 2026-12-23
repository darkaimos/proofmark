//! Pantalla inicial: elegir plantilla, abrir una carpeta o seguir con algo reciente.

use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{ActiveTheme as _, Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit_assets::IconName;

use super::workspace::Workspace;
use crate::core::i18n::{t, tf};
use crate::core::settings::documents_dir;
use crate::core::templates::TEMPLATES;

static LOGO: &[u8] = include_bytes!("../../assets/proofmark-128.png");

fn icon(id: &str) -> IconName {
    match id {
        "articulo" => IconName::FileText,
        "memoria" => IconName::BookOpen,
        "cv" => IconName::User,
        "presentacion" => IconName::Presentation,
        "apuntes" => IconName::Sigma,
        "carta" => IconName::Mail,
        _ => IconName::File,
    }
}

impl Workspace {
    pub(super) fn render_welcome(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let selected = self.template;
        let location = documents_dir();
        let recent = self.settings.recent.clone();

        let cards = TEMPLATES.iter().enumerate().map(|(ix, template)| {
            let active = ix == selected;
            h_flex()
                .id(("plantilla", ix))
                .w(px(300.))
                .p_3()
                .gap_3()
                .items_start()
                .rounded(px(8.))
                .border_1()
                .border_color(if active { theme.primary } else { theme.border })
                .bg(if active { theme.primary.opacity(0.10) } else { theme.background })
                .cursor_pointer()
                .hover(|s| s.border_color(theme.primary.opacity(0.6)))
                .child(
                    Icon::new(icon(template.id))
                        .size_5()
                        .mt(px(2.))
                        .text_color(if active { theme.primary } else { theme.muted_foreground }),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_semibold().child(t(template.name)))
                        .child(div().text_sm().text_color(theme.muted_foreground).child(t(template.description))),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.template = ix;
                    this.name_input.update(cx, |input, cx| input.focus(window, cx));
                    cx.notify();
                }))
        });

        let create = v_flex()
            .gap_2()
            .child(div().text_sm().font_semibold().child(t("Nombre del documento")))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().w(px(420.)).child(Input::new(&self.name_input)))
                    .child(
                        Button::new("crear")
                            .primary()
                            .label(t("Crear documento"))
                            .on_click(cx.listener(|this, _, window, cx| this.create_document(window, cx))),
                    ),
            )
            .when_some(self.create_error.clone(), |this, error| {
                this.child(div().text_sm().text_color(theme.danger).child(error))
            })
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(tf("Se guarda en {}", &[&location.display()])),
            );

        let side = v_flex()
            .w(px(280.))
            .flex_none()
            .gap_4()
            .child(
                Button::new("abrir")
                    .outline()
                    .icon(IconName::FolderOpen)
                    .label(t("Abrir una carpeta"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_folder(window, cx))),
            )
            .when(!recent.is_empty(), |this| {
                this.child(
                    v_flex()
                        .gap_1()
                        .child(div().px_2().pb_1().font_semibold().child(t("Recientes")))
                        .children(recent.into_iter().enumerate().map(|(ix, path)| {
                            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                            let parent = path.parent().unwrap_or(&path).display().to_string();
                            v_flex()
                                .id(("reciente", ix))
                                .px_2()
                                .py(px(6.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .hover(|s| s.bg(theme.accent))
                                .child(div().truncate().child(name))
                                .child(div().truncate().text_xs().text_color(theme.muted_foreground).child(parent))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_project(&path, window, cx);
                                }))
                        })),
                )
            });

        let logo = Arc::new(Image::from_bytes(ImageFormat::Png, LOGO.to_vec()));
        div()
            .id("bienvenida")
            // Soltar una carpeta o un .tex lo abre.
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(path) = paths.paths().first().cloned() {
                    this.open_project(&path, window, cx);
                }
            })).flex_1().min_h_0().overflow_y_scrollbar().child(
            h_flex().w_full().justify_center().items_start().px(px(40.)).py(px(48.)).child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(48.))
                    .child(
                        v_flex()
                            .w(px(612.))
                            .gap_6()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(img(logo).size(px(56.)).mb_3())
                                    .child(div().text_2xl().font_semibold().child(t("¿Qué vas a escribir?")))
                                    .child(
                                        div()
                                            .text_color(theme.muted_foreground)
                                            .child(t("Elige una plantilla. Todo se puede cambiar después.")),
                                    ),
                            )
                            .child(h_flex().flex_wrap().items_stretch().gap_3().children(cards))
                            .child(create),
                    )
                    .child(side),
            ),
        )
    }
}
