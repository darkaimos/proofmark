//! «Fragmentos propios»: la ventana donde se escriben y se cambian.

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputState, Textarea, TextareaState};
use gpui_component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit_assets::IconName;

use super::insert::Snippet;
use super::workspace::Workspace;
use crate::core::fragments::{self, Fragment};
use crate::core::i18n::{t, tf};
use crate::core::project::{self, FileKind};

pub struct FragmentForm {
    workspace: WeakEntity<Workspace>,
    all: Vec<Fragment>,
    /// El que se está cambiando; `None` si es nuevo.
    current: Option<usize>,
    word: Entity<InputState>,
    text: Entity<TextareaState>,
    error: Option<SharedString>,
    /// Ya se ha pulsado borrar una vez.
    sure: bool,
}

impl FragmentForm {
    fn open(workspace: WeakEntity<Workspace>, all: Vec<Fragment>, text: String, window: &mut Window, cx: &mut App) {
        let form = cx.new(|cx| {
            let word = cx.new(|cx| InputState::new(window, cx).placeholder(t("firma")));
            let area = cx.new(|cx| TextareaState::new(window, cx).placeholder(t("El texto o el código LaTeX que se escribirá")));
            let mut form = Self { workspace, all, current: None, word, text: area, error: None, sure: false };
            // Con algo seleccionado se viene a guardarlo; si no, a ver los que hay.
            let first = (text.is_empty() && !form.all.is_empty()).then_some(0);
            form.show(first, text, window, cx);
            form
        });
        let word = form.read(cx).word.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            let (on_enter, on_insert, on_click) = (form.clone(), form.clone(), form.clone());
            dialog
                .title(t("Fragmentos propios"))
                .w(px(680.))
                .on_ok(move |_, window, cx| on_enter.update(cx, |form, cx| form.keep(window, cx)))
                .child(form.clone())
                .footer(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(Button::new("insertar-fragmento").outline().label(t("Insertar en el texto")).on_click(move |_, window, cx| {
                            let ready = on_insert.update(cx, |form, cx| form.keep(window, cx).then(|| form.current.map(|ix| form.all[ix].text.clone())));
                            if let Some(text) = ready {
                                window.close_dialog(cx);
                                if let Some(text) = text {
                                    let workspace = on_insert.read(cx).workspace.clone();
                                    // Al cerrarse, el diálogo se queda con el teclado.
                                    window.defer(cx, move |window, cx| {
                                        let _ = workspace.update(cx, |this, cx| this.insert(Snippet::Text(text), window, cx));
                                    });
                                }
                            }
                        }))
                        .child(Button::new("listo").primary().label(t("Guardar")).on_click(move |_, window, cx| {
                            if on_click.update(cx, |form, cx| form.keep(window, cx)) {
                                window.close_dialog(cx);
                            }
                        })),
                )
        });
        window.defer(cx, move |window, cx| word.update(cx, |word, cx| word.focus(window, cx)));
    }

    fn show(&mut self, ix: Option<usize>, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Fragment { word, text } = ix.map_or(Fragment { word: String::new(), text }, |ix| self.all[ix].clone());
        self.current = ix;
        self.error = None;
        self.sure = false;
        self.word.update(cx, |input, cx| {
            input.set_value(word, window, cx);
            input.focus(window, cx);
        });
        self.text.update(cx, |input, cx| input.set_value(text, window, cx));
        cx.notify();
    }

    /// Guarda lo escrito. Falso si le falta algo; lo que está en blanco no cuenta.
    fn keep(&mut self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        let word = self.word.read(cx).value().trim().to_string();
        let text = self.text.read(cx).value().trim_end().to_string();
        let new = Fragment { word, text };
        if self.current.is_none() && new == Fragment::default() || self.current.is_some_and(|ix| self.all[ix] == new) {
            self.error = None;
            return true;
        }
        let taken = self.all.iter().enumerate().any(|(ix, f)| Some(ix) != self.current && f.word.to_lowercase() == new.word.to_lowercase());
        let problem = if !fragments::valid_word(&new.word) {
            Some(t("La palabra tiene que ser una sola, de letras o números, y con dos o más.").to_string())
        } else if taken {
            Some(tf("Ya hay un fragmento con la palabra «{}».", &[&new.word]))
        } else if new.text.trim().is_empty() {
            Some(t("Falta el texto que se escribirá.").to_string())
        } else {
            let mut all = self.all.clone();
            match self.current {
                Some(ix) => all[ix] = new.clone(),
                None => all.push(new.clone()),
            }
            all.sort_by_key(|f| f.word.to_lowercase());
            self.store(all, cx).inspect(|()| self.current = self.all.iter().position(|f| *f == new)).err()
        };
        self.error = problem.map(Into::into);
        cx.notify();
        self.error.is_none()
    }

    fn store(&mut self, all: Vec<Fragment>, cx: &mut Context<Self>) -> Result<(), String> {
        fragments::save(&all).map_err(|error| tf("No se pudo guardar: {}", &[&error]))?;
        self.all = all.clone();
        let _ = self.workspace.update(cx, |this, _| *this.fragments.borrow_mut() = all);
        Ok(())
    }

    fn remove(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let mut all = self.all.clone();
        all.remove(ix);
        match self.store(all, cx) {
            Ok(()) => {
                let next = (!self.all.is_empty()).then(|| ix.min(self.all.len() - 1));
                self.show(next, String::new(), window, cx);
            }
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
            }
        }
    }
}

impl Render for FragmentForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let list = v_flex()
            .id("lista-fragmentos")
            .w(px(170.))
            .h(px(290.))
            .flex_none()
            .gap(px(2.))
            .overflow_y_scroll()
            .child(
                h_flex()
                    .id("fragmento-nuevo")
                    .flex_none()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(theme.radius)
                    .cursor_pointer()
                    .text_sm()
                    .when(self.current.is_none(), |this| this.bg(theme.accent))
                    .hover(|s| s.bg(theme.accent))
                    .child(Icon::new(IconName::Plus).small())
                    .child(t("Nuevo"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.keep(window, cx) {
                            this.show(None, String::new(), window, cx);
                        }
                    })),
            )
            .children(self.all.iter().enumerate().map(|(ix, fragment)| {
                let word = fragment.word.clone();
                div()
                    .id(("fragmento", ix))
                    .flex_none()
                    .px_2()
                    .py_1()
                    .rounded(theme.radius)
                    .cursor_pointer()
                    .when(self.current == Some(ix), |this| this.bg(theme.accent))
                    .hover(|s| s.bg(theme.accent))
                    .child(div().text_sm().truncate().child(fragment.word.clone()))
                    .child(div().text_xs().truncate().text_color(theme.muted_foreground).child(fragment.summary()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        // Al guardar lo de antes, la lista puede haberse ordenado de otra forma.
                        if this.keep(window, cx) {
                            let ix = this.all.iter().position(|f| f.word == word);
                            this.show(ix, String::new(), window, cx);
                        }
                    }))
            }));
        let sure = self.sure;
        let hint = |text: &'static str| div().text_xs().text_color(theme.muted_foreground).child(text);
        let form = v_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(
                v_flex().gap_1().child(div().text_sm().child(t("Palabra"))).child(
                    h_flex().gap_2().child(div().flex_1().min_w_0().child(Input::new(&self.word))).when_some(self.current, |this, ix| {
                        this.child(
                            Button::new("borrar-fragmento")
                                .ghost()
                                .icon(IconName::Trash)
                                .tooltip(t("Borrar este fragmento"))
                                .when(sure, |button| button.danger().label(t("¿Borrarlo?")))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if this.sure {
                                        this.remove(ix, window, cx);
                                    }
                                    this.sure = !sure;
                                    cx.notify();
                                })),
                        )
                    }),
                ).child(hint(t("Escríbela en el documento y pulsa Intro o Tab para cambiarla por el texto."))),
            )
            .child(
                v_flex().gap_1().child(div().text_sm().child(t("Texto"))).child(Textarea::new(&self.text).h(px(150.))).child(
                    hint(t("Pon @@ donde quieras que quede el cursor.")),
                ),
            )
            .when_some(self.error.clone(), |this, error| this.child(div().text_sm().text_color(theme.danger).child(error)));
        h_flex().items_start().gap_4().child(list).child(form)
    }
}

impl Workspace {
    /// Con texto seleccionado, abre uno nuevo con él dentro.
    pub(super) fn open_fragments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.docs.get(self.active).filter(|d| project::kind(&d.path) == FileKind::Tex).map(|d| {
            let state = d.state.read(cx);
            state.value()[state.selected_range()].to_string()
        });
        let all = self.fragments.borrow().clone();
        FragmentForm::open(cx.entity().downgrade(), all, selected.filter(|s| !s.trim().is_empty()).unwrap_or_default(), window, cx);
    }
}
