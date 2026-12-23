//! El editor de tablas: una rejilla como la de una hoja de cálculo que escribe el `tabular`.

use std::ops::Range;
use std::path::PathBuf;

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputState};
use gpui_component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit_assets::IconName;

use super::insert::Snippet;
use super::workspace::Workspace;
use super::*;
use crate::core::i18n::{t, tf};
use crate::core::table::{self, Style, Table};

const CELL: f32 = 138.;

pub struct TableEditor {
    workspace: WeakEntity<Workspace>,
    table: Table,
    /// Celda en la que se escribe; solo ella tiene un campo de texto de verdad.
    at: (usize, usize),
    input: Entity<InputState>,
    caption: Entity<InputState>,
    /// La tabla del documento que se está cambiando: archivo, sitio y texto que tenía.
    old: Option<(PathBuf, Range<usize>, String)>,
    error: Option<SharedString>,
    scroll: ScrollHandle,
}

impl TableEditor {
    fn open(
        workspace: WeakEntity<Workspace>,
        table: Table,
        old: Option<(PathBuf, Range<usize>, String)>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let editing = old.is_some();
        let form = cx.new(|cx| {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(table.cells[0][0].clone()));
            let caption = cx.new(|cx| InputState::new(window, cx).placeholder(t("Qué muestra la tabla")));
            input.update(cx, |input, cx| input.focus(window, cx));
            Self { workspace, table, at: (0, 0), input, caption, old, error: None, scroll: ScrollHandle::new() }
        });
        let first = form.clone();
        window.open_dialog(cx, move |dialog, window, _| {
            let accept = form.clone();
            // Intro baja de celda, así que el diálogo no debe tomarlo como «Aceptar».
            let on_enter = form.clone();
            let width = (window.viewport_size().width - px(80.)).min(px(920.));
            dialog
                .title(if editing { t("Editar la tabla") } else { t("Tabla nueva") })
                .w(width)
                // Un clic fuera no puede tirar una tabla a medio escribir.
                .overlay_closable(false)
                .on_ok(move |_, window, cx| {
                    on_enter.update(cx, |form, cx| form.enter(window, cx));
                    false
                })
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
                        .child(
                            Button::new("aceptar")
                                .primary()
                                .label(if editing { t("Guardar cambios") } else { t("Insertar") })
                                .on_click(move |_, window, cx| {
                                    if accept.update(cx, |form, cx| form.accept(window, cx)) {
                                        window.close_dialog(cx);
                                    }
                                }),
                        ),
                )
        });
        // El diálogo, al abrirse, se queda con el primer botón.
        window.defer(cx, move |window, cx| {
            window.defer(cx, move |window, cx| first.update(cx, |form, cx| form.show(0, 0, window, cx)));
        });
    }

    /// Lo escrito en el campo pasa a su celda.
    fn store(&mut self, cx: &App) {
        let (row, column) = self.at;
        self.table.cells[row][column] = self.input.read(cx).value().to_string();
    }

    /// Lleva el campo a otra celda, sin guardar antes la actual.
    fn show(&mut self, row: usize, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.at = (row.min(self.table.rows() - 1), column.min(self.table.columns() - 1));
        let text = self.table.cells[self.at.0][self.at.1].clone();
        self.input.update(cx, |input, cx| {
            let end = text.len();
            input.set_value(text, window, cx);
            input.focus(window, cx);
            input.set_selected_range(0..end, cx);
        });
        self.scroll.scroll_to_item(self.at.0);
        self.error = None;
        cx.notify();
    }

    fn go(&mut self, row: usize, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.store(cx);
        self.show(row, column, window, cx);
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.caption.focus_handle(cx).is_focused(window) {
            self.show(0, 0, window, cx);
        } else {
            self.down(window, cx);
        }
    }

    fn down(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.store(cx);
        if self.at.0 + 1 == self.table.rows() {
            self.table.insert_row(self.table.rows());
        }
        self.show(self.at.0 + 1, self.at.1, window, cx);
    }

    /// Tab: la celda siguiente, y al final de la tabla una fila más.
    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.store(cx);
        let (row, column) = self.at;
        if column + 1 < self.table.columns() {
            self.show(row, column + 1, window, cx);
        } else {
            if row + 1 == self.table.rows() {
                self.table.insert_row(row + 1);
            }
            self.show(row + 1, 0, window, cx);
        }
    }

    fn previous(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (row, column) = self.at;
        match (row, column) {
            (0, 0) => {}
            (_, 0) => self.go(row - 1, self.table.columns() - 1, window, cx),
            _ => self.go(row, column - 1, window, cx),
        }
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else { return };
        let block = table::from_sheet(&text);
        let one = block.len() <= 1 && block.first().is_none_or(|row| row.len() <= 1);
        if one {
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            self.input.update(cx, |input, cx| input.replace(text, window, cx));
            return;
        }
        // La celda actual se va a pisar, pero lo de alrededor cuenta para saber si la tabla está vacía.
        self.store(cx);
        let (row, column) = self.at;
        self.table.fill(row, column, &block);
        self.show(row, column, window, cx);
    }

    /// Cambia filas, columnas o aspecto y vuelve a la celda en la que se estaba.
    fn change(&mut self, window: &mut Window, cx: &mut Context<Self>, f: impl FnOnce(&mut Table, usize, usize) -> (usize, usize)) {
        self.store(cx);
        let (row, column) = self.at;
        let (row, column) = f(&mut self.table, row, column);
        self.show(row, column, window, cx);
    }

    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.store(cx);
        if self.table.cells.iter().flatten().all(|c| c.trim().is_empty()) {
            self.error = Some(t("La tabla está vacía. Escribe algo o pega unas celdas.").into());
            cx.notify();
            return false;
        }
        // Las filas que sobran al final suelen venir de pulsar Intro de más.
        while self.table.rows() > 1 && self.table.cells.last().is_some_and(|row| row.iter().all(|c| c.trim().is_empty())) {
            self.table.remove_row(self.table.rows() - 1);
        }
        self.at.0 = self.at.0.min(self.table.rows() - 1);
        let (table, caption, old) = (self.table.clone(), self.caption.read(cx).value().to_string(), self.old.clone());
        let result = self.workspace.update(cx, |this, cx| this.place_table(&table, &caption, old, window, cx)).unwrap_or(Ok(()));
        self.error = result.err().map(Into::into);
        cx.notify();
        self.error.is_none()
    }

    fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let column = self.at.1;
        let align = self.table.aligns[column].clone();
        let line = || div().w(px(1.)).h(px(18.)).mx_1().bg(theme.sidebar_border);
        let icon = |id: &'static str, icon: IconName, tip: &'static str| Button::new(id).ghost().small().icon(icon).tooltip(tip);
        let align_button = |id: &'static str, which: &'static str, ic: IconName, tip: &'static str, cx: &mut Context<Self>| {
            icon(id, ic, tip).selected(align == which).on_click(cx.listener(move |this, _, window, cx| {
                this.change(window, cx, |table, r, c| {
                    table.aligns[c] = which.into();
                    (r, c)
                })
            }))
        };
        let style = |id: &'static str, label: &'static str, which: Style, cx: &mut Context<Self>| {
            Button::new(id).ghost().small().label(label).selected(self.table.style == which).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.change(window, cx, |table, r, c| {
                        table.style = which;
                        (r, c)
                    })
                },
            ))
        };
        h_flex()
            .flex_wrap()
            .gap(px(2.))
            .child(Button::new("mas-fila").ghost().small().icon(IconName::BetweenHorizontalStart).label(t("Fila")).tooltip(t("Añadir una fila debajo")).on_click(
                cx.listener(|this, _, window, cx| this.change(window, cx, |table, r, c| {
                    table.insert_row(r + 1);
                    (r + 1, c)
                })),
            ))
            .child(Button::new("mas-columna").ghost().small().icon(IconName::BetweenVerticalStart).label(t("Columna")).tooltip(t("Añadir una columna a la derecha")).on_click(
                cx.listener(|this, _, window, cx| this.change(window, cx, |table, r, c| {
                    table.insert_column(c + 1);
                    (r, c + 1)
                })),
            ))
            .child(line())
            .child(Button::new("menos-fila").ghost().small().label(t("Quitar fila")).disabled(self.table.rows() == 1).on_click(cx.listener(
                move |this, _, window, cx| this.change(window, cx, |table, r, c| {
                    table.remove_row(r);
                    (r, c)
                }),
            )))
            .child(Button::new("menos-columna").ghost().small().label(t("Quitar columna")).disabled(self.table.columns() == 1).on_click(
                cx.listener(move |this, _, window, cx| this.change(window, cx, |table, r, c| {
                    table.remove_column(c);
                    (r, c)
                })),
            ))
            .child(line())
            .child(align_button("izquierda", "l", IconName::TextAlignStart, t("Columna a la izquierda"), cx))
            .child(align_button("centro", "c", IconName::TextAlignCenter, t("Columna centrada"), cx))
            .child(align_button("derecha", "r", IconName::TextAlignEnd, t("Columna a la derecha"), cx))
            .child(align_button("texto-largo", "X", IconName::TextWrap, t("Texto largo: reparte la columna en varias líneas para que quepa en la página"), cx))
            .child(line())
            .child(style("fina", t("Líneas finas"), Style::Book, cx))
            .child(style("cuadricula", t("Cuadrícula"), Style::Grid, cx))
            .child(style("sin-lineas", t("Sin líneas"), Style::Plain, cx))
            .child(
                Button::new("cabecera")
                    .ghost()
                    .small()
                    .label(t("Cabecera"))
                    .tooltip(t("Separa la primera fila con una línea"))
                    .selected(self.table.header && self.table.style != Style::Grid)
                    .disabled(self.table.style == Style::Grid)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.change(window, cx, |table, r, c| {
                            table.header = !table.header;
                            (r, c)
                        })
                    })),
            )
            
    }
}

impl Render for TableEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let tools = self.tools(cx).into_any_element();
        let header = self.table.header && self.table.style != Style::Grid;
        let edge = if theme::look(cx).tiles { theme.sidebar_border } else { theme.border };
        let rows = self.table.cells.iter().enumerate().map(|(r, row)| {
            h_flex().flex_none().border_l_1().border_color(edge).when(r == 0, |this| this.border_t_1()).children(row.iter().enumerate().map(|(c, text)| {
                let here = self.at == (r, c);
                let align = self.table.aligns[c].as_str();
                div()
                    .id(("celda-tabla", r * 1000 + c))
                    .w(px(CELL))
                    .h(px(32.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .border_r_1()
                    .border_b_1()
                    .border_color(edge)
                    .when(r == 0 && header, |this| this.bg(theme.accent).font_semibold())
                    .text_sm()
                    .map(|this| {
                        if here {
                            return this
                                .border_1()
                                .border_color(theme.primary)
                                .child(Input::new(&self.input).appearance(false).small());
                        }
                        this.px_2()
                            .cursor_text()
                            .when(align == "c", |this| this.justify_center())
                            .when(align == "r", |this| this.justify_end())
                            .child(div().truncate().child(text.clone()))
                            .on_click(cx.listener(move |this, _, window, cx| this.go(r, c, window, cx)))
                    })
            }))
        });
        let height = (self.table.rows() as f32 * 32. + 14.).min(330.);
        v_flex()
            .key_context("Tabla")
            .gap_3()
            .on_action(cx.listener(|this, _: &TableAccept, window, cx| {
                if this.accept(window, cx) {
                    window.close_dialog(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &TableNext, window, cx| this.next(window, cx)))
            .on_action(cx.listener(|this, _: &TablePrevious, window, cx| this.previous(window, cx)))
            .on_action(cx.listener(|this, _: &TablePaste, window, cx| {
                if this.caption.focus_handle(cx).is_focused(window) {
                    let text = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
                    this.caption.update(cx, |input, cx| input.replace(text.replace('\n', " "), window, cx));
                } else {
                    this.paste(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &TableUp, window, cx| {
                if this.at.0 > 0 {
                    this.go(this.at.0 - 1, this.at.1, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &TableDown, window, cx| {
                if this.at.0 + 1 < this.table.rows() {
                    this.go(this.at.0 + 1, this.at.1, window, cx);
                }
            }))
            .child(tools)
            .child(
                div()
                    .id("rejilla")
                    .h(px(height))
                    .overflow_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .items_start()
                    .children(rows),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .flex()
                    .justify_between()
                    .gap_3()
                    .child(t("Puedes pegar celdas de Excel, LibreOffice o Google Sheets. Tab pasa a la siguiente e Intro baja."))
                    .child(div().flex_none().child(tf("{} × {}", &[&self.table.rows(), &self.table.columns()]))),
            )
            .when(self.old.is_none(), |this| {
                this.child(
                    v_flex()
                        .gap_1()
                        .child(div().text_sm().child(t("Título de la tabla")))
                        .child(Input::new(&self.caption)),
                )
            })
            .when_some(self.error.clone(), |this, error| {
                this.child(div().text_sm().text_color(theme.danger).child(error))
            })
    }
}

impl Workspace {
    /// Una tabla nueva, vacía o con lo que se haya pegado.
    pub(super) fn new_table(&mut self, table: Table, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        window.defer(cx, move |window, cx| TableEditor::open(weak, table, None, window, cx));
    }

    /// Si el cursor está en una tabla, la abre para cambiarla.
    pub(super) fn edit_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(self.active) else { return };
        let (text, cursor) = (doc.state.read(cx).value(), doc.state.read(cx).cursor());
        match table::at(&text, cursor) {
            Some((range, Ok(table))) => {
                let old = Some((doc.path.clone(), range.clone(), text[range].to_string()));
                let weak = cx.entity().downgrade();
                window.defer(cx, move |window, cx| TableEditor::open(weak, table, old, window, cx));
            }
            Some((_, Err(why))) => self.error(why, window, cx),
            None => self.error(t("Pon el cursor dentro de una tabla para editarla."), window, cx),
        }
    }

    pub(super) fn in_table(&self, cx: &App) -> bool {
        self.docs.get(self.active).is_some_and(|doc| {
            let state = doc.state.read(cx);
            table::at(&state.value(), state.cursor()).is_some()
        })
    }

    fn place_table(
        &mut self,
        table: &Table,
        caption: &str,
        old: Option<(PathBuf, Range<usize>, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some((path, range, before)) = old else {
            for package in table.packages().into_iter().chain(["caption"]) {
                self.need_package(package, window, cx);
            }
            // El cursor queda en el título si falta, y detrás de la tabla si no.
            let mut text = table.write_float(caption);
            let place = if caption.trim().is_empty() {
                text.find("\\caption{").map_or(text.len(), |i| i + "\\caption{".len())
            } else {
                text.len()
            };
            text.insert(place, '|');
            self.insert(Snippet::Block(text), window, cx);
            self.back_to_editor(window, cx);
            return Ok(());
        };
        let Some(doc) = self.docs.iter().find(|d| d.path == path) else {
            return Err(t("El archivo de la tabla ya no está abierto.").into());
        };
        let text = doc.state.read(cx).value();
        // Mientras tanto otro programa ha podido cambiarlo.
        let range = if text.get(range.clone()) == Some(before.as_str()) {
            range
        } else {
            let mut found = text.match_indices(before.as_str());
            match (found.next(), found.next()) {
                (Some((at, _)), None) => at..at + before.len(),
                _ => return Err(t("La tabla ha cambiado en el documento mientras la editabas. Cierra y vuelve a abrirla.").into()),
            }
        };
        let line = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
        let indent: String = text[line..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let new = table.write(&indent);
        doc.state.update(cx, |state, cx| {
            state.set_selected_range(range.clone(), cx);
            state.replace(new, window, cx);
            state.set_selected_range(range.start..range.start, cx);
            state.focus(window, cx);
        });
        for package in table.packages() {
            self.need_package(package, window, cx);
        }
        self.back_to_editor(window, cx);
        Ok(())
    }
}
