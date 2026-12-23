//! Pone el icono y los datos de versión en el .exe de Windows.

fn main() {
    println!("cargo:rerun-if-changed=assets/proofmark.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    // GPUI busca el icono de la ventana con el número 1.
    resource.set_icon_with_id("assets/proofmark.ico", "1");
    resource.set("ProductName", "Proofmark");
    resource.set("FileDescription", "Proofmark");
    resource.set("LegalCopyright", "MIT");
    resource.compile().expect("no se pudo incluir el icono");
}
