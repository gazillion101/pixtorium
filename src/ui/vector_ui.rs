//! #653: a PDF of several pages opens every page, each as a picture of its own
//! (the first twenty), in the window and in the browser.

use crate::formats::vector;
use crate::i18n::tr_args;

/// The most pages of one PDF opened at once.
pub const MOST_PAGES: usize = 20;

impl super::App {
    /// After page 1 of a PDF is open: the other pages, each as its own
    /// picture, with page 1 left as the one shown.
    pub(super) fn open_more_pdf_pages(&mut self, name: &str, bytes: &[u8]) {
        if !vector::is_pdf(bytes) {
            return;
        }
        let Ok(total) = vector::pdf_pages(bytes) else {
            return;
        };
        if total <= 1 {
            return;
        }
        // Page 1 is the last picture opened: when it was refused (no room)
        // the others are not opened either.
        if self.docs.last().is_none_or(|d| d.name != name) {
            return;
        }
        let first = self.docs.len() - 1;
        let upto = total.min(MOST_PAGES);
        let mut opened = 1;
        for page in 1..upto {
            let Ok(img) = vector::render_pdf(bytes, page, None) else {
                break;
            };
            let shown = tr_args(
                "{name} (page {page})",
                &[("name", &name), ("page", &(page + 1))],
            );
            self.add_doc(shown, None, img);
            opened += 1;
        }
        // Page 1 stays the one in view.
        if first < self.docs.len() {
            self.active = first;
        }
        let said = if opened < total {
            tr_args(
                "Opened the first {n} of the PDF's {total} pages, each as its own picture.",
                &[("n", &opened), ("total", &total)],
            )
        } else {
            tr_args(
                "Opened the PDF's {total} pages, each as its own picture.",
                &[("total", &total)],
            )
        };
        self.message = Some(match self.message.take() {
            Some(m) if !m.is_empty() => format!("{m} {said}"),
            _ => said,
        });
    }
}
