//! Dibuja las páginas del PDF en CPU, sin librerías externas.

use std::sync::Arc;

use anyhow::{Result, anyhow};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

use super::i18n::{t, tf};

/// Límite de lado: más allá las tarjetas gráficas no admiten la textura.
const MAX_SIDE: f32 = 8000.0;

pub struct Document {
    pdf: Pdf,
    /// Ancho y alto de cada página en puntos.
    pub sizes: Vec<(f32, f32)>,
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
        Ok(Arc::new(Self { pdf, sizes }))
    }

    pub fn render(&self, page: usize, scale: f32) -> Option<Bitmap> {
        guarded(|| self.draw(page, scale)).flatten()
    }

    fn draw(&self, page: usize, scale: f32) -> Option<Bitmap> {
        let page = self.pdf.pages().get(page)?;
        let (w, h) = page.render_dimensions();
        let scale = scale.min(MAX_SIDE / w.max(h));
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

/// Un gráfico incrustado defectuoso puede hacer fallar al intérprete: se queda sin dibujar y ya.
fn guarded<T>(work: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).ok()
}
