use crate::style::MarkdownStyle;
use gpui::{
    AnyElement, App, DefiniteLength, Div, ImageCacheError, InteractiveElement, IntoElement, Length,
    ObjectFit, ParentElement, Pixels, Refineable, Resource, Role, SharedString, Size,
    StatefulInteractiveElement, Styled, StyledImage, Window, div, img, prelude::FluentBuilder, px,
    size,
};
use language::tr;
use note_text::ImageReference;
use picture_limits::{PictureLoader, Unshown};
use std::sync::Arc;

const REM: Pixels = px(16.);

/// A picture that is never wider than the text. A card with its name stands in for one that cannot
/// be found or read.
pub(crate) fn image(
    image: &ImageReference,
    resource: Option<Resource>,
    style: &Arc<MarkdownStyle>,
    max_width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let name = if image.alt.is_empty() {
        &image.destination
    } else {
        &image.alt
    };
    let name = SharedString::from(name.clone());
    let Some(resource) = resource else {
        return card(name, style).into_any_element();
    };
    let read = window.use_asset::<PictureLoader>(&resource, cx);
    if let Some(Err(Unshown::TooLarge)) = &read {
        return too_large(&name, &resource, style, max_width).into_any_element();
    }
    let look = &style.parts.image;
    let widest = match look.max_size.width {
        Some(Length::Definite(DefiniteLength::Absolute(width))) => width.to_pixels(REM),
        Some(Length::Definite(DefiniteLength::Fraction(share))) => max_width * share,
        Some(Length::Auto) | None => max_width,
    };
    // A share has no meaning here, as in a browser.
    let highest = match look.max_size.height {
        Some(Length::Definite(DefiniteLength::Absolute(height))) => Some(height.to_pixels(REM)),
        _ => None,
    };
    let (width, height) = image.size.unzip();
    let mut widest = widest.min(max_width);
    let usual_height = width.is_none().then_some(style.parts.max_image_height);
    let mut highest = highest.or(usual_height);
    if let Some(width) = width {
        widest = widest.min(px(width as f32));
    }
    // A picture that only one of the two makes smaller would keep the other, with blanks around it.
    if height.flatten().is_none()
        && let Some(Ok(data)) = &read
    {
        let size = data.size(0).map(|length| length.0 as f32);
        if size.width > 0. && size.height > 0. {
            let shape = size.width / size.height;
            widest = highest.map_or(widest, |highest| widest.min(highest * shape));
            highest = Some(widest / shape);
        }
    }
    let fallback_style = style.clone();
    let source = move |window: &mut Window, cx: &mut App| {
        let read = window.use_asset::<PictureLoader>(&resource, cx)?;
        Some(read.map_err(|problem| match problem {
            Unshown::Other(error) => error,
            Unshown::TooLarge => {
                ImageCacheError::from(std::io::Error::other(tr!("it is too large").as_str()))
            }
        }))
    };
    let mut picture = img(source)
        .object_fit(ObjectFit::Contain)
        .rounded(style.parts.radius);
    picture.style().refine(look);
    picture.style().max_size.height = highest.map(Into::into);
    let picture = picture
        .max_w(widest)
        .when_some(width, |picture, width| picture.w(px(width as f32)))
        .when_some(height.flatten(), |picture, height| {
            picture.h(px(height as f32))
        })
        .with_fallback(move || card(name.clone(), &fallback_style).into_any_element());
    div()
        .py(style.parts.icon_size / 4.)
        .child(picture)
        .into_any_element()
}

/// The size to expect of a picture that has not been read yet.
pub(crate) fn image_size(image: &ImageReference, style: &MarkdownStyle) -> Size<Pixels> {
    let default = style.parts.max_image_height / 2.;
    match image.size {
        Some((width, height)) => {
            let width = px(width as f32);
            size(width, height.map_or(width, |height| px(height as f32)))
        }
        None => size(default, default),
    }
}

/// Stands for a note that is embedded in another.
pub(crate) fn note_card(target: SharedString, style: &MarkdownStyle) -> impl IntoElement + use<> {
    let mut card = card(target, style);
    card.style().refine(&style.parts.note_embed);
    let hover = style.parts.note_embed_hover.clone();
    card.when_some(hover, |card, hover| card.hover(|_| hover))
}

/// Stands for a picture that would take too much memory. Another app may cope with it.
fn too_large(
    name: &SharedString,
    resource: &Resource,
    style: &MarkdownStyle,
    max_width: Pixels,
) -> impl IntoElement + use<> {
    // A name could make the system run the file instead of showing it.
    let file = match resource {
        Resource::Path(path) if path.to_str().is_some_and(markdown::is_image) => Some(path.clone()),
        _ => None,
    };
    let open = file.map(|file| {
        div()
            .id("open-picture")
            .debug_selector(|| "open-picture".into())
            .role(Role::Button)
            .aria_label(tr!("Open in Default App"))
            .cursor_pointer()
            .underline()
            .block_mouse_except_scroll()
            .on_click(move |_, _, cx| cx.open_with_system(&file))
            .child(tr!("Open in Default App").as_str())
    });
    card(tr!("“{name}” is too large to show here.").into(), style)
        .max_w(max_width)
        .flex()
        .flex_wrap()
        .gap(style.parts.icon_size / 2.)
        .children(open)
}

fn card(label: SharedString, style: &MarkdownStyle) -> Div {
    let parts = &style.parts;
    div()
        .px(parts.icon_size / 2.)
        .rounded(parts.radius)
        .bg(parts.card)
        .text_color(parts.card_text)
        .child(label)
}
