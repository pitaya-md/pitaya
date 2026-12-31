use cssparser::{ParseError, Parser, match_ignore_ascii_case};

use super::{Assignments, Longhand};
use crate::diagnostic::Parse;
use crate::length::{Sign, parse_length};
use crate::parse::{Context, ParseValue, unsupported};
use crate::{GridAreas, GridLine, Keyword, Length, TrackList, Value};

macro_rules! shorthands {
    ($($variant:ident $name:literal $syntax:ident [$($longhand:ident)*];)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Shorthand {
            $($variant,)*
        }

        impl Shorthand {
            pub(super) const ALL: &'static [Self] = &[$(Self::$variant,)*];

            pub(super) const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            pub(super) const fn longhands(self) -> &'static [Longhand] {
                match self {
                    $(Self::$variant => &[$(Longhand::$longhand,)*],)*
                }
            }

            const fn syntax(self) -> Syntax {
                match self {
                    $(Self::$variant => Syntax::$syntax,)*
                }
            }
        }
    };
}

#[derive(Clone, Copy)]
enum Syntax {
    Sides,
    Pair,
    AnyOrder,
    Border,
    Background,
    Mask,
    Flex,
    Font,
    GridArea,
    GridLines,
    GridTemplate,
}

shorthands! {
    Margin "margin" Sides [MarginTop MarginRight MarginBottom MarginLeft];
    MarginBlock "margin-block" Pair [MarginTop MarginBottom];
    MarginInline "margin-inline" Pair [MarginLeft MarginRight];
    Padding "padding" Sides [PaddingTop PaddingRight PaddingBottom PaddingLeft];
    PaddingBlock "padding-block" Pair [PaddingTop PaddingBottom];
    PaddingInline "padding-inline" Pair [PaddingLeft PaddingRight];
    Inset "inset" Sides [Top Right Bottom Left];
    InsetBlock "inset-block" Pair [Top Bottom];
    InsetInline "inset-inline" Pair [Left Right];
    BorderWidth "border-width" Sides
        [BorderTopWidth BorderRightWidth BorderBottomWidth BorderLeftWidth];
    BorderStyle "border-style" Sides
        [BorderTopStyle BorderRightStyle BorderBottomStyle BorderLeftStyle];
    BorderColor "border-color" Sides
        [BorderTopColor BorderRightColor BorderBottomColor BorderLeftColor];
    BorderRadius "border-radius" Sides
        [BorderTopLeftRadius BorderTopRightRadius BorderBottomRightRadius BorderBottomLeftRadius];
    Border "border" Border [
        BorderTopWidth BorderRightWidth BorderBottomWidth BorderLeftWidth
        BorderTopStyle BorderRightStyle BorderBottomStyle BorderLeftStyle
        BorderTopColor BorderRightColor BorderBottomColor BorderLeftColor
    ];
    BorderTop "border-top" AnyOrder [BorderTopWidth BorderTopStyle BorderTopColor];
    BorderRight "border-right" AnyOrder [BorderRightWidth BorderRightStyle BorderRightColor];
    BorderBottom "border-bottom" AnyOrder [BorderBottomWidth BorderBottomStyle BorderBottomColor];
    BorderLeft "border-left" AnyOrder [BorderLeftWidth BorderLeftStyle BorderLeftColor];
    BorderBlockStart "border-block-start" AnyOrder [BorderTopWidth BorderTopStyle BorderTopColor];
    BorderBlockEnd "border-block-end" AnyOrder
        [BorderBottomWidth BorderBottomStyle BorderBottomColor];
    BorderInlineStart "border-inline-start" AnyOrder
        [BorderLeftWidth BorderLeftStyle BorderLeftColor];
    BorderInlineEnd "border-inline-end" AnyOrder
        [BorderRightWidth BorderRightStyle BorderRightColor];
    Outline "outline" AnyOrder [OutlineWidth OutlineStyle OutlineColor];
    TextDecoration "text-decoration" AnyOrder
        [TextDecorationLine TextDecorationStyle TextDecorationColor];
    Overflow "overflow" Pair [OverflowX OverflowY];
    Gap "gap" Pair [RowGap ColumnGap];
    LegacyGap "grid-gap" Pair [RowGap ColumnGap];
    PlaceContent "place-content" Pair [AlignContent JustifyContent];
    PlaceItems "place-items" Pair [AlignItems JustifyItems];
    PlaceSelf "place-self" Pair [AlignSelf JustifySelf];
    FlexFlow "flex-flow" AnyOrder [FlexDirection FlexWrap];
    ListStyle "list-style" AnyOrder [ListStyleType];
    Background "background" Background
        [BackgroundColor BackgroundImage BackgroundSize BackgroundClip];
    Mask "mask" Mask [MaskImage];
    LegacyMask "-webkit-mask" Mask [MaskImage];
    Flex "flex" Flex [FlexGrow FlexShrink FlexBasis];
    GridColumn "grid-column" GridLines [GridColumnStart GridColumnEnd];
    GridRow "grid-row" GridLines [GridRowStart GridRowEnd];
    GridArea "grid-area" GridArea [GridRowStart GridColumnStart GridRowEnd GridColumnEnd];
    GridTemplate "grid-template" GridTemplate
        [GridTemplateRows GridTemplateColumns GridTemplateAreas];
    Font "font" Font [FontStyle FontWeight FontSize LineHeight FontFamily];
}

impl Shorthand {
    pub(super) fn parse(self, input: &mut Parser<'_>, context: &Context) -> Parse<Assignments> {
        let longhands = self.longhands();
        match self.syntax() {
            Syntax::Sides => parse_sides(longhands, input, context),
            Syntax::Pair => parse_pair(longhands, input, context),
            Syntax::AnyOrder => parse_any_order(longhands, input, context),
            Syntax::Border => parse_border(longhands, input, context),
            Syntax::Background => parse_background(input, context),
            Syntax::Mask => parse_mask(input, context),
            Syntax::Flex => parse_flex(input, context),
            Syntax::Font => parse_font(input, context),
            Syntax::GridArea | Syntax::GridLines => parse_grid_lines(longhands, input, context),
            Syntax::GridTemplate => parse_grid_template(input, context),
        }
    }
}

fn parse_sides(
    longhands: &[Longhand],
    input: &mut Parser<'_>,
    context: &Context,
) -> Parse<Assignments> {
    let mut values = Vec::with_capacity(longhands.len());
    for longhand in longhands {
        if input.is_exhausted() {
            break;
        }
        values.push(longhand.parse(input, context)?);
    }
    let source = match values.len() {
        1 => [0, 0, 0, 0],
        2 => [0, 1, 0, 1],
        3 => [0, 1, 2, 1],
        4 => [0, 1, 2, 3],
        _ => return unsupported(),
    };
    Ok(longhands
        .iter()
        .zip(source)
        .map(|(longhand, index)| (*longhand, values[index].clone()))
        .collect())
}

fn parse_pair(
    longhands: &[Longhand],
    input: &mut Parser<'_>,
    context: &Context,
) -> Parse<Assignments> {
    let &[first, second] = longhands else {
        return unsupported();
    };
    let first_value = first.parse(input, context)?;
    let second_value = if input.is_exhausted() {
        first_value.clone()
    } else {
        second.parse(input, context)?
    };
    Ok(vec![(first, first_value), (second, second_value)])
}

fn parse_any_order(
    longhands: &[Longhand],
    input: &mut Parser<'_>,
    context: &Context,
) -> Parse<Assignments> {
    let mut assignments = Assignments::with_capacity(longhands.len());
    loop {
        let next = longhands
            .iter()
            .filter(|longhand| assignments.iter().all(|(set, _)| set != *longhand))
            .find_map(|longhand| {
                let value = input.try_parse(|input| longhand.parse(input, context));
                value.ok().map(|value| (*longhand, value))
            });
        match next {
            Some(assignment) => assignments.push(assignment),
            None => return unsupported(),
        }
        if input.is_exhausted() {
            return Ok(assignments);
        }
    }
}

fn parse_border(
    longhands: &[Longhand],
    input: &mut Parser<'_>,
    context: &Context,
) -> Parse<Assignments> {
    let sides = longhands.len() / 3;
    let first_of_each = [longhands[0], longhands[sides], longhands[2 * sides]];
    let first_side = parse_any_order(&first_of_each, input, context)?;
    Ok(longhands
        .chunks(sides)
        .zip(first_of_each)
        .filter_map(|(group, first)| {
            let (_, value) = first_side.iter().find(|(longhand, _)| *longhand == first)?;
            Some(group.iter().map(move |longhand| (*longhand, value.clone())))
        })
        .flatten()
        .collect())
}

/// Where a gradient goes does not matter as long as it fills the box.
fn parse_background(input: &mut Parser<'_>, context: &Context) -> Parse<Assignments> {
    let mut assignments = Assignments::new();
    while !input.is_exhausted() {
        let next = [Longhand::BackgroundColor, Longhand::BackgroundImage]
            .into_iter()
            .filter(|longhand| assignments.iter().all(|(set, _)| set != longhand))
            .find_map(|longhand| {
                let value = input.try_parse(|input| longhand.parse(input, context));
                value.ok().map(|value| (longhand, value))
            });
        if let Some(assignment) = next {
            assignments.push(assignment);
            continue;
        }
        if input.try_parse(|input| input.expect_delim('/')).is_ok() {
            let size = Longhand::BackgroundSize;
            assignments.push((size, size.parse(input, context)?));
            continue;
        }
        parse_placement(input, context)?;
    }
    Ok(assignments)
}

/// Where the shape goes does not matter, because it is only known as an address.
fn parse_mask(input: &mut Parser<'_>, context: &Context) -> Parse<Assignments> {
    let image = Longhand::MaskImage;
    let mut found = None;
    while !input.is_exhausted() {
        if found.is_none()
            && let Ok(value) = input.try_parse(|input| image.parse(input, context))
        {
            found = Some(value);
        } else if input.try_parse(|input| input.expect_delim('/')).is_ok() {
            Longhand::BackgroundSize.parse(input, context)?;
        } else {
            parse_placement(input, context)?;
        }
    }
    found.map_or_else(unsupported, |value| Ok(vec![(image, value)]))
}

fn parse_placement(input: &mut Parser<'_>, context: &Context) -> Parse<()> {
    let keyword = input.try_parse(|input| -> Parse<()> {
        let name = input.expect_ident_cloned()?;
        match_ignore_ascii_case! { &name,
            "repeat" | "no-repeat" | "repeat-x" | "repeat-y" | "center" | "left"
            | "right" | "top" | "bottom" | "scroll" => Ok(()),
            _ => unsupported(),
        }
    });
    keyword.or_else(|_| parse_length(input, context, Sign::Any).map(drop))
}

fn parse_flex(input: &mut Parser<'_>, context: &Context) -> Parse<Assignments> {
    let flex = |grow: f32, shrink: f32, basis: Value| {
        vec![
            (Longhand::FlexGrow, Value::Number(grow)),
            (Longhand::FlexShrink, Value::Number(shrink)),
            (Longhand::FlexBasis, basis),
        ]
    };
    if input
        .try_parse(|input| input.expect_ident_matching("none"))
        .is_ok()
    {
        return Ok(flex(0.0, 0.0, Value::Keyword(Keyword::Auto)));
    }
    let mut factors = None;
    let mut basis = None;
    while !input.is_exhausted() {
        if factors.is_none()
            && let Ok(grow) = input.try_parse(|input| parse_flex_factor(input, context))
        {
            let shrink = input
                .try_parse(|input| parse_flex_factor(input, context))
                .unwrap_or(1.0);
            factors = Some((grow, shrink));
        } else if basis.is_none() {
            basis = Some(Longhand::FlexBasis.parse(input, context)?);
        } else {
            return unsupported();
        }
    }
    if factors.is_none() && basis.is_none() {
        return unsupported();
    }
    let (grow, shrink) = factors.unwrap_or((1.0, 1.0));
    let basis = basis.unwrap_or(Value::Length(Length::percent(0.0)));
    Ok(flex(grow, shrink, basis))
}

fn parse_flex_factor(input: &mut Parser<'_>, context: &Context) -> Parse<f32> {
    match Longhand::FlexGrow.parse(input, context)? {
        Value::Number(factor) => Ok(factor),
        _ => unsupported(),
    }
}

fn parse_font(input: &mut Parser<'_>, context: &Context) -> Parse<Assignments> {
    let mut assignments = Assignments::new();
    loop {
        let size = input.try_parse(|input| Longhand::FontSize.parse(input, context));
        if let Ok(size) = size {
            assignments.push((Longhand::FontSize, size));
            break;
        }
        if input
            .try_parse(|input| input.expect_ident_matching("normal"))
            .is_ok()
        {
            continue;
        }
        let next = [Longhand::FontStyle, Longhand::FontWeight]
            .into_iter()
            .filter(|longhand| assignments.iter().all(|(set, _)| set != longhand))
            .find_map(|longhand| {
                let value = input.try_parse(|input| longhand.parse(input, context));
                value.ok().map(|value| (longhand, value))
            });
        match next {
            Some(assignment) => assignments.push(assignment),
            None => return Err(ParseError::unexpected_token()),
        }
    }
    if input.try_parse(|input| input.expect_delim('/')).is_ok() {
        assignments.push((
            Longhand::LineHeight,
            Longhand::LineHeight.parse(input, context)?,
        ));
    }
    assignments.push((
        Longhand::FontFamily,
        Longhand::FontFamily.parse(input, context)?,
    ));
    Ok(assignments)
}

/// `grid-area`, `grid-column` and `grid-row`. A missing end repeats a name and is `auto` otherwise.
fn parse_grid_lines(
    longhands: &[Longhand],
    input: &mut Parser<'_>,
    context: &Context,
) -> Parse<Assignments> {
    let mut lines = vec![GridLine::parse(input, context)?];
    while lines.len() < longhands.len() && !input.is_exhausted() {
        input.expect_delim('/')?;
        lines.push(GridLine::parse(input, context)?);
    }
    let opposite = |line: &GridLine| match line {
        GridLine::Named { name, index: None } => GridLine::Named {
            name: name.clone(),
            index: None,
        },
        _ => GridLine::Auto,
    };
    while lines.len() < longhands.len() {
        let source = if lines.len() == 1 { 0 } else { lines.len() - 2 };
        lines.push(opposite(&lines[source]));
    }
    Ok(longhands
        .iter()
        .zip(lines)
        .map(|(longhand, line)| (*longhand, Value::GridLine(line)))
        .collect())
}

fn parse_grid_template(input: &mut Parser<'_>, context: &Context) -> Parse<Assignments> {
    let with_areas = input.try_parse(|input| GridAreas::parse_with_rows(input, context));
    let (areas, rows) = match with_areas {
        Ok((areas, rows)) => (Some(areas), Value::TrackList(rows)),
        Err(_) => (None, Longhand::GridTemplateRows.parse(input, context)?),
    };
    let mut assignments = vec![(Longhand::GridTemplateRows, rows)];
    if let Some(areas) = areas {
        assignments.push((Longhand::GridTemplateAreas, Value::GridAreas(areas)));
    }
    if input.try_parse(|input| input.expect_delim('/')).is_ok() {
        let columns = TrackList::parse(input, context)?;
        assignments.push((Longhand::GridTemplateColumns, Value::TrackList(columns)));
    }
    Ok(assignments)
}
