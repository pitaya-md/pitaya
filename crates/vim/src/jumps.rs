//! The places that far moves started from.

use gpui::Context;

use crate::{Vim, command::Motion};

const MAX_JUMPS: usize = 100;

#[derive(Default)]
pub(crate) struct Jumps {
    places: Vec<usize>,
    /// Which place shows, or the number of places when none does.
    at: usize,
    /// Where the last jump started, for the mark `'`.
    pub previous: Option<usize>,
}

impl Jumps {
    pub fn offsets(&mut self) -> impl Iterator<Item = &mut usize> {
        self.places.iter_mut().chain(&mut self.previous)
    }
}

impl Motion {
    fn is_jump(self) -> bool {
        matches!(
            self,
            Self::GoTo
                | Self::GoToFirst
                | Self::Bracket
                | Self::Paragraph
                | Self::ParagraphBack
                | Self::Screen(_)
                | Self::RepeatSearch { .. }
                | Self::SearchWord { .. }
                | Self::Mark { .. }
        )
    }
}

impl Vim {
    /// Keeps where a move started when it was a jump.
    pub(crate) fn moved_from(&mut self, from: usize, motion: Motion, cx: &mut Context<Self>) {
        if motion.is_jump() && self.head(cx) != from {
            self.keep_jump(from, cx);
        }
    }

    pub(crate) fn keep_jump(&mut self, from: usize, cx: &mut Context<Self>) {
        self.follow_text(cx);
        let snapshot = self.snapshot(cx);
        let row = snapshot.row_at(from);
        let jumps = &mut self.places.jumps;
        jumps.places.retain(|place| snapshot.row_at(*place) != row);
        jumps.places.push(from);
        if jumps.places.len() > MAX_JUMPS {
            jumps.places.remove(0);
        }
        jumps.at = jumps.places.len();
        jumps.previous = Some(from);
    }

    /// Goes back or forward over the places, by Control and O or I.
    pub(crate) fn walk_jumps(&mut self, count: usize, is_back: bool, cx: &mut Context<Self>) {
        if self.is_visual() {
            return;
        }
        self.follow_text(cx);
        let head = self.head(cx);
        let mut at = self.places.jumps.at;
        if is_back {
            if at == self.places.jumps.places.len() {
                self.keep_jump(head, cx);
                at = self.places.jumps.places.len() - 1;
            }
            at = at.saturating_sub(count);
        } else {
            at += count;
        }
        let jumps = &mut self.places.jumps;
        let Some(offset) = jumps.places.get(at).copied() else {
            return;
        };
        jumps.at = at;
        jumps.previous = Some(head);
        self.select(editor::Selection::caret(offset), cx);
    }
}
