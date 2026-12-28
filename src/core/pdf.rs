//! Dibuja las páginas del PDF en CPU, sin librerías externas.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use anyhow::{Result, anyhow};
use hayro::hayro_interpret::font::GlyphRun;
use hayro::hayro_interpret::util::RectExt as _;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache,
    InterpreterSettings, SoftMask, interpret_page,
};
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, String as PdfString};
use hayro::hayro_syntax::page::Rotation;
use hayro::vello_cpu::kurbo::{Affine, BezPath};
use hayro::{PixmapSettings, RenderCache, RenderSettings};

use super::i18n::{t, tf};

/// Límite de lado: más allá las tarjetas gráficas no admiten la textura.
const MAX_SIDE: f32 = 8000.0;
/// Un póster A0 muy ampliado ocuparía más de un giga; pasado este tamaño (unos 100 MB) se estira la imagen.
const MAX_PIXELS: f32 = 24e6;

pub struct Document {
    pdf: Pdf,
    /// Ancho y alto de cada página en puntos.
    pub sizes: Vec<(f32, f32)>,
    links: OnceLock<Vec<Vec<Link>>>,
}

/// Una zona del PDF que lleva a otro sitio. En puntos, desde arriba a la izquierda.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub target: Target,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Página y altura dentro de ella.
    Place { page: usize, y: f32 },
    Web(String),
}

/// Una imagen tal como sale en la página, en puntos.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub page: usize,
    pub pixels: (u32, u32),
    pub width: f32,
    pub height: f32,
    /// Puntos por pulgada, en el sentido en que menos tiene.
    pub density: f32,
}

pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    /// BGRA, que es lo que espera GPUI.
    pub bgra: Vec<u8>,
}

impl Document {
    pub fn open(bytes: Vec<u8>) -> Result<Arc<Self>> {
        let (pdf, sizes) = guarded(|| {
            let pdf = Pdf::new(bytes).map_err(|e| anyhow!(tf("no se pudo abrir el PDF: {}", &[&format!("{e:?}")])))?;
            let sizes: Vec<_> = pdf.pages().iter().map(|p| p.render_dimensions()).collect();
            anyhow::Ok((pdf, sizes))
        })
        .ok_or_else(|| anyhow!(t("no se pudo interpretar el PDF")))??;
        if sizes.is_empty() {
            return Err(anyhow!(t("el PDF no tiene páginas")));
        }
        let document = Arc::new(Self { pdf, sizes, links: OnceLock::new() });
        // Ya, que esto corre en segundo plano y dibujar no.
        document.links(0);
        Ok(document)
    }

    pub fn render(&self, page: usize, scale: f32) -> Option<Bitmap> {
        guarded(|| self.draw(page, scale)).flatten()
    }

    /// Los enlaces de una página: el índice, las citas y las direcciones web.
    pub fn links(&self, page: usize) -> &[Link] {
        let all = self.links.get_or_init(|| guarded(|| self.find_links()).unwrap_or_default());
        all.get(page).map_or(&[], |l| l.as_slice())
    }

    fn find_links(&self) -> Vec<Vec<Link>> {
        let pages = self.pdf.pages();
        let numbers: HashMap<_, usize> =
            pages.iter().enumerate().filter_map(|(ix, p)| Some((p.raw().obj_id()?, ix))).collect();
        let named = self.named_places();
        let place = |dest: &Object| -> Option<Target> {
            let array = match dest {
                Object::Array(a) => a.clone(),
                Object::Dict(d) => d.get::<Array>("D")?,
                Object::String(s) => named.get(s.as_bytes())?.clone(),
                Object::Name(n) => named.get(n.as_ref())?.clone(),
                _ => return None,
            };
            let mut parts = array.raw_iter();
            let MaybeRef::Ref(id) = parts.next()? else { return None };
            let page = *numbers.get(&id.into())?;
            // [página /XYZ x y zoom] o [página /FitH y]; sin altura, el principio de la página.
            let rest: Vec<Object> = array.iter::<Object>().skip(1).collect();
            let kind = rest.first().cloned().and_then(Object::into_name);
            let at = if kind.is_some_and(|k| k.as_ref() == b"XYZ") { 2 } else { 1 };
            let top = rest.get(at).cloned().and_then(Object::into_f32);
            let crop = pages[page].intersected_crop_box();
            Some(Target::Place { page, y: top.map_or(0.0, |y| (crop.y1 as f32 - y).max(0.0)) })
        };
        pages
            .iter()
            .map(|page| {
                let mut out = Vec::new();
                if !matches!(page.rotation(), Rotation::None) {
                    return out;
                }
                let crop = page.intersected_crop_box();
                let notes = page.raw().get::<Array>("Annots");
                for note in notes.iter().flat_map(|a| a.filter_iter::<Dict>()) {
                    if note.get::<Name>("Subtype").is_none_or(|n| n.as_ref() != b"Link") {
                        continue;
                    }
                    let target = match note.get::<Dict>("A") {
                        Some(action) => match action.get::<Name>("S").as_ref().map(|n| n.as_ref()) {
                            Some(b"URI") => action
                                .get::<PdfString>("URI")
                                .map(|u| String::from_utf8_lossy(u.as_bytes()).into_owned())
                                // Un PDF ajeno no puede abrir programas ni archivos del equipo.
                                .filter(|u| ["http://", "https://", "mailto:"].iter().any(|p| u.to_lowercase().starts_with(p)))
                                .map(Target::Web),
                            Some(b"GoTo") => action.get::<Object>("D").and_then(|d| place(&d)),
                            _ => None,
                        },
                        None => note.get::<Object>("Dest").and_then(|d| place(&d)),
                    };
                    let rect: Vec<f32> = note.get::<Array>("Rect").iter().flat_map(|r| r.iter::<f32>()).collect();
                    if let (Some(target), &[x0, y0, x1, y1]) = (target, rect.as_slice()) {
                        out.push(Link {
                            x: x0.min(x1) - crop.x0 as f32,
                            y: crop.y1 as f32 - y0.max(y1),
                            width: (x1 - x0).abs(),
                            height: (y1 - y0).abs(),
                            target,
                        });
                    }
                }
                out
            })
            .collect()
    }

    /// Los destinos con nombre, que es como los escribe hyperref.
    fn named_places(&self) -> HashMap<Vec<u8>, Array<'_>> {
        fn array<'a>(object: Object<'a>) -> Option<Array<'a>> {
            match object {
                Object::Array(a) => Some(a),
                Object::Dict(d) => d.get::<Array>("D"),
                _ => None,
            }
        }
        let mut out = HashMap::new();
        let xref = self.pdf.xref();
        let Some(root) = xref.get::<Dict>(xref.root_id()) else { return out };
        if let Some(old) = root.get::<Dict>("Dests") {
            for name in old.keys() {
                if let Some(place) = old.get::<Object>(name.as_ref()).and_then(array) {
                    out.insert(name.as_ref().to_vec(), place);
                }
            }
        }
        let mut pending: Vec<Dict> = root.get::<Dict>("Names").and_then(|n| n.get::<Dict>("Dests")).into_iter().collect();
        let mut visited = 0;
        while let Some(node) = pending.pop() {
            visited += 1;
            if visited > 100_000 {
                break;
            }
            pending.extend(node.get::<Array>("Kids").iter().flat_map(|k| k.filter_iter::<Dict>()));
            let names: Vec<Object> = node.get::<Array>("Names").iter().flat_map(|n| n.iter::<Object>()).collect();
            for pair in names.chunks_exact(2) {
                if let (Object::String(name), Some(place)) = (&pair[0], array(pair[1].clone())) {
                    out.insert(name.as_bytes().to_vec(), place);
                }
            }
        }
        out
    }

    /// Las fotos e imágenes del documento. Los dibujos vectoriales no cuentan.
    pub fn pictures(&self) -> Vec<Picture> {
        (0..self.sizes.len()).flat_map(|page| guarded(|| self.page_pictures(page)).unwrap_or_default()).collect()
    }

    fn page_pictures(&self, number: usize) -> Vec<Picture> {
        let page = &self.pdf.pages()[number];
        let area = page.intersected_crop_box().to_kurbo();
        let cache = InterpreterCache::new();
        let mut context = Context::new(Affine::IDENTITY, area, &cache, page.xref(), InterpreterSettings::default());
        let mut collector = Collector { page: number, found: Vec::new() };
        interpret_page(page, &mut context, &mut collector);
        collector.found
    }

    fn draw(&self, page: usize, scale: f32) -> Option<Bitmap> {
        let page = self.pdf.pages().get(page)?;
        let (w, h) = page.render_dimensions();
        let scale = scale.min(MAX_SIDE / w.max(h)).min((MAX_PIXELS / (w * h)).sqrt());
        let pixmap = hayro::render(
            page,
            &RenderCache::new(),
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: hayro::vello_cpu::color::palette::css::WHITE },
        );
        let (width, height) = (pixmap.width() as u32, pixmap.height() as u32);
        let mut bgra = pixmap.data_as_u8_slice().to_vec();
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        Some(Bitmap { width, height, bgra })
    }
}

/// Recorre una página sin dibujarla y apunta sus imágenes.
struct Collector {
    page: usize,
    found: Vec<Picture>,
}

impl<'a> Device<'a> for Collector {
    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        let Image::Raster(image) = image else { return };
        let pixels = (image.width(), image.height());
        let [a, b, c, d, ..] = props.transform.as_coeffs();
        let (x, y) = (a.hypot(b) as f32, c.hypot(d) as f32);
        if x > 0.0 && y > 0.0 {
            let (width, height) = (x * pixels.0 as f32, y * pixels.1 as f32);
            self.found.push(Picture { page: self.page, pixels, width, height, density: 72.0 / x.max(y) });
        }
    }
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_glyph_run(&mut self, _: &GlyphRun<'_, 'a>, _: DrawProps<'a>, _: &DrawMode) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// Un gráfico incrustado defectuoso puede hacer fallar al intérprete: se queda sin dibujar y ya.
fn guarded<T>(work: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).ok()
}
