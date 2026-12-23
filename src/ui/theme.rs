//! Los temas. Además de los colores, dos cambian la forma: «Consola», con los paneles separados como
//! ventanas en mosaico, y «Neón», de bloques planos y etiquetas industriales.

use std::borrow::Cow;

use gpui::prelude::FluentBuilder as _;
use gpui::*;
use gpui_component::{ActiveTheme as _, StyledExt as _, Theme, ThemeMode, ThemeRegistry};

use crate::core::settings::ThemeChoice;

/// Lo que un tema decide y no es un color.
#[derive(Clone, Copy)]
pub struct Look {
    pub theme: ThemeChoice,
    /// Cada panel con su borde y un hueco alrededor.
    pub tiles: bool,
    /// Etiquetas en mayúsculas y de ancho fijo, y lo elegido en un bloque de color.
    pub blocks: bool,
}

impl Global for Look {}

pub fn look(cx: &App) -> Look {
    cx.try_global::<Look>().copied().unwrap_or(Look { theme: ThemeChoice::Dark, tiles: false, blocks: false })
}

pub fn init(cx: &mut App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!("../../assets/fuentes/JetBrainsMonoNL-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fuentes/JetBrainsMonoNL-Bold.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fuentes/JetBrainsMonoNL-Italic.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fuentes/JetBrainsMonoNL-BoldItalic.ttf")),
    ];
    // Si fallara, se usa la letra de ancho fijo del sistema.
    let _ = cx.text_system().add_fonts(fonts);
    ThemeRegistry::global_mut(cx)
        .load_themes_from_str(include_str!("themes.json"))
        .expect("los temas incluidos son válidos");
}

pub fn apply(choice: ThemeChoice, cx: &mut App) {
    let name = match choice {
        ThemeChoice::Dark => "Proofmark",
        ThemeChoice::Light => "Papel",
        ThemeChoice::Console => "Consola",
        ThemeChoice::Neon => "Neón",
    };
    let Some(config) = ThemeRegistry::global(cx).themes().get(name).cloned() else { return };
    cx.set_global(Look { theme: choice, tiles: choice == ThemeChoice::Console, blocks: choice == ThemeChoice::Neon });
    Theme::global_mut(cx).apply_config(&config);
    Theme::change(if choice == ThemeChoice::Light { ThemeMode::Light } else { ThemeMode::Dark }, None, cx);
}

/// Un panel: con los temas normales, tal cual; en mosaico, como una ventana con su borde.
pub fn tile(content: impl IntoElement, active: bool, cx: &App) -> AnyElement {
    if !look(cx).tiles {
        return content.into_any_element();
    }
    let theme = cx.theme();
    div()
        .size_full()
        .p(px(4.))
        .bg(theme.title_bar)
        .child(
            div()
                .size_full()
                .overflow_hidden()
                .border_1()
                .border_color(if active { theme.primary } else { theme.sidebar_border })
                .child(content),
        )
        .into_any_element()
}

/// El título de una sección.
pub fn heading(text: &str, cx: &App) -> Div {
    let theme = cx.theme();
    let blocks = look(cx).blocks;
    div()
        .text_xs()
        .font_semibold()
        .text_color(theme.muted_foreground)
        .when(blocks, |this| this.font_family(theme.mono_font_family.clone()))
        .child(if blocks { text.to_uppercase() } else { text.to_string() })
}
