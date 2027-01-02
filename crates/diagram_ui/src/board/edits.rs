use std::collections::HashSet;

use drawing::{Axis, Edge, NotPasted, Order, Place, Sheet};
use editor::actions::{Copy, Cut, Paste, SelectAll};
use gpui::{
    AnyElement, App, ClipboardItem, Context, Div, InteractiveElement, IntoElement, KeyBinding,
    ParentElement, Stateful, Styled, actions,
};
use language::{Text, tr};
use ui::{Cancel, ContextMenu, Menu, MenuItem};
use uuid::Uuid;

use super::{DrawingBoard, Tool, pictures::Source, writing::measure};

/// Adds to the key context while a field on the board has the keys.
pub(super) const WRITES: &str = "writes";
/// How far a duplicate is from what it came from.
const AWAY: (f64, f64) = (10., 10.);

actions!(
    drawing,
    [
        Duplicate,
        /// Makes one group of what is selected.
        Group,
        Ungroup,
        BringToFront,
        BringForward,
        SendBackward,
        SendToBack,
        DeleteSelected,
        Lock,
        /// Unlocks the element that the menu is about.
        Unlock,
        UnlockAll,
        EditLink,
        OpenElementLink,
        AlignLeft,
        AlignCenter,
        AlignRight,
        AlignTop,
        AlignMiddle,
        AlignBottom,
        DistributeHorizontally,
        DistributeVertically,
        /// Takes the corner that the menu is about out of its line.
        RemoveCorner,
        RenameFrame,
        RenameDrawing,
        /// Lets the user choose the part of a picture that shows.
        CropPicture,
        ShowWholePicture,
    ]
);

pub(super) fn bind_keys(is_mac: bool, context: Option<&str>, cx: &mut App) {
    macro_rules! bind {
        ($context:expr; $($mac:literal $other:literal => $action:ident,)*) => {
            cx.bind_keys([$(
                KeyBinding::new(if is_mac { $mac } else { $other }, $action, $context),
            )*])
        };
    }
    bind! { context;
        "cmd-x" "ctrl-x" => Cut,
        "cmd-c" "ctrl-c" => Copy,
        "cmd-v" "ctrl-v" => Paste,
        "cmd-d" "ctrl-d" => Duplicate,
        "cmd-k" "ctrl-k" => EditLink,
        "cmd-shift-l" "ctrl-shift-l" => Lock,
        "cmd-g" "ctrl-g" => Group,
        "cmd-shift-g" "ctrl-shift-g" => Ungroup,
        "cmd-alt-]" "ctrl-alt-]" => BringToFront,
        "cmd-]" "ctrl-]" => BringForward,
        "cmd-[" "ctrl-[" => SendBackward,
        "cmd-alt-[" "ctrl-alt-[" => SendToBack,
    }
    // In a text these select words or type characters.
    let outside_of_text = format!("{} && !{WRITES}", super::BOARD);
    bind! { Some(outside_of_text.as_str());
        "cmd-shift-left" "ctrl-shift-left" => AlignLeft,
        "cmd-shift-right" "ctrl-shift-right" => AlignRight,
        "cmd-shift-up" "ctrl-shift-up" => AlignTop,
        "cmd-shift-down" "ctrl-shift-down" => AlignBottom,
        "alt-h" "alt-h" => DistributeHorizontally,
        "alt-v" "alt-v" => DistributeVertically,
    }
}

impl DrawingBoard {
    /// Makes a change to the drawing, and brings along what depends on it.
    pub(super) fn change(&mut self, change: impl FnOnce(&Sheet) -> Sheet, cx: &mut Context<Self>) {
        self.finish_writing(cx);
        if self.gesture.is_some() || self.problem.is_some() {
            return;
        }
        let measure = measure(cx.svg_renderer());
        let sheet = change(&self.sheet).arranged(&self.sheet, measure);
        self.commit(sheet, cx);
        cx.notify();
    }

    pub(super) fn delete_selected(&mut self, cx: &mut Context<Self>) {
        let ids = self.with_rest(&self.selected);
        self.change(|sheet| sheet.deleted(&ids), cx);
    }

    fn order(&mut self, order: Order, cx: &mut Context<Self>) {
        let ids = self.sheet.with_framed(&self.selected);
        if !ids.is_empty() {
            self.change(|sheet| sheet.ordered(&ids, order), cx);
        }
    }

    fn align(&mut self, axis: Axis, edge: Edge, cx: &mut Context<Self>) {
        let ids = self.selected.clone();
        self.change(|sheet| sheet.aligned(&ids, axis, edge).framed(&ids), cx);
    }

    fn distribute(&mut self, axis: Axis, cx: &mut Context<Self>) {
        let ids = self.selected.clone();
        self.change(|sheet| sheet.distributed(&ids, axis).framed(&ids), cx);
    }

    fn remove_corner(&mut self, cx: &mut Context<Self>) {
        if let Some((line, corner)) = self.corner.take() {
            self.change(|sheet| sheet.without_corner(&line, corner), cx);
        }
    }

    fn copy(&self, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            let copied = self.sheet.copied(&self.sheet.with_framed(&self.selected));
            cx.write_to_clipboard(ClipboardItem::new_string(copied));
        }
    }

    /// Takes what is inside of frames along. What is locked there stays.
    fn cut(&mut self, cx: &mut Context<Self>) {
        let ids = self.sheet.with_framed(&self.selected);
        let ids = self.sheet.unlocked(&ids);
        if ids.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(self.sheet.copied(&ids)));
        self.change(|sheet| sheet.deleted(&ids), cx);
    }

    fn lock(&mut self, cx: &mut Context<Self>) {
        let ids = self.sheet.with_framed(&self.selected);
        self.change(|sheet| sheet.locked(&ids, true), cx);
        self.selected.clear();
    }

    fn unlock(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.locked.take() {
            let ids = self.sheet.together(&HashSet::from([id]));
            self.change(|sheet| sheet.locked(&ids, false), cx);
            self.selected = ids;
        }
    }

    fn unlock_all(&mut self, cx: &mut Context<Self>) {
        let ids = self.sheet.locked_ids();
        self.change(|sheet| sheet.locked(&ids, false), cx);
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let (Some(item), Some(at)) = (cx.read_from_clipboard(), self.free_place()) else {
            return;
        };
        let pictures = Source::of_clipboard(&item);
        if !pictures.is_empty() {
            return self.add_pictures(pictures, at, cx);
        }
        let Some(text) = item.text().filter(|text| !text.trim().is_empty()) else {
            return;
        };
        match self.add(&text, Place::At(at), cx) {
            Ok(()) => return,
            Err(NotPasted::NotElements) => {}
            Err(error) => return log::warn!("nothing was pasted: {error}"),
        }
        let id = Uuid::new_v4().to_string();
        let style = self.style.clone();
        let text = text.replace("\r\n", "\n");
        let measure = measure(cx.svg_renderer());
        self.change(|sheet| sheet.with_text(&id, at, &text, &style, measure), cx);
        self.selected = HashSet::from([id]);
        self.keep_selection();
    }

    /// Adds copied elements and selects them.
    fn add(&mut self, copied: &str, place: Place, cx: &mut Context<Self>) -> Result<(), NotPasted> {
        let new_id = || Uuid::new_v4().to_string();
        let (sheet, new) = self.sheet.pasted(copied, place, new_id)?;
        self.tool = Tool::Select;
        self.change(|_| sheet.framed(&new), cx);
        self.selected = new;
        self.keep_selection();
        Ok(())
    }

    fn duplicate(&mut self, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            let copied = self.sheet.copied(&self.sheet.with_framed(&self.selected));
            if let Err(error) = self.add(&copied, Place::By(AWAY), cx) {
                log::warn!("nothing was duplicated: {error}");
            }
        }
    }

    fn group(&mut self, cx: &mut Context<Self>) {
        let ids = self.with_rest(&self.selected);
        if self.sheet.only(&ids).is_none() && !ids.is_empty() {
            let group = Uuid::new_v4().to_string();
            self.change(|sheet| sheet.grouped(&ids, &group), cx);
        }
    }

    fn ungroup(&mut self, cx: &mut Context<Self>) {
        let ids = self.selected.clone();
        self.change(|sheet| sheet.ungrouped(&ids), cx);
    }

    /// Leaves what the user is doing, one step at a time. Says whether there was anything.
    pub(super) fn step_out(&mut self, cx: &mut Context<Self>) -> bool {
        if self.linking.take().is_some() {
            cx.notify();
            return true;
        }
        if self.finish_cropping(cx) {
            return true;
        }
        let is_busy = self.writing.is_some()
            || self.gesture.is_some()
            || !self.selected.is_empty()
            || self.tool != Tool::Select;
        if is_busy {
            self.gesture = None;
            self.draft = None;
            self.selected.clear();
            self.choose(Tool::Select, cx);
        }
        is_busy
    }

    pub(super) fn with_edits(&self, board: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        board
            .on_action(cx.listener(|this, _: &Cancel, window, cx| {
                if this.step_out(cx) {
                    this.focus.focus(window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Cut, _, cx| this.cut(cx)))
            .on_action(cx.listener(|this, _: &Paste, _, cx| this.paste(cx)))
            .on_action(cx.listener(|this, _: &Duplicate, _, cx| this.duplicate(cx)))
            .on_action(cx.listener(|this, _: &Group, _, cx| this.group(cx)))
            .on_action(cx.listener(|this, _: &Ungroup, _, cx| this.ungroup(cx)))
            .on_action(cx.listener(|this, _: &BringToFront, _, cx| this.order(Order::Front, cx)))
            .on_action(cx.listener(|this, _: &BringForward, _, cx| this.order(Order::Forward, cx)))
            .on_action(cx.listener(|this, _: &SendBackward, _, cx| this.order(Order::Backward, cx)))
            .on_action(cx.listener(|this, _: &SendToBack, _, cx| this.order(Order::Back, cx)))
            .on_action(cx.listener(|this, _: &AlignLeft, _, cx| {
                this.align(Axis::Across, Edge::Start, cx);
            }))
            .on_action(cx.listener(|this, _: &AlignCenter, _, cx| {
                this.align(Axis::Across, Edge::Center, cx);
            }))
            .on_action(cx.listener(|this, _: &AlignRight, _, cx| {
                this.align(Axis::Across, Edge::End, cx);
            }))
            .on_action(cx.listener(|this, _: &AlignTop, _, cx| {
                this.align(Axis::Down, Edge::Start, cx);
            }))
            .on_action(cx.listener(|this, _: &AlignMiddle, _, cx| {
                this.align(Axis::Down, Edge::Center, cx);
            }))
            .on_action(cx.listener(|this, _: &AlignBottom, _, cx| {
                this.align(Axis::Down, Edge::End, cx);
            }))
            .on_action(cx.listener(|this, _: &DistributeHorizontally, _, cx| {
                this.distribute(Axis::Across, cx);
            }))
            .on_action(cx.listener(|this, _: &DistributeVertically, _, cx| {
                this.distribute(Axis::Down, cx);
            }))
            .on_action(cx.listener(|this, _: &RemoveCorner, _, cx| this.remove_corner(cx)))
            .on_action(cx.listener(|this, _: &DeleteSelected, _, cx| this.delete_selected(cx)))
            .on_action(cx.listener(|this, _: &Lock, _, cx| this.lock(cx)))
            .on_action(cx.listener(|this, _: &Unlock, _, cx| this.unlock(cx)))
            .on_action(cx.listener(|this, _: &UnlockAll, _, cx| this.unlock_all(cx)))
            .on_action(cx.listener(|this, _: &RenameFrame, window, cx| {
                if let Some(frame) = this.nameable().map(str::to_owned) {
                    this.edit_name(frame, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &RenameDrawing, window, cx| {
                this.edit_title(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CropPicture, _, cx| this.crop_selected(cx)))
            .on_action(cx.listener(|this, _: &ShowWholePicture, _, cx| this.show_whole_picture(cx)))
            .on_action(cx.listener(|this, _: &EditLink, window, cx| this.edit_link(window, cx)))
            .on_action(cx.listener(|this, _: &OpenElementLink, window, cx| {
                if let Some(id) = this.linkable().map(str::to_owned) {
                    this.follow_link(&id, window, cx);
                }
            }))
    }

    pub(super) fn with_menu(
        &self,
        canvas: AnyElement,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let board = cx.weak_entity();
        let menu = move |menu: Menu, _: &mut gpui::Window, cx: &mut App| {
            let state = board.read_with(cx, |board, cx| {
                let has_one = !board.selected.is_empty();
                let has_more = has_one && board.sheet.only(&board.selected).is_none();
                let link = board.linkable().map(|id| board.sheet.link(id).is_some());
                let is_locked = board.locked.is_some();
                let has_locked = !board.sheet.locked_ids().is_empty();
                let has_group = board.sheet.has_group(&board.selected);
                let has_corner = board.corner.is_some();
                let has_frame = board.nameable().is_some();
                let may_edit = !board.is_read_only(cx);
                let picture = board.croppable();
                let pictures = [
                    picture.is_some(),
                    picture.is_some_and(|id| board.sheet.is_cropped(id)),
                ];
                let flags = [is_locked, has_locked, has_corner, has_frame, may_edit];
                let units = board.sheet.count_units(&board.selected);
                (has_one, has_more, has_group, link, flags, units, pictures)
            });
            let (has_one, has_more, has_group, link, flags, units, pictures) =
                state.unwrap_or_default();
            let [has_picture, has_cropped] = pictures;
            let [is_locked, has_locked, has_corner, has_frame, may_edit] = flags;
            let edits = |label: Text, action, is_enabled: bool| {
                MenuItem::action(label, action).disabled(!is_enabled || !may_edit)
            };
            let item = |label: Text, action, is_enabled: bool| {
                MenuItem::action(label, action).disabled(!is_enabled)
            };
            menu.item(edits(tr!("Cut"), Box::new(Cut), has_one))
                .item(item(tr!("Copy"), Box::new(Copy), has_one))
                .item(edits(tr!("Paste"), Box::new(Paste), true))
                .item(edits(tr!("Duplicate"), Box::new(Duplicate), has_one))
                .item(item(tr!("Select All"), Box::new(SelectAll), true))
                .separator()
                .item(edits(
                    tr!("Bring to Front"),
                    Box::new(BringToFront),
                    has_one,
                ))
                .item(edits(tr!("Bring Forward"), Box::new(BringForward), has_one))
                .item(edits(tr!("Send Backward"), Box::new(SendBackward), has_one))
                .item(edits(tr!("Send to Back"), Box::new(SendToBack), has_one))
                .separator()
                .item(edits(tr!("Group"), Box::new(Group), has_more))
                .item(edits(tr!("Ungroup"), Box::new(Ungroup), has_group))
                .submenu(tr!("Align"), None, |menu| {
                    menu.item(edits(tr!("Left"), Box::new(AlignLeft), units > 1))
                        .item(edits(tr!("Center"), Box::new(AlignCenter), units > 1))
                        .item(edits(tr!("Right"), Box::new(AlignRight), units > 1))
                        .separator()
                        .item(edits(tr!("Top"), Box::new(AlignTop), units > 1))
                        .item(edits(tr!("Middle"), Box::new(AlignMiddle), units > 1))
                        .item(edits(tr!("Bottom"), Box::new(AlignBottom), units > 1))
                })
                .submenu(tr!("Distribute"), None, |menu| {
                    let (across, down) = (DistributeHorizontally, DistributeVertically);
                    menu.item(edits(tr!("Horizontally"), Box::new(across), units > 2))
                        .item(edits(tr!("Vertically"), Box::new(down), units > 2))
                })
                .separator()
                .item(edits(
                    tr!("Remove Corner"),
                    Box::new(RemoveCorner),
                    has_corner,
                ))
                .item(edits(tr!("Rename Frame"), Box::new(RenameFrame), has_frame))
                .item(edits(
                    tr!("Crop Picture"),
                    Box::new(CropPicture),
                    has_picture,
                ))
                .item(edits(
                    tr!("Show Whole Picture"),
                    Box::new(ShowWholePicture),
                    has_cropped,
                ))
                .separator()
                .item(edits(
                    if link == Some(true) {
                        tr!("Edit Link")
                    } else {
                        tr!("Add Link")
                    },
                    Box::new(EditLink),
                    link.is_some(),
                ))
                .item(item(
                    tr!("Open Link"),
                    Box::new(OpenElementLink),
                    link == Some(true),
                ))
                .separator()
                .item(edits(tr!("Lock"), Box::new(Lock), has_one))
                .item(edits(tr!("Unlock"), Box::new(Unlock), is_locked))
                .item(edits(tr!("Unlock All"), Box::new(UnlockAll), has_locked))
                .separator()
                .item(edits(tr!("Rename Drawing"), Box::new(RenameDrawing), true))
                .separator()
                .item(edits(tr!("Delete"), Box::new(DeleteSelected), has_one).destructive())
        };
        ContextMenu::new("drawing-menu", menu)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(canvas)
    }
}
