//! The picture model: Google's Gemini image model with the person's own
//! key (docs/requirements/assistant.md, AS-30, AS-31). Pure: the request
//! and the reading of the reply are here; sending is `provider`
//! (desktop) and `web` (browser).

use serde_json::{Value, json};

pub const DEFAULT_MODEL: &str = "gemini-2.5-flash-image";
pub const KEY_PAGE: &str = "https://aistudio.google.com/apikey";
pub const ROOT: &str = "https://generativelanguage.googleapis.com/v1beta";

/// OpenAI's picture model, through its `images/edits` protocol (AS-31).
pub const OPENAI_MODEL: &str = "gpt-image-1";
pub const OPENAI_ROOT: &str = "https://api.openai.com/v1";
pub const OPENAI_KEY_PAGE: &str = "https://platform.openai.com/api-keys";
/// A server on this computer that speaks the same protocol: stable-
/// diffusion.cpp's `sd-server` with an editing model (AS-36).
pub const LOCAL_URL: &str = "http://127.0.0.1:1234";

/// The picture providers: id and name, in the menu's order.
pub const PROVIDERS: [(&str, &str); 4] = [
    ("gemini", "Google Gemini"),
    ("openai", "OpenAI"),
    // OM-29: the generator that ships with the desktop app.
    ("builtin", crate::i18n::n_("Built in (FLUX.2 klein)")),
    ("local", crate::i18n::n_("A server on this computer")),
];

/// The model a picture provider uses unless told otherwise.
pub fn default_model(provider: &str) -> &'static str {
    match provider {
        "openai" => OPENAI_MODEL,
        "local" | "builtin" => "",
        _ => DEFAULT_MODEL,
    }
}

/// How a provider marks where to edit in the mask it is sent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MaskStyle {
    /// OpenAI: the mask is the picture with transparent pixels where to
    /// edit.
    Alpha,
    /// stable-diffusion.cpp: white where to edit.
    White,
}

/// AS-31: what the assistant says when asked to add or change content
/// without a key.
pub const NO_KEY: &str = if cfg!(target_arch = "wasm32") {
    crate::i18n::n_(
        "To add or change things in the picture, set up a picture model under Pictures in the Assistant panel: Google Gemini or OpenAI with your key, or a server on this computer.",
    )
} else {
    // AS-144: the desktop app has its own picture model.
    crate::i18n::n_(
        "To add or change things in the picture, choose a picture model under Pictures in the Assistant panel: the built-in one, free and on this computer, or Google Gemini or OpenAI with your key.",
    )
};

/// The words the model gets with the area and the mask.
pub fn instructions(prompt: &str) -> String {
    format!(
        "Edit the first picture: {prompt}. Change only the white area of the second picture (a mask of the first); \
         keep everything else exactly as it is, including lighting, colors and perspective, so the edit fits in. \
         Return the edited picture at the same size, with nothing else."
    )
}

/// The request: URL, headers and body.
pub fn request(
    key: &str,
    model: &str,
    prompt: &str,
    area_png_base64: &str,
    mask_png_base64: &str,
) -> (String, Vec<(&'static str, String)>, Value) {
    let model = if model.trim().is_empty() {
        DEFAULT_MODEL
    } else {
        model.trim()
    };
    let url = format!("{ROOT}/models/{model}:generateContent");
    let body = json!({
        "contents": [{"parts": [
            {"text": instructions(prompt)},
            {"inline_data": {"mime_type": "image/png", "data": area_png_base64}},
            {"inline_data": {"mime_type": "image/png", "data": mask_png_base64}},
        ]}],
        "generationConfig": {"responseModalities": ["IMAGE"]},
    });
    (url, vec![("x-goog-api-key", key.to_string())], body)
}

/// The picture in the reply (PNG, JPEG or WebP bytes), or the model's
/// words when it sent none.
pub fn picture(v: &Value) -> Result<Vec<u8>, String> {
    if let Some(e) = v.get("error") {
        return Err(format!(
            "picture model: {}",
            e.get("message")
                .and_then(Value::as_str)
                .unwrap_or(&e.to_string())
        ));
    }
    let parts = v["candidates"][0]["content"]["parts"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut words = Vec::new();
    for p in &parts {
        let data = p
            .get("inlineData")
            .or_else(|| p.get("inline_data"))
            .and_then(|d| d["data"].as_str());
        if let Some(d) = data {
            return decode_base64(d).ok_or("picture model: unreadable picture data".to_string());
        }
        if let Some(t) = p["text"].as_str() {
            words.push(t.trim().to_string());
        }
    }
    let why = v["candidates"][0]["finishReason"]
        .as_str()
        .or_else(|| v["promptFeedback"]["blockReason"].as_str())
        .unwrap_or("");
    let said = words.join(" ");
    Err(match (said.is_empty(), why.is_empty()) {
        (false, _) => format!("the picture model did not make a picture; it said: {said}"),
        (true, false) => format!("the picture model did not make a picture ({why})"),
        (true, true) => "the picture model did not make a picture".into(),
    })
}

/// OpenAI's mask: the area with transparency where the black-and-white
/// mask is white (AS-31).
pub fn alpha_mask(area_png: &[u8], mask_png: &[u8]) -> Result<Vec<u8>, String> {
    let area = crate::formats::load_bytes(area_png, None).map_err(|e| e.to_string())?;
    let mask = crate::formats::load_bytes(mask_png, None).map_err(|e| e.to_string())?;
    if (area.w, area.h) != (mask.w, mask.h) {
        return Err("the mask and the area differ in size".into());
    }
    let alpha = crate::core::Mask {
        w: area.w,
        h: area.h,
        data: mask.px.iter().map(|p| 255 - p[0]).collect(),
    };
    crate::formats::encode_rgba(&area, &alpha, crate::formats::Format::Png)
        .map_err(|e| e.to_string())
}

const BOUNDARY: &str = "----PixtoriumPicture7MA4YWxkTrZu0gW";

/// A request ready to send: URL, headers, content type and body.
pub type Request = (String, Vec<(&'static str, String)>, String, Vec<u8>);

/// An `images/edits` request (OpenAI's protocol, multipart). `key` is
/// None for a server on this computer.
pub fn edits_request(
    root: &str,
    key: Option<&str>,
    model: &str,
    prompt: &str,
    area_png: &[u8],
    mask_png: &[u8],
    style: MaskStyle,
) -> Result<Request, String> {
    let url = format!("{}/images/edits", root.trim_end_matches('/'));
    let mut headers = Vec::new();
    if let Some(k) = key {
        headers.push(("Authorization", format!("Bearer {k}")));
    }
    let mask = match style {
        MaskStyle::Alpha => alpha_mask(area_png, mask_png)?,
        MaskStyle::White => mask_png.to_vec(),
    };
    let mut body = Vec::new();
    let mut field = |name: &str, value: &str| {
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    };
    if !model.trim().is_empty() {
        field("model", model.trim());
    }
    field("prompt", &instructions(prompt));
    let mut file = |name: &str, filename: &str, bytes: &[u8]| {
        body.extend_from_slice(
            format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\nContent-Type: image/png\r\n\r\n")
                .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    };
    file("image", "area.png", area_png);
    file("mask", "mask.png", &mask);
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    Ok((
        url,
        headers,
        format!("multipart/form-data; boundary={BOUNDARY}"),
        body,
    ))
}

/// The picture in an `images/edits` reply.
pub fn edits_picture(v: &Value) -> Result<Vec<u8>, String> {
    if let Some(e) = v.get("error") {
        return Err(format!(
            "picture model: {}",
            e.get("message")
                .and_then(Value::as_str)
                .unwrap_or(&e.to_string())
        ));
    }
    let first = &v["data"][0];
    if let Some(b) = first["b64_json"].as_str() {
        return decode_base64(b).ok_or("picture model: unreadable picture data".to_string());
    }
    if first["url"].is_string() {
        return Err(
            "picture model: it sent a link instead of the picture; ask it for base64".into(),
        );
    }
    Err("the picture model did not make a picture".into())
}

/// Standard base64 (with or without padding) to bytes.
pub fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a') as u32 + 26,
            b'0'..=b'9' => (c - b'0') as u32 + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        })
    };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for &c in s.as_bytes() {
        if c == b'=' || c == b'\n' || c == b'\r' || c == b' ' {
            continue;
        }
        acc = (acc << 6) | val(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// A picture model the loop can call: the area, the mask and the prompt
/// in; the picture out.
pub trait Generator {
    fn generate(
        &self,
        prompt: &str,
        area_png_base64: &str,
        mask_png_base64: &str,
    ) -> Result<Vec<u8>, String>;
    /// For the transcript.
    fn describe(&self) -> String;
}

/// A failed picture request in plain words (UX-45): an unreachable server
/// is named by its address, without the network library's words.
pub fn plain_error(error: &str) -> String {
    let Some(rest) = error.strip_prefix("cannot reach ") else {
        return super::presets::explain(error);
    };
    let url = rest.split_once(": ").map_or(rest, |(u, _)| u);
    // The server's address: scheme, host and port, without the path.
    let origin = match url.find("://") {
        Some(i) => {
            let host = &url[i + 3..];
            &url[..i + 3 + host.find('/').unwrap_or(host.len())]
        }
        None => url,
    };
    if super::presets::is_local_root(origin) {
        crate::i18n::en_args(
            "The picture server at {origin} isn't answering. Is it running?",
            &[("origin", &origin)],
        )
    } else {
        crate::i18n::en_args(
            "Cannot reach the picture service at {origin}: check the connection.",
            &[("origin", &origin)],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UX-45: an unreachable picture server is said in plain words.
    #[test]
    fn unreachable_servers_in_plain_words() {
        assert_eq!(
            plain_error(
                "cannot reach http://127.0.0.1:1234/v1/images/edits: io: Connection refused (os error 111)"
            ),
            "The picture server at http://127.0.0.1:1234 isn't answering. Is it running?"
        );
        assert_eq!(
            plain_error("cannot reach https://api.openai.com/v1/images/edits: dns failed"),
            "Cannot reach the picture service at https://api.openai.com: check the connection."
        );
        assert!(plain_error("401 bad key").contains("did not accept this key"));
    }

    #[test]
    fn the_request_carries_the_area_the_mask_and_the_words() {
        let (url, headers, body) = request("k", "", "add a boat", "AAAA", "BBBB");
        assert_eq!(
            url,
            format!("{ROOT}/models/{DEFAULT_MODEL}:generateContent")
        );
        assert_eq!(headers[0], ("x-goog-api-key", "k".to_string()));
        let parts = body["contents"][0]["parts"].as_array().unwrap();
        assert!(parts[0]["text"].as_str().unwrap().contains("add a boat"));
        assert!(parts[0]["text"].as_str().unwrap().contains("white area"));
        assert_eq!(parts[1]["inline_data"]["data"], "AAAA");
        assert_eq!(parts[2]["inline_data"]["data"], "BBBB");
        assert_eq!(body["generationConfig"]["responseModalities"][0], "IMAGE");
        let (url, ..) = request("k", " my-model ", "x", "", "");
        assert!(url.contains("/models/my-model:"));
    }

    #[test]
    fn the_reply_is_a_picture_or_the_models_words() {
        let ok = json!({"candidates": [{"content": {"parts": [
            {"text": "Here"},
            {"inlineData": {"mimeType": "image/png", "data": "aGVsbG8="}}]}}]});
        assert_eq!(picture(&ok).unwrap(), b"hello");
        let words = json!({"candidates": [{"content": {"parts": [{"text": "I cannot do that."}]},
                                           "finishReason": "STOP"}]});
        assert_eq!(
            picture(&words).unwrap_err(),
            "the picture model did not make a picture; it said: I cannot do that."
        );
        let blocked = json!({"candidates": [{"finishReason": "SAFETY"}]});
        assert!(picture(&blocked).unwrap_err().contains("(SAFETY)"));
        let err = json!({"error": {"message": "API key not valid"}});
        assert_eq!(
            picture(&err).unwrap_err(),
            "picture model: API key not valid"
        );
    }

    #[test]
    fn an_edits_request_is_multipart_with_the_picture_and_the_mask() {
        use crate::core::{Image, Mask};
        use crate::formats::{Format, encode};
        let area = encode(&Image::new(4, 2, [10, 20, 30]), Format::Png).unwrap();
        let mut m = Image::new(4, 2, [0, 0, 0]);
        m.set(1, 0, [255, 255, 255]);
        let mask = encode(&m, Format::Png).unwrap();
        let (url, headers, ct, body) = edits_request(
            "http://127.0.0.1:1234/v1/",
            None,
            "",
            "a boat",
            &area,
            &mask,
            MaskStyle::White,
        )
        .unwrap();
        assert_eq!(url, "http://127.0.0.1:1234/v1/images/edits");
        assert!(headers.is_empty(), "no key for a local server");
        assert!(ct.starts_with("multipart/form-data; boundary="));
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("name=\"prompt\"\r\n\r\nEdit the first picture: a boat."));
        assert!(text.contains("name=\"image\"; filename=\"area.png\""));
        assert!(text.contains("name=\"mask\"; filename=\"mask.png\""));
        assert!(!text.contains("name=\"model\""));
        assert!(text.trim_end().ends_with("--"));
        // OpenAI: a key, a model, and the mask as transparency in the area.
        let (_, headers, _, body) = edits_request(
            OPENAI_ROOT,
            Some("sk-1"),
            OPENAI_MODEL,
            "a boat",
            &area,
            &mask,
            MaskStyle::Alpha,
        )
        .unwrap();
        assert_eq!(headers[0], ("Authorization", "Bearer sk-1".to_string()));
        assert!(String::from_utf8_lossy(&body).contains("name=\"model\"\r\n\r\ngpt-image-1"));
        let png = alpha_mask(&area, &mask).unwrap();
        let (img, alpha) = crate::formats::load_bytes_rgba(&png, None).unwrap();
        let alpha = alpha.unwrap_or_else(|| Mask::full(img.w, img.h));
        assert_eq!(img.get(0, 0), [10, 20, 30]);
        assert_eq!(
            (alpha.get(1, 0), alpha.get(0, 0)),
            (0, 255),
            "transparent where to edit"
        );
        let ok = json!({"data": [{"b64_json": "aGVsbG8="}]});
        assert_eq!(edits_picture(&ok).unwrap(), b"hello");
        assert!(
            edits_picture(&json!({"data": [{"url": "http://x"}]}))
                .unwrap_err()
                .contains("link")
        );
        assert_eq!(
            edits_picture(&json!({"error": {"message": "bad key"}})).unwrap_err(),
            "picture model: bad key"
        );
    }

    #[test]
    fn base64_round_trips() {
        for bytes in [
            &b""[..],
            b"a",
            b"ab",
            b"abc",
            b"hello, world",
            &[0u8, 255, 128, 7],
        ] {
            let enc = crate::mcp::base64(bytes);
            assert_eq!(decode_base64(&enc).unwrap(), bytes);
            assert_eq!(decode_base64(enc.trim_end_matches('=')).unwrap(), bytes);
        }
        assert!(decode_base64("a*b").is_none());
    }
}
