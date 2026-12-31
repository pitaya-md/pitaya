use cssparser::{ParseError, ParseErrorKind, Parser, Token, match_ignore_ascii_case, parse_nth};

use super::{
    AttributeOperation, AttributeOperator, AttributeTest, ChildPosition, Combinator, Compound,
    PseudoElement, Selector, SelectorList, Simple, Specificity, StateTest,
};
use crate::Issue;
use crate::diagnostic::{Position, excerpt};

pub(crate) struct ParsedSelectors {
    pub(crate) selectors: SelectorList,
    pub(crate) rejected: Vec<(Position, Issue)>,
}

enum Rejection {
    Unsupported(Box<str>),
    TooComplex,
}

type ParseSelector<T> = Result<T, ParseError<Rejection>>;

/// Deeper than any real selector. Matching recurses once per compound and per nested list.
const MAX_DEPTH: usize = 128;

struct SelectorParser<'p> {
    parent: Option<&'p SelectorList>,
    /// How many functions such as `:is()` are around the current selector.
    nesting: usize,
    is_in_has: bool,
    rejected: Vec<(Position, Issue)>,
}

/// Parses the prelude of a style rule. An unsupported selector is dropped alone. A malformed one
/// invalidates the whole list, as CSS requires.
pub(crate) fn parse_selector_list(
    input: &mut Parser<'_>,
    parent: Option<&SelectorList>,
) -> Result<ParsedSelectors, ParseError<Issue>> {
    let start = input.position();
    let mut parser = SelectorParser {
        parent,
        nesting: 0,
        is_in_has: false,
        rejected: Vec::new(),
    };
    match parser.parse_list(input, parent.is_some()) {
        Ok(selectors) => Ok(ParsedSelectors {
            selectors: selectors.into(),
            rejected: parser.rejected,
        }),
        Err(_) => {
            while input.next().is_ok() {}
            let text = excerpt(input.slice_from(start));
            Err(ParseError::custom(Issue::InvalidSelector(text)))
        }
    }
}

impl SelectorParser<'_> {
    fn parse_list(
        &mut self,
        input: &mut Parser<'_>,
        is_nested_rule: bool,
    ) -> ParseSelector<Vec<Selector>> {
        let selectors = input.parse_comma_separated(|input| {
            input.skip_whitespace();
            let start = input.position();
            let position = input.current_source_location().into();
            match self.parse_selector(input, is_nested_rule) {
                Ok(selector) => Ok(Some(selector)),
                Err(ParseError {
                    kind: ParseErrorKind::Custom(rejection),
                }) => {
                    while input.next().is_ok() {}
                    let selector = excerpt(input.slice_from(start));
                    let issue = match rejection {
                        Rejection::TooComplex => Issue::SelectorTooComplex(selector),
                        Rejection::Unsupported(feature) => {
                            Issue::UnsupportedSelector { selector, feature }
                        }
                    };
                    self.rejected.push((position, issue));
                    Ok(None)
                }
                Err(error) => Err(error),
            }
        })?;
        Ok(selectors.into_iter().flatten().collect())
    }

    fn parse_forgiving_list(&mut self, input: &mut Parser<'_>) -> SelectorList {
        input
            .parse_comma_separated_ignoring_errors(|input| {
                input.skip_whitespace();
                let start = input.position();
                let position = input.current_source_location().into();
                let selectors = self.parse_list(input, false);
                if selectors.is_err() {
                    while input.next().is_ok() {}
                    let text = excerpt(input.slice_from(start));
                    self.rejected.push((position, Issue::InvalidSelector(text)));
                }
                selectors
            })
            .into_iter()
            .flatten()
            .collect()
    }

    fn parse_selector(
        &mut self,
        input: &mut Parser<'_>,
        is_nested_rule: bool,
    ) -> ParseSelector<Selector> {
        let start = input.position();
        let position = input.current_source_location().into();
        let leading = input.try_parse(parse_explicit_combinator).ok();
        if leading.is_some() && !is_nested_rule {
            return Err(ParseError::unexpected_token());
        }

        let mut uses_parent = false;
        let mut uses_pseudo_element = None;
        let mut compounds =
            vec![self.parse_compound(input, &mut uses_parent, &mut uses_pseudo_element)?];
        let mut combinators = Vec::new();
        while let Some(combinator) = parse_combinator(input)? {
            if compounds.len() == MAX_DEPTH {
                return Err(ParseError::custom(Rejection::TooComplex));
            }
            if let Some(pseudo) = uses_pseudo_element {
                return unsupported(format!("::{}", pseudo.name()));
            }
            combinators.push(combinator);
            compounds.push(self.parse_compound(
                input,
                &mut uses_parent,
                &mut uses_pseudo_element,
            )?);
        }

        if let Some(parent) = self.parent
            && is_nested_rule
            && (leading.is_some() || !uses_parent)
        {
            compounds.insert(0, vec![Simple::Is(parent.clone())]);
            combinators.insert(0, leading.unwrap_or(Combinator::Descendant));
        }

        let nested_depth = compounds.iter().flatten().map(Simple::depth).max();
        let depth = compounds.len() + nested_depth.unwrap_or(0);
        if depth > MAX_DEPTH {
            return Err(ParseError::custom(Rejection::TooComplex));
        }
        let specificity = compounds.iter().flatten().map(Simple::specificity).fold(
            uses_pseudo_element.map_or(Specificity::default(), |_| Specificity::TYPE),
            Specificity::plus,
        );
        let Some(mut subject) = compounds.pop() else {
            return Err(ParseError::unexpected_token());
        };
        let pseudo_element = uses_pseudo_element.take();
        if pseudo_element.is_some() && subject.is_empty() {
            subject.push(Simple::Universal);
        }
        Ok(Selector {
            subject,
            pseudo_element,
            context: combinators.into_iter().zip(compounds).rev().collect(),
            specificity,
            depth,
            text: excerpt(input.slice_from(start)),
            position,
        })
    }

    fn parse_compound(
        &mut self,
        input: &mut Parser<'_>,
        uses_parent: &mut bool,
        pseudo_element: &mut Option<PseudoElement>,
    ) -> ParseSelector<Compound> {
        input.skip_whitespace();
        let mut compound = Compound::new();
        loop {
            let before = input.state();
            let Ok(token) = input.next_including_whitespace() else {
                break;
            };
            let token = token.clone();
            let is_first = compound.is_empty() && pseudo_element.is_none();
            match token {
                Token::Ident(name) if is_first => {
                    compound.push(Simple::Type(name.to_ascii_lowercase().into()));
                }
                Token::Delim('*') if is_first => compound.push(Simple::Universal),
                Token::Delim('&') => {
                    *uses_parent = true;
                    compound.push(match self.parent {
                        Some(parent) => Simple::Is(parent.clone()),
                        None => Simple::Root,
                    });
                }
                Token::IDHash(id) => compound.push(Simple::Id(id.as_ref().into())),
                Token::Delim('.') => match input.next_including_whitespace()? {
                    Token::Ident(class) => compound.push(Simple::Class(class.as_ref().into())),
                    _ => return Err(ParseError::unexpected_token()),
                },
                Token::SquareBracketBlock => {
                    let test = input.parse_nested_block(parse_attribute)?;
                    compound.push(Simple::Attribute(test));
                }
                Token::Colon => {
                    if let Some(pseudo) = pseudo_element {
                        return unsupported(format!("::{}", pseudo.name()));
                    }
                    *pseudo_element = self.parse_pseudo(input, uses_parent, &mut compound)?;
                }
                Token::Delim('|') => {
                    return Err(ParseError::custom(Rejection::Unsupported("|".into())));
                }
                _ => {
                    input.reset(&before);
                    break;
                }
            }
        }
        if compound.is_empty() && pseudo_element.is_none() {
            return Err(ParseError::unexpected_token());
        }
        Ok(compound)
    }

    fn parse_pseudo(
        &mut self,
        input: &mut Parser<'_>,
        uses_parent: &mut bool,
        compound: &mut Compound,
    ) -> ParseSelector<Option<PseudoElement>> {
        let token = input.next_including_whitespace()?.clone();
        match token {
            Token::Colon => match input.next_including_whitespace()? {
                Token::Ident(name) => match pseudo_element(name) {
                    Some(pseudo) if self.nesting == 0 => Ok(Some(pseudo)),
                    _ => unsupported(format!("::{name}")),
                },
                Token::Function(name) => unsupported(format!("::{name}()")),
                _ => Err(ParseError::unexpected_token()),
            },
            Token::Ident(name) => {
                let first = ChildPosition {
                    step: 0,
                    offset: 1,
                    from_end: false,
                    of_type: false,
                };
                let last = ChildPosition {
                    from_end: true,
                    ..first
                };
                let of_type = |position| ChildPosition {
                    of_type: true,
                    ..position
                };
                match_ignore_ascii_case! { &name,
                    "root" => compound.push(Simple::Root),
                    "empty" => compound.push(Simple::Empty),
                    "link" | "any-link" => compound.push(Simple::Link),
                    "visited" | "target" => compound.push(Simple::Never),
                    "hover" => compound.push(Simple::State(StateTest::Hover)),
                    "focus" => compound.push(Simple::State(StateTest::Focus)),
                    "focus-visible" => compound.push(Simple::State(StateTest::FocusVisible)),
                    "focus-within" => compound.push(Simple::State(StateTest::FocusWithin)),
                    "active" => compound.push(Simple::State(StateTest::Active)),
                    "disabled" => compound.push(Simple::State(StateTest::Disabled)),
                    "enabled" => compound.push(Simple::State(StateTest::Enabled)),
                    "checked" => compound.push(Simple::State(StateTest::Checked)),
                    "placeholder-shown" => {
                        compound.push(Simple::State(StateTest::PlaceholderShown));
                    },
                    "before" if self.nesting == 0 => return Ok(Some(PseudoElement::Before)),
                    "after" if self.nesting == 0 => return Ok(Some(PseudoElement::After)),
                    "first-of-type" => compound.push(Simple::Position(of_type(first))),
                    "last-of-type" => compound.push(Simple::Position(of_type(last))),
                    "only-of-type" => {
                        compound.push(Simple::Position(of_type(first)));
                        compound.push(Simple::Position(of_type(last)));
                    },
                    "first-child" => compound.push(Simple::Position(first)),
                    "last-child" => compound.push(Simple::Position(last)),
                    "only-child" => {
                        compound.push(Simple::Position(first));
                        compound.push(Simple::Position(last));
                    },
                    _ => return unsupported(format!(":{name}")),
                }
                Ok(None)
            }
            Token::Function(name) => {
                let simple = match_ignore_ascii_case! { &name,
                    "is" => Simple::Is(self.parse_nested(input, uses_parent)?),
                    "where" => Simple::Where(self.parse_nested(input, uses_parent)?),
                    "not" => input.parse_nested_block(|input| self.parse_not(input))?,
                    "has" if !self.is_in_has => {
                        input.parse_nested_block(|input| self.parse_has(input))?
                    },
                    "lang" => input.parse_nested_block(parse_language)?,
                    "nth-child" => {
                        input.parse_nested_block(|input| parse_position(input, false, false))?
                    },
                    "nth-last-child" => {
                        input.parse_nested_block(|input| parse_position(input, true, false))?
                    },
                    "nth-of-type" => {
                        input.parse_nested_block(|input| parse_position(input, false, true))?
                    },
                    "nth-last-of-type" => {
                        input.parse_nested_block(|input| parse_position(input, true, true))?
                    },
                    _ => return unsupported(format!(":{name}()")),
                };
                if let Simple::Not(list) = &simple {
                    *uses_parent |= self.contains_parent(list);
                }
                compound.push(simple);
                Ok(None)
            }
            _ => Err(ParseError::unexpected_token()),
        }
    }

    fn parse_nested(
        &mut self,
        input: &mut Parser<'_>,
        uses_parent: &mut bool,
    ) -> ParseSelector<SelectorList> {
        self.nesting += 1;
        let list = input.parse_nested_block(|input| Ok(self.parse_forgiving_list(input)));
        self.nesting -= 1;
        let list = list?;
        *uses_parent |= self.contains_parent(&list);
        Ok(list)
    }

    /// Dropping an unsupported selector from `:not()` would make it match more, so the selector
    /// around it is dropped instead.
    fn parse_not(&mut self, input: &mut Parser<'_>) -> ParseSelector<Simple> {
        self.nesting += 1;
        let list = input.parse_comma_separated(|input| self.parse_selector(input, false));
        self.nesting -= 1;
        Ok(Simple::Not(list?.into()))
    }

    /// The selectors are relative: each gets the anchor as its outermost compound.
    fn parse_has(&mut self, input: &mut Parser<'_>) -> ParseSelector<Simple> {
        self.nesting += 1;
        self.is_in_has = true;
        let list = input.parse_comma_separated(|input| {
            let leading = input.try_parse(parse_explicit_combinator);
            let mut selector = self.parse_selector(input, false)?;
            let leading = leading.unwrap_or(Combinator::Descendant);
            selector.context.push((leading, vec![Simple::Anchor]));
            Ok(selector)
        });
        self.is_in_has = false;
        self.nesting -= 1;
        Ok(Simple::Has(list?.into()))
    }

    fn contains_parent(&self, list: &SelectorList) -> bool {
        let Some(parent) = self.parent else {
            return false;
        };
        list.iter().any(|selector| {
            selector
                .context
                .iter()
                .map(|(_, compound)| compound)
                .chain([&selector.subject])
                .flatten()
                .any(|simple| match simple {
                    Simple::Is(inner) if std::sync::Arc::ptr_eq(inner, parent) => true,
                    Simple::Is(inner)
                    | Simple::Where(inner)
                    | Simple::Not(inner)
                    | Simple::Has(inner) => self.contains_parent(inner),
                    _ => false,
                })
        })
    }
}

fn parse_combinator(input: &mut Parser<'_>) -> ParseSelector<Option<Combinator>> {
    if input.is_exhausted() {
        return Ok(None);
    }
    if let Ok(combinator) = input.try_parse(parse_explicit_combinator) {
        return Ok(Some(combinator));
    }
    let is_spaced = matches!(input.next_including_whitespace()?, Token::WhiteSpace(_));
    if !is_spaced {
        return Err(ParseError::unexpected_token());
    }
    Ok(Some(Combinator::Descendant))
}

fn parse_explicit_combinator(input: &mut Parser<'_>) -> ParseSelector<Combinator> {
    match input.next()? {
        Token::Delim('>') => Ok(Combinator::Child),
        Token::Delim('+') => Ok(Combinator::NextSibling),
        Token::Delim('~') => Ok(Combinator::LaterSibling),
        _ => Err(ParseError::unexpected_token()),
    }
}

fn unsupported<T>(feature: String) -> ParseSelector<T> {
    Err(ParseError::custom(Rejection::Unsupported(feature.into())))
}

fn pseudo_element(name: &str) -> Option<PseudoElement> {
    match_ignore_ascii_case! { name,
        "before" => Some(PseudoElement::Before),
        "after" => Some(PseudoElement::After),
        "placeholder" => Some(PseudoElement::Placeholder),
        _ => None,
    }
}

fn parse_language(input: &mut Parser<'_>) -> ParseSelector<Simple> {
    let languages = input.parse_comma_separated(|input| {
        let start = input.position();
        let position = input.current_source_location().into();
        let language = input.expect_ident_or_string()?.to_ascii_lowercase();
        Ok(Selector {
            subject: vec![Simple::Language(language.into())],
            pseudo_element: None,
            context: Vec::new(),
            specificity: Specificity::CLASS,
            depth: 1,
            text: excerpt(input.slice_from(start)),
            position,
        })
    })?;
    Ok(Simple::Is(languages.into()))
}

fn parse_position(input: &mut Parser<'_>, from_end: bool, of_type: bool) -> ParseSelector<Simple> {
    let (step, offset) = parse_nth(input)?;
    if input
        .try_parse(|input| input.expect_ident_matching("of"))
        .is_ok()
    {
        let feature = ":nth-child(… of …)".into();
        return Err(ParseError::custom(Rejection::Unsupported(feature)));
    }
    Ok(Simple::Position(ChildPosition {
        step,
        offset,
        from_end,
        of_type,
    }))
}

fn parse_attribute(input: &mut Parser<'_>) -> ParseSelector<AttributeTest> {
    let name = input.expect_ident()?.to_ascii_lowercase().into();
    if input.is_exhausted() {
        return Ok(AttributeTest {
            name,
            operation: None,
        });
    }
    let operator = match input.next()? {
        Token::Delim('=') => AttributeOperator::Equals,
        Token::IncludeMatch => AttributeOperator::Includes,
        Token::DashMatch => AttributeOperator::DashMatch,
        Token::PrefixMatch => AttributeOperator::Prefix,
        Token::SuffixMatch => AttributeOperator::Suffix,
        Token::SubstringMatch => AttributeOperator::Substring,
        _ => return Err(ParseError::unexpected_token()),
    };
    let value = input.expect_ident_or_string()?.as_ref().into();
    let ignores_case = match input.try_parse(|input| input.expect_ident_cloned()) {
        Ok(flag) if flag.eq_ignore_ascii_case("i") => true,
        Ok(flag) if flag.eq_ignore_ascii_case("s") => false,
        Ok(_) => return Err(ParseError::unexpected_token()),
        Err(_) => false,
    };
    Ok(AttributeTest {
        name,
        operation: Some(AttributeOperation {
            operator,
            value,
            ignores_case,
        }),
    })
}
