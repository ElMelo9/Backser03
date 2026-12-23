fn main() {
    let c = slint_build::CompilerConfiguration::new()
        .with_style("fluent-light".into())
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config("ui/principal.slint", c).unwrap();
    iconos();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set("ProductName", "CaronteSync").set("FileDescription", "CaronteSync").set_icon("iconos/caronte.ico").set_language(0x0C0A);
        if let Err(e) = r.compile() {
            println!("cargo:warning=sin datos de versión: {e}");
        }
    }
}

/// Tabla con todos los cuadros del icono junto al reloj: (nombre, cuadro, tamaño, PNG).
fn iconos() {
    println!("cargo:rerun-if-changed=iconos/bandeja");
    let mut t = String::from("pub const CUADROS: &[(&str, usize, i32, &[u8])] = &[\n");
    for e in std::fs::read_dir("iconos/bandeja").unwrap().flatten() {
        let ruta = std::fs::canonicalize(e.path()).unwrap();
        let n = ruta.file_stem().unwrap().to_string_lossy().into_owned();
        let p: Vec<&str> = n.split('_').collect();
        t += &format!("({:?}, {}, {}, include_bytes!({:?})),\n", p[0], p[1], p[2], ruta);
    }
    let salida = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("cuadros.rs");
    std::fs::write(salida, t + "];\n").unwrap();
}
