//! El icono de la app con los colores y la forma de cada tema.

use std::sync::Arc;

use gpui::*;

use super::theme::look;
use crate::core::settings::ThemeChoice;

/// Fondo arriba y abajo, borde, barra invertida, P y radio de las esquinas.
fn colors(theme: ThemeChoice) -> [&'static str; 6] {
    match theme {
        ThemeChoice::Dark => ["#2d2d36", "#141418", "#4a4a55", "#ab95f5", "#f4f3f8", "108"],
        ThemeChoice::Light => ["#ffffff", "#f1ede6", "#cfc8bb", "#6d4fc7", "#29243a", "108"],
        ThemeChoice::Console => ["#1f2335", "#1a1b26", "#7aa2f7", "#7aa2f7", "#c0caf5", "0"],
        ThemeChoice::Neon => ["#c8ff1f", "#c8ff1f", "#c8ff1f", "#0b0c0c", "#0b0c0c", "0"],
    }
}

/// `size` en píxeles de pantalla: así se dibuja justo a su tamaño y sale nítido.
fn svg(theme: ThemeChoice, size: u32) -> String {
    let [top, bottom, edge, slash, letter, radius] = colors(theme);
    // En pequeño, el dibujo ocupa más.
    let zoom = if size <= 48 { 1.24 } else { 1.0 };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 512 512">
<defs><linearGradient id="f" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{top}"/><stop offset="1" stop-color="{bottom}"/></linearGradient></defs>
<rect x="22" y="22" width="468" height="468" rx="{radius}" fill="url(#f)" stroke="{edge}" stroke-width="12"/>
<g transform="translate(256 256) scale({zoom}) translate(-256 -256)">
<path fill="{slash}" d="M112 112H184L270.4 400H198.4Z"/>
<path fill="{letter}" d="M212 112H306A94 94 0 0 1 306 300H268.4L249.8 238H306A32 32 0 0 0 306 174H230.6Z"/>
</g></svg>"##
    )
}

pub fn view(size: f32, window: &Window, cx: &App) -> Img {
    let pixels = (size * window.scale_factor()).round().max(8.0) as u32;
    let image = Image::from_bytes(ImageFormat::Svg, svg(look(cx).theme, pixels).into_bytes());
    img(Arc::new(image)).size(px(size)).flex_none()
}

/// En Windows, también el icono de la ventana y de la barra de tareas mientras la app está abierta.
#[cfg(not(windows))]
pub fn taskbar(_: &Window, _: ThemeChoice) {}

#[cfg(windows)]
pub fn taskbar(window: &Window, theme: ThemeChoice) {
    use std::cell::Cell;

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateIconFromResourceEx(bits: *const u8, size: u32, icon: i32, version: u32, w: i32, h: i32, flags: u32) -> isize;
        fn DestroyIcon(icon: isize) -> i32;
        fn PostMessageW(window: isize, message: u32, wparam: usize, lparam: isize) -> i32;
    }
    const WM_SETICON: u32 = 0x0080;
    const VERSION: u32 = 0x0003_0000;

    thread_local! {
        static NOW: Cell<Option<ThemeChoice>> = const { Cell::new(None) };
        /// Los penúltimos ya no los usa nadie; los últimos quizá aún no se hayan cambiado.
        static OLD: Cell<[isize; 4]> = const { Cell::new([0; 4]) };
    }
    if NOW.get() == Some(theme) {
        return;
    }
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
    NOW.set(Some(theme));
    let (small, big): (&[u8], &[u8]) = match theme {
        ThemeChoice::Dark => (include_bytes!("../../assets/iconos/oscuro-32.png"), include_bytes!("../../assets/iconos/oscuro-64.png")),
        ThemeChoice::Light => (include_bytes!("../../assets/iconos/claro-32.png"), include_bytes!("../../assets/iconos/claro-64.png")),
        ThemeChoice::Console => (include_bytes!("../../assets/iconos/consola-32.png"), include_bytes!("../../assets/iconos/consola-64.png")),
        ThemeChoice::Neon => (include_bytes!("../../assets/iconos/neon-32.png"), include_bytes!("../../assets/iconos/neon-64.png")),
    };
    // SAFETY: los PNG viven todo el programa, sus tamaños son los suyos y la ventana es la que se dibuja.
    // Se envía sin esperar, porque ahora mismo la ventana está ocupada.
    unsafe {
        let make = |png: &[u8], side| CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1, VERSION, side, side, 0);
        let (small, big) = (make(small, 32), make(big, 64));
        for (kind, icon) in [(0, small), (1, big)] {
            if icon != 0 {
                PostMessageW(handle.hwnd.get(), WM_SETICON, kind, icon);
            }
        }
        let [a, b, c, d] = OLD.replace([small, big, 0, 0]);
        let _ = [c, d].map(|icon| if icon != 0 { DestroyIcon(icon) } else { 0 });
        OLD.set([small, big, a, b]);
    }
}

#[cfg(test)]
mod tests {
    use super::{ThemeChoice, svg};

    /// `PROOFMARK_ICONOS=1 cargo test icons` vuelve a escribir los SVG de `assets/iconos`.
    #[test]
    fn icons_match_the_themes() {
        for (name, theme) in [("oscuro", ThemeChoice::Dark), ("claro", ThemeChoice::Light), ("consola", ThemeChoice::Console), ("neon", ThemeChoice::Neon)] {
            for size in [32, 64] {
                let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("assets/iconos/{name}-{size}.svg"));
                if std::env::var_os("PROOFMARK_ICONOS").is_some() {
                    std::fs::write(&file, svg(theme, size)).unwrap();
                }
                assert_eq!(std::fs::read_to_string(&file).unwrap_or_default(), svg(theme, size), "{name}");
            }
        }
    }
}
