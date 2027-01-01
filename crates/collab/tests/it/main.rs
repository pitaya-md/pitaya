#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

mod fixtures;
mod room;
mod sharing;

use std::time::Duration;

use collab::{Edit, FileRole, LocalNote, Selection, Status};
use pretty_assertions::assert_eq;
use rand::{Rng, SeedableRng, rngs::StdRng};
use room::Room;
use sync::collab::CloseReason;

const NOTE: &str = "---\ntags: [a]\n---\n# Título 🔋\n\ntexto\n";

#[test]
fn everyone_ends_with_the_same_text_whatever_happens() {
    for seed in 0..60 {
        let mut random = StdRng::seed_from_u64(seed);
        let mut room = Room::new();
        for number in 0..3 {
            room.join(number, NOTE, true);
        }
        for _ in 0..150 {
            let number = random.random_range(0..3);
            match random.random_range(0..20) {
                0 => room.cut(number),
                1 => room.is_reachable = !room.is_reachable,
                2 => {
                    let text = room.at(number).editor.clone();
                    room.leave(number);
                    room.join(number, &text, true);
                }
                3..9 => {
                    let text = room.at(number).editor.clone();
                    let places: Vec<_> = text.char_indices().map(|(place, _)| place).collect();
                    let place = |random: &mut StdRng| {
                        let place = random.random_range(0..=places.len());
                        places.get(place).copied().unwrap_or(text.len())
                    };
                    let (start, end) = (place(&mut random), place(&mut random));
                    let end = if random.random_bool(0.7) { start } else { end };
                    let words = ["a", "🔋", "---\n", "\n", "ção", "e\u{301}", ""];
                    let word = words[random.random_range(0..words.len())];
                    room.write(number, start.min(end)..start.max(end), word);
                }
                9..12 => room.wait(Duration::from_millis(random.random_range(1..3000))),
                _ => {
                    room.deliver(number);
                }
            }
        }
        room.is_reachable = true;
        for _ in 0..40 {
            room.settle();
        }
        let texts: Vec<_> = room.computers.values().map(|it| &it.editor).collect();
        assert!(
            room.computers.values().all(|it| it.is_live()),
            "seed {seed}"
        );
        assert_eq!(texts[0], texts[1], "seed {seed}");
        assert_eq!(texts[0], texts[2], "seed {seed}");
        assert_eq!(room.leaders().len(), 1, "seed {seed}");
    }
}

#[test]
fn two_people_who_open_a_note_at_once_do_not_get_its_text_twice() {
    let mut room = Room::new();
    room.join(0, NOTE, true);
    room.join(1, NOTE, true);
    room.settle();
    assert_eq!(room.at(0).editor, NOTE);
    assert_eq!(room.at(1).editor, NOTE);
}

#[test]
fn a_text_that_nobody_else_has_is_never_lost() {
    let mut room = Room::new();
    room.join(0, "shared\n", true);
    room.settle();
    room.leave(0);

    room.join(0, "changed in another app\n", true);
    room.settle();
    assert_eq!(room.at(0).editor, "changed in another app\n");
    assert_eq!(room.at(0).copies, ["shared\n"]);

    room.join(1, "shared\n", true);
    room.write(1, 0..0, "typed too early ");
    room.settle();
    assert_eq!(room.at(1).editor, "changed in another app\n");
    assert_eq!(room.at(1).copies, ["typed too early shared\n"]);

    room.join(2, "older\n", true);
    room.settle();
    assert_eq!(room.at(2).copies, [""; 0], "the server has the older text");
}

#[test]
fn an_old_file_does_not_replace_what_others_wrote() {
    let mut room = Room::new();
    room.join(0, "old\n", true);
    room.settle();
    room.write(0, 0..0, "new, not ");
    room.settle();
    room.leave(0);

    let old = LocalNote {
        is_current: false,
        ..room::settled("old\n")
    };
    room.join_with(1, old.clone(), true);
    room.settle();
    assert_eq!(room.at(1).editor, "new, not old\n");
    assert_eq!(room.at(1).copies, [""; 0]);
    room.leave(1);

    let edited = LocalNote {
        text: "old, edited on a plane\n".to_owned(),
        ..old
    };
    room.join_with(2, edited, true);
    room.settle();
    assert_eq!(room.at(2).editor, "new, not old\n");
    assert_eq!(room.at(2).copies, ["old, edited on a plane\n"]);
}

#[test]
fn an_edit_from_before_the_app_started_is_kept_when_others_are_there() {
    let mut room = Room::new();
    room.join(0, "shared\n", true);
    room.settle();
    let edited = LocalNote {
        text: "edited on a plane\n".to_owned(),
        ..room::settled("older\n")
    };
    room.join_with(1, edited, true);
    room.settle();
    assert_eq!(room.at(1).editor, "shared\n");
    assert_eq!(room.at(1).copies, ["edited on a plane\n"]);
}

#[test]
fn what_someone_wrote_just_before_their_connection_broke_stays() {
    let mut room = Room::new();
    room.join(0, NOTE, true);
    room.settle();
    room.write(0, 0..0, "not in the file yet\n");
    room.settle();
    room.cut(0);
    room.is_reachable = false;
    room.write(0, 0..0, "written alone\n");

    room.is_reachable = true;
    room.join(1, NOTE, true);
    room.write(1, NOTE.len()..NOTE.len(), "typed too early\n");
    while room.deliver(1) {}
    let shared = format!("not in the file yet\n{NOTE}typed too early\n");
    assert_eq!(room.at(1).editor, shared);
    assert_eq!(room.at(1).copies, [""; 0]);

    for _ in 0..10 {
        room.settle();
    }
    for number in [0, 1] {
        assert_eq!(room.at(number).editor, format!("written alone\n{shared}"));
    }
}

/// The places are bytes, and the first part of a note is a text of its own.
#[test]
fn several_changes_at_once_reach_everyone() {
    let text = "---\ntags: é\n---\n# Plán\n- 一二 three\n- four\n";
    for places in [["一二", "four"], ["é", "four"], ["Plán", "- four\n"]] {
        for insert in ["", "ü 三"] {
            let mut room = Room::new();
            for number in [0, 1] {
                room.join(number, text, true);
                room.settle();
            }
            let edits = places.map(|place| {
                let start = text.find(place).unwrap();
                Edit {
                    range: start..start + place.len(),
                    text: insert.to_owned(),
                }
            });
            let expected = places.iter().fold(text.to_owned(), |text, place| {
                text.replacen(place, insert, 1)
            });
            let now = room.now;
            assert!(room.at(0).session.edit_all(edits.to_vec(), now));
            room.at(0).editor.clone_from(&expected);
            room.act(0);
            room.settle();
            for number in [0, 1] {
                assert_eq!(room.at(number).session.text(), expected);
                assert_eq!(room.at(number).editor, expected);
            }
        }
    }
}

#[test]
fn lines_that_two_people_put_at_one_place_stay_whole() {
    let mut room = Room::new();
    for number in [0, 1] {
        room.join(number, "# Plan\n- order bread\n- call\n", true);
        room.settle();
    }
    for (number, text) in [
        (0, "# Plan\n- broader cellar\n- call\n"),
        (1, "# Plan\n- border garden\n- call today\n"),
    ] {
        let now = room.now;
        assert!(room.at(number).session.replace(text, now));
        room.at(number).editor = text.to_owned();
        room.act(number);
    }
    room.settle();
    let text = room.at(0).editor.clone();
    assert_eq!(text, room.at(1).editor);
    let mut lines: Vec<_> = text.lines().collect();
    lines.sort_unstable();
    let expected = [
        "# Plan",
        "- border garden",
        "- broader cellar",
        "- call today",
    ];
    assert_eq!(lines, expected);
}

/// Sync cannot tell a line that the others deleted meanwhile from one that is new in the file.
#[test]
fn someone_who_comes_back_hears_which_lines_the_others_had() {
    for is_complete in [true, false] {
        let mut room = Room::new();
        room.join(1, "one\nmilk\n", true);
        room.join(2, "one\nmilk\n", true);
        room.settle();
        assert!(room.at(2).missed.is_empty());
        room.is_reachable = false;
        room.cut(2);
        room.write(1, 4..4, "bread\nmilk\n");
        room.settle();
        room.write(1, 4..9, "butter");
        room.settle();
        if !is_complete {
            room.store_garbage();
        }
        room.is_reachable = true;
        room.wait(Duration::from_secs(40));
        room.settle();
        assert_eq!(room.at(2).session.text(), "one\nbutter\nmilk\nmilk\n");
        let missed = room.at(2).missed.pop().unwrap_or_default();
        if is_complete {
            assert_eq!(
                (missed.get("bread"), missed.get("milk")),
                (Some(&1), Some(&2))
            );
        } else {
            assert!(missed.is_empty());
        }
    }
}

#[test]
fn someone_who_may_only_read_now_gets_a_copy_of_what_they_wrote() {
    let mut room = Room::new();
    room.join(0, "shared\n", true);
    room.join(1, "shared\n", true);
    room.settle();
    room.is_reachable = false;
    room.cut(1);
    room.write(1, 0..0, "from a plane ");
    room.at(1).can_write = false;
    room.write(0, 6..6, " too");
    room.is_reachable = true;
    room.wait(Duration::from_secs(30));
    room.settle();
    assert_eq!(room.at(1).editor, "shared too\n");
    assert_eq!(room.at(1).copies, ["from a plane shared too\n"]);
    let now = room.now;
    assert!(!room.at(1).session.edit(0..0, "no", now));
    assert_eq!(room.at(1).session.text(), "shared too\n");
    room.write(0, 0..0, "and ");
    room.settle();
    assert_eq!(room.at(1).editor, "and shared too\n");
}

#[test]
fn two_notes_that_only_share_a_name_do_not_become_one_text() {
    let mut room = Room::new();
    room.join(0, "shared\n", true);
    room.settle();
    room.is_reachable = false;
    room.cut(0);
    room.write(0, 0..0, "from a plane ");
    room.make_another();
    room.is_reachable = true;
    room.join(1, "someone deleted it and began again\n", true);
    room.settle();
    room.wait(Duration::from_secs(30));
    room.settle();
    assert_eq!(room.at(0).editor, "from a plane shared\n");
    assert_eq!(room.at(0).role, None);
    assert_eq!(room.at(1).editor, "someone deleted it and began again\n");
}

#[test]
fn a_note_opens_although_the_server_has_something_unreadable() {
    let mut room = Room::new();
    room.join(0, "shared\n", true);
    room.settle();
    room.store_garbage();
    room.write(0, 0..0, "still ");
    room.settle();
    for number in [1, 2] {
        room.join(number, "shared\n", true);
        room.settle();
        assert_eq!(room.at(number).editor, "still shared\n");
        assert_eq!(room.at(number).reports, 1);
        room.leave(number);
    }
    room.leave(0);
    room.join(3, "still shared\n", true);
    room.settle();
    assert_eq!(room.at(3).editor, "still shared\n");
    room.leave(3);
    room.join(4, "still shared\n", true);
    room.settle();
    assert_eq!(room.at(4).reports, 1, "nobody took it off the server");
}

#[test]
fn one_computer_keeps_the_file() {
    let mut room = Room::new();
    room.join(0, NOTE, true);
    let first = room.at(0).session.role();
    assert_eq!(first, Some(FileRole::Waiting));
    room.settle();
    assert_eq!(room.leaders(), [0]);

    room.join(1, NOTE, true);
    room.join(2, NOTE, false);
    room.settle();
    let [leader] = room.leaders()[..] else {
        panic!("{:?}", room.leaders())
    };
    assert_ne!(leader, 2, "someone who only reads cannot write the file");

    room.cut(leader);
    room.is_reachable = false;
    room.settle();
    assert_eq!(room.leaders(), [1 - leader]);
    assert_eq!(room.at(leader).role, Some(FileRole::Waiting));

    let now = room.now;
    let session = &mut room.at(1 - leader).session;
    session.receive_close(CloseReason::Subscription, now);
    room.act(1 - leader);
    assert_eq!(room.at(1 - leader).role, None);
    let status = room.at(1 - leader).session.status();
    assert_eq!(status, Status::Unavailable(CloseReason::Subscription));
}

#[test]
fn a_writer_who_says_nothing_holds_the_file_back_for_a_moment() {
    let mut room = Room::new();
    room.join(0, NOTE, true);
    room.settle();
    room.join(1, NOTE, true);
    room.act(1);
    while room.deliver(0) {}
    assert_eq!(room.at(0).role, Some(FileRole::Follower));
    room.wait(Duration::from_secs(5));
    assert_eq!(room.at(0).role, Some(FileRole::Leader));
}

#[test]
fn a_cursor_stays_at_its_letters_until_its_owner_goes() {
    let mut room = Room::new();
    room.join(0, NOTE, true);
    room.join(1, NOTE, true);
    room.settle();
    let place = NOTE.find("texto").unwrap();
    let (anchor, head) = (place, NOTE.len());
    let now = room.now;
    let selection = Some(Selection { anchor, head });
    room.at(1).session.select(selection, now);
    room.write(0, place - 1..place - 1, "🔋🔋");
    room.settle();
    let people = room.at(0).session.people();
    let moved = Selection {
        anchor: anchor + 8,
        head: head + 8,
    };
    assert_eq!(people[0].selection, Some(moved));
    assert_eq!(people[0].peer.display_name, "person 1");

    for _ in 0..100 {
        room.settle();
    }
    assert_eq!(
        room.at(0).session.people().len(),
        1,
        "it says that it is there"
    );
    room.computers.remove(&1);
    for _ in 0..31 {
        room.settle();
    }
    assert_eq!(room.at(0).session.people(), []);
}

/// The file of someone who joins can have words that the others lack. The one who keeps the file for
/// them knows what it had before, so that one brings the words in.
#[test]
fn someone_with_another_text_does_not_take_the_file_over() {
    for _ in 0..8 {
        let mut room = Room::new();
        room.join(0, NOTE, true);
        room.settle();
        room.join(1, "written alone\n", true);
        while room.deliver(1) {}
        room.settle();
        assert_eq!(room.at(1).editor, NOTE);
        assert_eq!(room.leaders(), [0]);
        room.leave(0);
        room.settle();
        assert_eq!(room.leaders(), [1]);
    }
}

#[test]
fn several_with_other_texts_agree_on_who_takes_the_file_over() {
    for _ in 0..8 {
        let mut room = Room::new();
        room.join(0, NOTE, true);
        room.settle();
        room.join(1, "written alone\n", true);
        room.join(2, "written alone too\n", true);
        room.settle();
        assert_eq!(room.leaders(), [0]);
        room.crash(0);
        for _ in 0..30 {
            while room.deliver(1) || room.deliver(2) {
                assert!(room.leaders().len() < 2);
            }
            room.wait(Duration::from_millis(100));
        }
        assert_eq!(room.leaders().len(), 1);
    }
}
