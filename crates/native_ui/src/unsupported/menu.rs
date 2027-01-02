use async_channel::Receiver;
use gpui::{SharedString, Window};
use icons::IconName;

use crate::{Menu, MenuPlace};

pub(crate) fn has_menus(_: &Window) -> bool {
    false
}

pub(crate) fn show_menu(_: &Menu, _: MenuPlace, _: &Window) -> Receiver<Option<usize>> {
    async_channel::bounded(1).1
}

pub(crate) fn finish_menu_bar(_: &[(SharedString, IconName)], _: SharedString) {}
