//! What differs between the desktop and the browser: picking files (a
//! native dialog vs. the browser's file input), saving (a file vs. a
//! download), and running operations (a worker thread vs. inline).

use std::path::PathBuf;

#[allow(unused_imports)]
use crate::i18n::{n_, tr, tr_args, tr_str};
use std::sync::mpsc::{self, Receiver, Sender};

/// Why a file is being picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Open,
    Pattern,
    /// A color lookup table (.cube) for Color lookup (UX-53).
    Cube,
    /// A Photoshop curves file (.acv) for Curves (UX-154).
    Acv,
    /// A Photoshop levels file (.alv) for Levels (UX-156).
    Alv,
    /// A Photoshop gradients file (.grd) for Gradient map (UX-167).
    Grd,
    /// A Lightroom preset (.xmp) imported as a look (UX-158).
    Preset,
    PasteFrom,
    /// A picture from the clipboard (the browser): placed, or a new image
    /// when nothing is open (UX-38).
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    Clipboard,
    /// UX-197: a picture from the clipboard (the browser), always a new
    /// image.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    ClipboardNew,
}

/// A file the user picked: its bytes, plus its path on the desktop.
pub struct Picked {
    pub purpose: Purpose,
    pub name: String,
    pub path: Option<PathBuf>,
    pub bytes: Vec<u8>,
    /// Why the file could not be read (F-16), if it could not.
    pub error: Option<String>,
}

pub struct Files {
    tx: Sender<Picked>,
    rx: Receiver<Picked>,
    /// Words from asynchronous work (the browser clipboard).
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    note_tx: Sender<String>,
    note_rx: Receiver<String>,
    /// To wake the app when a file arrives asynchronously.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    ctx: eframe::egui::Context,
}

impl Files {
    pub fn new(ctx: eframe::egui::Context) -> Self {
        let (tx, rx) = mpsc::channel();
        let (note_tx, note_rx) = mpsc::channel();
        Files {
            tx,
            rx,
            note_tx,
            note_rx,
            ctx,
        }
    }
}

const CUBE_EXTS: &[&str] = &["cube"];
const ACV_EXTS: &[&str] = &["acv"];
const ALV_EXTS: &[&str] = &["alv"];
const PRESET_EXTS: &[&str] = &["xmp"];
const GRD_EXTS: &[&str] = &["grd"];

/// Every picture file Pixtorium opens, by extension.
pub(crate) const IMAGE_EXTS: &[&str] = &[
    "bmp", "dib", "gif", "tif", "tiff", "jpg", "jpeg", "tga", "pcx", "png", "webp", "heic", "heif",
    "avif", "exr", "ora", "psd", "psb", "dng", "cr2", "cr3", "nef", "arw", "rw2", "orf", "raf",
    "pbm", "pgm", "ppm", "pnm", "svg", "pdf",
];

/// UX-165: the Open dialog's file types, one choice each beside "All
/// images", which also shows what Pixtorium reads.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub const OPEN_FILTERS: &[(&str, &[&str])] = &[
    (n_("JPEG"), &["jpg", "jpeg"]),
    (n_("PNG"), &["png"]),
    (n_("WebP"), &["webp"]),
    (n_("HEIC (iPhone)"), &["heic", "heif"]),
    (n_("AVIF"), &["avif"]),
    (n_("OpenEXR"), &["exr"]),
    (n_("TIFF"), &["tif", "tiff"]),
    (n_("GIF"), &["gif"]),
    (n_("BMP"), &["bmp", "dib"]),
    (n_("Targa (TGA)"), &["tga"]),
    (n_("PCX"), &["pcx"]),
    (n_("Photoshop (PSD, PSB)"), &["psd", "psb"]),
    (n_("OpenRaster (ORA)"), &["ora"]),
    (
        n_("Camera RAW (DNG, CR2, CR3, NEF, ARW, RW2, ORF, RAF)"),
        &["dng", "cr2", "cr3", "nef", "arw", "rw2", "orf", "raf"],
    ),
    (n_("Netpbm (PBM, PGM, PPM)"), &["pbm", "pgm", "ppm", "pnm"]),
    (n_("SVG drawing"), &["svg"]),
    (n_("PDF document (first page)"), &["pdf"]),
];

impl Files {
    /// Ask for a file (several for Open). The result arrives through
    /// [`Files::poll`]: on the desktop right away (the native dialog
    /// blocks), in the browser once the user has chosen.
    pub fn request(&self, purpose: Purpose, title: &str) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            // For tests that press anything (tests/e2e_app.rs): no native
            // dialog, as if it were canceled.
            if std::env::var_os("PIXTORIUM_NO_DIALOGS").is_some() {
                return;
            }
            let d = rfd::FileDialog::new().set_title(tr_str(title));
            let d = if purpose == Purpose::Cube {
                d.add_filter(tr("Color lookup tables"), CUBE_EXTS)
            } else if purpose == Purpose::Acv {
                d.add_filter(tr("Photoshop curves"), ACV_EXTS)
            } else if purpose == Purpose::Alv {
                d.add_filter(tr("Photoshop levels"), ALV_EXTS)
            } else if purpose == Purpose::Grd {
                d.add_filter(tr("Photoshop gradients"), GRD_EXTS)
            } else if purpose == Purpose::Preset {
                d.add_filter(tr("Lightroom presets"), PRESET_EXTS)
            } else {
                // All images first (the one shown), then one entry per type.
                OPEN_FILTERS.iter().fold(
                    d.add_filter(tr("All images"), IMAGE_EXTS),
                    |d, (name, exts)| d.add_filter(tr(name), exts),
                )
            };
            let paths = if purpose == Purpose::Open {
                d.pick_files().unwrap_or_default()
            } else {
                d.pick_file().into_iter().collect()
            };
            for path in paths {
                let name = path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                match crate::formats::read_file(&path) {
                    Ok(bytes) => {
                        let _ = self.tx.send(Picked {
                            purpose,
                            name,
                            path: Some(path),
                            bytes,
                            error: None,
                        });
                    }
                    Err(e) => {
                        let _ = self.tx.send(Picked {
                            purpose,
                            name,
                            path: Some(path),
                            bytes: Vec::new(),
                            error: Some(e.to_string()),
                        });
                    }
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = title;
            if let Err(e) = pick_in_browser(purpose, self.tx.clone(), self.ctx.clone()) {
                // said as a note, not as a file that failed to open.
                let _ = self.note_tx.send(e);
                self.ctx.request_repaint();
            }
        }
    }

    pub fn poll(&self) -> Vec<Picked> {
        self.rx.try_iter().collect()
    }

    /// What asynchronous work has to say (shown in the status bar).
    pub fn notes(&self) -> Vec<String> {
        self.note_rx.try_iter().collect()
    }

    /// Puts a PNG on the browser's clipboard (UX-38).
    #[cfg(target_arch = "wasm32")]
    pub fn copy_png(&self, png: Vec<u8>, what: String) {
        let (note, ctx) = (self.note_tx.clone(), self.ctx.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let said = match web_clipboard::write_png(&png).await {
                Ok(()) => what,
                Err(e) => tr_args("The browser would not copy the picture: {e}", &[("e", &e)]),
            };
            let _ = note.send(said);
            ctx.request_repaint();
        });
    }

    /// Reads a picture from the browser's clipboard; it arrives as a
    /// `Picked` with `purpose` (UX-38).
    #[cfg(target_arch = "wasm32")]
    pub fn paste_png(&self, purpose: Purpose) {
        let (tx, note, ctx) = (self.tx.clone(), self.note_tx.clone(), self.ctx.clone());
        wasm_bindgen_futures::spawn_local(async move {
            match web_clipboard::read_png().await {
                Ok(Some(bytes)) => {
                    let _ = tx.send(Picked {
                        purpose,
                        name: "Pasted.png".into(),
                        path: None,
                        bytes,
                        error: None,
                    });
                }
                Ok(None) => {
                    let _ = note.send(tr("The clipboard holds no picture.").into());
                }
                Err(e) => {
                    let _ = note.send(tr_args(
                        "The browser would not let Pixtorium read the clipboard: {e}",
                        &[("e", &e)],
                    ));
                }
            }
            ctx.request_repaint();
        });
    }
}

/// The browser picker's `accept` list for `purpose`. Pictures also take
/// `image/*`: with extensions alone browsers offer only "Custom files"
///; the extensions stay for types with no standard media type.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn accept(purpose: Purpose) -> String {
    let exts = match purpose {
        Purpose::Cube => CUBE_EXTS,
        Purpose::Acv => ACV_EXTS,
        Purpose::Alv => ALV_EXTS,
        Purpose::Grd => GRD_EXTS,
        Purpose::Preset => PRESET_EXTS,
        Purpose::Open
        | Purpose::Pattern
        | Purpose::PasteFrom
        | Purpose::Clipboard
        | Purpose::ClipboardNew => IMAGE_EXTS,
    };
    let list = exts.iter().map(|e| format!(".{e}"));
    if exts == IMAGE_EXTS {
        std::iter::once("image/*".to_string())
            .chain(list)
            .collect::<Vec<_>>()
            .join(",")
    } else {
        list.collect::<Vec<_>>().join(",")
    }
}

/// UX-165: the browser picker's named file types, as the desktop dialog's:
/// (description, media type, extensions), "All images" first.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn picker_types(purpose: Purpose) -> Vec<(&'static str, &'static str, Vec<String>)> {
    let dotted = |exts: &[&str]| exts.iter().map(|e| format!(".{e}")).collect::<Vec<_>>();
    let one = |name, exts: &[&str]| vec![(name, "application/octet-stream", dotted(exts))];
    match purpose {
        Purpose::Cube => one(tr("Color lookup tables (.cube)"), CUBE_EXTS),
        Purpose::Acv => one(tr("Photoshop curves"), ACV_EXTS),
        Purpose::Alv => one(tr("Photoshop levels"), ALV_EXTS),
        Purpose::Grd => one(tr("Photoshop gradients"), GRD_EXTS),
        Purpose::Preset => one(tr("Lightroom presets"), PRESET_EXTS),
        Purpose::Open
        | Purpose::Pattern
        | Purpose::PasteFrom
        | Purpose::Clipboard
        | Purpose::ClipboardNew => {
            let mime = |exts: &[&str]| match exts[0] {
                "jpg" => "image/jpeg",
                "png" => "image/png",
                "webp" => "image/webp",
                "heic" => "image/heic",
                "tif" => "image/tiff",
                "gif" => "image/gif",
                "bmp" => "image/bmp",
                "tga" => "image/x-tga",
                "pcx" => "image/x-pcx",
                "psd" => "image/vnd.adobe.photoshop",
                "ora" => "image/openraster",
                "dng" => "image/x-adobe-dng",
                "cr2" => "image/x-canon-cr2",
                "nef" => "image/x-nikon-nef",
                "arw" => "image/x-sony-arw",
                "rw2" => "image/x-panasonic-rw2",
                "orf" => "image/x-olympus-orf",
                _ => "application/octet-stream",
            };
            std::iter::once((tr("All images"), "image/*", dotted(IMAGE_EXTS)))
                .chain(
                    OPEN_FILTERS
                        .iter()
                        .map(|(n, e)| (tr(n), mime(e), dotted(e))),
                )
                .collect()
        }
    }
}

/// UX-165: opens Chrome's and Edge's picker (`showOpenFilePicker`), which
/// lists each file type by name; false where the browser has none (Firefox,
/// Safari) or refuses it here, and the plain chooser is used instead.
#[cfg(target_arch = "wasm32")]
fn named_picker(purpose: Purpose, tx: Sender<Picked>, ctx: eframe::egui::Context) -> bool {
    use eframe::wasm_bindgen::{JsCast, JsValue};
    let Some(window) = web_sys::window() else {
        return false;
    };
    let Ok(f) = js_sys::Reflect::get(&window, &JsValue::from_str("showOpenFilePicker")) else {
        return false;
    };
    let Ok(f) = f.dyn_into::<js_sys::Function>() else {
        return false;
    };
    let set = |o: &js_sys::Object, k: &str, v: &JsValue| {
        let _ = js_sys::Reflect::set(o, &JsValue::from_str(k), v);
    };
    let types = js_sys::Array::new();
    for (name, mime, exts) in picker_types(purpose) {
        let t = js_sys::Object::new();
        set(&t, "description", &JsValue::from_str(name));
        let accept = js_sys::Object::new();
        let list = js_sys::Array::new();
        for e in exts {
            list.push(&JsValue::from_str(&e));
        }
        set(&accept, mime, &list);
        set(&t, "accept", &accept);
        types.push(&t);
    }
    let opts = js_sys::Object::new();
    set(&opts, "types", &types);
    set(
        &opts,
        "multiple",
        &JsValue::from_bool(purpose == Purpose::Open),
    );
    let Ok(promise) = f.call1(&window, &opts) else {
        return false;
    };
    let Ok(promise) = promise.dyn_into::<js_sys::Promise>() else {
        return false;
    };
    wasm_bindgen_futures::spawn_local(async move {
        // Closed without a choice: nothing to do.
        let Ok(handles) = wasm_bindgen_futures::JsFuture::from(promise).await else {
            return;
        };
        for h in js_sys::Array::from(&handles).iter() {
            let Ok(get) = js_sys::Reflect::get(&h, &JsValue::from_str("getFile")) else {
                continue;
            };
            let Ok(get) = get.dyn_into::<js_sys::Function>() else {
                continue;
            };
            let Ok(Ok(p)) = get.call0(&h).map(|p| p.dyn_into::<js_sys::Promise>()) else {
                continue;
            };
            if let Ok(file) = wasm_bindgen_futures::JsFuture::from(p).await
                && let Ok(file) = file.dyn_into::<web_sys::File>()
            {
                send_file(file, purpose, tx.clone(), ctx.clone()).await;
            }
        }
    });
    true
}

/// Reads a chosen file and hands it to the app.
#[cfg(target_arch = "wasm32")]
async fn send_file(
    file: web_sys::File,
    purpose: Purpose,
    tx: Sender<Picked>,
    ctx: eframe::egui::Context,
) {
    let name = file.name();
    // F-16: a file too big is refused before it is read.
    let (mut bytes, error) = match crate::formats::check_size(file.size() as usize) {
        Err(e) => (Vec::new(), Some(e.to_string())),
        Ok(()) => match wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
            Ok(buf) => (js_sys::Uint8Array::new(&buf).to_vec(), None),
            Err(_) => (Vec::new(), None),
        },
    };
    // F-29: the browser reads AVIF (the decoder built into the desktop app
    // does not build for the web): the picture goes on as a PNG. A browser
    // that cannot read it leaves the file as it is, and the message says so.
    if crate::formats::is_avif_file(&bytes)
        && let Some(png) = avif_to_png(&bytes).await
    {
        bytes = png;
    }
    let _ = tx.send(Picked {
        purpose,
        name,
        path: None,
        bytes,
        error,
    });
    // Nothing else would wake the app to show the file.
    ctx.request_repaint();
}

/// F-29: an AVIF file as a PNG, by the browser's own decoder (ImageBitmap
/// and a canvas), with its transparency; `None` when the browser cannot read
/// it. The browser hands over sRGB 8-bit pixels, so an HDR AVIF opens as its
/// ordinary picture here.
#[cfg(target_arch = "wasm32")]
async fn avif_to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    use eframe::wasm_bindgen::JsCast;
    let window = web_sys::window()?;
    let parts = js_sys::Array::new();
    parts.push(&js_sys::Uint8Array::from(bytes));
    let opts = web_sys::BlobPropertyBag::new();
    opts.set_type("image/avif");
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts).ok()?;
    let promise = window.create_image_bitmap_with_blob(&blob).ok()?;
    let bitmap: web_sys::ImageBitmap = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .ok()?
        .dyn_into()
        .ok()?;
    let (w, h) = (bitmap.width(), bitmap.height());
    if w == 0 || h == 0 || crate::core::checked_area(w as usize, h as usize).is_none() {
        return None;
    }
    let canvas: web_sys::HtmlCanvasElement = window
        .document()?
        .create_element("canvas")
        .ok()?
        .dyn_into()
        .ok()?;
    canvas.set_width(w);
    canvas.set_height(h);
    let ctx: web_sys::CanvasRenderingContext2d = canvas.get_context("2d").ok()??.dyn_into().ok()?;
    ctx.draw_image_with_image_bitmap(&bitmap, 0.0, 0.0).ok()?;
    bitmap.close();
    let data = ctx
        .get_image_data(0.0, 0.0, w as f64, h as f64)
        .ok()?
        .data()
        .0;
    let (w, h) = (w as usize, h as usize);
    if data.len() != w * h * 4 {
        return None;
    }
    let mut img = crate::core::Image::new(w, h, [0; 3]);
    let mut alpha = crate::core::Mask::full(w, h);
    for (i, px) in data.as_chunks::<4>().0.iter().enumerate() {
        img.px[i] = [px[0], px[1], px[2]];
        alpha.data[i] = px[3];
    }
    crate::formats::encode_rgba(&img, &alpha, crate::formats::Format::Png).ok()
}

/// the id of the page's file chooser input.
#[cfg(target_arch = "wasm32")]
pub const FILE_INPUT_ID: &str = "pixtorium-file";

/// Did a real click or key press just happen (the browser's "transient
/// user activation")? True where the browser cannot tell.
#[cfg(target_arch = "wasm32")]
fn user_active() -> bool {
    use eframe::wasm_bindgen::JsValue;
    let Some(nav) = web_sys::window().map(|w| w.navigator()) else {
        return true;
    };
    let Ok(ua) = js_sys::Reflect::get(&nav, &JsValue::from_str("userActivation")) else {
        return true;
    };
    if ua.is_undefined() {
        return true;
    }
    js_sys::Reflect::get(&ua, &JsValue::from_str("isActive")).is_ok_and(|v| v.is_truthy())
}

/// The browser's own file picker: a hidden `<input type=file>`. (rfd's web
/// backend panicked when its element was already gone.)
#[cfg(target_arch = "wasm32")]
fn pick_in_browser(
    purpose: Purpose,
    tx: Sender<Picked>,
    ctx: eframe::egui::Context,
) -> Result<(), String> {
    use eframe::wasm_bindgen::{JsCast, closure::Closure};
    let document = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("no document")?;
    let input: web_sys::HtmlInputElement = document
        .create_element("input")
        .map_err(|e| format!("{e:?}"))?
        .dyn_into()
        .map_err(|_| "not an input")?;
    // one chooser input at a time (one left by a chooser closed
    // without a choice is replaced), with an id tests can fill.
    if let Some(old) = document.get_element_by_id(FILE_INPUT_ID) {
        old.remove();
    }
    input.set_id(FILE_INPUT_ID);
    input.set_type("file");
    input.set_accept(&accept(purpose));
    input.set_multiple(purpose == Purpose::Open);
    // Some browsers only open the picker for an input that is in the page.
    input.set_hidden(true);
    if let Some(body) = document.body() {
        let _ = body.append_child(&input);
    }
    let (tx_named, ctx_named) = (tx.clone(), ctx.clone());
    let el = input.clone();
    let on_change = Closure::<dyn FnMut()>::new(move || {
        let Some(files) = el.files() else { return };
        el.remove();
        for i in 0..files.length() {
            let Some(file) = files.get(i) else { continue };
            let (tx, ctx) = (tx.clone(), ctx.clone());
            wasm_bindgen_futures::spawn_local(send_file(file, purpose, tx, ctx));
        }
    });
    input.set_onchange(Some(on_change.as_ref().unchecked_ref()));
    // The input lives as long as the closure; both are tiny.
    on_change.forget();
    // without a real click or key just before, the browser opens no
    // chooser and says nothing; say why (an automated click, as the GUI
    // driver makes) and where files can be given instead.
    if !user_active() {
        return Err(format!(
            "The browser opens its file chooser only right after a real click or key press. To give files without one, set them on the page's input#{FILE_INPUT_ID}."
        ));
    }
    // UX-165: the picker that names each file type, where there is one.
    if named_picker(purpose, tx_named, ctx_named) {
        return Ok(());
    }
    input.click();
    Ok(())
}

/// Offer `bytes` as a download named `name` (browser only).
#[cfg(target_arch = "wasm32")]
pub fn download(name: &str, bytes: &[u8]) -> Result<(), String> {
    use eframe::wasm_bindgen::JsCast;
    let err = |e: eframe::wasm_bindgen::JsValue| format!("{e:?}");
    let window = web_sys::window().ok_or("no window")?;
    let document = window.document().ok_or("no document")?;
    let array = js_sys::Uint8Array::from(bytes);
    let parts = js_sys::Array::of1(&array);
    let blob = web_sys::Blob::new_with_u8_array_sequence(&parts).map_err(err)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(err)?;
    let a: web_sys::HtmlAnchorElement = document
        .create_element("a")
        .map_err(err)?
        .dyn_into()
        .map_err(|_| "anchor")?;
    a.set_href(&url);
    a.set_download(name);
    a.click();
    web_sys::Url::revoke_object_url(&url).map_err(err)?;
    Ok(())
}

/// Run `f` off the UI thread where threads exist; in the browser it runs
/// inline (the result is delivered the same way).
/// W-24: which worker a task goes to in the browser: previews may
/// be replaced by newer ones; other work never is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Lane {
    Preview,
    Job,
    /// Keeping the session (ST-7): never in an operation's way.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    Keep,
}

/// W-24: runs `input` away from the page (a thread on the desktop,
/// a Web Worker in the browser); `then` turns its result into what the
/// receiver gets.
pub fn run_task<T: Send + 'static>(
    input: crate::engine::work::Input,
    lane: Lane,
    ctx: &eframe::egui::Context,
    then: impl FnOnce(Result<crate::engine::work::Output, String>) -> T + Send + 'static,
) -> Receiver<T> {
    let (tx, rx) = mpsc::channel();
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (lane, ctx);
        std::thread::spawn(move || {
            let _ = tx.send(then(crate::engine::work::run(input)));
        });
    }
    #[cfg(target_arch = "wasm32")]
    super::worker::submit(
        input,
        lane,
        ctx,
        Box::new(move |r| {
            let _ = tx.send(then(r));
        }),
    );
    rx
}

pub fn spawn<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = mpsc::channel();
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    #[cfg(target_arch = "wasm32")]
    let _ = tx.send(f());
    rx
}

/// Sizes the page's canvas to its CSS size times `devicePixelRatio`, the
/// scale egui draws and reads the pointer with. Some browsers (Linux with
/// fractional display scaling) report a device-pixel size that disagrees
/// with `devicePixelRatio`; eframe sizes the canvas by the one and scales
/// by the other, which draws the interface small and moves the pointer
/// off. True if the canvas changed.
#[cfg(target_arch = "wasm32")]
pub fn fit_canvas() -> bool {
    use eframe::wasm_bindgen::JsCast;
    let Some(window) = web_sys::window() else {
        return false;
    };
    let Some(canvas) = window
        .document()
        .and_then(|d| d.get_element_by_id(crate::web_start::CANVAS_ID))
        .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
    else {
        return false;
    };
    let dpr = window.device_pixel_ratio();
    let rect = canvas.get_bounding_client_rect();
    let (w, h) = (
        (rect.width() * dpr).round() as u32,
        (rect.height() * dpr).round() as u32,
    );
    if w == 0 || h == 0 || (canvas.width() == w && canvas.height() == h) {
        return false;
    }
    canvas.set_width(w);
    canvas.set_height(h);
    true
}

/// The async Clipboard API, through plain JavaScript calls (web-sys keeps it
/// behind an unstable flag).
#[cfg(target_arch = "wasm32")]
mod web_clipboard {
    use eframe::wasm_bindgen::{JsCast, JsValue};
    use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
    use wasm_bindgen_futures::JsFuture;

    fn get(o: &JsValue, k: &str) -> Result<JsValue, String> {
        Reflect::get(o, &JsValue::from_str(k)).map_err(|e| format!("{e:?}"))
    }

    fn call(o: &JsValue, k: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let f: Function = get(o, k)?.dyn_into().map_err(|_| format!("no {k}"))?;
        let list = Array::new();
        for a in args {
            list.push(a);
        }
        f.apply(o, &list).map_err(|e| format!("{e:?}"))
    }

    async fn wait(v: JsValue) -> Result<JsValue, String> {
        let p: Promise = v.dyn_into().map_err(|_| "not a promise".to_string())?;
        JsFuture::from(p).await.map_err(|e| {
            get(&e, "message")
                .ok()
                .and_then(|m| m.as_string())
                .unwrap_or_else(|| format!("{e:?}"))
        })
    }

    fn clipboard() -> Result<JsValue, String> {
        let window = web_sys::window().ok_or("no window")?;
        let clip = get(window.navigator().as_ref(), "clipboard")?;
        if clip.is_undefined() || clip.is_null() {
            return Err("this browser has no clipboard access here".into());
        }
        Ok(clip)
    }

    pub async fn write_png(png: &[u8]) -> Result<(), String> {
        let global = js_sys::global();
        let blob_ctor: Function = get(&global, "Blob")?.dyn_into().map_err(|_| "no Blob")?;
        let opts = Object::new();
        Reflect::set(&opts, &"type".into(), &"image/png".into()).map_err(|e| format!("{e:?}"))?;
        let parts = Array::of1(&Uint8Array::from(png));
        let blob = Reflect::construct(&blob_ctor, &Array::of2(&parts, &opts))
            .map_err(|e| format!("{e:?}"))?;
        let record = Object::new();
        Reflect::set(&record, &"image/png".into(), &Promise::resolve(&blob))
            .map_err(|e| format!("{e:?}"))?;
        let item_ctor: Function = get(&global, "ClipboardItem")?
            .dyn_into()
            .map_err(|_| "this browser can't copy pictures".to_string())?;
        let item =
            Reflect::construct(&item_ctor, &Array::of1(&record)).map_err(|e| format!("{e:?}"))?;
        wait(call(&clipboard()?, "write", &[Array::of1(&item).into()])?).await?;
        Ok(())
    }

    /// The first picture on the clipboard, as the bytes of its file.
    pub async fn read_png() -> Result<Option<Vec<u8>>, String> {
        let items = wait(call(&clipboard()?, "read", &[])?).await?;
        for item in Array::from(&items).iter() {
            for t in Array::from(&get(&item, "types")?).iter() {
                let Some(kind) = t.as_string().filter(|k| k.starts_with("image/")) else {
                    continue;
                };
                let blob = wait(call(&item, "getType", &[JsValue::from_str(&kind)])?).await?;
                let buf = wait(call(&blob, "arrayBuffer", &[])?).await?;
                return Ok(Some(Uint8Array::new(&buf).to_vec()));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UX-165: the browser's picker names each type as the desktop dialog
    /// does, "All images" first, every extension that opens included.
    #[test]
    fn the_browser_picker_names_each_type() {
        let t = picker_types(Purpose::Open);
        assert_eq!(t[0].0, "All images");
        assert_eq!(t.len(), OPEN_FILTERS.len() + 1);
        assert!(t.iter().any(|(n, m, e)| *n == "JPEG"
            && *m == "image/jpeg"
            && e.contains(&".jpg".to_string())));
        for ext in IMAGE_EXTS {
            assert!(t[0].2.contains(&format!(".{ext}")), "{ext}");
        }
        for (_, m, _) in &t {
            assert!(m.contains('/'), "{m}");
        }
        assert_eq!(picker_types(Purpose::Acv)[0].2, vec![".acv".to_string()]);
    }
    use crate::formats::Format;

    /// the browser picker for pictures offers the browser's "Images"
    /// choice (image/*) and still names the types with no media type; the
    /// other pickers stay extension-only.
    #[test]
    fn the_web_picture_picker_accepts_images_and_named_types() {
        let open = accept(Purpose::Open);
        let parts: Vec<&str> = open.split(',').collect();
        assert_eq!(parts[0], "image/*");
        for ext in [
            ".heic", ".psd", ".dng", ".cr2", ".cr3", ".nef", ".arw", ".rw2", ".orf", ".raf",
            ".ora", ".jpg",
        ] {
            assert!(parts.contains(&ext), "{ext} missing from {open}");
        }
        assert_eq!(accept(Purpose::PasteFrom), open);
        assert_eq!(accept(Purpose::Cube), ".cube");
        assert!(!accept(Purpose::Grd).contains("image/"));
    }

    /// UX-165: the per-type choices are exactly the types in the all-images
    /// list (none missing, none extra, none twice), and every format the
    /// program can read is in it (WebP was once left out, so its files could
    /// not be picked).
    #[test]
    fn the_open_dialog_lists_every_readable_type_once() {
        let mut from_filters: Vec<&str> = OPEN_FILTERS
            .iter()
            .flat_map(|(_, e)| e.iter().copied())
            .collect();
        from_filters.sort();
        let mut all: Vec<&str> = IMAGE_EXTS.to_vec();
        all.sort();
        assert_eq!(from_filters, all);
        for f in [
            Format::Bmp,
            Format::Gif,
            Format::Tiff,
            Format::Jpeg,
            Format::Targa,
            Format::Pcx,
            Format::Png,
            Format::WebP,
            Format::Exr,
            #[cfg(not(target_arch = "wasm32"))]
            Format::Avif,
        ] {
            assert!(f.can_read());
            for e in f.extensions() {
                assert!(IMAGE_EXTS.contains(e), "{e} is readable but not offered");
            }
        }
        for e in [
            "psd", "psb", "ora", "dng", "cr2", "cr3", "nef", "arw", "rw2", "orf", "raf",
        ] {
            assert!(IMAGE_EXTS.contains(&e), "{e}");
        }
        // Each choice has a name and extensions, all lower case.
        assert!(OPEN_FILTERS.iter().all(|(n, e)| !n.is_empty()
            && !e.is_empty()
            && e.iter().all(|x| *x == x.to_lowercase())));
    }
}
