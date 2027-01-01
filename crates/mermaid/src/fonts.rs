use std::{sync::Arc, thread};

use html_escape::encode_double_quoted_attribute;
use usvg::{Node, Options, Tree, fontdb::Database};

use crate::{Canceller, Error, Font, Look, Svg, render};

const STACK: usize = 16 * 1024 * 1024;

/// Like [`render`], with the words as wide as `usvg` draws them, on a thread with a large stack. It
/// waits for that thread, and a panic there is an error.
pub fn render_with_fonts(
    source: &str,
    look: &Look,
    canceller: &Canceller,
    fonts: Arc<Database>,
) -> Result<Option<Svg>, Error> {
    let draw = move || {
        render(source, look, canceller, move |text, font| {
            width(text, &font, &fonts)
        })
    };
    thread::scope(|scope| {
        let worker = thread::Builder::new()
            .name("mermaid".into())
            .stack_size(STACK)
            .spawn_scoped(scope, draw);
        let worker = worker.map_err(|_| Error::Failed)?;
        worker.join().unwrap_or(Err(Error::Failed))
    })
}

/// How wide a line of text is in an SVG. The line under it tells, because the letters do not reach
/// over the spaces.
fn width(text: &str, font: &Font, fonts: &Arc<Database>) -> Option<f64> {
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\"><text xml:space=\"preserve\" \
         text-decoration=\"underline\" font-family=\"{}\" font-size=\"{}\" font-weight=\"{}\">{}</text></svg>",
        encode_double_quoted_attribute(font.family),
        font.size,
        encode_double_quoted_attribute(font.weight),
        html_escape::encode_text(text),
    );
    let options = Options {
        fontdb: fonts.clone(),
        ..Options::default()
    };
    let tree = Tree::from_str(&svg, &options).ok()?;
    let text = tree.root().children().iter().find_map(|node| match node {
        Node::Text(text) => Some(text),
        _ => None,
    })?;
    let lines = text
        .layouted()
        .iter()
        .filter_map(|span| span.underline.as_ref());
    Some(
        lines
            .map(|line| f64::from(line.data().bounds().width()))
            .sum(),
    )
}
