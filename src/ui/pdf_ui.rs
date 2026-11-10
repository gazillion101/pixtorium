//! #644: File › Save all as PDF…: every open picture, a page each, in the
//! order of the tabs (desktop).

use crate::i18n::{tr, tr_args};

impl super::App {
    /// Asks for a file and writes the open pictures into it.
    pub(super) fn save_all_as_pdf(&mut self) {
        if self.docs.is_empty() {
            return;
        }
        let pages: Vec<crate::core::Image> = self.docs.iter().map(|d| d.composite()).collect();
        let bytes = match crate::formats::pdf::write(&pages, 200.0, 85) {
            Ok(b) => b,
            Err(e) => {
                self.message = Some(tr_args(
                    "Can't save the PDF: {err}",
                    &[("err", &e.to_string())],
                ));
                return;
            }
        };
        if std::env::var_os("PIXTORIUM_NO_DIALOGS").is_some() {
            return; // tests: as if canceled
        }
        let Some(path) = rfd::FileDialog::new()
            .set_title(tr("Save all as PDF"))
            .set_file_name("pictures.pdf")
            .add_filter("PDF", &["pdf"])
            .save_file()
        else {
            return;
        };
        self.message = Some(match std::fs::write(&path, &bytes) {
            Ok(()) => tr_args(
                "Saved {n} pages to {file}",
                &[("n", &pages.len()), ("file", &path.display())],
            ),
            Err(e) => tr_args("Can't save the PDF: {err}", &[("err", &e)]),
        });
    }
}
