use note_text::LinkTarget;

/// The reader asked to open a link. Whoever shows the note decides what that means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenLink {
    pub target: LinkTarget,
    pub in_new_tab: bool,
}
