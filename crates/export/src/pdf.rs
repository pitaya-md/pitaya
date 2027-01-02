//! The page as a PDF, drawn here and not by a browser. The text stays text: it can be selected,
//! searched and read aloud.
//!
//! [`flow`] turns the blocks into pieces that never break, [`pagination`] puts the pieces on pages,
//! and [`paint`] draws them.

mod flow;
mod look;
mod pagination;
mod paint;
mod picture;
mod text;

use language::tr;
use mermaid::Canceller;

use large_stack::with_large_stack;

use crate::page::Page;

#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    #[error("{}", tr!("a font of the system cannot be put into a PDF"))]
    Font,
    #[error("{}", tr!("nobody waits for the PDF any more"))]
    Cancelled,
    #[error("{}", tr!("the PDF could not be made: {reason}", reason = .0))]
    Document(String),
}

/// The page as a PDF file that needs no other file, in the light look of the app, on A4.
///
/// Uses the fonts of the system. Takes a while, so call it from a background thread.
pub fn pdf(page: &Page, canceller: &Canceller) -> Result<Vec<u8>, PdfError> {
    // Pictures in SVG are read by functions that call themselves.
    let made = with_large_stack("export", || {
        let flow = flow::Flow::of(page, canceller);
        if canceller.is_cancelled() {
            return Err(PdfError::Cancelled);
        }
        let sheets = pagination::paginate(&flow.pieces, &flow.tables, look::BODY_HEIGHT);
        paint::paint(&page.title, flow, &sheets)
    });
    made.unwrap_or_else(|| {
        Err(PdfError::Document(
            tr!("something in the note broke it").into(),
        ))
    })
}
