use std::{
    iter,
    time::{Duration, Instant, SystemTime},
};

use collab::{Attempts, FileRole, Reached, Sharing, Standing, Status, Step};
use pretty_assertions::assert_eq;
use sync::collab::{CloseReason, ControlMessage};

use crate::fixtures::{peer, welcomed};

const SECOND: Duration = Duration::from_secs(1);

fn steps(sharing: &mut Sharing, now: Instant) -> Vec<Step> {
    iter::from_fn(|| sharing.next_step(now)).collect()
}

fn shared(now: Instant) -> Sharing {
    let mut sharing = Sharing::new(welcomed("text\n", Vec::new()));
    sharing.session.receive_message(ControlMessage::Synced, now);
    steps(&mut sharing, now);
    assert!(sharing.is_settled());
    sharing
}

#[test]
fn a_note_waits_until_a_server_that_answers_refuses_twice() {
    let mut now = Instant::now();
    let mut sharing = shared(now);
    let mut is_refused = |has_answered, pause| {
        now += pause;
        sharing.receive_close(CloseReason::Network, now);
        let asks = steps(&mut sharing, now).contains(&Step::AskServer);
        asks.then(|| sharing.hear_whether_it_answers(has_answered))
    };
    assert_eq!(is_refused(true, SECOND), None);
    assert_eq!(is_refused(true, 29 * SECOND), None);
    assert_eq!(is_refused(true, SECOND), Some(false));
    assert_eq!(is_refused(false, SECOND), Some(false));
    assert_eq!(is_refused(true, SECOND), Some(false));
    assert_eq!(is_refused(true, SECOND), Some(true));
}

#[test]
fn sync_keeps_the_file_only_after_a_look_at_it() {
    for has_left in [false, true] {
        let now = Instant::now();
        let mut sharing = shared(now);
        sharing.receive_close(CloseReason::Network, now);
        steps(&mut sharing, now);
        assert!(!sharing.is_settled());

        sharing.session.hurry(now);
        let welcome = ControlMessage::Welcome {
            client_id: None,
            me: peer("own"),
            up_to: 0,
            peers: Vec::new(),
        };
        sharing.session.receive_message(welcome, now);
        sharing.session.receive_message(ControlMessage::Synced, now);
        let back = steps(&mut sharing, now);
        assert!(back.contains(&Step::LookAtFile("text\n".to_owned())));
        let keeps = Step::Role(Some(FileRole::Leader));
        assert!(!back.contains(&keeps));

        sharing.hear_whether_file_left(has_left);
        assert_eq!(steps(&mut sharing, now).contains(&keeps), !has_left);
    }
}

#[test]
fn a_note_waits_longer_after_each_attempt_in_vain() {
    let mut attempts = Attempts::default();
    let mut waits = |reason| {
        let waits = iter::from_fn(|| Some(attempts.give_up(Status::Offline(reason), true)));
        let waits = waits.take(5).map(|wait| wait.as_secs()).collect::<Vec<_>>();
        let refused = attempts.refused();
        attempts.succeed();
        (waits, refused, attempts.refused())
    };
    let too_many = (vec![10, 20, 40, 60, 60], Some(Standing::TooMany), None);
    assert_eq!(waits(CloseReason::TooMany), too_many);
    let network = (
        vec![60, 120, 240, 480, 600],
        Some(Standing::OutOfReach),
        None,
    );
    assert_eq!(waits(CloseReason::Network), network);
}

#[test]
fn an_answer_of_the_server_counts_for_one_file_and_not_for_long() {
    let now = SystemTime::now();
    let mut reached = Reached::default();
    reached.hear("file", now);
    assert!(reached.has(&"file", now + 9 * SECOND));
    assert!(!reached.has(&"file", now + 10 * SECOND));
    assert!(!reached.has(&"file", now - SECOND));
    assert!(!reached.has(&"another", now));
}
