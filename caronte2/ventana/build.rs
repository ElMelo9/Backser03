fn main() {
    let c = slint_build::CompilerConfiguration::new()
        .with_style("fluent-light".into())
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config("ui/principal.slint", c).unwrap();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set("ProductName", "CaronteSync").set("FileDescription", "CaronteSync").set_icon("iconos/caronte.ico").set_language(0x0C0A);
        if let Err(e) = r.compile() {
            println!("cargo:warning=sin datos de versión: {e}");
        }
    }
}
