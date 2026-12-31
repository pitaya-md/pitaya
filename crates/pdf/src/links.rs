use crate::{
    page::{Link, LinkTarget, WebAddress},
    text::rect,
};
use hayro::{
    hayro_syntax::{
        Pdf,
        object::{
            Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, Rect, String as PdfString,
        },
        page::Page,
    },
    kurbo::{Affine, Rect as Area},
};
use std::{
    cell::OnceCell,
    collections::{HashMap, HashSet},
};

/// The most names of places that are read.
const MAX_NAMES: usize = 200_000;

/// The places of a file that links lead to.
pub(crate) struct Destinations<'a> {
    pages: HashMap<ObjectIdentifier, usize>,
    sizes: Vec<Affine>,
    catalog: Option<Dict<'a>>,
    names: OnceCell<HashMap<Vec<u8>, Object<'a>>>,
}

impl<'a> Destinations<'a> {
    pub fn new(pdf: &'a Pdf) -> Self {
        let pages = pdf.pages().iter().enumerate();
        let ids = pages.filter_map(|(index, page)| Some((page.raw().obj_id()?, index)));
        Self {
            pages: ids.collect(),
            sizes: pdf.pages().iter().map(|page| transform_of(page)).collect(),
            catalog: pdf.xref().get(pdf.xref().root_id()),
            names: OnceCell::new(),
        }
    }

    pub fn links_of(&self, page: &Page, transform: Affine) -> Vec<Link> {
        let annotations = page.raw().get::<Array>("Annots");
        let annotations = annotations.iter().flat_map(Array::iter::<Dict>);
        let links = annotations.filter_map(|annotation| {
            if annotation.get::<Name>("Subtype")?.as_str() != "Link" {
                return None;
            }
            let area = annotation.get::<Rect>("Rect")?;
            let area = Area::new(area.x0, area.y0, area.x1, area.y1);
            Some(Link {
                bounds: rect(transform.transform_rect_bbox(area)),
                target: self.target(&annotation)?,
            })
        });
        links.collect()
    }

    pub fn outline(&self) -> Option<Dict<'a>> {
        self.catalog.as_ref()?.get("Outlines")
    }

    /// Where a link or an entry of the outline leads.
    pub fn target(&self, item: &Dict) -> Option<LinkTarget> {
        if let Some(destination) = item.get::<Object>("Dest") {
            return self.place(destination);
        }
        let action = item.get::<Dict>("A")?;
        match action.get::<Name>("S")?.as_str() {
            "URI" => {
                let address = action.get::<PdfString>("URI")?;
                let address = String::from_utf8_lossy(address.as_bytes())
                    .trim()
                    .to_owned();
                WebAddress::try_from(address).ok().map(LinkTarget::Web)
            }
            "GoTo" => self.place(action.get::<Object>("D")?),
            _ => None,
        }
    }

    /// A place, or the name of one.
    fn place(&self, destination: Object) -> Option<LinkTarget> {
        let named = match &destination {
            Object::Name(name) => self.named(name.as_ref()),
            Object::String(name) => self.named(name.as_bytes()),
            _ => None,
        };
        let array = match named.unwrap_or(destination) {
            Object::Array(array) => array,
            Object::Dict(dict) => dict.get::<Array>("D")?,
            _ => return None,
        };
        let index = match array.raw_iter().next()? {
            MaybeRef::Ref(page) => *self.pages.get(&page.into())?,
            MaybeRef::NotRef(Object::Number(number)) => usize::try_from(number.as_i64()).ok()?,
            MaybeRef::NotRef(_) => return None,
        };
        let numbers = array.iter::<Object>().map(|value| match value {
            Object::Number(number) => Some(number.as_f64()),
            _ => None,
        });
        let numbers = numbers.collect::<Vec<_>>();
        let kind = array.iter::<Object>().nth(1);
        let kind = kind.and_then(|kind| match kind {
            Object::Name(name) => Some(name.as_str().to_owned()),
            _ => None,
        });
        let top = match kind.as_deref() {
            Some("XYZ") => numbers.get(3),
            Some("FitH" | "FitBH") => numbers.get(2),
            Some("FitR") => numbers.get(5),
            _ => None,
        };
        let top = top.copied().flatten().map(|top| {
            let place = *self.sizes.get(index).unwrap_or(&Affine::IDENTITY)
                * hayro::kurbo::Point::new(0., top);
            place.y.max(0.) as f32
        });
        (index < self.sizes.len()).then_some(LinkTarget::Page { index, top })
    }

    fn named(&self, name: &[u8]) -> Option<Object<'a>> {
        let catalog = self.catalog.as_ref()?;
        if let Some(found) = catalog
            .get::<Dict>("Dests")
            .and_then(|names| names.get::<Object>(name))
        {
            return Some(found);
        }
        self.names
            .get_or_init(|| names_of(catalog))
            .get(name)
            .cloned()
    }
}

/// The names of the tree of a file. They are read once, because an outline can ask for thousands.
fn names_of<'a>(catalog: &Dict<'a>) -> HashMap<Vec<u8>, Object<'a>> {
    let mut found = HashMap::new();
    let mut seen = HashSet::new();
    let root = catalog.get::<Dict>("Names");
    let mut nodes = Vec::from_iter(root.and_then(|names| names.get::<Dict>("Dests")));
    while let Some(node) = nodes.pop() {
        if node.obj_id().is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        let names = node.get::<Array>("Names");
        let mut names = names.iter().flat_map(Array::iter::<Object>);
        while let (Some(key), Some(value)) = (names.next(), names.next()) {
            if found.len() == MAX_NAMES {
                return found;
            }
            if let Object::String(key) = key {
                found.entry(key.as_bytes().to_vec()).or_insert(value);
            }
        }
        let kids = node.get::<Array>("Kids");
        nodes.extend(kids.iter().flat_map(Array::iter::<Dict>));
    }
    found
}

pub(crate) fn transform_of(page: &Page) -> Affine {
    use hayro::hayro_interpret::util::TransformExt;
    page.initial_transform(true).to_kurbo()
}
