/// Tests joined by `OR`, `-` and parentheses.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Tree<T> {
    All(Vec<Self>),
    Any(Vec<Self>),
    Not(Box<Self>),
    Test(T),
}

impl<T> Tree<T> {
    pub fn everything() -> Self {
        Self::All(Vec::new())
    }

    /// Without a part there is nothing to ask for.
    pub fn all(mut parts: Vec<Self>) -> Option<Self> {
        match parts.len() {
            0 | 1 => parts.pop(),
            _ => Some(Self::All(parts)),
        }
    }

    pub fn any(mut parts: Vec<Self>) -> Option<Self> {
        match parts.len() {
            0 | 1 => parts.pop(),
            _ => Some(Self::Any(parts)),
        }
    }

    pub fn accepts(&self, test: &impl Fn(&T) -> bool) -> bool {
        self.decide(&|leaf| Some(test(leaf))) == Some(true)
    }

    /// `None` when it depends on a test whose answer is not known.
    pub fn decide(&self, test: &impl Fn(&T) -> Option<bool>) -> Option<bool> {
        let first = |parts: &[Self], decisive: bool| {
            let mut is_known = true;
            for part in parts {
                match part.decide(test) {
                    Some(answer) if answer == decisive => return Some(decisive),
                    Some(_) => {}
                    None => is_known = false,
                }
            }
            is_known.then_some(!decisive)
        };
        match self {
            Self::All(parts) => first(parts, false),
            Self::Any(parts) => first(parts, true),
            Self::Not(part) => part.decide(test).map(|answer| !answer),
            Self::Test(leaf) => test(leaf),
        }
    }

    /// The tests that are not excluded.
    pub fn visit_wanted<'a>(&'a self, visit: &mut impl FnMut(&'a T)) {
        match self {
            Self::All(parts) | Self::Any(parts) => {
                parts.iter().for_each(|part| part.visit_wanted(visit));
            }
            Self::Not(_) => {}
            Self::Test(leaf) => visit(leaf),
        }
    }

    pub fn try_map<'a, U, E>(
        &'a self,
        map: &mut impl FnMut(&'a T) -> Result<U, E>,
    ) -> Result<Tree<U>, E> {
        let mut each = |parts: &'a [Self]| -> Result<Vec<_>, E> {
            parts.iter().map(|part| part.try_map(map)).collect()
        };
        Ok(match self {
            Self::All(parts) => Tree::All(each(parts)?),
            Self::Any(parts) => Tree::Any(each(parts)?),
            Self::Not(part) => Tree::Not(Box::new(part.try_map(map)?)),
            Self::Test(leaf) => Tree::Test(map(leaf)?),
        })
    }
}
