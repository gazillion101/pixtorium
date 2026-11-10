//! W-24: heavy work described as data, so it can run away from the
//! page. On the desktop a task runs on a thread; in the browser, where the
//! page has one thread and a long operation froze it for seconds, it is
//! sent to a Web Worker (a second, engine-only module) as bytes, and the
//! result comes back the same way. Both run the same [`run`].

use serde_json::{Map, Value, json};

use super::blend::{BlendMode, Mix};
use super::catalog::{self, Images};
use super::layers::{Content, Layer, LayerData, Stack};
use crate::core::{Image, Mask};
use crate::formats::{Export, Format};

/// What to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Task {
    /// A catalog operation on the pixels of `img`, through `sel`, blended
    /// by `mix`. `proxy`: first reduced to about this size (a quick
    /// preview, UX-56). `alpha`: the layer's transparency, whose hidden
    /// colors are kept out of filters and put back after (not for fills).
    Op {
        op: String,
        params: Map<String, Value>,
        mix: Mix,
        proxy: Option<usize>,
    },
    /// ST-7: the open images, kept for the next session, as the stored
    /// bytes (each as OpenRaster). Encoding a large photo froze the page
    /// for seconds.
    Session {
        /// Name, file, layers and unsaved changes of each image.
        stacks: Vec<(String, Option<String>, Stack, bool)>,
        active: usize,
    },
    /// A classic command (the UI's, by name) with its settings as data,
    /// on `img` through `sel` (the selected area), `alpha` (its blend
    /// weights, when there is a selection), `images["backup"]` and
    /// `images["pattern"]`; `scope` and the random generator's state too.
    Classic {
        cmd: String,
        params: Value,
        scope: Value,
        mix: Mix,
        rng: u32,
    },
    /// F-29: the picture of `Input::stack` as an AVIF, with the settings of
    /// File › Export (`hdr`: the HDR kind, 10 bits); AV1 encoding takes
    /// seconds on one thread, which in the browser must not be the page's.
    /// `mark`: the watermark the copy gets, if any.
    ExportAvif {
        export: Export,
        mark: Option<crate::watermark::Watermark>,
    },
    /// UX-16: a change of size or shape to every layer of `Input::stack`
    /// (and its transparency), through `sel` for a catalog operation.
    Geometry(Shape),
    /// An agent's tool call (JSON-RPC `body`) on a copy of one picture,
    /// `Input::stack` with `Input::sel`, known to the call as `id`; W-24:
    /// in the browser it ran on the page.
    Agent {
        body: String,
        id: String,
        path: Option<String>,
    },
}

/// What a geometry task does to each layer.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// A catalog operation; its `background` (when it has one) is the
    /// layer's (transparent above the bottom layer).
    Op {
        op: String,
        params: Map<String, Value>,
    },
    Resize {
        w: usize,
        h: usize,
    },
    Crop {
        x: usize,
        y: usize,
        w: usize,
        h: usize,
    },
    Rotate {
        angle: f64,
        background: crate::core::Rgb,
    },
}

/// A task with what it works on.
#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    pub task: Task,
    pub img: Image,
    pub alpha: Option<Mask>,
    pub sel: Option<Mask>,
    pub images: Images,
    /// The layers, for a geometry task.
    pub stack: Option<Stack>,
}

/// The new pixels, or the bytes made.
#[derive(Clone, Debug, PartialEq)]
pub enum Output {
    Image(Image),
    /// L-111: a 16-bit layer's new pixels and their fractions (as a
    /// picture of the fraction bytes), and the random generator's new state
    /// when a classic command made them.
    Deep(Image, Image, Option<u32>),
    /// A classic command's pixels and the random generator's new state.
    Classic(Image, u32),
    Bytes(Vec<u8>),
    /// W-24: the session's bytes were stored by the worker itself (in the
    /// browser's IndexedDB), so they never cross the page; or why not.
    Stored(Option<String>),
    Stack(Stack),
    /// An agent call's reply, and what it changed: the layers and
    /// selection after it and the History labels it added (none when it
    /// changed nothing).
    Agent {
        reply: Option<String>,
        after: Option<(Stack, Option<Mask>, Vec<String>)>,
    },
}

impl Output {
    pub fn image(self) -> Result<Image, String> {
        match self {
            Output::Image(i) | Output::Classic(i, _) | Output::Deep(i, ..) => Ok(i),
            _ => Err("not a picture".into()),
        }
    }

    pub fn bytes(self) -> Result<Vec<u8>, String> {
        match self {
            Output::Bytes(b) => Ok(b),
            _ => Err("not bytes".into()),
        }
    }

    pub fn stack(self) -> Result<Stack, String> {
        match self {
            Output::Stack(s) => Ok(s),
            _ => Err("not layers".into()),
        }
    }
}

/// Runs a classic command ([`Task::Classic`]); the UI provides it (the
/// worker sets it when it starts).
pub type ClassicRunner =
    fn(Task, Image, Option<Mask>, Option<Mask>, Images) -> Result<Output, String>;

static CLASSIC: std::sync::OnceLock<ClassicRunner> = std::sync::OnceLock::new();

/// Sets who runs classic commands.
pub fn set_classic_runner(f: ClassicRunner) {
    let _ = CLASSIC.set(f);
}

/// Runs `input` (on a thread, or in the browser's worker). A panic in an
/// operation is an error, not the end of the program.
pub fn run(input: Input) -> Result<Output, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_deep(input)))
        .unwrap_or_else(|_| Err(crate::i18n::n_("Unknown error.").to_string()))
}

/// The name under which a task is given the fractions of a 16-bit layer's
/// pixels (a picture of the fraction bytes).
pub const DEEP_LO: &str = "deep_lo";

/// L-111: a pixel task on a 16-bit layer runs on the picture and on its
/// neighbor (one level toward each sample's fraction), and the two results
/// are taken together, so the fractions go through the operation.
fn run_deep(mut input: Input) -> Result<Output, String> {
    let Some(lo) = input.images.remove(DEEP_LO) else {
        return run_inner(input);
    };
    let reduced = matches!(&input.task, Task::Op { proxy: Some(_), .. });
    if reduced || !matches!(&input.task, Task::Op { .. } | Task::Classic { .. }) {
        return run_inner(input);
    }
    let deep = crate::depth::Deep::new(&input.img, lo.px);
    let mut near = input.clone();
    near.img = crate::depth::neighbor(&input.img);
    let (at, near) = (run_inner(input)?, run_inner(near)?);
    let (at, near, rng) = match (at, near) {
        (Output::Image(a), Output::Image(b)) => (a, b, None),
        (Output::Classic(a, s), Output::Classic(b, _)) => (a, b, Some(s)),
        (other, _) => return Ok(other),
    };
    if (at.w, at.h) != (near.w, near.h) || at.px.len() != deep.lo.len() {
        return Ok(rng.map_or(Output::Image(at.clone()), |s| Output::Classic(at, s)));
    }
    let (img, merged) = deep.merge(&at, &near);
    let lo = Image {
        w: img.w,
        h: img.h,
        px: merged.lo,
    };
    Ok(Output::Deep(img, lo, rng))
}

fn run_inner(input: Input) -> Result<Output, String> {
    let Input {
        task,
        img,
        alpha,
        sel,
        images,
        stack,
    } = input;
    if let Task::Classic { .. } = &task {
        let f = CLASSIC
            .get()
            .ok_or("classic commands are not available here")?;
        return f(task, img, sel, alpha, images);
    }
    match task {
        Task::Classic { .. } => unreachable!(),
        Task::Agent { body, id, path } => {
            let mut copy =
                super::Document::new(Image::new(1, 1, [0; 3]), path.map(std::path::PathBuf::from));
            copy.stack = stack.ok_or("no picture for the call")?;
            copy.selection = sel;
            let mut session = super::Session::default();
            session.insert(id.clone(), copy);
            let reply = crate::mcp::handle(&mut session, &body);
            let after = session.get(Some(&id)).ok().and_then(|(_, d)| {
                (!d.history.is_empty())
                    .then(|| (d.stack.clone(), d.selection.clone(), d.history.clone()))
            });
            Ok(Output::Agent { reply, after })
        }
        Task::Op {
            op,
            params,
            mix,
            proxy,
        } => {
            let op = catalog::find(&op).ok_or(format!("unknown operation `{op}`"))?;
            let (src, params, sel) = match proxy {
                Some(side) => {
                    let small = super::thumbnail(&img, side);
                    // Sizes in pixels shrink with the copy.
                    let f = small.w as f32 / img.w.max(1) as f32;
                    let p = catalog::proxy_params(op, &params, f);
                    let s = sel.map(|m| catalog::mask_for_copy(&m, small.w, small.h));
                    (small, p, s)
                }
                None => (img, params, sel),
            };
            // Filters must not mix in the color under transparent pixels.
            let alpha = alpha.filter(|a| (a.w, a.h) == (src.w, src.h));
            let (src, restore) = match alpha {
                Some(a) => match super::layers::bleed_hidden(&src, &a) {
                    Some(b) => (b, Some((src, a))),
                    None => (src, None),
                },
                None => (src, None),
            };
            let mut out = catalog::run_mixed(op, &params, &src, sel.as_ref(), &images, mix)?;
            if let Some((orig, a)) = &restore {
                super::layers::restore_hidden(&mut out, orig, a);
            }
            Ok(Output::Image(out))
        }
        Task::ExportAvif { export, mark } => {
            let stack = stack.ok_or("no picture to export")?;
            crate::formats::export_marked(&stack, &export, mark.as_ref(), None)
                .map(Output::Bytes)
                .map_err(|e| e.to_string())
        }
        Task::Session { stacks, active } => {
            let images = stacks
                .into_iter()
                .filter_map(|(name, path, st, modified)| {
                    crate::formats::ora::encode_quick(&st)
                        .ok()
                        .map(|ora| crate::storage::Kept {
                            name,
                            path,
                            ora,
                            modified,
                        })
                })
                .collect();
            Ok(Output::Bytes(
                crate::storage::Session { images, active }.encode(),
            ))
        }
        Task::Geometry(shape) => {
            let mut st = stack.ok_or("no layers to change")?;
            match shape {
                Shape::Op { op, params } => {
                    let op = catalog::find(&op).ok_or(format!("unknown operation `{op}`"))?;
                    // UX-208: Frames adds a layer of its own.
                    if op.name == "frame" {
                        st.add_frame(op, &params)?;
                        return Ok(Output::Stack(st));
                    }
                    // UX-369: Frequency separation adds a layer of its own.
                    if op.name == "frequency_separation" {
                        st.add_frequency_separation(op, &params)?;
                        return Ok(Output::Stack(st));
                    }
                    st.map_geometry_with(catalog::keeps_samples(op, &params), &|img, bg| {
                        let mut p = params.clone();
                        if let Some([r, g, b]) = bg
                            && op.params.iter().any(|q| q.name == "background")
                        {
                            p.insert(
                                "background".into(),
                                format!("#{r:02x}{g:02x}{b:02x}").into(),
                            );
                        }
                        catalog::run(op, &p, img, sel.as_ref(), &images)
                    })?;
                }
                Shape::Resize { w, h } => {
                    st.map_geometry(&|img, _| Ok(crate::ops::transform::resize(img, w, h)))?
                }
                Shape::Crop { x, y, w, h } => {
                    let r = crate::core::Rect { x, y, w, h };
                    st.map_geometry_with(true, &|img, _| Ok(img.crop(r)))?
                }
                Shape::Rotate { angle, background } => st.map_geometry(&|img, over| {
                    crate::ops::transform::rotate(img, angle, over.unwrap_or(background))
                        .ok_or_else(|| crate::i18n::n_("Incorrect parameters.").to_string())
                })?,
            }
            Ok(Output::Stack(st))
        }
    }
}

// Bytes: a JSON header, then the pictures' bytes in the order it lists.

fn frame(head: &Value, blobs: &[&[u8]]) -> Vec<u8> {
    let h = head.to_string();
    let mut out =
        Vec::with_capacity(8 + h.len() + blobs.iter().map(|b| b.len() + 8).sum::<usize>());
    out.extend_from_slice(&(h.len() as u64).to_le_bytes());
    out.extend_from_slice(h.as_bytes());
    for b in blobs {
        out.extend_from_slice(&(b.len() as u64).to_le_bytes());
        out.extend_from_slice(b);
    }
    out
}

fn unframe(bytes: &[u8]) -> Result<(Value, Vec<&[u8]>), String> {
    let bad = || "a damaged task".to_string();
    let mut at = 0;
    let take = |at: &mut usize| -> Result<&[u8], String> {
        let n = u64::from_le_bytes(bytes.get(*at..*at + 8).ok_or_else(bad)?.try_into().unwrap())
            as usize;
        let b = bytes.get(*at + 8..*at + 8 + n).ok_or_else(bad)?;
        *at += 8 + n;
        Ok(b)
    };
    let head: Value = serde_json::from_slice(take(&mut at)?).map_err(|_| bad())?;
    let mut blobs = Vec::new();
    while at < bytes.len() {
        blobs.push(take(&mut at)?);
    }
    Ok((head, blobs))
}

fn image_bytes(img: &Image) -> &[u8] {
    img.px.as_flattened()
}

fn image_from(w: usize, h: usize, b: &[u8]) -> Result<Image, String> {
    if b.len() != w * h * 3 {
        return Err("a damaged task".into());
    }
    Ok(Image {
        w,
        h,
        px: b.as_chunks::<3>().0.to_vec(),
    })
}

fn mask_from(w: usize, h: usize, b: &[u8]) -> Result<Mask, String> {
    if b.len() != w * h {
        return Err("a damaged task".into());
    }
    Ok(Mask {
        w,
        h,
        data: b.to_vec(),
    })
}

fn blend_index(m: BlendMode) -> usize {
    if m == BlendMode::PassThrough {
        return BlendMode::ALL.len();
    }
    BlendMode::ALL.iter().position(|x| *x == m).unwrap_or(0)
}

fn blend_of_index(i: usize) -> Option<BlendMode> {
    if i == BlendMode::ALL.len() {
        return Some(BlendMode::PassThrough);
    }
    BlendMode::ALL.get(i).copied()
}

fn put_stack<'a>(st: &'a Stack, blobs: &mut Vec<&'a [u8]>) -> Value {
    let layers: Vec<Value> = st
        .layers
        .iter()
        .map(|l| {
            let mask = l.mask.as_ref().map(|m| {
                blobs.push(&m.data);
                json!([m.w, m.h])
            });
            let content = match &l.content {
                Content::Pixels { img, alpha } => {
                    blobs.push(image_bytes(img));
                    blobs.push(&alpha.data);
                    // L-110: a 16-bit layer's fractions follow; L-120: a
                    // float layer's light.
                    match (l.fractions(), l.light()) {
                        (_, Some(d)) => {
                            blobs.push(bytemuck::cast_slice(d.px.as_flattened()));
                            json!({"pixels": [img.w, img.h], "light": true})
                        }
                        (Some(d), None) => {
                            blobs.push(d.lo.as_flattened());
                            json!({"pixels": [img.w, img.h], "deep": true})
                        }
                        (None, None) => json!({"pixels": [img.w, img.h]}),
                    }
                }
                Content::Adjustment { op, params } => json!({"op": op, "params": params}),
                Content::Group => json!({"group": true}),
            };
            let text = l.text.as_ref().map(|s| {
                json!({"text": s.text, "font": s.font, "size": s.size, "color": s.color,
                       "x": s.x, "y": s.y, "align": s.align as u8,
                       "style": [s.style.outline, s.style.shadow, s.style.plate],
                       "style_colors": [s.style.outline_color, s.style.plate_color]})
            });
            json!({"id": l.id, "name": l.name, "visible": l.visible, "opacity": l.opacity,
                   "blend": blend_index(l.blend), "mask": mask, "content": content, "text": text,
                   "lock": [l.lock.alpha, l.lock.image, l.lock.position, l.lock.all],
                   "clipped": l.clipped, "depth": l.depth, "expanded": l.expanded,
                   "styles": crate::engine::styles::list_to_json(&l.styles)})
        })
        .collect();
    json!({"w": st.w, "h": st.h, "active": st.active, "layers": layers})
}

/// L-120: light from its bytes (half floats, three a pixel).
fn light_from(w: usize, h: usize, b: &[u8]) -> Result<Vec<crate::depth::RgbLight>, String> {
    if b.len() != w * h * 6 {
        return Err("a damaged task".into());
    }
    Ok(b.chunks_exact(6)
        .map(|c| std::array::from_fn(|k| half::f16::from_le_bytes([c[2 * k], c[2 * k + 1]])))
        .collect())
}

fn get_stack<'a>(
    v: &Value,
    next: &mut impl FnMut() -> Result<&'a [u8], String>,
) -> Result<Stack, String> {
    let bad = || "a damaged task".to_string();
    let n = |v: &Value| v.as_u64().ok_or_else(bad).map(|x| x as usize);
    let mut layers = Vec::new();
    for l in v["layers"].as_array().ok_or_else(bad)? {
        let mask = match l["mask"].as_array() {
            Some(m) => Some(mask_from(n(&m[0])?, n(&m[1])?, next()?)?),
            None => None,
        };
        let mut deep = None;
        let mut light = None;
        let content = if l["content"]["group"].as_bool() == Some(true) {
            Content::Group
        } else if let Some(p) = l["content"]["pixels"].as_array() {
            let (w, h) = (n(&p[0])?, n(&p[1])?);
            let img = image_from(w, h, next()?)?;
            let alpha = mask_from(w, h, next()?)?;
            if l["content"]["deep"].as_bool() == Some(true) {
                let lo = image_from(w, h, next()?)?;
                deep = Some(crate::depth::Deep::new(&img, lo.px));
            }
            if l["content"]["light"].as_bool() == Some(true) {
                light = Some(crate::depth::Light::for_image(
                    &img,
                    light_from(w, h, next()?)?,
                ));
            }
            Content::Pixels { img, alpha }
        } else {
            let name = l["content"]["op"].as_str().ok_or_else(bad)?;
            let op = catalog::find(name).ok_or_else(bad)?;
            Content::Adjustment {
                op: op.name,
                params: l["content"]["params"]
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
            }
        };
        let text = match l["text"].as_object() {
            Some(s) => {
                let c = s["color"].as_array().ok_or_else(bad)?;
                let byte = |i: usize| c.get(i).and_then(Value::as_u64).unwrap_or(0) as u8;
                Some(crate::text::TextSpec {
                    text: s["text"].as_str().unwrap_or_default().to_string(),
                    font: s["font"].as_str().unwrap_or_default().to_string(),
                    size: s["size"].as_f64().unwrap_or(32.0) as f32,
                    color: [byte(0), byte(1), byte(2)],
                    x: s["x"].as_i64().unwrap_or(0) as i32,
                    y: s["y"].as_i64().unwrap_or(0) as i32,
                    align: match s["align"].as_u64() {
                        Some(1) => crate::text::Align::Center,
                        Some(2) => crate::text::Align::Right,
                        _ => crate::text::Align::Left,
                    },
                    // UX-298 (older sessions have none: plain text).
                    style: {
                        let n = |i: usize| s["style"][i].as_u64().unwrap_or(0).min(100) as u8;
                        let rgb = |k: usize, def: [u8; 3]| -> [u8; 3] {
                            match s["style_colors"][k].as_array() {
                                Some(c) => {
                                    let b = |i: usize| {
                                        c.get(i).and_then(Value::as_u64).unwrap_or(0) as u8
                                    };
                                    [b(0), b(1), b(2)]
                                }
                                None => def,
                            }
                        };
                        crate::text::Style {
                            outline: n(0).min(30),
                            outline_color: rgb(0, [0, 0, 0]),
                            shadow: n(1),
                            plate: n(2),
                            plate_color: rgb(1, [255, 255, 255]),
                        }
                    },
                })
            }
            None => None,
        };
        layers.push(Layer::from(LayerData {
            styles: crate::engine::styles::list_from_json(&l["styles"]),
            id: l["id"].as_u64().ok_or_else(bad)?,
            name: l["name"].as_str().unwrap_or_default().to_string(),
            visible: l["visible"].as_bool().unwrap_or(true),
            opacity: l["opacity"].as_u64().unwrap_or(100) as u8,
            blend: blend_of_index(n(&l["blend"])?).ok_or_else(bad)?,
            mask,
            content,
            text,
            lock: {
                let on = |i: usize| l["lock"][i].as_bool().unwrap_or(false);
                crate::engine::layers::Locks {
                    alpha: on(0),
                    image: on(1),
                    position: on(2),
                    all: on(3),
                }
            },
            clipped: l["clipped"].as_bool().unwrap_or(false),
            depth: l["depth"].as_u64().unwrap_or(0) as u8,
            expanded: l["expanded"].as_bool().unwrap_or(true),
            deep,
            light,
        }));
    }
    Ok(Stack::from_parts(
        n(&v["w"])?,
        n(&v["h"])?,
        layers,
        n(&v["active"])?,
    ))
}

/// `input` as bytes, for the worker.
pub fn encode_input(input: &Input) -> Vec<u8> {
    let (head, blobs) = input_parts(input);
    frame(&head, &blobs)
}

/// The total length and the pieces of [`encode_input`]'s bytes, in order,
/// for writing them straight where they go (W-24: the page copies a large
/// picture once, into the message, not first into a buffer of its own).
pub fn encode_input_pieces(input: &Input) -> (usize, Vec<Vec<u8>>, Vec<&[u8]>) {
    let (head, blobs) = input_parts(input);
    let h = head.to_string();
    let total = 8 + h.len() + blobs.iter().map(|b| b.len() + 8).sum::<usize>();
    // Each blob follows its own length; the lengths are the small pieces.
    let mut small = vec![[(h.len() as u64).to_le_bytes().to_vec(), h.into_bytes()].concat()];
    small.extend(
        blobs
            .iter()
            .map(|b| (b.len() as u64).to_le_bytes().to_vec()),
    );
    (total, small, blobs)
}

/// The pieces of [`encode_input`]'s bytes in order (the small ones and the
/// pictures), for copying them a part at a time (W-24).
pub fn input_message_pieces<'a>(small: &'a [Vec<u8>], blobs: &[&'a [u8]]) -> Vec<&'a [u8]> {
    let mut pieces: Vec<&[u8]> = vec![&small[0]];
    for (n, b) in small[1..].iter().zip(blobs) {
        pieces.push(n);
        pieces.push(b);
    }
    pieces
}

/// The parts of `pieces` (one message, end to end) that fall in bytes
/// `from..to` of it, each with where it goes in the message.
pub fn window<'a>(pieces: &[&'a [u8]], from: usize, to: usize) -> Vec<(usize, &'a [u8])> {
    let mut out = Vec::new();
    let mut at = 0usize;
    for b in pieces {
        let (lo, hi) = (at.max(from), (at + b.len()).min(to));
        if lo < hi {
            out.push((lo, &b[lo - at..hi - at]));
        }
        at += b.len();
    }
    out
}

fn input_parts(input: &Input) -> (Value, Vec<&[u8]>) {
    let size = |w: usize, h: usize| json!([w, h]);
    let mut blobs: Vec<&[u8]> = vec![image_bytes(&input.img)];
    let alpha = input.alpha.as_ref().map(|a| {
        blobs.push(&a.data);
        size(a.w, a.h)
    });
    let sel = input.sel.as_ref().map(|m| {
        blobs.push(&m.data);
        size(m.w, m.h)
    });
    let images: Vec<Value> = input
        .images
        .iter()
        .map(|(id, im)| {
            blobs.push(image_bytes(im));
            json!([id, im.w, im.h])
        })
        .collect();
    let task = match &input.task {
        Task::Op {
            op,
            params,
            mix,
            proxy,
        } => json!({"op": op, "params": params,
                    "mix": [blend_index(mix.mode), mix.opacity], "proxy": proxy}),
        Task::Session { stacks, active } => {
            let list: Vec<Value> = stacks
                .iter()
                .map(|(name, path, st, modified)| json!({"name": name, "path": path, "modified": modified, "stack": put_stack(st, &mut blobs)}))
                .collect();
            json!({"session": list, "active": active})
        }
        Task::Classic {
            cmd,
            params,
            scope,
            mix,
            rng,
        } => json!({"classic": cmd, "params": params, "scope": scope,
                    "mix": [blend_index(mix.mode), mix.opacity], "rng": rng}),
        Task::Agent { body, id, path } => json!({"agent": body, "id": id, "path": path}),
        Task::ExportAvif { export, mark } => json!({"export_avif": {
            "hdr": export.format == Format::AvifHdr, "quality": export.quality,
            "long_side": export.long_side, "strip": export.strip_metadata,
            "strip_location": export.strip_location,
            "sharpen": export.sharpen, "mark": export.mark,
            "watermark": mark.as_ref().map(|m| json!({
                "text": m.text, "corner": m.corner as u8, "size": m.size,
                "opacity": m.opacity, "dark": m.dark})),
        }}),
        Task::Geometry(shape) => json!({"geometry": match shape {
            Shape::Op { op, params } => json!({"op": op, "params": params}),
            Shape::Resize { w, h } => json!({"resize": [w, h]}),
            Shape::Crop { x, y, w, h } => json!({"crop": [x, y, w, h]}),
            Shape::Rotate { angle, background } => json!({"rotate": angle, "background": background}),
        }}),
    };
    let stack = input.stack.as_ref().map(|st| put_stack(st, &mut blobs));
    let head = json!({
        "task": task,
        "img": size(input.img.w, input.img.h),
        "alpha": alpha,
        "sel": sel,
        "images": images,
        "stack": stack,
    });
    (head, blobs)
}

/// The bytes of [`encode_input`] back as a task.
pub fn decode_input(bytes: &[u8]) -> Result<Input, String> {
    let bad = || "a damaged task".to_string();
    let (h, blobs) = unframe(bytes)?;
    let mut blobs = blobs.into_iter();
    let mut next = || blobs.next().ok_or_else(bad);
    let wh = |v: &Value| -> Option<(usize, usize)> {
        Some((v.get(0)?.as_u64()? as usize, v.get(1)?.as_u64()? as usize))
    };
    let (w, hh) = wh(&h["img"]).ok_or_else(bad)?;
    let img = image_from(w, hh, next()?)?;
    let alpha = match wh(&h["alpha"]) {
        Some((w, hh)) => Some(mask_from(w, hh, next()?)?),
        None => None,
    };
    let sel = match wh(&h["sel"]) {
        Some((w, hh)) => Some(mask_from(w, hh, next()?)?),
        None => None,
    };
    let mut images = Images::new();
    for v in h["images"].as_array().into_iter().flatten() {
        let id = v.get(0).and_then(Value::as_str).ok_or_else(bad)?;
        let (w, hh) = (
            v.get(1).and_then(Value::as_u64).ok_or_else(bad)? as usize,
            v.get(2).and_then(Value::as_u64).ok_or_else(bad)? as usize,
        );
        images.insert(id.to_string(), image_from(w, hh, next()?)?);
    }
    let t = &h["task"];
    let task = if let Some(body) = t["agent"].as_str() {
        Task::Agent {
            body: body.to_string(),
            id: t["id"].as_str().ok_or_else(bad)?.to_string(),
            path: t["path"].as_str().map(str::to_string),
        }
    } else if let Some(e) = t.get("export_avif") {
        let n = |k: &str| e[k].as_u64().unwrap_or(0);
        let mark = e["watermark"]
            .as_object()
            .map(|m| crate::watermark::Watermark {
                text: m
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                corner: match m.get("corner").and_then(Value::as_u64).unwrap_or(0) {
                    1 => crate::watermark::Corner::BottomLeft,
                    2 => crate::watermark::Corner::TopRight,
                    3 => crate::watermark::Corner::TopLeft,
                    4 => crate::watermark::Corner::Center,
                    _ => crate::watermark::Corner::BottomRight,
                },
                size: m.get("size").and_then(Value::as_u64).unwrap_or(5) as u8,
                opacity: m.get("opacity").and_then(Value::as_u64).unwrap_or(60) as u8,
                dark: m.get("dark").and_then(Value::as_bool).unwrap_or(false),
            });
        Task::ExportAvif {
            export: Export {
                format: if e["hdr"].as_bool().unwrap_or(false) {
                    Format::AvifHdr
                } else {
                    Format::Avif
                },
                quality: n("quality") as u8,
                long_side: n("long_side") as usize,
                strip_metadata: e["strip"].as_bool().unwrap_or(false),
                strip_location: e["strip_location"].as_bool().unwrap_or(false),
                mark: e["mark"].as_bool().unwrap_or(false),
                frame_ms: 0,
                sharpen: n("sharpen") as u8,
            },
            mark,
        }
    } else if let Some(cmd) = t["classic"].as_str() {
        Task::Classic {
            cmd: cmd.to_string(),
            params: t["params"].clone(),
            scope: t["scope"].clone(),
            mix: Mix {
                mode: *BlendMode::ALL
                    .get(t["mix"][0].as_u64().unwrap_or(0) as usize)
                    .ok_or_else(bad)?,
                opacity: t["mix"][1].as_u64().unwrap_or(100) as u8,
            },
            rng: t["rng"].as_u64().unwrap_or(1) as u32,
        }
    } else if let Some(g) = t.get("geometry") {
        let n = |v: &Value| v.as_u64().map(|x| x as usize).ok_or_else(bad);
        Task::Geometry(if let Some(op) = g["op"].as_str() {
            Shape::Op {
                op: op.to_string(),
                params: g["params"].as_object().cloned().unwrap_or_default(),
            }
        } else if let Some(r) = g["resize"].as_array() {
            Shape::Resize {
                w: n(&r[0])?,
                h: n(&r[1])?,
            }
        } else if let Some(c) = g["crop"].as_array() {
            Shape::Crop {
                x: n(&c[0])?,
                y: n(&c[1])?,
                w: n(&c[2])?,
                h: n(&c[3])?,
            }
        } else {
            let b = g["background"].as_array().ok_or_else(bad)?;
            let byte = |i: usize| b.get(i).and_then(Value::as_u64).unwrap_or(0) as u8;
            Shape::Rotate {
                angle: g["rotate"].as_f64().ok_or_else(bad)?,
                background: [byte(0), byte(1), byte(2)],
            }
        })
    } else if let Some(list) = t["session"].as_array() {
        let mut stacks = Vec::new();
        for s in list {
            stacks.push((
                s["name"].as_str().unwrap_or_default().to_string(),
                s["path"].as_str().map(str::to_string),
                get_stack(&s["stack"], &mut next)?,
                s["modified"].as_bool().unwrap_or(true),
            ));
        }
        Task::Session {
            stacks,
            active: t["active"].as_u64().unwrap_or(0) as usize,
        }
    } else {
        let mode = t["mix"][0].as_u64().unwrap_or(0) as usize;
        Task::Op {
            op: t["op"].as_str().ok_or_else(bad)?.to_string(),
            params: t["params"].as_object().cloned().unwrap_or_default(),
            mix: Mix {
                mode: *BlendMode::ALL.get(mode).ok_or_else(bad)?,
                opacity: t["mix"][1].as_u64().unwrap_or(100) as u8,
            },
            proxy: t["proxy"].as_u64().map(|v| v as usize),
        }
    };
    let stack = match h.get("stack") {
        Some(v) if !v.is_null() => Some(get_stack(v, &mut next)?),
        _ => None,
    };
    Ok(Input {
        task,
        img,
        alpha,
        sel,
        images,
        stack,
    })
}

/// A result as bytes, for the page.
pub fn encode_output(out: &Result<Output, String>) -> Vec<u8> {
    match out {
        Ok(Output::Image(img)) => frame(&json!({"ok": [img.w, img.h]}), &[image_bytes(img)]),
        Ok(Output::Bytes(b)) => frame(&json!({"bytes": true}), &[b]),
        Ok(Output::Stored(why)) => frame(&json!({"stored": why}), &[]),
        Ok(Output::Classic(img, rng)) => frame(
            &json!({"ok": [img.w, img.h], "rng": rng}),
            &[image_bytes(img)],
        ),
        Ok(Output::Deep(img, lo, rng)) => frame(
            &json!({"deep": [img.w, img.h], "rng": rng}),
            &[image_bytes(img), image_bytes(lo)],
        ),
        Ok(Output::Stack(st)) => {
            let mut blobs = Vec::new();
            let head = json!({"stack": put_stack(st, &mut blobs)});
            frame(&head, &blobs)
        }
        Ok(Output::Agent { reply, after }) => {
            let mut blobs = Vec::new();
            let after = after.as_ref().map(|(st, sel, labels)| {
                let stack = put_stack(st, &mut blobs);
                let sel = sel.as_ref().map(|m| {
                    blobs.push(&m.data);
                    json!([m.w, m.h])
                });
                json!({"stack": stack, "sel": sel, "labels": labels})
            });
            frame(&json!({"agent": {"reply": reply, "after": after}}), &blobs)
        }
        Err(e) => frame(&json!({"err": e}), &[]),
    }
}

/// The bytes of [`encode_output`] back as a result.
pub fn decode_output(bytes: &[u8]) -> Result<Output, String> {
    let (h, blobs) = unframe(bytes)?;
    if let Some(e) = h["err"].as_str() {
        return Err(e.to_string());
    }
    if let Some(a) = h.get("agent") {
        let bad = || "a damaged result".to_string();
        let mut it = blobs.into_iter();
        let mut next = || it.next().ok_or_else(bad);
        let after = match a.get("after") {
            Some(v) if !v.is_null() => {
                let st = get_stack(&v["stack"], &mut next)?;
                let sel = match v["sel"].as_array() {
                    Some(s) => {
                        let n = |i: usize| s.get(i).and_then(Value::as_u64).ok_or_else(bad);
                        Some(mask_from(n(0)? as usize, n(1)? as usize, next()?)?)
                    }
                    None => None,
                };
                let labels = v["labels"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|l| l.as_str().map(str::to_string))
                    .collect();
                Some((st, sel, labels))
            }
            _ => None,
        };
        return Ok(Output::Agent {
            reply: a["reply"].as_str().map(str::to_string),
            after,
        });
    }
    if let Some(why) = h.get("stored") {
        return Ok(Output::Stored(why.as_str().map(str::to_string)));
    }
    if let Some(size) = h.get("deep") {
        let bad = || "a damaged result".to_string();
        let w = size[0].as_u64().ok_or_else(bad)? as usize;
        let hh = size[1].as_u64().ok_or_else(bad)? as usize;
        let img = image_from(w, hh, blobs.first().ok_or_else(bad)?)?;
        let lo = image_from(w, hh, blobs.get(1).ok_or_else(bad)?)?;
        return Ok(Output::Deep(img, lo, h["rng"].as_u64().map(|r| r as u32)));
    }
    if h["bytes"].as_bool() == Some(true) {
        return Ok(Output::Bytes(
            blobs.first().ok_or("a damaged result")?.to_vec(),
        ));
    }
    if let Some(v) = h.get("stack") {
        let mut it = blobs.into_iter();
        let mut next = || it.next().ok_or_else(|| "a damaged result".to_string());
        return get_stack(v, &mut next).map(Output::Stack);
    }
    let w = h["ok"][0].as_u64().ok_or("a damaged result")? as usize;
    let hh = h["ok"][1].as_u64().ok_or("a damaged result")? as usize;
    let img = image_from(w, hh, blobs.first().ok_or("a damaged result")?)?;
    Ok(match h["rng"].as_u64() {
        Some(r) => Output::Classic(img, r as u32),
        None => Output::Image(img),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, [0; 3]);
        for (i, p) in img.px.iter_mut().enumerate() {
            *p = [(i * 7) as u8, (i * 3) as u8, (i / 5) as u8];
        }
        img
    }

    /// L-137: a layer's styles cross to the worker and back.
    #[test]
    fn layer_styles_cross_to_the_worker_and_back() {
        use crate::engine::styles::{LayerStyle, StyleKind};
        let mut st = Stack::new(picture(8, 6));
        st.layers[0].styles = vec![
            LayerStyle::new(StyleKind::OuterGlow),
            LayerStyle::new(StyleKind::Bevel),
        ];
        let mut blobs = Vec::new();
        let head = put_stack(&st, &mut blobs);
        let owned: Vec<Vec<u8>> = blobs.iter().map(|b| b.to_vec()).collect();
        let mut it = owned.iter();
        let mut next = || it.next().map(|b| b.as_slice()).ok_or("short".to_string());
        let back = get_stack(&head, &mut next).unwrap();
        assert_eq!(back.layers[0].styles, st.layers[0].styles);
    }

    fn export_task(hdr: bool, mark: Option<crate::watermark::Watermark>) -> Input {
        Input {
            task: Task::ExportAvif {
                export: Export {
                    format: if hdr { Format::AvifHdr } else { Format::Avif },
                    quality: 70,
                    long_side: 48,
                    strip_metadata: true,
                    strip_location: false,
                    mark: mark.is_some(),
                    frame_ms: 0,
                    sharpen: 1,
                },
                mark,
            },
            img: Image::new(1, 1, [0; 3]),
            alpha: None,
            sel: None,
            images: Images::new(),
            stack: Some(Stack::new(picture(64, 40))),
        }
    }

    /// F-29: an AVIF export crosses to the worker and back with its settings
    /// and its watermark, and its picture.
    #[test]
    fn an_avif_export_task_crosses_to_the_worker_and_back() {
        let mark = crate::watermark::Watermark {
            text: "mine".into(),
            corner: crate::watermark::Corner::TopLeft,
            size: 7,
            opacity: 55,
            dark: true,
        };
        for hdr in [false, true] {
            let input = export_task(hdr, Some(mark.clone()));
            let back = decode_input(&encode_input(&input)).unwrap();
            assert_eq!(back.task, input.task, "hdr {hdr}");
            assert_eq!(back.stack.as_ref().map(|s| s.layers.len()), Some(1));
        }
        let plain = decode_input(&encode_input(&export_task(false, None))).unwrap();
        assert!(matches!(plain.task, Task::ExportAvif { mark: None, .. }));
    }

    /// F-29: running it gives an AVIF of the picture at the size asked for.
    #[test]
    fn an_avif_export_task_makes_the_file() {
        let Ok(Output::Bytes(bytes)) = run(export_task(false, None)) else {
            panic!("bytes");
        };
        assert!(crate::formats::is_avif_file(&bytes));
        let img = crate::formats::load_bytes(&bytes, None).unwrap();
        assert_eq!((img.w, img.h), (48, 30), "scaled to 48 px on the long side");
        // No picture to export is said in words.
        let mut none = export_task(false, None);
        none.stack = None;
        assert!(run(none).is_err());
    }

    /// W-24: a message copied a part at a time is the message.
    #[test]
    fn a_message_copied_in_parts_is_whole() {
        let input = Input {
            task: Task::Op {
                op: "invert".into(),
                params: Default::default(),
                mix: Mix::default(),
                proxy: None,
            },
            img: picture(40, 30),
            alpha: Some(Mask::full(40, 30)),
            sel: None,
            images: Images::new(),
            stack: None,
        };
        let whole = encode_input(&input);
        let (total, small, blobs) = encode_input_pieces(&input);
        assert_eq!(total, whole.len());
        let pieces = input_message_pieces(&small, &blobs);
        for part in [1usize, 7, 64, 1000, total, total + 5] {
            let mut copy = vec![0u8; total];
            let mut at = 0;
            while at < total {
                let end = (at + part).min(total);
                for (to, bytes) in window(&pieces, at, end) {
                    copy[to..to + bytes.len()].copy_from_slice(bytes);
                }
                at = end;
            }
            assert_eq!(copy, whole, "parts of {part} bytes");
        }
    }

    /// W-24: a task survives the trip to the worker and back, and running
    /// it there gives what running it here gives.
    #[test]
    fn a_task_crosses_and_runs_the_same() {
        let mut sel = Mask::full(40, 30);
        sel.data[5] = 0;
        let mut alpha = Mask::full(40, 30);
        alpha.data[7] = 0;
        let mut images = Images::new();
        images.insert("b".into(), picture(10, 8));
        let input = Input {
            task: Task::Op {
                op: "posterize".into(),
                params: json!({"levels": 3}).as_object().unwrap().clone(),
                mix: Mix {
                    mode: BlendMode::Multiply,
                    opacity: 60,
                },
                proxy: None,
            },
            img: picture(40, 30),
            alpha: Some(alpha),
            sel: Some(sel),
            images,
            stack: None,
        };
        let back = decode_input(&encode_input(&input)).unwrap();
        assert_eq!(back, input);
        let here = run(input.clone());
        let there = decode_output(&encode_output(&run(back)));
        assert_eq!(here, there);
        assert!(here.is_ok());
        let quick = Input {
            task: Task::Op {
                op: "posterize".into(),
                params: Map::new(),
                mix: Mix::default(),
                proxy: Some(16),
            },
            ..input
        };
        assert!(run(quick).unwrap().image().unwrap().w <= 16);
        let err = decode_output(&encode_output(&Err("no".into())));
        assert_eq!(err, Err("no".to_string()));
    }

    /// L-111: a pixel task on a 16-bit layer keeps the fractions, here and
    /// after the trip to the worker and back; a layer's fractions cross with
    /// its stack.
    #[test]
    fn a_16_bit_task_keeps_its_fractions_across_the_worker() {
        let n = 512;
        let v: Vec<crate::depth::Rgb16> = (0..n)
            .map(|i| {
                let x = (30.0 * 257.0 + 40.0 * 257.0 * i as f64 / (n - 1) as f64) as u16;
                [x; 3]
            })
            .collect();
        let (img, deep) = crate::depth::Deep::from_u16(n, 1, &v);
        let lo = Image {
            w: n,
            h: 1,
            px: deep.lo.clone(),
        };
        let mut images = Images::new();
        images.insert(DEEP_LO.into(), lo);
        let input = Input {
            task: Task::Op {
                op: "levels".into(),
                params: json!({"in_black": 30, "in_white": 70})
                    .as_object()
                    .unwrap()
                    .clone(),
                mix: Mix::default(),
                proxy: None,
            },
            img: img.clone(),
            alpha: None,
            sel: None,
            images,
            stack: None,
        };
        let back = decode_input(&encode_input(&input)).unwrap();
        assert_eq!(back, input);
        let here = run(input).unwrap();
        let there = decode_output(&encode_output(&Ok(run(back).unwrap()))).unwrap();
        assert_eq!(here, there);
        let Output::Deep(out, lo, None) = here else {
            panic!("a 16-bit result");
        };
        let after = crate::depth::Deep::new(&out, lo.px);
        let mut distinct: Vec<u16> = after.to_u16(&out).iter().map(|p| p[0]).collect();
        distinct.dedup();
        assert!(distinct.len() > 400, "{} steps", distinct.len());
        // A reduced preview of it is a plain picture.
        let quick = Input {
            task: Task::Op {
                op: "levels".into(),
                params: Map::new(),
                mix: Mix::default(),
                proxy: Some(16),
            },
            img,
            alpha: None,
            sel: None,
            images: [(DEEP_LO.to_string(), Image::new(n, 1, [0; 3]))].into(),
            stack: None,
        };
        assert!(matches!(run(quick).unwrap(), Output::Image(_)));
        // The stack: pixels and fractions cross whole.
        let mut st = Stack::new(Image::new(4, 1, [0; 3]));
        let (pic, d) =
            crate::depth::Deep::from_u16(4, 1, &[[1000; 3], [2000; 3], [3000; 3], [65535; 3]]);
        st.layers[0].content = Content::Pixels {
            img: pic,
            alpha: Mask::full(4, 1),
        };
        st.layers[0].deep = Some(d);
        let mut blobs = Vec::new();
        let head = put_stack(&st, &mut blobs);
        let mut it = blobs.into_iter();
        let got = get_stack(&head, &mut || it.next().ok_or("short".to_string())).unwrap();
        assert_eq!(got.layers[0].deep, st.layers[0].deep);
        assert!(got.layers[0].is_deep());
    }

    /// W-24: the open images cross to the worker whole (pixels, masks,
    /// adjustments, text), and the session it makes reads back.
    #[test]
    fn a_session_crosses_and_is_kept() {
        use crate::engine::layers::LayerCmd;
        let mut st = Stack::new(picture(20, 12));
        st.apply_cmd(&LayerCmd::Duplicate, None).unwrap();
        st.apply_cmd(&LayerCmd::Opacity(40), None).unwrap();
        st.apply_cmd(&LayerCmd::MaskFromSelection, Some(&Mask::full(20, 12)))
            .unwrap();
        st.apply_cmd(
            &LayerCmd::AddAdjustment {
                op: "posterize",
                params: json!({"levels": 3}).as_object().unwrap().clone(),
            },
            None,
        )
        .unwrap();
        st.layers[0].text = Some(crate::text::TextSpec {
            text: "Hi".into(),
            font: String::new(),
            size: 12.0,
            color: [1, 2, 3],
            x: 4,
            y: 5,
            align: crate::text::Align::Center,
            style: crate::text::Style {
                outline: 7,
                outline_color: [9, 8, 7],
                shadow: 40,
                plate: 60,
                plate_color: [200, 100, 50],
            },
        });
        let input = Input {
            task: Task::Session {
                stacks: vec![("a.png".into(), Some("/x/a.png".into()), st.clone(), false)],
                active: 0,
            },
            img: Image::new(1, 1, [0; 3]),
            alpha: None,
            sel: None,
            images: Images::new(),
            stack: None,
        };
        let back = decode_input(&encode_input(&input)).unwrap();
        let Task::Session { stacks, .. } = &back.task else {
            panic!("a session")
        };
        assert_eq!(stacks[0].2.layers, st.layers);
        assert_eq!(
            (stacks[0].2.w, stacks[0].2.h, stacks[0].2.active),
            (20, 12, st.active)
        );
        let bytes = decode_output(&encode_output(&run(back)))
            .unwrap()
            .bytes()
            .unwrap();
        let s = crate::storage::Session::decode(&bytes).unwrap();
        assert_eq!(s.images[0].name, "a.png");
        assert!(!s.images[0].modified, "unchanged, as it was");
        let kept = crate::formats::ora::decode(&s.images[0].ora).unwrap();
        assert_eq!(kept.layers.len(), st.layers.len());
    }

    /// W-24: a change of size or shape crosses with all its layers and
    /// gives what it gives here.
    #[test]
    fn a_geometry_task_crosses_and_runs_the_same() {
        use crate::engine::layers::LayerCmd;
        let mut st = Stack::new(picture(20, 12));
        st.apply_cmd(&LayerCmd::Duplicate, None).unwrap();
        st.apply_cmd(&LayerCmd::Opacity(50), None).unwrap();
        // L-18: locks cross too (image-wide geometry is not refused).
        st.apply_cmd(
            &LayerCmd::Lock(crate::engine::layers::LockKind::Position),
            None,
        )
        .unwrap();
        for shape in [
            Shape::Resize { w: 10, h: 6 },
            Shape::Crop {
                x: 2,
                y: 3,
                w: 8,
                h: 5,
            },
            Shape::Rotate {
                angle: 90.0,
                background: [1, 2, 3],
            },
            Shape::Op {
                op: "canvas_size".into(),
                params: json!({"width": 30, "height": 20})
                    .as_object()
                    .unwrap()
                    .clone(),
            },
        ] {
            let input = Input {
                task: Task::Geometry(shape.clone()),
                img: Image::new(1, 1, [0; 3]),
                alpha: None,
                sel: None,
                images: Images::new(),
                stack: Some(st.clone()),
            };
            let back = decode_input(&encode_input(&input)).unwrap();
            assert_eq!(back, input, "{shape:?}");
            let here = run(input).unwrap().stack().unwrap();
            let there = decode_output(&encode_output(&run(back)))
                .unwrap()
                .stack()
                .unwrap();
            assert_eq!(here.layers, there.layers, "{shape:?}");
            assert_eq!(here.layers.len(), 2);
        }
    }

    /// W-24: an agent's call crosses to the worker, runs on the copy, and
    /// its reply and changes come back whole.
    #[test]
    fn an_agent_call_crosses_and_runs_the_same() {
        let mut sel = Mask::full(40, 30);
        sel.data[9] = 0;
        let body = json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": {"name": "apply", "arguments": {"image": "a", "operation": "invert"}}})
        .to_string();
        let input = Input {
            task: Task::Agent {
                body,
                id: "a".into(),
                path: Some("/x/a.png".into()),
            },
            img: Image::new(1, 1, [0; 3]),
            alpha: None,
            sel: Some(sel),
            images: Images::new(),
            stack: Some(Stack::new(picture(40, 30))),
        };
        let crossed = decode_input(&encode_input(&input)).unwrap();
        assert_eq!(crossed, input);
        let here = run(input).unwrap();
        let there = decode_output(&encode_output(&run(crossed))).unwrap();
        assert_eq!(there, here);
        let Output::Agent { reply, after } = here else {
            panic!("not an agent's result")
        };
        assert!(reply.unwrap().contains("\"id\":7"));
        let (st, sel, labels) = after.expect("the call changed the picture");
        assert_eq!(labels.len(), 1, "{labels:?}");
        assert!(sel.is_some());
        assert_ne!(st, Stack::new(picture(40, 30)));
    }

    /// W-24: "stored by the worker" (or why not) crosses whole.
    #[test]
    fn a_stored_session_crosses() {
        for why in [
            None,
            Some("the browser's storage for this site is full".to_string()),
        ] {
            let out = Ok(Output::Stored(why));
            assert_eq!(decode_output(&encode_output(&out)), out);
        }
    }

    /// W-24: the pieces written in order are the bytes of encode_input.
    #[test]
    fn the_pieces_make_the_bytes() {
        let input = Input {
            task: Task::Geometry(Shape::Rotate {
                angle: 90.0,
                background: [1, 2, 3],
            }),
            img: picture(3, 2),
            alpha: Some(Mask::full(3, 2)),
            sel: None,
            images: Images::new(),
            stack: Some(Stack::new(picture(5, 4))),
        };
        let (total, small, blobs) = encode_input_pieces(&input);
        let mut out = small[0].clone();
        for (n, b) in small[1..].iter().zip(&blobs) {
            out.extend_from_slice(n);
            out.extend_from_slice(b);
        }
        assert_eq!(out.len(), total);
        assert_eq!(out, encode_input(&input));
    }
}
