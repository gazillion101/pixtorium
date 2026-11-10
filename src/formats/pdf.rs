//! #644: several pictures saved as one PDF, a page for each, in the order
//! given: each page is the picture as a JPEG (DCTDecode), its page as big as
//! the picture at `dpi` (so it prints at its size), nothing else in the file.

use crate::core::Image;

use super::{Result, encode_jpeg};

/// The PDF of `pages` at `dpi` dots per inch and JPEG `quality`.
pub fn write(pages: &[Image], dpi: f32, quality: u8) -> Result<Vec<u8>> {
    assert!(!pages.is_empty(), "a PDF has a page");
    let k = 72.0 / dpi.max(1.0);
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets: Vec<usize> = Vec::new();
    let mut obj = |out: &mut Vec<u8>, body: Vec<u8>| {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", offsets.len()).as_bytes());
        out.extend_from_slice(&body);
        out.extend_from_slice(b"\nendobj\n");
    };
    // 1: the catalog, 2: the page list; then three objects a page.
    obj(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    let kids: Vec<String> = (0..pages.len())
        .map(|i| format!("{} 0 R", 3 + 3 * i))
        .collect();
    obj(
        &mut out,
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            pages.len()
        )
        .into_bytes(),
    );
    for (i, p) in pages.iter().enumerate() {
        let (w, h) = (p.w as f32 * k, p.h as f32 * k);
        let (_page, content, image) = (3 + 3 * i, 4 + 3 * i, 5 + 3 * i);
        obj(
            &mut out,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.2} {h:.2}] /Resources << /XObject << /Im0 {image} 0 R >> >> /Contents {content} 0 R >>"
            )
            .into_bytes(),
        );
        let draw = format!("q {w:.2} 0 0 {h:.2} 0 0 cm /Im0 Do Q");
        obj(
            &mut out,
            format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()).into_bytes(),
        );
        let jpeg = encode_jpeg(p, quality)?;
        let mut body = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            p.w,
            p.h,
            jpeg.len()
        )
        .into_bytes();
        body.extend_from_slice(&jpeg);
        body.extend_from_slice(b"\nendstream");
        obj(&mut out, body);
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes(),
    );
    for o in &offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #644: a PDF of two pictures has two pages sized by the pictures at
    /// the dpi, each carrying its JPEG, with a cross-reference table whose
    /// offsets point at the objects.
    #[test]
    fn pictures_make_one_page_each_with_a_true_table() {
        let a = Image::new(300, 200, [200, 30, 30]);
        let b = Image::new(150, 300, [30, 30, 200]);
        let pdf = write(&[a, b], 150.0, 85).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/Count 2"));
        assert!(
            text.contains("/MediaBox [0 0 144.00 96.00]"),
            "300 x 200 px at 150 dpi is 2 x 1.33 in"
        );
        assert!(text.contains("/MediaBox [0 0 72.00 144.00]"));
        assert_eq!(text.matches("/Filter /DCTDecode").count(), 2);
        // Every offset in the table is where its object starts.
        let tail = String::from_utf8_lossy(&pdf[pdf.len() - 40..]).into_owned();
        let xref: usize = tail
            .split("startxref\n")
            .nth(1)
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(pdf[xref..].starts_with(b"xref\n0 9\n"));
        let table = String::from_utf8_lossy(&pdf[xref..]).into_owned();
        let rows: Vec<&str> = table.lines().skip(3).take(8).collect();
        for (n, row) in rows.iter().enumerate() {
            let off: usize = row[..10].parse().unwrap();
            assert!(
                pdf[off..].starts_with(format!("{} 0 obj", n + 1).as_bytes()),
                "object {} at {off}",
                n + 1
            );
        }
        // The JPEG streams are real: they open.
        let jpegs = pdf
            .windows(3)
            .enumerate()
            .filter(|(_, w)| w == &[0xFF, 0xD8, 0xFF])
            .count();
        assert_eq!(jpegs, 2);
    }
}
