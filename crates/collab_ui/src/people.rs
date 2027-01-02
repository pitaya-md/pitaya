use std::collections::BTreeSet;

use collab::Standing;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window,
    div, px, white,
};
use language::tr;
use ui::{Label, Tooltip};
use workspace::{ActiveItem, NoteView, StatusItem, StatusItemKind, StatusPlace, Workspace};

use crate::{LiveNote, cursors::hsla};

/// Who else is in the open note, in the status bar.
pub struct People {
    note: Option<(Entity<LiveNote>, Subscription)>,
    workspace: WeakEntity<Workspace>,
    /// Who a screen reader said is in the note.
    told: BTreeSet<String>,
}

impl People {
    pub const ID: &'static str = "people";

    pub(crate) fn kind() -> StatusItemKind {
        StatusItemKind::new(Self::ID, StatusPlace::End, |place, _, cx: &mut App| {
            cx.new(|_| Self {
                note: None,
                workspace: place.workspace,
                told: BTreeSet::new(),
            })
        })
        .show_while_writing()
    }

    fn follow(&mut self, view: Option<&Entity<NoteView>>, cx: &mut Context<Self>) {
        let document = view.map(|view| view.read(cx).document().clone());
        let note = document.and_then(|document| LiveNote::known(&document, cx));
        if note.as_ref() != self.note.as_ref().map(|(note, _)| note) {
            self.note = note.map(|note| {
                let changes = cx.observe(&note, |this, _, cx| {
                    this.tell(cx);
                    cx.notify();
                });
                (note, changes)
            });
            self.told.clear();
            self.tell(cx);
        }
        cx.notify();
    }

    /// Has a screen reader say who comes and who goes. Nobody goes while the connection is away.
    fn tell(&mut self, cx: &mut Context<Self>) {
        let Some((note, _)) = &self.note else {
            return;
        };
        let note = note.read(cx);
        match note.standing(cx) {
            Standing::Together => {}
            Standing::Connecting | Standing::Reconnecting => return,
            Standing::Alone | Standing::OutOfReach | Standing::TooMany => return self.told.clear(),
        }
        let people = note.people().into_iter();
        let people: BTreeSet<_> = people.map(|person| person.peer.display_name).collect();
        let came = people.difference(&self.told);
        let went = self.told.difference(&people);
        let came = came.map(|name| tr!("{name} is in this note"));
        let words: Vec<_> = came
            .chain(went.map(|name| tr!("{name} left this note")))
            .collect();
        self.told = people;
        if words.is_empty() {
            return;
        }
        let workspace = self.workspace.clone();
        cx.defer(move |cx| {
            workspace
                .update(cx, |workspace, cx| workspace.say(words.join(". "), cx))
                .ok();
        });
    }
}

fn initials(name: &str) -> SharedString {
    let words = name
        .split_whitespace()
        .filter_map(|word| word.chars().next());
    let letters = words.take(2).flat_map(char::to_uppercase);
    letters.collect::<String>().into()
}

impl StatusItem for People {
    fn active_item_changed(
        &mut self,
        active: Option<&ActiveItem>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item = active.and_then(|active| active.item.as_ref());
        let view = item.and_then(|item| item.downcast::<NoteView>());
        self.follow(view.as_ref(), cx);
    }
}

impl Render for People {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let note = self.note.as_ref().map(|(note, _)| note.read(cx));
        let notice = match note.map(|note| note.standing(cx)) {
            Some(Standing::OutOfReach) => Some((
                tr!("No live editing"),
                tr!("You do not see others write in this note. It syncs as usual."),
            )),
            Some(Standing::TooMany) => Some((
                tr!("No live editing"),
                tr!(
                    "You have too many notes open for live editing. Close one of them to see \
                     others write here. Until then, this note syncs as usual."
                ),
            )),
            Some(Standing::Reconnecting) => Some((
                tr!("Reconnecting…"),
                tr!("What you write goes to the others when the connection is back."),
            )),
            _ => None,
        };
        let people = note.map(LiveNote::people).unwrap_or_default();
        let people = people.into_iter().enumerate().map(|(index, person)| {
            let name = person.peer.display_name;
            let about = match person.peer.can_write {
                true => name.clone(),
                false => tr!("{name} (can view)"),
            };
            div()
                .id(("person", index))
                .debug_selector(|| "person".to_owned())
                .size(px(18.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(hsla(person.color))
                .text_color(white())
                .text_size(px(9.))
                .tooltip(Tooltip::new(about).build())
                .child(initials(&name))
                .into_any_element()
        });
        let people: Vec<AnyElement> = people.collect();
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .children(notice.map(|(label, about)| {
                div()
                    .id("live-notice")
                    .debug_selector(|| "live-notice".to_owned())
                    .tooltip(Tooltip::new(about).build())
                    .child(Label::status_item(label))
            }))
            .children(people)
    }
}
