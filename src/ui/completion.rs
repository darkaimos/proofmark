//! Une el autocompletado de `core::complete` con el editor.

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::Result;
use gpui::*;
use gpui_component::RopeExt as _;
use gpui_component::input::{
    AutoClosingPair, BracketPair, CompletionProvider, Rope, language_config::LanguageConfig, set_language_config,
};
use lsp_types::{CompletionContext, CompletionItem, CompletionResponse, CompletionTextEdit, Range, TextEdit};

use crate::core::complete::{Index, suggest};
use crate::core::fragments::{self, Fragment};

pub const LANGUAGE: &str = "latex";

pub fn init(cx: &mut App) {
    // Sin comillas ni apóstrofos: en prosa cerrarlos solos molesta más que ayuda.
    let pairs = [("{", "}"), ("[", "]"), ("(", ")")];
    // Las parejas con barra van aparte: `\\(` se cierra con `\\)`, no con `)`.
    let closing = [
        ("\\left(", "\\right)"),
        ("\\left[", "\\right]"),
        ("\\(", "\\)"),
        ("\\[", "\\]"),
        ("\\{", "\\}"),
        ("{", "}"),
        ("[", "]"),
        ("(", ")"),
        ("$", "$"),
    ];
    set_language_config(
        LANGUAGE,
        LanguageConfig::default()
            .brackets(pairs.map(|(a, b)| BracketPair::new(a, b)))
            .auto_closing_pairs(closing.map(|(a, b)| AutoClosingPair::new(a, b))),
        cx,
    );
}

/// Textos ofrecidos cuyo cursor no va al final, con lo que hay que retroceder.
pub type Offered = Rc<RefCell<Vec<(String, usize)>>>;

pub struct LatexCompletion {
    pub index: Rc<RefCell<Index>>,
    pub offered: Offered,
    pub fragments: Rc<RefCell<Vec<Fragment>>>,
}

impl CompletionProvider for LatexCompletion {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        _: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let source = text.to_string();
        let found = suggest(&source, offset, &self.index.borrow()).or_else(|| fragments::suggest(&source, offset, &self.fragments.borrow()));
        let items = match found {
            Some((start, items)) => {
                *self.offered.borrow_mut() =
                    items.iter().filter(|i| i.caret_back > 0).map(|i| (i.insert.clone(), i.caret_back)).collect();
                let range = Range { start: text.offset_to_position(start), end: text.offset_to_position(offset) };
                items
                    .into_iter()
                    .map(|item| CompletionItem {
                        label: item.label,
                        detail: (!item.detail.is_empty()).then_some(item.detail),
                        text_edit: Some(CompletionTextEdit::Edit(TextEdit { range, new_text: item.insert })),
                        ..Default::default()
                    })
                    .collect()
            }
            None => {
                self.offered.borrow_mut().clear();
                Vec::new()
            }
        };
        Task::ready(Ok(CompletionResponse::Array(items)))
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        // Al borrar (texto vacío) también se vuelve a preguntar, para cerrar el menú.
        new_text.chars().count() <= 2 && !new_text.contains('\n')
    }
}

/// Dónde debe quedar el cursor si lo que hay justo antes es una sugerencia recién aceptada.
pub fn caret_after_accept(text: &Rope, cursor: usize, offered: &Offered) -> Option<usize> {
    let hit = offered.borrow().iter().find_map(|(inserted, back)| {
        let start = cursor.checked_sub(inserted.len())?;
        (text.is_char_boundary(start) && text.slice(start..cursor) == inserted.as_str()).then(|| cursor - back)
    })?;
    offered.borrow_mut().clear();
    Some(hit)
}
