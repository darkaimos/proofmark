//! Pantalla inicial: elegir plantilla, abrir una carpeta o seguir con algo reciente.

use std::path::PathBuf;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::notification::Notification;
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit_assets::IconName;

use super::theme;
use super::workspace::Workspace;
use crate::core::i18n::{t, tf};
use crate::core::own_templates::{MAX_MB, OwnTemplates};
use crate::core::project;
use crate::core::settings::documents_dir;
use crate::core::templates::TEMPLATES;

fn icon(id: &str) -> IconName {
    match id {
        "articulo" => IconName::FileText,
        "memoria" => IconName::BookOpen,
        "tfg" => IconName::GraduationCap,
        "laboratorio" => IconName::FlaskConical,
        "examen" => IconName::ListChecks,
        "poster" => IconName::Image,
        "cv" => IconName::User,
        "presentacion" => IconName::Presentation,
        "apuntes" => IconName::Sigma,
        "carta" => IconName::Mail,
        _ => IconName::File,
    }
}

/// Anchuras de la columna de recientes, la de plantillas y el hueco entre ambas.
const SIDE: f32 = 260.;
const NEW: f32 = 684.;
const GAP: f32 = 56.;

/// La plantilla elegida.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Pick {
    BuiltIn(usize),
    Own(String),
}

impl Workspace {
    fn refresh_templates(&mut self, cx: &mut Context<Self>) {
        self.own_templates = OwnTemplates::of_user().map(|own| own.list()).unwrap_or_default();
        if matches!(&self.template, Pick::Own(name) if !self.own_templates.contains(name)) {
            self.template = Pick::BuiltIn(0);
        }
        cx.notify();
    }

    /// Guarda una copia del proyecto para empezar otros a partir de ella.
    pub(super) fn save_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(project), Some(own)) = (&self.project, OwnTemplates::of_user()) else { return };
        let root = project.root.clone();
        let name = root.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.save_all(cx);
        self.ask_name(
            t("Guardar como plantilla"),
            &name,
            project::valid_name,
            move |this, name, window, cx| {
                match own.save(&root, name) {
                    Ok(()) => this.template_saved(window, cx),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => this.replace_template(root.clone(), name.to_string(), window, cx),
                    Err(error) if error.kind() == std::io::ErrorKind::FileTooLarge => {
                        return Err(tf("El proyecto ocupa más de {} MB. Quita los archivos grandes y prueba otra vez.", &[&MAX_MB]));
                    }
                    Err(error) => return Err(tf("No se pudo guardar: {}", &[&error])),
                }
                Ok(())
            },
            window,
            cx,
        );
    }

    fn template_saved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_templates(cx);
        window.push_notification(Notification::success(t("Plantilla guardada. La tienes la primera en la pantalla de inicio.")), cx);
    }

    fn replace_template(&mut self, root: PathBuf, name: String, window: &mut Window, cx: &mut Context<Self>) {
        // Se espera a que se suelte el Intro del nombre, que si no aceptaría también esta pregunta.
        cx.spawn_in(window, async move |weak, cx| {
            let _ = weak.update_in(cx, |this, window, cx| this.back_to_editor(window, cx));
            cx.background_executor().timer(Duration::from_millis(400)).await;
            let _ = cx.update(|window, cx| window.open_alert_dialog(cx, move |alert, _, _| {
                let (weak, root, name) = (weak.clone(), root.clone(), name.clone());
                alert
                    .title(tf("Ya tienes una plantilla llamada «{}»", &[&name]))
                    .description(t("Puedes cambiarla por este proyecto. La anterior va a la papelera."))
                    .confirm()
                    .ok_text(t("Cambiarla"))
                    .cancel_text(t("Cancelar"))
                    .on_ok(move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            let Some(own) = OwnTemplates::of_user() else { return };
                            match own.replace(&root, &name) {
                                Ok(()) => this.template_saved(window, cx),
                                Err(error) => {
                                    this.refresh_templates(cx);
                                    this.error(tf("No se pudo guardar: {}", &[&error]), window, cx);
                                }
                            }
                        });
                        true
                    })
            }));
        })
        .detach();
    }

    fn remove_template(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (weak, name) = (weak.clone(), name.clone());
            alert
                .title(tf("¿Quitar la plantilla «{}»?", &[&name]))
                .description(t("Va a la papelera del sistema. Los documentos que hiciste con ella no cambian."))
                .confirm()
                .ok_text(t("Mover a la papelera"))
                .cancel_text(t("Cancelar"))
                .on_ok(move |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        let Some(own) = OwnTemplates::of_user() else { return };
                        if let Err(error) = trash::delete(own.path(&name)) {
                            this.error(tf("No se pudo mover a la papelera: {}", &[&error]), window, cx);
                        }
                        this.refresh_templates(cx);
                    });
                    true
                })
        });
    }

    pub(super) fn render_welcome(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let recents = theme::heading(t("Recientes"), cx).px_2().pb_1();
        let selected = self.template.clone();
        let location = documents_dir();
        let recent: Vec<_> = self.settings.recent.iter().take(8).cloned().collect();
        let home = dirs::home_dir();
        // «Documents\\Tinta» dice lo mismo que la ruta entera.
        let short = |path: &std::path::Path| {
            let inside = home.as_deref().and_then(|home| path.strip_prefix(home).ok()).filter(|p| !p.as_os_str().is_empty());
            inside.unwrap_or(path).display().to_string()
        };

        let builtin = TEMPLATES
            .iter()
            .enumerate()
            .map(|(ix, template)| (Pick::BuiltIn(ix), icon(template.id), t(template.name).to_string(), t(template.description)));
        let own = self.own_templates.iter().map(|name| (Pick::Own(name.clone()), IconName::LayoutTemplate, name.clone(), t("Plantilla tuya")));
        let cards: Vec<_> = own.chain(builtin).enumerate().map(|(ix, (pick, icon, name, description))| {
            let active = pick == selected;
            let mine = matches!(pick, Pick::Own(_)).then(|| name.clone());
            h_flex()
                .id(("plantilla", ix))
                .group("plantilla")
                .relative()
                .w(px(220.))
                .flex_none()
                .p_3()
                .gap_3()
                .items_start()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(if active { theme.primary } else { theme.sidebar_border })
                .bg(if active { theme.primary.opacity(0.10) } else { theme.background })
                .cursor_pointer()
                .hover(|s| s.border_color(theme.primary.opacity(0.6)))
                .child(
                    Icon::new(icon)
                        .size_5()
                        .mt(px(2.))
                        .text_color(if active { theme.primary } else { theme.muted_foreground }),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_semibold().child(name))
                        .child(div().text_sm().text_color(theme.muted_foreground).child(description)),
                )
                .when_some(mine, |this, name| {
                    this.child(
                        div().absolute().top_1().right_1().invisible().group_hover("plantilla", |s| s.visible()).child(
                            Button::new(("quitar-plantilla", ix)).ghost().xsmall().icon(IconName::Trash).tooltip(t("Quitar esta plantilla")).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.remove_template(name.clone(), window, cx);
                                }),
                            ),
                        ),
                    )
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.template = pick.clone();
                    this.name_input.update(cx, |input, cx| input.focus(window, cx));
                    cx.notify();
                }))
        }).collect();

        let create = v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .gap_4()
                    .child(div().flex_none().text_sm().font_semibold().child(t("Nombre del documento")))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tf("Se guarda en {}", &[&short(&location)])),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.name_input)))
                    .child(
                        Button::new("crear")
                            .primary()
                            .label(t("Crear documento"))
                            .on_click(cx.listener(|this, _, window, cx| this.create_document(window, cx))),
                    ),
            )
            .when_some(self.create_error.clone(), |this, error| {
                this.child(div().text_sm().text_color(theme.danger).child(error))
            });

        let returning = !recent.is_empty();
        let side = v_flex()
            .w(px(SIDE))
            .flex_none()
            .gap_4()
            .child(
                Button::new("abrir")
                    .outline()
                    .icon(IconName::FolderOpen)
                    .label(t("Abrir una carpeta"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_folder(window, cx))),
            )
            .child(
                Button::new("importar")
                    .outline()
                    .icon(IconName::FileArchive)
                    .label(t("Importar ZIP o Word"))
                    .tooltip(t("Un proyecto de Overleaf u otro editor, o un documento de Word"))
                    .on_click(cx.listener(|this, _, window, cx| this.pick_zip(window, cx))),
            )
            .when(returning, |this| {
                this.child(
                    v_flex()
                        .gap_1()
                        .child(recents)
                        .children(recent.into_iter().enumerate().map(|(ix, path)| {
                            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                            let parent = short(path.parent().unwrap_or(&path));
                            h_flex()
                                .id(("reciente", ix))
                                .gap_3()
                                .px_2()
                                .py(px(6.))
                                .rounded(theme.radius)
                                .cursor_pointer()
                                .hover(|s| s.bg(theme.accent))
                                .child(Icon::new(IconName::Folder).size_4().flex_none().text_color(theme.muted_foreground))
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .child(div().truncate().text_sm().child(name))
                                        .child(div().truncate().text_xs().text_color(theme.muted_foreground).child(parent)),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_project(&path, window, cx);
                                }))
                        })),
                )
            });

        // Siempre a la vista, por muchas plantillas que haya o pequeña que sea la ventana.
        let create = h_flex()
            .flex_none()
            .w_full()
            .justify_center()
            .px(px(40.))
            .py_3()
            .border_t_1()
            .border_color(theme.sidebar_border)
            .bg(theme.sidebar)
            .child(
                h_flex()
                    .w(px(SIDE + GAP + NEW))
                    .max_w_full()
                    .gap(px(GAP))
                    .when(returning, |this| this.child(div().flex_none().w(px(SIDE))))
                    .child(create)
                    .when(!returning, |this| this.child(div().flex_none().w(px(SIDE)))),
            );

        let logo = super::logo::view(48., window, cx);
        let content = div()
            .id("bienvenida")
            // Soltar una carpeta o un .tex lo abre.
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(path) = paths.paths().first().cloned() {
                    if !this.import_file(&path, window, cx) {
                        this.open_project(&path, window, cx);
                    }
                }
            })).flex_1().min_h_0().overflow_y_scrollbar().child(
            h_flex().w_full().justify_center().items_start().px(px(40.)).py(px(36.)).child({
                let new = v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_5()
                    .child(
                        h_flex().gap_4().child(logo).child(
                            v_flex()
                                .child(div().text_2xl().font_semibold().child(t("¿Qué vas a escribir?")))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(theme.muted_foreground)
                                        .child(t("Elige una plantilla. Todo se puede cambiar después.")),
                                ),
                        ),
                    )
                    .child(h_flex().flex_wrap().items_stretch().gap_3().children(cards));
                // Quien ya tiene documentos casi siempre viene a seguir con uno.
                let row = h_flex().w(px(SIDE + GAP + NEW)).max_w_full().items_start().gap(px(GAP));
                if returning { row.child(side).child(new) } else { row.child(new).child(side) }
            }),
        );
        v_flex().flex_1().min_h_0().child(content).child(create)
    }
}
