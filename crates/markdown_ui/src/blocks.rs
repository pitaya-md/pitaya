//! The elements that stand for Markdown which is not plain text. They know nothing about the view
//! that shows them.

mod callout;
mod checkbox;
mod conflict;
mod copy_button;
mod fold_control;
mod image;
mod link_area;

pub(crate) use callout::{callout_icon, fold_button};
pub(crate) use checkbox::checkbox;
pub(crate) use conflict::{conflict_buttons, conflict_side_name};
pub(crate) use copy_button::copy_button;
pub(crate) use fold_control::fold_control;
pub(crate) use image::{image, image_size, note_card};
pub(crate) use link_area::{LinkArea, LinkClicks};

use crate::style::MarkdownStyle;
use gpui::{IntoElement, ParentElement, Pixels, Styled, div, prelude::FluentBuilder};
use ui::{Icon, IconName};

pub(crate) fn external_link(style: &MarkdownStyle) -> impl IntoElement + use<> {
    let icon = Icon::new(IconName::ArrowUpRight).size(style.parts.label_size);
    icon.color(style.parts.link)
}

pub(crate) fn bullet(style: &MarkdownStyle) -> impl IntoElement + use<> {
    let parts = &style.parts;
    div().map(|bullet| match &parts.bullet_icon {
        Some(own) => bullet.child(own.draw(parts.bullet_icon_size, parts.bullet)),
        None => bullet
            .size(parts.bullet_size)
            .rounded_full()
            .bg(parts.bullet),
    })
}

pub(crate) fn rule(style: &MarkdownStyle, width: Pixels) -> impl IntoElement + use<> {
    let parts = &style.parts;
    div()
        .w(width)
        .h(parts.line_height)
        .flex()
        .items_center()
        .child(div().w_full().h(parts.hairline).bg(parts.rule))
}
