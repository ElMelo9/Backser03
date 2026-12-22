fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set("ProductName", "CaronteSync").set("FileDescription", "Servicio de copias de CaronteSync")
            .set_icon("../ventana/iconos/caronte.ico").set_language(0x0C0A);
        if let Err(e) = r.compile() {
            println!("cargo:warning=sin datos de versión: {e}");
        }
    }
}
