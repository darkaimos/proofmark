//! Visor del PDF: dibuja solo las páginas visibles y conserva la posición al recompilar.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::tooltip::Tooltip;
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit_assets::IconName;

use crate::core::pdf::{Bitmap, Document, Target};
use crate::core::i18n::{t, tf};
use crate::core::synctex::{Area, SyncTex};

const MARGIN: f32 = 20.0;
const GAP: f32 = 14.0;
/// Píxeles por punto al 100 %.
const BASE: f32 = 96.0 / 72.0;

#[derive(Clone, Copy, PartialEq)]
enum Zoom {
    FitWidth,
    Factor(f32),
}

struct PageImage {
    image: Arc<RenderImage>,
    scale: f32,
    revision: u64,
}

pub enum ViewerEvent {
    GoToSource { file: PathBuf, line: u32 },
    Export,
}

pub struct Viewer {
    document: Option<Arc<Document>>,
    sync: Option<SyncTex>,
    revision: u64,
    images: HashMap<usize, PageImage>,
    zoom: Zoom,
    viewport: Bounds<Pixels>,
    scroll: ScrollHandle,
    /// Dónde quedó cada página en pantalla, para saber dónde se pulsa.
    page_bounds: Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>,
    highlight: Option<Area>,
    pending_reveal: Option<Area>,
    painting: Option<Task<()>>,
    highlight_task: Option<Task<()>>,
    page_input: Entity<InputState>,
    /// Desde dónde se siguió cada enlace: página y puntos dentro de ella.
    visited: Vec<(usize, f32)>,
    _subscription: Subscription,
}

impl EventEmitter<ViewerEvent> for Viewer {}

impl Viewer {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let page_input = cx.new(|cx| InputState::new(window, cx));
        let subscription = cx.subscribe_in(&page_input, window, |this, input, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                if let Ok(page) = input.read(cx).value().trim().parse::<usize>() {
                    this.go_to_page(page.clamp(1, this.page_count().max(1)) - 1, cx);
                }
                // Al soltar el foco vuelve a mostrar la página en la que se está.
                window.blur(cx);
                cx.notify();
            }
        });
        Self {
            document: None,
            sync: None,
            revision: 0,
            images: HashMap::new(),
            zoom: Zoom::FitWidth,
            viewport: Bounds::default(),
            scroll: ScrollHandle::new(),
            page_bounds: Rc::default(),
            highlight: None,
            pending_reveal: None,
            painting: None,
            highlight_task: None,
            page_input,
            visited: Vec::new(),
            _subscription: subscription,
        }
    }

    pub fn document(&self) -> Option<Arc<Document>> {
        self.document.clone()
    }

    pub fn has_document(&self) -> bool {
        self.document.is_some()
    }

    pub fn page_count(&self) -> usize {
        self.document.as_ref().map_or(0, |d| d.sizes.len())
    }

    /// Las imágenes antiguas siguen a la vista hasta que estén las nuevas: así no parpadea.
    pub fn show(&mut self, document: Arc<Document>, sync: Option<SyncTex>, cx: &mut Context<Self>) {
        self.revision += 1;
        let pages = document.sizes.len();
        self.document = Some(document);
        self.sync = sync;
        self.highlight = None;
        self.pending_reveal = None;
        self.forget(|page, _| page >= pages, cx);
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.document = None;
        self.sync = None;
        self.revision += 1;
        self.painting = None;
        self.zoom = Zoom::FitWidth;
        self.visited.clear();
        self.forget(|_, _| true, cx);
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn forget(&mut self, drop: impl Fn(usize, &PageImage) -> bool, cx: &mut Context<Self>) {
        let old: Vec<usize> = self.images.iter().filter(|(p, i)| drop(**p, i)).map(|(p, _)| *p).collect();
        for page in old {
            if let Some(gone) = self.images.remove(&page) {
                // Fuera del ciclo actual: la ventana puede estar dibujándose.
                cx.defer(move |cx| cx.drop_image(gone.image, None));
            }
        }
    }

    /// Lleva la vista al resultado de una línea del código y lo resalta un momento.
    pub fn reveal(&mut self, file: &std::path::Path, line: u32, cx: &mut Context<Self>) -> bool {
        let Some(area) = self.sync.as_ref().and_then(|s| s.area_of(file, line)) else { return false };
        if area.page >= self.page_count() {
            return false;
        }
        self.highlight = Some(area);
        self.pending_reveal = Some(area);
        self.highlight_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1800)).await;
            let _ = this.update(cx, |this, cx| {
                this.highlight = None;
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    /// Píxeles lógicos por punto PDF.
    fn scale(&self) -> f32 {
        match self.zoom {
            Zoom::Factor(f) => f * BASE,
            Zoom::FitWidth => {
                let widest = self.document.iter().flat_map(|d| &d.sizes).map(|s| s.0).fold(1.0, f32::max);
                ((f32::from(self.viewport.size.width) - 2.0 * MARGIN) / widest).clamp(0.1 * BASE, 4.0 * BASE)
            }
        }
    }

    pub fn zoom_by(&mut self, factor: f32, cx: &mut Context<Self>) {
        let old = self.scale();
        let new = (old / BASE * factor).clamp(0.25, 4.0);
        // Pasa por el 100 % exacto en vez de rondarlo.
        let new = if (new - 1.0).abs() < 0.04 { 1.0 } else { new };
        // Los márgenes no crecen con el zoom: se recuerda la página y a qué altura de ella se está.
        let middle = f32::from(self.viewport.size.height) / 2.0;
        let y = middle - f32::from(self.scroll.offset().y);
        let tops = self.page_tops(old);
        let page = tops.iter().rposition(|(top, _)| *top <= y).unwrap_or(0);
        let within = tops.get(page).map_or(0.0, |(top, height)| (y - top) / height.max(1.0));
        self.zoom = Zoom::Factor(new);
        // Se mantiene en su sitio lo que está en el centro de la vista.
        let ratio = new * BASE / old;
        let place = self.page_tops(new * BASE).get(page).map_or(0.0, |(top, height)| top + within * height);
        self.scroll.set_offset(point(self.scroll.offset().x * ratio, px((middle - place).min(0.0))));
        cx.notify();
    }

    fn fit(&mut self, cx: &mut Context<Self>) {
        self.zoom = Zoom::FitWidth;
        cx.notify();
    }

    fn page_tops(&self, scale: f32) -> Vec<(f32, f32)> {
        let mut y = MARGIN;
        let sizes = self.document.iter().flat_map(|d| &d.sizes);
        sizes
            .map(|(_, h)| {
                let top = y;
                y += h * scale + GAP;
                (top, h * scale)
            })
            .collect()
    }

    fn current_page(&self) -> usize {
        let scale = self.scale();
        let line = f32::from(self.viewport.size.height) * 0.4 - f32::from(self.scroll.offset().y);
        self.page_tops(scale).iter().rposition(|(top, _)| *top <= line).unwrap_or(0)
    }

    fn go_to_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if let Some((top, _)) = self.page_tops(self.scale()).get(page) {
            let x = self.scroll.offset().x;
            self.scroll.set_offset(point(x, px(MARGIN - GAP - top)));
            cx.notify();
        }
    }

    fn follow(&mut self, target: &Target, cx: &mut Context<Self>) {
        match target {
            Target::Web(url) => cx.open_url(url),
            Target::Place { page, y } => {
                let scale = self.scale();
                let top = -f32::from(self.scroll.offset().y);
                let tops = self.page_tops(scale);
                let here = tops.iter().rposition(|(t, _)| *t <= top).unwrap_or(0);
                if let Some((start, _)) = tops.get(here) {
                    self.visited.push((here, (top - start) / scale));
                }
                // Un poco de aire por encima del título.
                self.scroll_to(*page, (y - 14.0).max(-10.0), cx);
            }
        }
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some((page, y)) = self.visited.pop() {
            self.scroll_to(page, y, cx);
        }
    }

    /// Pone arriba del todo una altura de una página, en puntos.
    fn scroll_to(&mut self, page: usize, y: f32, cx: &mut Context<Self>) {
        let scale = self.scale();
        let tops = self.page_tops(scale);
        let Some((start, _)) = tops.get(page) else { return };
        let total = tops.last().map_or(0.0, |(t, h)| t + h + MARGIN);
        let limit = (total - f32::from(self.viewport.size.height)).max(0.0);
        let offset = (start + y * scale).clamp(0.0, limit);
        self.scroll.set_offset(point(self.scroll.offset().x, px(-offset)));
        cx.notify();
    }

    /// Dibuja en segundo plano lo que falte cerca de la vista.
    fn paint_missing(&mut self, visible: std::ops::Range<usize>, pixel_scale: f32, cx: &mut Context<Self>) {
        let Some(document) = self.document.clone() else { return };
        // Se guardan unas pocas páginas alrededor, menos cuanto más grandes; el resto serían cientos de megas.
        let (w, h) = document.sizes.get(visible.start).copied().unwrap_or((1.0, 1.0));
        let keep = if w * h * pixel_scale * pixel_scale > 8e6 { 1 } else { 4 };
        let (from, to) = (visible.start.saturating_sub(keep), visible.end + keep);
        self.forget(|page, _| page < from || page >= to, cx);
        if self.painting.is_some() {
            return;
        }
        let revision = self.revision;
        let near = visible.clone().chain(visible.end..(visible.end + 1).min(document.sizes.len()));
        let Some(page) = near.into_iter().find(|page| {
            self.images.get(page).is_none_or(|i| i.revision != revision || (i.scale - pixel_scale).abs() > 0.001)
        }) else {
            return;
        };
        let work = cx.background_executor().spawn(async move { document.render(page, pixel_scale) });
        self.painting = Some(cx.spawn(async move |this, cx| {
            let bitmap = work.await;
            let _ = this.update(cx, |this, cx| {
                this.painting = None;
                if this.revision == revision {
                    let bitmap = bitmap.unwrap_or(Bitmap { width: 1, height: 1, bgra: vec![255; 4] });
                    if let Some(image) = to_image(bitmap) {
                        let new = PageImage { image, scale: pixel_scale, revision };
                        if let Some(old) = this.images.insert(page, new) {
                            cx.defer(move |cx| cx.drop_image(old.image, None));
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    fn click(&mut self, page: usize, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(bounds) = self.page_bounds.borrow().get(&page).copied() else { return };
        let scale = self.scale();
        let local = position - bounds.origin;
        let (x, y) = (f32::from(local.x) / scale, f32::from(local.y) / scale);
        if let Some((file, line)) = self.sync.as_ref().and_then(|s| s.source_at(page, x, y)) {
            cx.emit(ViewerEvent::GoToSource { file: file.to_path_buf(), line });
        }
    }

    fn toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (page, pages) = (self.current_page(), self.page_count());
        let ready = self.has_document();
        let shown = (page + 1).to_string();
        if !self.page_input.focus_handle(cx).is_focused(window) && self.page_input.read(cx).value() != shown {
            self.page_input.update(cx, |input, cx| input.set_value(shown, window, cx));
        }
        let percent = (self.scale() / BASE * 100.0).round();
        h_flex()
            .h(px(38.))
            .flex_none()
            .px_2()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().sidebar_border)
            .bg(cx.theme().sidebar)
            .child(
                Button::new("page-prev")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronUp)
                    .tooltip(t("Página anterior"))
                    .disabled(!ready || page == 0)
                    .on_click(cx.listener(|this, _, _, cx| this.go_to_page(this.current_page().saturating_sub(1), cx))),
            )
            .child(
                Button::new("page-next")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronDown)
                    .tooltip(t("Página siguiente"))
                    .disabled(!ready || page + 1 >= pages)
                    .on_click(cx.listener(|this, _, _, cx| this.go_to_page(this.current_page() + 1, cx))),
            )
            .when(ready, |this| {
                this.child(div().w(px(44.)).flex_none().child(Input::new(&self.page_input).small())).child(
                    div()
                        .px_1()
                        .whitespace_nowrap()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(tf("de {}", &[&pages])),
                )
            })
            .when(!self.visited.is_empty(), |this| {
                this.child(
                    Button::new("volver")
                        .ghost()
                        .small()
                        .icon(IconName::Undo2)
                        .tooltip(t("Volver a donde estabas"))
                        .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                )
            })
            .child(div().flex_1())
            .child(
                Button::new("zoom-out")
                    .ghost()
                    .small()
                    .icon(IconName::Minus)
                    .tooltip(t("Alejar"))
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1.0 / 1.15, cx))),
            )
            .when(ready, |this| {
                this.child(
                    div()
                        .w(px(50.))
                        .whitespace_nowrap()
                        .text_center()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{percent} %")),
                )
            })
            .child(
                Button::new("zoom-in")
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .tooltip(t("Acercar"))
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1.15, cx))),
            )
            .child(
                Button::new("zoom-fit")
                    .ghost()
                    .small()
                    .icon(IconName::MoveHorizontal)
                    .tooltip(t("Ajustar al ancho"))
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, _, cx| this.fit(cx))),
            )
            .child(
                Button::new("export")
                    .small()
                    .outline()
                    .icon(IconName::Download)
                    .map(|this| {
                        if self.viewport.size.width > px(430.) || !ready {
                            this.label(t("Exportar PDF"))
                        } else {
                            this.tooltip(t("Exportar PDF"))
                        }
                    })
                    .disabled(!ready)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ViewerEvent::Export))),
            )
    }

    fn pages(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(document) = self.document.clone() else { return div().into_any_element() };
        let scale = self.scale();
        let tops = self.page_tops(scale);
        let measured = self.viewport.size.width > px(1.);

        if measured {
            if let Some(area) = self.pending_reveal.take() {
                let y = tops[area.page].0 + (area.y + area.height / 2.0) * scale;
                let view = f32::from(self.viewport.size.height);
                let total = tops.last().map_or(0.0, |(t, h)| t + h + MARGIN);
                let offset = (y - view * 0.4).clamp(0.0, (total - view).max(0.0));
                self.scroll.set_offset(point(self.scroll.offset().x, px(-offset)));
            }
            let view_top = -f32::from(self.scroll.offset().y);
            let view_bottom = view_top + f32::from(self.viewport.size.height);
            let first = tops.iter().position(|(t, h)| t + h >= view_top).unwrap_or(0);
            let last = tops.iter().rposition(|(t, _)| *t <= view_bottom).map_or(first + 1, |i| i + 1);
            self.paint_missing(first..last.max(first + 1), scale * window.scale_factor(), cx);
        }

        // Solo se montan las páginas cercanas; las demás son un hueco de su mismo tamaño.
        let view_top = -f32::from(self.scroll.offset().y);
        let height = f32::from(self.viewport.size.height).max(1.0);
        let near = move |(top, h): (f32, f32)| top + h >= view_top - height && top <= view_top + 2.0 * height;
        self.page_bounds.borrow_mut().retain(|page, _| tops.get(*page).is_some_and(|t| near(*t)));

        let accent = cx.theme().primary;
        let mut column = v_flex().items_center().gap(px(GAP)).py(px(MARGIN)).px(px(MARGIN)).min_w_full();
        for (page, (w, h)) in document.sizes.iter().enumerate() {
            if !near(tops[page]) {
                column = column.child(div().flex_none().w(px(w * scale)).h(px(h * scale)));
                continue;
            }
            let bounds = self.page_bounds.clone();
            let highlight = self.highlight.filter(|a| a.page == page);
            column = column.child(
                div()
                    .id(("page", page))
                    .relative()
                    .flex_none()
                    .w(px(w * scale))
                    .h(px(h * scale))
                    .bg(white())
                    .shadow_md()
                    .child(
                        canvas(move |b, _, _| { bounds.borrow_mut().insert(page, b); }, |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .when_some(self.images.get(&page), |this, i| {
                        this.child(img(i.image.clone()).absolute().top_0().left_0().size_full())
                    })
                    .children(document.links(page).iter().enumerate().map(|(ix, link)| {
                        let target = link.target.clone();
                        let tip = match &target {
                            Target::Web(url) => url.clone(),
                            Target::Place { page, .. } => tf("Ir a la página {}", &[&(page + 1)]),
                        };
                        div()
                            .id(("enlace", ix))
                            .absolute()
                            .left(px(link.x * scale))
                            .top(px(link.y * scale))
                            .w(px(link.width * scale))
                            .h(px(link.height * scale))
                            .rounded(px(2.))
                            .cursor_pointer()
                            .hover(|s| s.bg(accent.opacity(0.18)))
                            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.follow(&target, cx);
                            }))
                    }))
                    .when_some(highlight, |this, a| {
                        this.child(
                            div()
                                .absolute()
                                .left(px(a.x * scale - 4.))
                                .top(px(a.y * scale - 3.))
                                .w(px(a.width * scale + 8.))
                                .h(px(a.height * scale + 6.))
                                .rounded(px(3.))
                                .bg(accent.opacity(0.28)),
                        )
                    })
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        if event.click_count() == 2 {
                            this.click(page, event.position(), cx);
                        }
                    })),
            );
        }
        column.into_any_element()
    }
}

fn to_image(bitmap: Bitmap) -> Option<Arc<RenderImage>> {
    let buffer = image::RgbaImage::from_raw(bitmap.width, bitmap.height, bitmap.bgra)?;
    Some(Arc::new(RenderImage::new(smallvec::smallvec![image::Frame::new(buffer)])))
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pages = self.pages(window, cx);
        let this = cx.entity().downgrade();
        v_flex().size_full().child(self.toolbar(window, cx)).child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .bg(cx.theme().muted)
                .when(super::theme::look(cx).blocks, |this| {
                    let stripes = pattern_slash(cx.theme().sidebar_border, 1.0, 7.0);
                    this.child(div().absolute().size_full().bg(stripes))
                })
                .child(
                    canvas(
                        move |bounds, window, cx| {
                            // El ancho solo se conoce al maquetar; si cambia, se dibuja otra vez.
                            let this = this.clone();
                            window.defer(cx, move |_, cx| {
                                let _ = this.update(cx, |this, cx| {
                                    if this.viewport.size != bounds.size {
                                        this.viewport = bounds;
                                        cx.notify();
                                    }
                                });
                            });
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .child(
                    div()
                        .id("pdf-scroll")
                        .size_full()
                        .overflow_scroll()
                        .track_scroll(&self.scroll)
                        .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                            if event.modifiers.secondary(cx) {
                                let delta = event.delta.pixel_delta(window.line_height()).y;
                                if delta != px(0.) {
                                    this.zoom_by(if delta > px(0.) { 1.1 } else { 1.0 / 1.1 }, cx);
                                }
                                cx.stop_propagation();
                            } else {
                                cx.notify();
                            }
                        }))
                        .child(pages),
                )
                .vertical_scrollbar(&self.scroll),
        )
    }
}
