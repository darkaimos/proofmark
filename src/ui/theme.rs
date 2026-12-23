//! Dos temas: «Proofmark» (oscuro) y «Papel» (claro).

use gpui::App;
use gpui_component::{Theme, ThemeMode, ThemeRegistry};

pub fn init(cx: &mut App) {
    ThemeRegistry::global_mut(cx)
        .load_themes_from_str(include_str!("themes.json"))
        .expect("los temas incluidos son válidos");
}

pub fn apply(dark: bool, cx: &mut App) {
    let name = if dark { "Proofmark" } else { "Papel" };
    let Some(config) = ThemeRegistry::global(cx).themes().get(name).cloned() else { return };
    Theme::global_mut(cx).apply_config(&config);
    Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
}
