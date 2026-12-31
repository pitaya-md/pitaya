use css::Location;
use thiserror::Error;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Error)]
#[error("{}:{}:{}: {issue}", location.sheet, location.line, location.column)]
pub struct Diagnostic {
    pub location: Location,
    pub issue: Issue,
}

/// Why something in a community theme has no effect, or less effect than it asks for.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Error)]
#[non_exhaustive]
pub enum Issue {
    #[error(transparent)]
    Css(css::Issue),
    #[error("`{0}` matches none of the public hooks")]
    UnknownHook(Box<str>),
    #[error("`{0}` has no effect on macOS and Windows, which draw these surfaces themselves")]
    SystemSurface(Box<str>),
    #[error("`{variable}` cannot be `{value}`")]
    InvalidToken { variable: Box<str>, value: Box<str> },
    #[error("`{0}` is not a theme token and nothing uses it")]
    UnusedVariable(Box<str>),
    #[error("`{0}` changes the theme only when set on `body`; here it reaches this rule's hooks")]
    LocalToken(Box<str>),
    #[error("`{0}` is set on the root element, but `body` sets it again")]
    ShadowedToken(Box<str>),
    #[error("the font `{0}` has no `.ttf` or `.otf` file inside the theme")]
    FontOutside(Box<str>),
    #[error("`{0}` names no `.svg` file inside the theme")]
    IconOutside(Box<str>),
    #[error("`{0}` is no `.png`, `.jpg`, `.webp` or `.svg` file inside the theme")]
    PictureOutside(Box<str>),
}

impl From<css::Diagnostic> for Diagnostic {
    fn from(diagnostic: css::Diagnostic) -> Self {
        Self {
            location: diagnostic.location,
            issue: Issue::Css(diagnostic.issue),
        }
    }
}
