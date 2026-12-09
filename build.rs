// Embed the Windows icon and version information in the executable, and
// the translations (locales/*.po) without what only translators read.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=locales");
    println!("cargo:rerun-if-changed=assets/fonts");
    println!("cargo:rerun-if-changed=assets/appicon/pixtorium.ico");
    compact_translations();
    font_hashes();
    // OM-35: CoreML is part of every Apple-silicon Mac build, and of any
    // build made with `gpu-coreml`.
    println!("cargo:rustc-check-cfg=cfg(coreml)");
    let target = |k: &str| std::env::var(format!("CARGO_CFG_TARGET_{k}")).unwrap_or_default();
    if std::env::var_os("CARGO_FEATURE_GPU_COREML").is_some()
        || (target("OS") == "macos" && target("ARCH") == "aarch64")
    {
        println!("cargo:rustc-cfg=coreml");
    }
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

/// LC-8: each `locales/<tag>.po` as the program reads it, in `OUT_DIR`:
/// the header and the translated messages only; comments, source
/// references, untranslated and obsolete messages left out (in the web
/// app every byte is downloaded).
fn compact_translations() {
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    for tag in ["es", "ru", "fr", "de", "it", "ar", "zh-Hans", "ja"] {
        let text = std::fs::read_to_string(format!("locales/{tag}.po")).unwrap_or_default();
        let mut kept = String::new();
        // Messages are separated by blank lines.
        for block in text.replace("\r\n", "\n").split("\n\n") {
            let lines: Vec<&str> = block
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && (!l.starts_with('#') || l.starts_with("#,")))
                .collect();
            let header =
                lines.contains(&"msgid \"\"") && !lines.iter().any(|l| l.starts_with("msgctxt"));
            let mut in_str = false;
            let mut translated = false;
            for l in &lines {
                if l.starts_with("msgstr") {
                    in_str = true;
                    translated |= !l.ends_with("\"\"");
                } else if l.starts_with("msg") {
                    in_str = false;
                } else if in_str && *l != "\"\"" {
                    translated = true;
                }
            }
            if (header || translated) && !lines.is_empty() {
                kept.push_str(&lines.join("\n"));
                kept.push_str("\n\n");
            }
        }
        std::fs::write(out.join(format!("{tag}.po")), kept).expect("write a compacted .po");
    }
}

/// LC-12: the web app fetches a language's font from the site under a name
/// with a hash of its content (so it is cached for good, W-9, and a new
/// font is a new name); the program is told the hashes. The same 64-bit
/// FNV-1a as scripts/build-site.sh uses.
fn font_hashes() {
    for (var, file) in [
        ("PIXTORIUM_FONT_SC", "noto-sc.otf"),
        ("PIXTORIUM_FONT_JP", "noto-jp.otf"),
        ("PIXTORIUM_FONT_AR", "noto-ar.ttf"),
    ] {
        let bytes = std::fs::read(format!("assets/fonts/{file}")).unwrap_or_default();
        let mut h: u64 = 0xcbf29ce484222325;
        for b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
        println!("cargo:rustc-env={var}={h:016x}");
    }
}
