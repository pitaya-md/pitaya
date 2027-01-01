//! Notes and tables for programs outside Pitaya: a [`Page`] that is cleaned and stands alone, its
//! HTML or PDF, and tables as CSV.

mod csv;
mod database;
mod diagram;
mod html;
mod page;
mod pdf;
mod plain_markdown;
mod raw_html;
mod read;
mod roomy;

pub use csv::{CsvRow, csv};
pub use database::view_rows;
pub use html::{fragment, html, html_with_mermaid_source};
/// Ends an export that nobody waits for any more.
pub use mermaid::Canceller;
pub use page::{
    Block, Callout, Diagram, DiagramKind, Heading, Inline, List, ListItem, Page, Picture,
    PictureFormat, Style, Table, Target, plain_text,
};
pub use pdf::{PdfError, pdf};
pub use plain_markdown::plain_markdown;
pub use read::{ReadError, Replacement, Run, Shown, read_page};
pub use theme::CalloutTypes;
