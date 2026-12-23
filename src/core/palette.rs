//! Qué acciones encajan con lo que se escribe en el buscador.

use super::project::slug;

/// Cuanto más bajo, mejor encaja; `None` si falta alguna palabra. Da igual el orden, las tildes y las mayúsculas.
pub fn score(label: &str, extra: &str, query: &str) -> Option<usize> {
    let (label, extra) = (slug(label), slug(extra));
    let mut total = 0;
    for word in slug(query).split('-').filter(|w| !w.is_empty()) {
        total += match (label.find(word), extra.find(word)) {
            (Some(0), _) => 0,
            (Some(at), _) if label[..at].ends_with('-') => 1,
            (Some(_), _) => 3,
            (None, Some(at)) if at == 0 || extra[..at].ends_with('-') => 4,
            (None, Some(_)) => 6,
            _ => return None,
        };
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_by_any_word() {
        assert_eq!(score("Lista numerada", "", "num"), Some(1));
        assert_eq!(score("Ecuación centrada", "fórmula", "ecuacion"), Some(0));
        assert_eq!(score("Ecuación centrada", "fórmula", "formula"), Some(4));
        assert_eq!(score("capitulo-dos.tex", "", "dos cap"), Some(1));
        assert_eq!(score("Tabla", "", "tabla x"), None);
        assert!(score("Exportar PDF", "", "pdf") > score("PDF", "", "pdf"));
        assert_eq!(score("Lo que sea", "", "  "), Some(0));
    }
}
