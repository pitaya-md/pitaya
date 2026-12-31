//! What the notes share: registers, the last search and the last change.

use editor::FindOptions;
use gpui::{App, ClipboardItem, Global};
use std::{collections::HashMap, rc::Rc};

use crate::{
    Inserted,
    command::{Command, FindChar, VisualKind},
    macros::Macro,
    mappings::Mapping,
};

/// What was yanked or deleted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Register {
    /// Lines end with a line feed only between them.
    pub text: String,
    pub kind: Option<VisualKind>,
}

#[derive(Clone, Debug)]
pub(crate) struct Search {
    pub pattern: String,
    pub is_forward: bool,
    pub options: FindOptions,
}

/// How far a selection reached, to do the same from another place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reach {
    pub kind: VisualKind,
    pub rows: usize,
    /// The characters in the last row.
    pub columns: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct LastChange {
    pub command: Command,
    pub reach: Option<Reach>,
    pub inserted: Option<Inserted>,
}

#[derive(Default)]
pub(crate) struct Shared {
    registers: HashMap<char, Register>,
    pub search: Option<Search>,
    pub find: Option<FindChar>,
    pub change: Option<LastChange>,
    pub macros: HashMap<char, Macro>,
    pub last_macro: Option<char>,
    /// What was typed after `:`.
    pub last_line: Option<String>,
    pub mappings: Vec<Rc<Mapping>>,
    /// Names after `:` that stand for keys or for another line.
    pub lines: HashMap<String, String>,
    /// How often something was done that neither the text nor the selection shows.
    pub effects: usize,
}

impl Shared {
    pub fn set_register(&mut self, name: char, register: Register) {
        self.registers.insert(name, register);
    }
}

impl Global for Shared {}

pub(crate) fn shared(cx: &mut App) -> &mut Shared {
    cx.default_global::<Shared>()
}

/// Reads a register. `None` is the one that every yank and deletion writes.
pub(crate) fn read(name: Option<char>, cx: &mut App) -> Option<Register> {
    let name = name.unwrap_or('"');
    if matches!(name, '+' | '*') {
        let text = cx.read_from_clipboard()?.text()?.replace("\r\n", "\n");
        let line = text.strip_suffix('\n').map(str::to_owned);
        let kind = line.as_ref().map(|_| VisualKind::Lines);
        return Some(Register {
            text: line.unwrap_or(text),
            kind: kind.or(Some(VisualKind::Chars)),
        });
    }
    let shared = shared(cx);
    if name == '/' {
        return Some(Register {
            text: shared.search.as_ref()?.pattern.clone(),
            kind: Some(VisualKind::Chars),
        });
    }
    shared.registers.get(&name.to_ascii_lowercase()).cloned()
}

/// Keeps what was yanked or deleted, in the register that the user named or in those that Vim
/// fills by itself.
pub(crate) fn write(name: Option<char>, register: Register, is_deletion: bool, cx: &mut App) {
    match name {
        Some('_') => return,
        Some('+' | '*') => {
            let mut text = register.text.clone();
            if register.kind == Some(VisualKind::Lines) {
                text.push('\n');
            }
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        _ => {}
    }
    let shared = shared(cx);
    let registers = &mut shared.registers;
    match name {
        Some(name) if name.is_ascii_uppercase() => {
            let kept = registers.entry(name.to_ascii_lowercase()).or_default();
            let is_lines = [&*kept, &register].map(|it| it.kind == Some(VisualKind::Lines));
            if kept.kind.is_some() && is_lines.contains(&true) {
                kept.text.push('\n');
                kept.kind = Some(VisualKind::Lines);
            } else if kept.kind.is_none() {
                kept.kind = register.kind;
            }
            kept.text.push_str(&register.text);
            let kept = kept.clone();
            registers.insert('"', kept);
            shared.effects += 1;
            return;
        }
        Some(name) if name.is_ascii_alphanumeric() => {
            registers.insert(name, register.clone());
        }
        Some(_) => {}
        None if !is_deletion => {
            registers.insert('0', register.clone());
        }
        None if register.kind == Some(VisualKind::Lines) || register.text.contains('\n') => {
            for number in ('2'..='9').rev() {
                let before = char::from(number as u8 - 1);
                if let Some(older) = registers.get(&before).cloned() {
                    registers.insert(number, older);
                }
            }
            registers.insert('1', register.clone());
        }
        None => {
            registers.insert('-', register.clone());
        }
    }
    registers.insert('"', register);
}
