//! La vista previa de la fórmula en la que está el cursor.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::*;
use gpui_component::ActiveTheme as _;
use gpui_component::input::{EditorState, Rope};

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
    /// Editor, cursor y si había selección la última vez, para no repetir el trabajo.
    seen: Option<(EntityId, usize, bool)>,
    task: Option<Task<()>>,
}

/// Lo necesario para dibujar una fórmula sin ocupar la interfaz. Copiar un `Rope` no copia el texto.
struct Work {
    text: Rope,
    path: PathBuf,
    cursor: usize,
    main: Option<(PathBuf, Option<Rope>)>,
    size: f32,
    color: [f32; 3],
    svg: SvgRenderer,
}

type Picture = (Arc<RenderImage>, Size<Pixels>);

impl Work {
    /// Dónde está la fórmula y su dibujo, si se entiende.
    fn run(self) -> Option<(Range<usize>, Option<Picture>)> {
        let text = self.text.to_string();
        let formula = math::at(&text, self.cursor).filter(|f| f.is_worth_drawing())?;
        // Las órdenes propias suelen estar en el documento principal o en un archivo que este incluye.
        let (main, open) = self.main.unwrap_or((self.path.clone(), None));
        let main_text = match open {
            Some(open) => open.to_string(),
            None if main == self.path => text.clone(),
            None => std::fs::read_to_string(&main).unwrap_or_default(),
        };
        let files = diagnose::sources(&main, &main_text);
        let texts: Vec<&str> =
            files.iter().filter(|(path, _)| *path != self.path).map(|(_, text)| text.as_str()).chain([text.as_str()]).collect();
        let packages = main.parent().map(|folder| math::own_packages(folder, &texts)).unwrap_or_default();
        let macros = Macros::read(packages.iter().map(String::as_str).chain(texts));
        let picture = formula.draw(&macros, self.size, self.color).and_then(|drawing| {
            let image = self.svg.render_single_frame(drawing.svg.as_bytes(), 1.0).ok()?;
            Some((image, size(px(drawing.width), px(drawing.height))))
        });
        Some((formula.range, picture))
    }
}

impl Workspace {
    /// Ha cambiado el cursor o el texto de un editor.
    pub(super) fn follow_formula(&mut self, state: &Entity<EditorState>, changed: bool, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(self.active).filter(|d| d.state == *state) else { return };
        let editor = state.entity_id();
        let (cursor, selecting) = {
            let state = state.read(cx);
            (state.cursor(), !state.selected_range().is_empty())
        };
        let now = Some((editor, cursor, selecting));
        if !changed && self.formulas.seen == now {
            return;
        }
        self.formulas.seen = now;
        let is_tex = doc.path.extension().is_some_and(|e| e == "tex");
        if !self.settings.show_formulas || !is_tex || selecting {
            self.hide_formula(cx);
            return;
        }
        // Moverse por la misma fórmula no la cambia.
        let inside = |s: &Preview| s.editor == editor && s.range.start < cursor && cursor < s.range.end;
        if !changed && self.formulas.task.is_none() && self.formulas.shown.as_ref().is_some_and(inside) {
            return;
        }
        // El texto se pide tras la pausa: una copia por tecla, en un documento enorme, llena la memoria.
        self.formulas.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let Ok(Some(work)) = this.update(cx, |this, cx| this.formula_work(cursor, cx)) else { return };
            let found = cx.background_spawn(async move { work.run() }).await;
            let _ = this.update(cx, |this, cx| {
                this.formulas.task = None;
                let same = |s: &Preview, range: &Range<usize>| s.editor == editor && s.range.start == range.start;
                match found {
                    Some((range, Some((image, size)))) => {
                        this.drop_formula(cx);
                        this.formulas.shown = Some(Preview { editor, range, image, size });
                        cx.notify();
                    }
                    // Si no se entiende, que a medio escribir es lo normal, se queda la anterior.
                    Some((range, None)) if this.formulas.shown.as_ref().is_some_and(|s| same(s, &range)) => {
                        if let Some(shown) = &mut this.formulas.shown {
                            shown.range = range;
                        }
                    }
                    _ => this.hide_formula(cx),
                }
            });
        }));
    }

    fn formula_work(&self, cursor: usize, cx: &App) -> Option<Work> {
        let doc = self.docs.get(self.active)?;
        let color = Rgba::from(cx.theme().popover_foreground);
        // El principal puede ser este mismo, otro abierto o uno del disco.
        let main = self.main.clone().map(|path| {
            let open = self.docs.iter().find(|d| d.path == path && path != doc.path);
            (path, open.map(|d| d.state.read(cx).text().clone()))
        });
        Some(Work {
            text: doc.state.read(cx).text().clone(),
            path: doc.path.clone(),
            cursor,
            main,
            size: self.settings.font_size * 1.35,
            color: [color.r, color.g, color.b],
            svg: cx.svg_renderer(),
        })
    }

    pub(super) fn hide_formula(&mut self, cx: &mut Context<Self>) {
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
