use gpui::SharedString;
use markdown::callout_family;
use theme::{CALLOUT_LOOKS, CalloutTypes};
use ui::IconName;

/// The type written in `[!type]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CalloutKind {
    name: Box<str>,
    known: usize,
    label: Option<SharedString>,
}

impl CalloutKind {
    pub fn new(written: &str, declared: &CalloutTypes) -> Self {
        let name = written.trim().to_lowercase();
        let declared = declared.get(&*name);
        let family = callout_family(declared.map_or(&name, |declared| &declared.name));
        let known = CALLOUT_LOOKS.iter().position(|known| known.name == family);
        Self {
            name: name.into(),
            known: known.unwrap_or_default(),
            label: declared
                .and_then(|declared| declared.label.as_deref())
                .map(|label| label.to_owned().into()),
        }
    }

    /// The names of the types that look different, in the order to offer them.
    pub fn known() -> impl Iterator<Item = &'static str> {
        CALLOUT_LOOKS.iter().map(|known| known.name)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The type that this one is another name of. Unknown types look like notes.
    pub fn known_as(&self) -> &'static str {
        CALLOUT_LOOKS[self.known].name
    }

    pub fn icon(&self) -> IconName {
        CALLOUT_LOOKS[self.known].icon
    }

    /// The title of a callout that has none.
    pub fn label(&self) -> SharedString {
        if let Some(label) = &self.label {
            return label.clone();
        }
        let mut characters = self.name.chars();
        let first = characters.next().into_iter().flat_map(char::to_uppercase);
        first.chain(characters).collect::<String>().into()
    }
}
