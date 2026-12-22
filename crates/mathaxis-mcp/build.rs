//! Metadatos e icono del ejecutable en Windows.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    #[cfg(windows)]
    {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("../../assets/icon.ico")
            .set("ProductName", "MathAxis")
            .set("FileDescription", "MathAxis — Puente MCP stdio")
            .set("CompanyName", "Miguel Serra Cortés")
            .set("LegalCopyright", "Copyright (c) 2026 Miguel Serra Cortés");
        // Solo en este ejecutable: un recurso de versión repetido no enlaza.
        r.compile_for("mathaxis-mcp")
            .expect("no se pudieron incrustar los recursos");
    }
}
