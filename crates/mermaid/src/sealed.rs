use std::ops::Range;

use usvg::{Group, Node, NonZeroRect, Tree, roxmltree};

const LINK: &str = "pitaya-link-";

#[derive(Default)]
pub(crate) struct Sealed {
    pub markup: String,
    pub size: Option<(f64, f64)>,
    /// Where the area of the picture starts.
    pub corner: (f64, f64),
    /// Where the links of the picture lead. The markup only has the number of each.
    pub addresses: Vec<String>,
}

/// Takes out the addresses that lead out of the picture. What draws SVG would open the files of the
/// user that a picture names.
pub(crate) fn seal(markup: &str) -> Sealed {
    let mut sealed = Sealed::default();
    let mut kept = 0;
    let mut replace = |sealed: &mut Sealed, range: Range<usize>, new: &str| {
        sealed.markup.push_str(&markup[kept..range.start]);
        sealed.markup.push_str(new);
        kept = range.end;
    };
    let mut is_inside = false;
    let mut place = 0;
    while let Some(start) = markup[place..].find('<').map(|start| place + start) {
        let attributes;
        (attributes, place) = read_tag(markup, start);
        let tag = &markup[start + 1..place];
        let tag = tag.split(|c: char| c.is_whitespace() || matches!(c, '/' | '>'));
        let tag = tag.into_iter().next().unwrap_or_default();
        let is_root = !is_inside && tag == "svg";
        is_inside |= is_root;
        let is_address = |name: &str| name == "href" || name.ends_with(":href");
        let address = attributes
            .iter()
            .filter(|(name, _)| tag == "a" && is_address(&markup[name.clone()]))
            .find_map(|(_, value)| unescaped(&markup[value.clone()]));
        if let Some(address) = address {
            let id = format!(" id=\"{LINK}{}\"", sealed.addresses.len());
            let end = start + 1 + tag.len();
            replace(&mut sealed, end..end, &id);
            sealed.addresses.push(address);
        }
        for (name, value) in attributes {
            match &markup[name.clone()] {
                "viewBox" if is_root => {
                    sealed.corner = corner(&markup[value.clone()]);
                    sealed.size = extent(&markup[value]);
                }
                // The area alone says how large the picture is, so that a part of it can show.
                "width" | "height" if is_root => {
                    replace(&mut sealed, name.start..value.end + 1, "");
                }
                "id" if tag == "a" => replace(&mut sealed, name.start..value.end + 1, ""),
                name if is_address(name)
                    && (tag == "a" || !markup[value.clone()].starts_with('#')) =>
                {
                    replace(&mut sealed, value, "");
                }
                _ => {}
            }
        }
    }
    sealed.markup.push_str(&markup[kept..]);
    sealed
}

/// The value of an attribute as it was before it went into the markup.
fn unescaped(value: &str) -> Option<String> {
    let markup = format!("<a b=\"{value}\"/>");
    let document = roxmltree::Document::parse(&markup).ok()?;
    let address = document.root_element().attribute("b")?.trim();
    (!address.is_empty()).then(|| address.to_owned())
}

/// Where each link of a sealed picture is, in parts of its width and its height.
pub(crate) fn places(markup: &str) -> Result<Vec<(usize, [f32; 4])>, usvg::Error> {
    let tree = Tree::from_str(markup, &usvg::Options::default())?;
    let mut places = Vec::new();
    find_links(tree.root(), &mut |number, link| {
        let Some(area) = area(link) else {
            return;
        };
        let (width, height) = (tree.size().width(), tree.size().height());
        places.push((
            number,
            [
                area.left() / width,
                area.top() / height,
                area.right() / width,
                area.bottom() / height,
            ],
        ));
    });
    Ok(places)
}

fn find_links(group: &Group, found: &mut impl FnMut(usize, &Group)) {
    let number = group.id().strip_prefix(LINK);
    if let Some(number) = number.and_then(|number| number.parse().ok()) {
        found(number, group);
    }
    for child in group.children() {
        if let Node::Group(child) = child {
            find_links(child, found);
        }
    }
}

/// The shapes alone. No fonts are loaded here, and text without glyphs counts as a point in the
/// corner of the picture.
fn area(group: &Group) -> Option<NonZeroRect> {
    let areas = group.children().iter().filter_map(|child| match child {
        Node::Group(child) => area(child),
        Node::Path(path) => path.abs_bounding_box().to_non_zero_rect(),
        Node::Image(_) | Node::Text(_) => None,
    });
    areas.reduce(|one, other| {
        NonZeroRect::from_ltrb(
            one.left().min(other.left()),
            one.top().min(other.top()),
            one.right().max(other.right()),
            one.bottom().max(other.bottom()),
        )
        .unwrap_or(one)
    })
}

/// An area of a sealed picture. The picture stays as it is inside of another one, because its
/// percentages count on its size.
pub(crate) fn showing(
    markup: &str,
    (width, height): (f64, f64),
    [left, top, right, bottom]: [f64; 4],
) -> Option<String> {
    let (before, picture) = markup.split_once("<svg")?;
    let (wide, high) = (right - left, bottom - top);
    Some(format!(
        "{before}<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{left} {top} {wide} {high}\">\
         <svg width=\"{width}\" height=\"{height}\"{picture}</svg>"
    ))
}

/// Puts other markup in place of single characters of the text that shows. Everywhere else they go.
pub(crate) fn with_text(markup: &str, replace: impl Fn(char) -> Option<String>) -> String {
    let mut new = String::with_capacity(markup.len());
    let mut place = 0;
    let mut is_shown = true;
    while place < markup.len() {
        let is_tag = markup[place..].starts_with('<');
        let end = match is_tag {
            true => read_tag(markup, place).1,
            false => markup[place..]
                .find('<')
                .map_or(markup.len(), |end| place + end),
        };
        let part = &markup[place..end];
        if is_tag {
            is_shown = !["<title", "<desc", "<style"]
                .iter()
                .any(|tag| part.starts_with(tag));
        }
        for letter in part.chars() {
            match replace(letter) {
                Some(other) if !is_tag && is_shown => new.push_str(&other),
                Some(_) => {}
                None => new.push(letter),
            }
        }
        place = end;
    }
    new
}

fn corner(area: &str) -> (f64, f64) {
    let mut numbers = area.split_whitespace().map_while(|it| it.parse().ok());
    (numbers.next().unwrap_or(0.), numbers.next().unwrap_or(0.))
}

fn extent(area: &str) -> Option<(f64, f64)> {
    let mut numbers = area.split_whitespace().skip(2).map(str::parse::<f64>);
    let mut side = || {
        let side = numbers.next()?.ok()?;
        (side.is_finite() && side > 0.).then_some(side)
    };
    side().zip(side())
}

type Attribute = (Range<usize>, Range<usize>);

/// The names and the values of a tag, and where it ends.
fn read_tag(markup: &str, start: usize) -> (Vec<Attribute>, usize) {
    let mut attributes = Vec::new();
    let mut place = start + 1;
    loop {
        let rest = &markup[place..];
        let Some(next) = rest.find(['"', '\'', '>']) else {
            return (attributes, markup.len());
        };
        let quote = rest.as_bytes()[next];
        if quote == b'>' {
            return (attributes, place + next + 1);
        }
        let before = rest[..next].trim_end().trim_end_matches('=').trim_end();
        let name = before
            .rfind(char::is_whitespace)
            .map_or(0, |space| space + 1);
        let value = place + next + 1;
        let Some(length) = markup[value..].find(quote as char) else {
            return (attributes, markup.len());
        };
        attributes.push((place + name..place + before.len(), value..value + length));
        place = value + length + 1;
    }
}
