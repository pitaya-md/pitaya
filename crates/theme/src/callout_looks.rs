use icons::IconName;

/// A type of callout, with the look it takes unless the theme has one of its own.
#[derive(Clone, Copy, Debug)]
pub struct CalloutLook {
    pub name: &'static str,
    pub icon: IconName,
}

const fn look(name: &'static str, icon: IconName) -> CalloutLook {
    CalloutLook { name, icon }
}

pub const CALLOUT_LOOKS: &[CalloutLook] = &[
    look("note", IconName::Pencil),
    look("abstract", IconName::ClipboardList),
    look("info", IconName::CircleInfo),
    look("todo", IconName::CircleCheck),
    look("tip", IconName::Flame),
    look("success", IconName::Check),
    look("question", IconName::CircleHelp),
    look("warning", IconName::TriangleWarning),
    look("failure", IconName::Close),
    look("danger", IconName::Zap),
    look("bug", IconName::Bug),
    look("example", IconName::ListUnordered),
    look("quote", IconName::Quote),
];
