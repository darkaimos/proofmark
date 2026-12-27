//! La vista previa de la fórmula en la que está el cursor.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use gpui::*;
use gpui_component::ActiveTheme as _;
use gpui_component::input::EditorState;

use super::workspace::Workspace;
use crate::core::diagnose;
use crate::core::math::{self, Macros};

/// Al teclear seguido solo se dibuja la última.
const PAUSE: Duration = Duration::from_millis(25);
const PADDING: Pixels = px(10.);
const GAP: Pixels = px(6.);

/// Lo que se ve.
pub(super) struct Preview {
    editor: EntityId,
    range: Range<usize>,
    image: Arc<RenderImage>,
    size: Size<Pixels>,
}

#[derive(Default)]
pub(super) struct Formulas {
    shown: Option<Preview>,
    /// Editor y cursor de la última vez, para no repetir el trabajo.
    seen: Option<(EntityId, usize)>,
    task: Option<Task<()>>,
}

impl Workspace {
    /// Ha cambiado el cursor o el texto de un editor.
    pub(super) fn follow_formula(&mut self, state: &Entity<EditorState>, changed: bool, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(self.active).filter(|d| d.state == *state) else { return };
        let (cursor, selecting) = {
            let state = state.read(cx);
            (state.cursor(), !state.selected_range().is_empty())
        };
        let now = Some((state.entity_id(), cursor));
        if !changed && self.formulas.seen == now {
            return;
        }
        self.formulas.seen = now;
        let is_tex = doc.path.extension().is_some_and(|e| e == "tex");
        if !self.settings.show_formulas || !is_tex || selecting {
            self.hide_formula(cx);
            return;
        }
        let text = state.read(cx).text().to_string();
        let Some(formula) = math::at(&text, cursor).filter(|f| f.is_worth_drawing()) else {
            self.hide_formula(cx);
            return;
        };
        let editor = state.entity_id();
        // La de otra fórmula no se deja puesta mientras se dibuja esta.
        match &mut self.formulas.shown {
            Some(shown) if shown.editor == editor && shown.range.start == formula.range.start => {
                shown.range = formula.range.clone();
            }
            _ => self.drop_formula(cx),
        }
        let main = self.main.clone().and_then(|main| Some((self.text_of(&main, cx)?, main)));
        let (color, svg) = (Rgba::from(cx.theme().popover_foreground), cx.svg_renderer());
        let size = self.settings.font_size * 1.35;
        let range = formula.range.clone();
        self.formulas.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let drawn = cx
                .background_spawn(async move {
                    // Las órdenes propias suelen estar en el documento principal o en un archivo que este incluye.
                    let files = main.map(|(text, main)| diagnose::sources(&main, &text)).unwrap_or_default();
                    let macros = Macros::read(files.iter().map(|(_, text)| text.as_str()).chain([text.as_str()]));
                    let drawing = formula.draw(&macros, size, [color.r, color.g, color.b])?;
                    let image = svg.render_single_frame(drawing.svg.as_bytes(), 1.0).ok()?;
                    Some((image, gpui::size(px(drawing.width), px(drawing.height))))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Si no se entiende, que a medio escribir es lo normal, se queda la anterior.
                let Some((image, size)) = drawn else { return };
                this.drop_formula(cx);
                this.formulas.shown = Some(Preview { editor, range, image, size });
                cx.notify();
            });
        }));
    }

    fn hide_formula(&mut self, cx: &mut Context<Self>) {
        self.formulas.task = None;
        if self.formulas.shown.is_some() {
            self.drop_formula(cx);
            cx.notify();
        }
    }

    fn drop_formula(&mut self, cx: &mut Context<Self>) {
        if let Some(old) = self.formulas.shown.take() {
            // Fuera del ciclo actual: la ventana puede estar dibujándose.
            cx.defer(move |cx| cx.drop_image(old.image, None));
        }
    }

    /// Vuelve a dibujarla: ha cambiado el tema, el tamaño de letra o el archivo.
    pub(super) fn refresh_formula(&mut self, cx: &mut Context<Self>) {
        self.hide_formula(cx);
        if let Some(state) = self.docs.get(self.active).map(|d| d.state.clone()) {
            self.follow_formula(&state, true, cx);
        }
    }

    pub(super) fn toggle_formulas(&mut self, cx: &mut Context<Self>) {
        self.settings.show_formulas = !self.settings.show_formulas;
        self.settings.save();
        self.refresh_formula(cx);
        cx.notify();
    }

    /// Se pinta después del editor, cuando ya se sabe dónde ha quedado cada letra.
    pub(super) fn render_formula(&self, state: &Entity<EditorState>) -> Option<impl IntoElement + use<>> {
        let shown = self.formulas.shown.as_ref().filter(|s| s.editor == state.entity_id())?;
        let (state, range, image, size) = (state.clone(), shown.range.clone(), shown.image.clone(), shown.size);
        Some(
            canvas(
                |_, _, _| {},
                move |area, _, window, cx| {
                    let editor = state.read(cx);
                    if !editor.focus_handle(cx).is_focused(window) {
                        return;
                    }
                    let place = |at: usize| {
                        let text = editor.text();
                        (at <= text.len() && text.is_char_boundary(at)).then(|| editor.range_to_bounds(&(at..at))).flatten()
                    };
                    let card = position(area, size, place(range.start), place(range.end), place(editor.cursor()));
                    let theme = cx.theme();
                    window.paint_quad(quad(
                        card,
                        theme.radius,
                        theme.popover,
                        px(1.),
                        theme.border,
                        BorderStyle::default(),
                    ));
                    let inside = card.inset(PADDING);
                    let _ = window.paint_image(inside, inside, Corners::default(), image, 0, false);
                },
            )
            .absolute()
            .inset_0(),
        )
    }
}

/// Encima de la fórmula; si no cabe, debajo; y si no se ve entera, en el lado contrario al cursor.
/// Debajo del cursor sale el autocompletado, así que se evita.
fn position(
    area: Bounds<Pixels>,
    image: Size<Pixels>,
    start: Option<Bounds<Pixels>>,
    end: Option<Bounds<Pixels>>,
    cursor: Option<Bounds<Pixels>>,
) -> Bounds<Pixels> {
    let border = PADDING * 2.;
    let room = size((area.size.width - border - GAP * 2.).max(px(1.)), (area.size.height * 0.4 - border).max(px(1.)));
    let fit = (room.width / image.width).min(room.height / image.height).min(1.);
    let card = size(image.width * fit + border, image.height * fit + border);
    let left = start.or(cursor).map_or(area.left(), |b| b.left() - PADDING);
    let x = left.min(area.right() - card.width - GAP).max(area.left() + GAP);
    let above = start.map(|b| b.top() - GAP - card.height).filter(|y| *y >= area.top());
    let below = end.map(|b| b.bottom() + GAP).filter(|y| *y + card.height <= area.bottom());
    let y = above.or(below).unwrap_or_else(|| {
        let high = cursor.is_some_and(|c| c.top() < area.center().y);
        if high { area.bottom() - card.height - GAP } else { area.top() + GAP }
    });
    Bounds::new(point(x, y), card)
}

#[cfg(test)]
mod tests {
    use gpui::{Bounds, Pixels, point, px, size};

    use super::position;

    fn caret(x: f32, y: f32) -> Option<Bounds<Pixels>> {
        Some(Bounds::new(point(px(x), px(y)), size(px(0.), px(20.))))
    }

    #[test]
    fn the_card_stays_inside_and_off_the_formula() {
        let area = Bounds::new(point(px(100.), px(50.)), size(px(600.), px(500.)));
        let image = size(px(200.), px(60.));
        let inside = |b: Bounds<Pixels>| {
            assert!(b.left() >= area.left() && b.right() <= area.right() && b.top() >= area.top() && b.bottom() <= area.bottom(), "{b:?}")
        };
        let above = position(area, image, caret(300., 300.), caret(400., 300.), caret(350., 300.));
        assert!(above.bottom() < px(300.));
        inside(above);
        // En la primera línea no cabe encima.
        let below = position(area, image, caret(680., 60.), caret(690., 80.), caret(690., 80.));
        assert!(below.top() > px(100.));
        inside(below);
        // Una fórmula más alta que la ventana.
        let far = position(area, image, None, None, caret(300., 100.));
        assert!(far.top() > px(300.));
        inside(far);
        inside(position(area, size(px(5000.), px(3000.)), caret(300., 300.), None, caret(300., 300.)));
    }
}
