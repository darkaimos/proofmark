#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `tinta carpeta` o `tinta documento.tex` abre directamente ese proyecto.
    let open = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    tinta::ui::run(open);
}
