//! Places in the text that move with it: marks, jumps and the last selection.

use editor::{Bias, Snapshot};
use gpui::Context;
use std::collections::HashMap;

use crate::{Ends, Mode, Vim, jumps::Jumps};

/// All offsets are in the same text, so that one look at what changed moves all of them.
pub(crate) struct Places {
    text: Snapshot,
    pub marks: HashMap<char, usize>,
    pub jumps: Jumps,
    pub last_visual: Option<(Mode, Ends)>,
}

impl Places {
    pub fn new(text: Snapshot) -> Self {
        Self {
            text,
            marks: HashMap::new(),
            jumps: Jumps::default(),
            last_visual: None,
        }
    }
}

impl Vim {
    /// Brings the places to the text of now. A buffer only knows its last changes, so this runs
    /// after each edit, and between the parts of what makes many at once.
    pub(crate) fn follow_text(&mut self, cx: &mut Context<Self>) {
        let buffer = self.buffer(cx);
        let buffer = buffer.read(cx);
        if buffer.is_current(self.places.text.version()) {
            return;
        }
        let changes = buffer.changes_since(&self.places.text);
        let Places {
            text,
            marks,
            jumps,
            last_visual,
        } = &mut self.places;
        *text = buffer.snapshot();
        for offset in marks.values_mut().chain(jumps.offsets()) {
            *offset = changes.map_offset(*offset, Bias::Right);
        }
        if let Some((_, ends)) = last_visual {
            ends.anchor = changes.map_offset(ends.anchor, Bias::Left);
            ends.head = changes.map_offset(ends.head, Bias::Left);
        }
    }
}
