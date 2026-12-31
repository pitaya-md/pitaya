//! What a diagram says, for people who do not see it.

use usvg::{Tree, roxmltree};

use crate::{
    Error,
    formulas::{find_texts, put_back, with_a_font},
};

/// A text in a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub text: String,
    /// Left, top, right and bottom.
    pub area: [f64; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Told {
    /// What the author wrote with `accTitle` and `accDescr`.
    pub description: Option<String>,
    /// The texts that show.
    pub words: Vec<Words>,
}

pub(crate) fn read(markup: &str, sources: &[String]) -> Result<Told, Error> {
    let document = roxmltree::Document::parse(markup).map_err(|_| Error::Failed)?;
    let about = document.root_element().children();
    let about = about.filter(|node| matches!(node.tag_name().name(), "title" | "desc"));
    let about: Vec<_> = about
        .filter_map(|node| node.text().map(str::trim))
        .filter(|text| !text.is_empty())
        .collect();
    let tree = Tree::from_xmltree(&document, &with_a_font()).map_err(|_| Error::Failed)?;
    let mut texts = Vec::new();
    find_texts(tree.root(), &mut texts);
    let words = texts.into_iter().map(|text| {
        let lines = text.chunks().iter().map(|chunk| chunk.text());
        let area = text.abs_bounding_box();
        Words {
            text: put_back(&lines.collect::<Vec<_>>().join(" "), sources),
            area: [area.left(), area.top(), area.right(), area.bottom()].map(f64::from),
        }
    });
    let words = words.filter(|words| !words.text.trim().is_empty());
    Ok(Told {
        description: (!about.is_empty()).then(|| about.join(". ")),
        words: words.collect(),
    })
}
