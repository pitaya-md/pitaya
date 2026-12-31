use std::sync::Arc;

use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, Delimiter, ParseError, Parser, ParserState,
    QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, StyleSheetParser,
    match_ignore_ascii_case, parse_important,
};

use super::font_face::parse_font_face;
use super::{
    Declaration, DeclarationKind, LayerName, MediaRule, PropertyValue, StyleRule, Stylesheet,
};
use crate::custom_property::{CustomValue, Template};
use crate::diagnostic::{Parse, Position, excerpt, issue_from};
use crate::media::MediaQueryList;
use crate::parse::{Context, parser};
use crate::property::Property;
use crate::selector::{ParsedSelectors, SelectorList, parse_selector_list};
use crate::supports::parse_supports;
use crate::{Diagnostic, Issue};

pub(super) fn parse(name: Arc<str>, source: &str) -> Stylesheet {
    let mut sheet = Stylesheet {
        name,
        rules: Vec::new(),
        media: Vec::new(),
        layers: Vec::new(),
        font_faces: Vec::new(),
        diagnostics: Vec::new(),
    };
    let mut input = parser(source);
    let mut rules = RuleParser::new(&mut sheet, Scope::default());
    let mut iterator = StyleSheetParser::new(&mut input, &mut rules);
    while let Some(result) = iterator.next() {
        if let Err((error, text, location)) = result {
            iterator.parser.reject(error, text, location.into());
        }
    }
    sheet
        .diagnostics
        .sort_by_key(|diagnostic| (diagnostic.location.line, diagnostic.location.column));
    sheet
}

pub(super) fn parse_style_attribute(name: Arc<str>, source: &str) -> Stylesheet {
    let mut sheet = parse(name, "");
    let mut input = parser(source);
    let mut declarations = Vec::new();
    let selectors: SelectorList = Arc::new([]);
    let scope = Scope {
        selectors: Some(selectors.clone()),
        ..Scope::default()
    };
    let mut rules = RuleParser::new(&mut sheet, scope);
    let mut iterator = RuleBodyParser::new(&mut input, &mut rules);
    while let Some(result) = iterator.next() {
        match result {
            Ok(Item::Declaration(declaration)) => declarations.push(declaration),
            Ok(Item::Rule) => {}
            Err((error, text, location)) => iterator.parser.reject(error, text, location.into()),
        }
    }
    sheet.media.clear();
    sheet.layers.clear();
    sheet.rules = vec![StyleRule {
        selectors,
        declarations,
        media: None,
        layer: LayerName::new(),
    }];
    sheet
}

#[derive(Clone, Default)]
struct Scope {
    selectors: Option<SelectorList>,
    media: Option<usize>,
    layer: LayerName,
}

struct RuleParser<'s> {
    sheet: &'s mut Stylesheet,
    scope: Scope,
    /// Declarations since the last nested rule. Nested rules split them, so that source order
    /// holds between both.
    pending: Vec<Declaration>,
    /// Set when the text last tried as a nested rule had a bad prelude.
    prelude_issue: Option<Issue>,
}

enum Item {
    Declaration(Declaration),
    Rule,
}

enum AtRule {
    Media(MediaQueryList, Vec<Issue>),
    Supports { is_met: bool, condition: Box<str> },
    Layer(Vec<LayerName>),
    FontFace,
}

impl<'s> RuleParser<'s> {
    fn new(sheet: &'s mut Stylesheet, scope: Scope) -> Self {
        Self {
            sheet,
            scope,
            pending: Vec::new(),
            prelude_issue: None,
        }
    }

    fn report(&mut self, position: Position, issue: Issue) {
        self.sheet.diagnostics.push(Diagnostic {
            location: position.in_sheet(&self.sheet.name),
            issue,
        });
    }

    fn reject(&mut self, error: ParseError<Issue>, text: &str, position: Position) {
        let prelude_issue = self.prelude_issue.take().filter(|_| text.contains('{'));
        let issue = prelude_issue.unwrap_or_else(|| issue_from(error, text));
        self.report(position, issue);
    }

    fn flush(&mut self) {
        let declarations = std::mem::take(&mut self.pending);
        if let Some(selectors) = &self.scope.selectors
            && !declarations.is_empty()
        {
            self.sheet.rules.push(StyleRule {
                selectors: selectors.clone(),
                declarations,
                media: self.scope.media,
                layer: self.scope.layer.clone(),
            });
        }
    }

    fn parse_body(&mut self, scope: Scope, input: &mut Parser<'_>) {
        self.flush();
        let mut body = RuleParser::new(self.sheet, scope);
        let mut iterator = RuleBodyParser::new(input, &mut body);
        while let Some(result) = iterator.next() {
            match result {
                Ok(Item::Declaration(declaration)) => iterator.parser.pending.push(declaration),
                Ok(Item::Rule) => {}
                Err((error, text, location)) => {
                    iterator.parser.reject(error, text, location.into());
                }
            }
        }
        body.flush();
    }

    fn register_layer(&mut self, layer: &LayerName) {
        if !self.sheet.layers.contains(layer) {
            self.sheet.layers.push(layer.clone());
        }
    }
}

impl<'i> QualifiedRuleParser<'i> for RuleParser<'_> {
    type Prelude = ParsedSelectors;
    type QualifiedRule = Item;
    type Error = Issue;

    fn parse_prelude(&mut self, input: &mut Parser<'i>) -> Parse<ParsedSelectors> {
        let parsed = parse_selector_list(input, self.scope.selectors.as_ref());
        self.prelude_issue = match &parsed {
            Err(ParseError {
                kind: cssparser::ParseErrorKind::Custom(issue),
            }) => Some(issue.clone()),
            _ => None,
        };
        parsed
    }

    fn parse_block(
        &mut self,
        prelude: ParsedSelectors,
        _: &ParserState,
        input: &mut Parser<'i>,
    ) -> Parse<Item> {
        for (position, issue) in prelude.rejected {
            self.report(position, issue);
        }
        let scope = Scope {
            selectors: Some(prelude.selectors),
            ..self.scope.clone()
        };
        self.parse_body(scope, input);
        Ok(Item::Rule)
    }
}

impl<'i> AtRuleParser<'i> for RuleParser<'_> {
    type Prelude = AtRule;
    type AtRule = Item;
    type Error = Issue;

    fn parse_prelude(&mut self, name: CowRcStr<'i>, input: &mut Parser<'i>) -> Parse<AtRule> {
        self.prelude_issue = None;
        match_ignore_ascii_case! { &name,
            "media" => {
                let mut issues = Vec::new();
                let queries = MediaQueryList::parse(input, &mut issues)?;
                Ok(AtRule::Media(queries, issues))
            },
            "supports" => {
                input.skip_whitespace();
                let start = input.position();
                let is_met = parse_supports(input)?;
                Ok(AtRule::Supports {
                    is_met,
                    condition: excerpt(input.slice_from(start)),
                })
            },
            "layer" => parse_layer_names(input).map(AtRule::Layer),
            "font-face" => Ok(AtRule::FontFace),
            _ => Err(ParseError::custom(Issue::UnsupportedAtRule(name.as_ref().into()))),
        }
    }

    fn rule_without_block(&mut self, prelude: AtRule, _: &ParserState) -> Result<Item, ()> {
        let AtRule::Layer(names) = prelude else {
            return Err(());
        };
        if names.is_empty() {
            return Err(());
        }
        for name in names {
            let layer = [&self.scope.layer[..], &name].concat();
            self.register_layer(&layer);
        }
        Ok(Item::Rule)
    }

    fn parse_block(
        &mut self,
        prelude: AtRule,
        start: &ParserState,
        input: &mut Parser<'i>,
    ) -> Parse<Item> {
        let mut scope = self.scope.clone();
        match prelude {
            AtRule::FontFace => {
                let location = Position::from(start.source_location()).in_sheet(&self.sheet.name);
                self.sheet
                    .font_faces
                    .extend(parse_font_face(input, location));
                return Ok(Item::Rule);
            }
            AtRule::Media(queries, issues) => {
                for issue in issues {
                    self.report(start.source_location().into(), issue);
                }
                self.sheet.media.push(MediaRule {
                    queries,
                    parent: self.scope.media,
                });
                scope.media = Some(self.sheet.media.len() - 1);
            }
            AtRule::Supports { is_met: true, .. } => {}
            AtRule::Supports { condition, .. } => {
                while input.next().is_ok() {}
                return Err(ParseError::custom(Issue::UnmetSupports(condition)));
            }
            AtRule::Layer(names) => {
                match names.as_slice() {
                    [] => {
                        let segment = format!("#{}", self.sheet.layers.len());
                        scope.layer.push(segment.into());
                    }
                    [name] => scope.layer.extend_from_slice(name),
                    _ => return Err(ParseError::unexpected_token()),
                }
                self.register_layer(&scope.layer);
            }
        }
        self.parse_body(scope, input);
        Ok(Item::Rule)
    }
}

impl<'i> DeclarationParser<'i> for RuleParser<'_> {
    type Declaration = Item;
    type Error = Issue;

    fn parse_value(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        start: &ParserState,
    ) -> Parse<Item> {
        let (kind, is_important) = parse_declaration_value(&name, input)?;
        Ok(Item::Declaration(Declaration {
            kind,
            is_important,
            position: start.source_location().into(),
        }))
    }
}

impl RuleBodyItemParser<'_, Item, Issue> for RuleParser<'_> {
    fn parse_declarations(&self) -> bool {
        self.scope.selectors.is_some()
    }

    fn parse_qualified(&self) -> bool {
        true
    }
}

fn parse_layer_names(input: &mut Parser<'_>) -> Parse<Vec<LayerName>> {
    if input.is_exhausted() {
        return Ok(Vec::new());
    }
    input.parse_comma_separated(|input| {
        let mut name = vec![input.expect_ident()?.as_ref().into()];
        while !input.is_exhausted() {
            input.expect_delim('.')?;
            name.push(input.expect_ident()?.as_ref().into());
        }
        Ok(name)
    })
}

pub(crate) fn parse_declaration_value(
    name: &str,
    input: &mut Parser<'_>,
) -> Parse<(DeclarationKind, bool)> {
    let kind = input.parse_until_before(Delimiter::Bang, |input| {
        if name.starts_with("--") {
            return parse_custom_property(name, input);
        }
        let Some(property) = Property::from_name(name) else {
            let issue = Issue::UnsupportedProperty(name.into());
            return Err(ParseError::custom(issue));
        };
        parse_property(property, input)
    })?;
    let is_important = input.try_parse(parse_important).is_ok();
    input.expect_exhausted()?;
    Ok((kind, is_important))
}

enum WideKeyword {
    Inherit,
    Initial,
    Unset,
    Unsupported,
}

fn parse_wide_keyword(input: &mut Parser<'_>) -> Parse<WideKeyword> {
    input.try_parse(|input| {
        let name = input.expect_ident_cloned()?;
        input.expect_exhausted()?;
        match_ignore_ascii_case! { &name,
            "inherit" => Ok(WideKeyword::Inherit),
            "initial" => Ok(WideKeyword::Initial),
            "unset" => Ok(WideKeyword::Unset),
            "revert" | "revert-layer" | "revert-rule" => Ok(WideKeyword::Unsupported),
            _ => Err(ParseError::unexpected_token()),
        }
    })
}

fn unsupported_value<T>(name: &str, value: &str) -> Parse<T> {
    Err(ParseError::custom(Issue::UnsupportedValue {
        property: name.into(),
        value: excerpt(value),
    }))
}

fn parse_custom_property(name: &str, input: &mut Parser<'_>) -> Parse<DeclarationKind> {
    let start = input.position();
    let value = match parse_wide_keyword(input) {
        Ok(WideKeyword::Inherit | WideKeyword::Unset) => CustomValue::Inherit,
        Ok(WideKeyword::Initial) => CustomValue::Invalid,
        Ok(WideKeyword::Unsupported) => {
            return unsupported_value(name, input.slice_from(start));
        }
        Err(_) => CustomValue::Template(Template::parse(input)?),
    };
    Ok(DeclarationKind::Custom {
        name: name.into(),
        value,
    })
}

fn parse_property(property: Property, input: &mut Parser<'_>) -> Parse<DeclarationKind> {
    let start = input.state();
    let value = match parse_wide_keyword(input) {
        Ok(WideKeyword::Inherit) => PropertyValue::Inherit,
        Ok(WideKeyword::Initial) => PropertyValue::Initial,
        Ok(WideKeyword::Unset) => PropertyValue::Unset,
        Ok(WideKeyword::Unsupported) => {
            return unsupported_value(property.name(), input.slice_from(start.position()));
        }
        Err(_) => {
            let template = Template::parse_without_braces(input)?;
            if template.has_references() {
                PropertyValue::Deferred(template)
            } else {
                input.reset(&start);
                let context = Context::validation();
                match property.parse(input, &context) {
                    Ok(_) if context.is_contextual() => PropertyValue::Deferred(template),
                    Ok(assignments) => PropertyValue::Resolved(assignments),
                    Err(_) => return unsupported_value(property.name(), template.text()),
                }
            }
        }
    };
    Ok(DeclarationKind::Property { property, value })
}
