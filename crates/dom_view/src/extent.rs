//! What boxes cover with everything in them, for leaving out what is not on screen and for knowing
//! how far a box scrolls.

use taffy::Size;

use crate::{
    area::Area,
    boxes::{BoxId, BoxTree},
};

/// Room for shadows and outlines, which reach over the edge of a box.
const DECORATION_REACH: f32 = 48.0;

/// Measures every box after layout.
pub(crate) fn measure(tree: &mut BoxTree) {
    if let Some(root) = tree.root() {
        measure_box(tree, root);
    }
}

fn measure_box(tree: &mut BoxTree, id: BoxId) {
    let mut content = Area::default();
    let layout_box = &tree[id];
    let layout = &layout_box.layout;
    let size = layout.size;
    if let Some(inline) = layout_box.inline() {
        let left = layout.border.left + layout.padding.left;
        let top = layout.border.top + layout.padding.top + layout_box.content_offset;
        for line in &inline.lines {
            let end = line
                .fragments
                .last()
                .map_or(0.0, |fragment| fragment.x + fragment.width);
            content = content.union(Area::new(
                left,
                top + line.top,
                end + layout.padding.right,
                line.height + layout.padding.bottom,
            ));
        }
    }
    let content_offset = layout_box.content_offset;
    let children = layout_box.children.clone();
    let hoisted = layout_box.hoisted.clone();
    let padding = layout.padding;
    let mut bottom: f32 = 0.0;
    for child in children {
        if tree[child].style.is_out_of_flow() {
            // The box that it is placed from counts it.
            continue;
        }
        measure_box(tree, child);
        let child = &tree[child];
        let location = child.layout.location;
        content = content.union(child.ink.offset(location.x, location.y + content_offset));
        bottom = bottom.max(location.y + child.layout.size.height + child.layout.margin.bottom);
    }
    if bottom > 0.0 {
        content.bottom = content.bottom.max(bottom + padding.bottom);
    }
    for child in hoisted {
        measure_box(tree, child);
        let child = &tree[child];
        let location = child.layout.location;
        content = content.union(child.ink.offset(location.x, location.y));
    }
    let layout_box = tree.get_mut(id);
    layout_box.scroll_size = Size {
        width: content.right - layout_box.layout.border.left,
        height: content.bottom - layout_box.layout.border.top,
    };
    let own = Area::new(0.0, 0.0, size.width, size.height);
    let style = &layout_box.style;
    if style.scroll.x.clips() {
        (content.left, content.right) = (own.left, own.right);
    }
    if style.scroll.y.clips() {
        (content.top, content.bottom) = (own.top, own.bottom);
    }
    let decorations = &style.decorations;
    let reaches_out = decorations.shadows.is_some() || decorations.outline.width > 0.0;
    let own = if reaches_out {
        own.grow(DECORATION_REACH)
    } else {
        own
    };
    layout_box.ink = own.union(content);
}
