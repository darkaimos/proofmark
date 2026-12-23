#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    proofmark::core::settings::adopt_old_name();
    // `proofmark carpeta` o `proofmark documento.tex` abre directamente ese proyecto.
    let open = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    proofmark::ui::run(open);
}
