//! «Añadir una referencia»: se busca por su código o se escribe a mano, y queda citada en el texto.

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit_assets::IconName;

use super::workspace::Workspace;
use crate::core::bib::{self, Reference};
use crate::core::i18n::t;

/// Tipo de BibTeX, cómo se llama aquí, y el campo y el nombre del sitio donde se publicó.
fn kinds() -> [(&'static str, &'static str, &'static str, &'static str); 5] {
    [
        ("article", t("Artículo"), "journal", t("Revista")),
        ("book", t("Libro"), "publisher", t("Editorial")),
        ("inproceedings", t("Congreso"), "booktitle", t("Nombre del congreso")),
        ("phdthesis", t("Tesis"), "school", t("Universidad")),
        ("misc", t("Página web"), "howpublished", t("Nombre del sitio")),
    ]
}

pub struct ReferenceForm {
    workspace: WeakEntity<Workspace>,
    code: Entity<InputState>,
    title: Entity<InputState>,
    author: Entity<InputState>,
    year: Entity<InputState>,
    place: Entity<InputState>,
    url: Entity<InputState>,
    /// Lo encontrado, con campos que el formulario no enseña (volumen, páginas, DOI…).
    found: Reference,
    searching: Option<Task<()>>,
    error: Option<SharedString>,
    /// Se enseña junto al código, que es donde hay que arreglarlo.
    code_error: Option<SharedString>,
    _subscription: Subscription,
}

impl ReferenceForm {
    pub fn open(workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut App) {
        let form = cx.new(|cx| Self::new(workspace, window, cx));
        window.open_dialog(cx, move |dialog, _, _| {
            let (on_enter, on_click) = (form.clone(), form.clone());
            dialog
                .title(t("Añadir una referencia"))
                .w(px(540.))
                .on_ok(move |_, window, cx| on_enter.update(cx, |form, cx| form.enter(window, cx)))
                .child(form.clone())
                .footer(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("cancelar")
                                .outline()
                                .label(t("Cancelar"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("citar").primary().label(t("Añadir y citar")).on_click(move |_, window, cx| {
                            if on_click.update(cx, |form, cx| form.accept(window, cx)) {
                                window.close_dialog(cx);
                            }
                        })),
                )
        });
    }

    fn new(workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut input = |hint: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let code = input("10.1038/171737a0");
        let (title, author, year) = (input(""), input(t("Ana Pérez; Luis Gil")), input("2026"));
        let (place, url) = (input(""), input("https://"));
        code.update(cx, |code, cx| code.focus(window, cx));
        let subscription = cx.subscribe(&code, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.code_error = None;
                cx.notify();
            }
        });
        let found = Reference { kind: "article".into(), ..Default::default() };
        Self { workspace, code, title, author, year, place, url, found, searching: None, error: None, code_error: None, _subscription: subscription }
    }

    fn place_field(&self) -> (&'static str, &'static str) {
        kinds().iter().find(|k| k.0 == self.found.kind).map_or(("publisher", t("Editorial")), |k| (k.2, k.3))
    }

    /// Intro busca si se está en el código y añade si se está en los datos.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.code.focus_handle(cx).is_focused(window) {
            self.search(window, cx);
            return false;
        }
        self.accept(window, cx)
    }

    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.code.read(cx).value();
        if typed.trim().is_empty() || self.searching.is_some() {
            return;
        }
        self.code_error = None;
        // La cita que copian Google Académico y las editoriales.
        if typed.contains('@') && typed.contains('{') {
            if let Some(found) = bib::parse(&typed) {
                self.fill(found, window, cx);
                return;
            }
        }
        let Some(query) = bib::recognise(&typed) else {
            self.code_error = Some(t("No reconozco ese código. Pega un DOI, un ISBN, un enlace de arXiv o una cita BibTeX.").into());
            cx.notify();
            return;
        };
        let work = cx.background_executor().spawn(async move { bib::fetch(&query) });
        self.searching = Some(cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.searching = None;
                match result {
                    Ok(found) => this.fill(found, window, cx),
                    Err(error) => this.code_error = Some(error.to_string().into()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn fill(&mut self, mut found: Reference, window: &mut Window, cx: &mut Context<Self>) {
        // arXiv responde @misc con «publisher», que ese tipo no imprime.
        if found.kind == "misc" && found.get("howpublished").is_empty() {
            let publisher = found.get("publisher").to_string();
            found.set("howpublished", &publisher);
            found.set("publisher", "");
        }
        self.found = found;
        self.error = None;
        let author = self.found.get("author").to_string();
        let author = if author.contains('{') { author } else { author.replace(" and ", "; ") };
        let values = [
            (&self.title, self.found.get("title").to_string()),
            (&self.author, author),
            (&self.year, self.found.get("year").to_string()),
            (&self.place, self.found.get(self.place_field().0).to_string()),
            (&self.url, self.found.get("url").to_string()),
        ];
        for (input, value) in values {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        self.title.update(cx, |title, cx| title.focus(window, cx));
        cx.notify();
    }

    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let value = |input: &Entity<InputState>| input.read(cx).value().trim().to_string();
        if value(&self.title).is_empty() {
            self.error = Some(t("Escribe al menos el título.").into());
            cx.notify();
            return false;
        }
        let mut reference = self.found.clone();
        let author = value(&self.author);
        let author: Vec<&str> = author.split(';').map(str::trim).filter(|a| !a.is_empty()).collect();
        reference.set("title", &value(&self.title));
        reference.set("author", &author.join(" and "));
        reference.set("year", &value(&self.year));
        for (_, _, field, _) in kinds() {
            if field != self.place_field().0 && field != "publisher" {
                reference.set(field, "");
            }
        }
        reference.set(self.place_field().0, &value(&self.place));
        reference.set("url", &value(&self.url));
        let result = self.workspace.update(cx, |this, cx| this.add_reference(reference, window, cx)).unwrap_or(Ok(()));
        self.error = result.err().map(Into::into);
        cx.notify();
        self.error.is_none()
    }
}

impl Render for ReferenceForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let field = |label: &'static str, input: &Entity<InputState>| {
            v_flex().gap_1().flex_1().min_w_0().child(div().text_sm().child(label)).child(Input::new(input))
        };
        let busy = self.searching.is_some();
        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_sm().child(t("Buscar por DOI, ISBN o arXiv")))
                    .child(
                        h_flex().gap_2().child(div().flex_1().min_w_0().child(Input::new(&self.code))).child(
                            Button::new("buscar")
                                .outline()
                                .icon(IconName::Search)
                                .label(if busy { t("Buscando…") } else { t("Buscar") })
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, window, cx| this.search(window, cx))),
                        ),
                    )
                    .child(match self.code_error.clone() {
                        Some(error) => div().text_sm().text_color(theme.danger).child(error),
                        None => div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(t("También puedes pegar una cita BibTeX, o rellenar los datos a mano.")),
                    }),
            )
            .child(div().h(px(1.)).bg(theme.sidebar_border))
            .child(h_flex().gap_1().flex_wrap().children(kinds().into_iter().map(|(kind, label, ..)| {
                Button::new(kind).small().ghost().label(label).selected(self.found.kind == kind).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.found.kind = kind.into();
                        cx.notify();
                    },
                ))
            })))
            .child(field(t("Título"), &self.title))
            .child(field(t("Autores, separados por punto y coma"), &self.author))
            .child(h_flex().gap_3().child(field(self.place_field().1, &self.place)).child(
                div().w(px(90.)).flex_none().child(field(t("Año"), &self.year)),
            ))
            .child(field(t("Dirección web (opcional)"), &self.url))
            .when_some(self.error.clone(), |this, error| {
                this.child(div().text_sm().text_color(theme.danger).child(error))
            })
    }
}

impl Workspace {
    pub(super) fn ask_reference(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        window.defer(cx, move |window, cx| ReferenceForm::open(weak, window, cx));
    }

    /// La guarda en el `.bib` del proyecto (creándolo si hace falta) y la cita donde está el cursor.
    fn add_reference(&mut self, mut reference: Reference, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let Some(main) = self.main_file() else { return Err(t("No hay nada que compilar").into()) };
        let folder = main.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
        let text = self.text_of(&main, cx).unwrap_or_default();
        let declared = bib::declared(&text);
        let name = declared.clone().unwrap_or_else(|| format!("{}.bib", t("bibliografia")));
        let file = name.split('/').fold(folder, |path, part| path.join(part));
        let old = match self.text_of(&file, cx) {
            Some(text) => text,
            None if file.exists() => return Err(t("Hay que pasar a UTF-8 el archivo de la bibliografía. Ábrelo primero.").into()),
            None => String::new(),
        };

        let biblatex = text.lines().any(|l| crate::core::outline::strip_comment(l).contains("{biblatex}"));
        let url = reference.get("url").to_string();
        // Los estilos clásicos no imprimen la dirección.
        let show_url = !biblatex && reference.kind == "misc" && !url.is_empty() && reference.get("note").is_empty();
        if show_url {
            reference.set("note", &format!("\\url{{{url}}}"));
        }
        let key = match bib::repeated(&old, &reference) {
            Some(key) => key,
            None => {
                reference.choose_key(&bib::keys(&old).collect());
                let gap = if old.is_empty() || old.ends_with("\n\n") { "" } else if old.ends_with('\n') { "\n" } else { "\n\n" };
                let entry = format!("{gap}{}", reference.write());
                self.insert_at(&file, |text| vec![(text.len(), entry.clone())], window, cx)?;
                reference.key.clone()
            }
        };
        if show_url {
            self.need_package("hyperref", window, cx);
        }
        if declared.is_none() {
            self.insert_at(&main, |text| bib::declaration(text, t("bibliografia")), window, cx)?;
        }
        if let Some(doc) = self.docs.get(self.active) {
            doc.state.update(cx, |state, cx| {
                let at = state.selected_range().end;
                let at = super::insert::inside_body(&state.value(), at..at).end;
                let (at, new) = bib::citation(&state.value(), at, &key);
                state.set_selected_range(at..at, cx);
                state.replace(new, window, cx);
                state.focus(window, cx);
            });
        }
        self.rescan(cx);
        self.back_to_editor(window, cx);
        Ok(())
    }
}
