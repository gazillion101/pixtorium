// Embed the Windows icon and version information in the executable.
fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/appicon/pixtorium.ico");
        res.set("ProductName", "Pixtorium");
        res.set("FileDescription", "Pixtorium image editor");
        res.set(
            "LegalCopyright",
            "© 2026 Igor Plotnikov",
        );
        if let Err(e) = res.compile() {
            println!("cargo:warning=icon not embedded: {e}");
        }
    }
}
