use cssparser::{ParseError, Parser, Token, match_ignore_ascii_case};

use crate::Issue;
use crate::diagnostic::Parse;
use crate::selector::parse_selector_list;
use crate::stylesheet::parse_declaration_value;

pub(crate) fn parse_supports(input: &mut Parser<'_>) -> Parse<bool> {
    if input
        .try_parse(|input| input.expect_ident_matching("not"))
        .is_ok()
    {
        return Ok(!parse_group(input)?);
    }
    let mut result = parse_group(input)?;
    let mut previous_joiner = None;
    while !input.is_exhausted() {
        let joiner = input.expect_ident_cloned()?;
        let is_and = match_ignore_ascii_case! { &joiner,
            "and" => true,
            "or" => false,
            _ => return Err(ParseError::unexpected_token()),
        };
        if previous_joiner.is_some_and(|previous| previous != is_and) {
            return Err(ParseError::unexpected_token());
        }
        previous_joiner = Some(is_and);
        let group = parse_group(input)?;
        result = if is_and {
            result && group
        } else {
            result || group
        };
    }
    Ok(result)
}

fn parse_group(input: &mut Parser<'_>) -> Parse<bool> {
    match input.next()?.clone() {
        Token::Function(name) => {
            let is_selector = name.eq_ignore_ascii_case("selector");
            input.parse_nested_block(|input| {
                let is_supported = is_selector
                    && parse_selector_list(input, None).is_ok_and(|parsed| {
                        parsed.rejected.is_empty() && parsed.selectors.len() == 1
                    });
                skip(input);
                Ok(is_supported)
            })
        }
        Token::ParenthesisBlock => input.parse_nested_block(|input| {
            let declaration = input.try_parse(|input| -> Parse<bool> {
                let name = input.expect_ident_cloned()?;
                input.expect_colon()?;
                let is_supported = parse_declaration_value(&name, input).is_ok();
                skip(input);
                Ok(is_supported)
            });
            if declaration.is_ok() {
                return declaration;
            }
            let condition = input.try_parse(parse_supports);
            skip(input);
            Ok(condition.unwrap_or(false))
        }),
        _ => Err(ParseError::<Issue>::unexpected_token()),
    }
}

fn skip(input: &mut Parser<'_>) {
    while input.next().is_ok() {}
}
