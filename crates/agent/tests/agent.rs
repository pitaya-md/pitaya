//! Pip with a model that says what the test wrote, in a real vault.

#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    fs,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

use agent::{
    Conversation, Ended, FAILURE_NOT_KEPT, ModelChoice, NOT_KEPT, Pip, Progress, Stop, Threads,
    TurnError,
};
use language_model::{
    Answer, Call, Content, Event, Item, Model, ModelError, Original, Output, Provider, Request,
    Usage,
};
use memory::{
    Grant, Mode, Reach,
    store::{connect, turn_off, turn_on},
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tempfile::TempDir;
use vault::{Vault, VaultPath};

type Said = Vec<Result<Event, ModelError>>;

/// Each request gets the next answer. One without an end is followed by silence.
struct Script {
    answers: Mutex<std::vec::IntoIter<Said>>,
    asked: Mutex<Vec<Request>>,
    silence: Mutex<Option<Receiver<()>>>,
    _speak: Sender<()>,
}

impl Script {
    fn new(answers: Vec<Said>) -> Arc<Self> {
        let (speak, silence) = channel();
        Arc::new(Self {
            answers: Mutex::new(answers.into_iter()),
            asked: Mutex::default(),
            silence: Mutex::new(Some(silence)),
            _speak: speak,
        })
    }

    /// The last request, as the provider would send it.
    fn last(&self) -> Request {
        self.asked.lock().unwrap().last().unwrap().clone()
    }
}

impl Provider for Script {
    fn id(&self) -> &'static str {
        "script"
    }

    fn company(&self) -> &'static str {
        "Script"
    }

    fn models(&self) -> Result<Vec<Model>, ModelError> {
        Ok(Vec::new())
    }

    fn ask(&self, request: &Request) -> Result<Answer, ModelError> {
        self.asked.lock().unwrap().push(request.clone());
        let said = self.answers.lock().unwrap().next().unwrap();
        let is_whole = matches!(said.last(), Some(Ok(Event::Finished(_)) | Err(_)));
        let silence = (!is_whole).then(|| self.silence.lock().unwrap().take().unwrap());
        let rest = std::iter::from_fn(move || {
            silence.as_ref()?.recv().ok();
            None
        });
        Ok(Box::new(said.into_iter().chain(rest)))
    }
}

struct Fixture {
    folder: TempDir,
    vault: Vault,
}

impl Fixture {
    /// Pip is connected, and was given nothing but the right to suggest.
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("Work")).unwrap();
        fs::write(
            folder.path().join("Work/Plan.md"),
            "# Plan\n\nShip the zebra.\n",
        )
        .unwrap();
        fs::write(
            folder.path().join("Work/Diary.md"),
            "# Diary\n\nA secret.\n",
        )
        .unwrap();
        let (vault, _) = Vault::open(folder.path()).unwrap();
        turn_on(&vault).unwrap();
        let grant = Grant::new(Mode::Suggest, Reach::default());
        connect(&vault, &agent::id(), &grant).unwrap();
        Self { folder, vault }
    }

    fn pip(&self) -> Pip {
        Pip::open(self.vault.clone(), Conversation::default()).unwrap()
    }
}

fn path(path: &str) -> VaultPath {
    VaultPath::parse(path).unwrap()
}

fn ask(pip: &mut Pip, script: &Arc<Script>) -> Result<Ended, TurnError> {
    ask_with(pip, script, &Stop::default(), |_| {})
}

fn ask_with(
    pip: &mut Pip,
    script: &Arc<Script>,
    stop: &Stop,
    show: impl FnMut(Progress),
) -> Result<Ended, TurnError> {
    pip.ask("What do we ship?".to_owned(), &choice(script), stop, show)
}

fn choice(script: &Arc<Script>) -> ModelChoice {
    ModelChoice {
        provider: script.clone(),
        model: "m".to_owned(),
    }
}

fn said(content: Content) -> Result<Event, ModelError> {
    Ok(Event::Output(Output {
        content,
        original: Some(Original {
            provider: "script".to_owned(),
            value: json!({ "sealed": "thought" }),
        }),
    }))
}

fn calls(id: &str, tool: &str, arguments: Value) -> Result<Event, ModelError> {
    said(Content::Call(Call {
        id: id.to_owned(),
        tool: tool.to_owned(),
        arguments,
    }))
}

fn reads(id: &str, note: &str) -> Result<Event, ModelError> {
    calls(id, "read", json!({ "path": note }))
}

fn text(text: &str) -> Result<Event, ModelError> {
    said(Content::Text(text.to_owned()))
}

fn finished() -> Result<Event, ModelError> {
    Ok(Event::Finished(Usage {
        input: 10,
        kept: 5,
        output: 1,
    }))
}

fn results(items: &[Item]) -> Vec<&str> {
    let results = items.iter().filter_map(|item| match item {
        Item::Result { text, .. } => Some(text.as_str()),
        _ => None,
    });
    results.collect()
}

#[test]
fn an_attached_note_can_be_read_and_the_saved_conversation_has_no_text_of_it() {
    let fixture = Fixture::new();
    let mut pip = fixture.pip();
    pip.attach(vec![path("Work/Plan.md")]).unwrap();
    let edits = json!([{ "old": "Ship the zebra.", "new": "Wait." }]);
    let suggestion = json!({ "path": "Work/Plan.md", "edits": edits });
    let script = Script::new(vec![
        vec![
            said(Content::Thought),
            reads("1", "Work/Plan.md"),
            finished(),
        ],
        vec![
            reads("2", "Work/Diary.md"),
            calls("3", "suggest", suggestion),
            finished(),
        ],
        vec![text("An animal."), finished()],
    ]);
    assert_eq!(ask(&mut pip, &script).unwrap(), Ended::Answered);
    let request = script.last();
    let Item::Person(question) = &request.items[0] else {
        panic!("{:?}", request.items);
    };
    assert!(question.ends_with("- Work/Plan.md"), "{question}");
    let seen = results(&request.items);
    assert!(seen[0].contains("Ship the zebra"), "{seen:?}");
    assert!(
        seen[1].starts_with("Error") && seen[2].starts_with("Error"),
        "{seen:?}"
    );
    assert_eq!(pip.conversation().usage().input, 30);

    let threads = Threads::new(fixture.vault.clone());
    threads.keep(pip.conversation()).unwrap();
    let folder = fixture.folder.path().join(".pitaya/agent/threads");
    let file = folder.join(format!("{}.json", pip.conversation().id()));
    let kept = fs::read_to_string(&file).unwrap();
    assert!(
        !kept.contains("zebra") && !kept.contains("sealed"),
        "{kept}"
    );
    let local = fs::read_to_string(fixture.folder.path().join(".pitaya/local.json")).unwrap();
    assert!(!local.contains("Work"), "{local}");

    let summary = threads.list().unwrap().remove(0);
    assert_eq!(summary.title, "What do we ship?");
    let saved = threads.read(summary.id).unwrap().unwrap();
    let mut again = Pip::open(fixture.vault, saved).unwrap();
    let expected = [NOT_KEPT, FAILURE_NOT_KEPT, FAILURE_NOT_KEPT];
    assert_eq!(results(again.conversation().items()), expected);
    let script = Script::new(vec![
        vec![reads("4", "Work/Plan.md"), finished()],
        vec![text("Still an animal."), finished()],
    ]);
    ask(&mut again, &script).unwrap();
    assert!(results(&script.last().items)[3].contains("zebra"));

    fs::write(folder.join("broken.json"), "{").unwrap();
    let newer = kept.replacen("\"version\": 1", "\"version\": 2", 1);
    fs::write(&file, &newer).unwrap();
    threads.keep(again.conversation()).unwrap_err();
    assert_eq!(fs::read_to_string(&file).unwrap(), newer);
    let other = Conversation::default();
    threads.keep(&other).unwrap();
    let deleted = Conversation::default();
    threads.delete(deleted.id()).unwrap();
    threads.keep(&deleted).unwrap();
    let stuck = Conversation::default();
    let place = folder.join(format!("{}.json", stuck.id()));
    fs::create_dir(&place).unwrap();
    threads.delete(stuck.id()).unwrap_err();
    fs::remove_dir(&place).unwrap();
    threads.keep(&stuck).unwrap();
    assert!(place.is_file());
    threads.delete(stuck.id()).unwrap();
    let listed: Vec<_> = threads
        .list()
        .unwrap()
        .iter()
        .map(|found| found.id)
        .collect();
    assert_eq!(listed, [other.id()]);
}

#[test]
fn what_a_person_lost_does_not_go_to_the_model_again() {
    let losses: [fn(&Fixture, &mut Pip); 3] = [
        |_, pip| pip.lent().take_back(&path("Work")),
        |fixture, _| turn_off(&fixture.vault).unwrap(),
        |fixture, _| fs::remove_file(fixture.folder.path().join("Work/Plan.md")).unwrap(),
    ];
    for lose in losses {
        let fixture = Fixture::new();
        let mut pip = fixture.pip();
        pip.lent().add(path("Work")).unwrap();
        let script = Script::new(vec![
            vec![reads("1", "Work/Plan.md"), finished()],
            vec![text("An animal."), finished()],
            vec![text("Yes."), finished()],
            vec![text("No."), finished()],
        ]);
        ask(&mut pip, &script).unwrap();
        ask(&mut pip, &script).unwrap();
        assert!(results(&script.last().items)[0].contains("zebra"));
        lose(&fixture, &mut pip);
        ask(&mut pip, &script).unwrap();
        assert_eq!(results(&script.last().items), [NOT_KEPT]);
    }
}

#[test]
fn a_call_of_an_answer_without_an_end_never_runs() {
    let fixture = Fixture::new();
    let mut pip = fixture.pip();
    pip.attach(vec![path("Work/Plan.md")]).unwrap();
    let call = reads("1", "Work/Plan.md");
    let script = Script::new(vec![vec![call, Err(ModelError::Unfinished)]]);
    let mut shown = Vec::new();
    let ended = ask_with(&mut pip, &script, &Stop::default(), |progress| {
        shown.push(progress);
    });
    assert!(matches!(
        ended,
        Err(TurnError::Model(ModelError::Unfinished))
    ));
    assert_eq!(shown, []);
    assert_eq!(pip.conversation().items().len(), 1);
}

/// A provider can refuse a thought whose past is not the one it had.
#[test]
fn what_a_model_wrote_for_itself_goes_once_its_past_changes() {
    type Change = fn(&Fixture, &mut Pip);
    let changes: [(Change, bool); 3] = [
        (|_, _| {}, true),
        (|_, pip| pip.lent().take_back(&path("Work/Diary.md")), false),
        (|fixture, _| turn_off(&fixture.vault).unwrap(), false),
    ];
    for (change, stays) in changes {
        let fixture = Fixture::new();
        let mut pip = fixture.pip();
        pip.attach(vec![path("Work/Diary.md")]).unwrap();
        let script = Script::new(vec![
            vec![said(Content::Thought), text("Yes."), finished()],
            vec![text("No."), finished()],
        ]);
        ask(&mut pip, &script).unwrap();
        change(&fixture, &mut pip);
        ask(&mut pip, &script).unwrap();
        let items = script.last().items;
        let is_original =
            |item: &Item| matches!(item, Item::Model(output) if output.original.is_some());
        assert_eq!(items.iter().any(is_original), stays, "{items:?}");
    }
}

#[test]
fn a_note_that_is_taken_back_counts_before_the_next_call() {
    let fixture = Fixture::new();
    let mut pip = fixture.pip();
    pip.attach(vec![path("Work/Plan.md")]).unwrap();
    let lent = pip.lent().clone();
    let (first, second) = (reads("1", "Work/Plan.md"), reads("2", "Work/Plan.md"));
    let script = Script::new(vec![
        vec![first, second, finished()],
        vec![text("No."), finished()],
    ]);
    ask_with(&mut pip, &script, &Stop::default(), |progress| {
        if let Progress::Called { call, worked } = progress {
            assert_eq!(worked, call == "1");
            lent.take_back(&path("Work/Plan.md"));
        }
    })
    .unwrap();
    let sent = format!("{:?}", script.last().items);
    assert!(
        !sent.contains("zebra") && !sent.contains("attached"),
        "{sent}"
    );
}

#[test]
fn after_a_stop_nothing_counts_and_no_tool_starts() {
    let fixture = Fixture::new();
    let mut pip = fixture.pip();
    let stop = Stop::default();
    let piece = Ok(Event::Text("The zoo".to_owned()));
    let script = Script::new(vec![vec![reads("0", "Work/Plan.md"), piece]]);
    let mut stopped = Instant::now();
    let ended = ask_with(&mut pip, &script, &stop, |_| {
        stop.stop();
        stopped = Instant::now();
    });
    assert_eq!(ended.unwrap(), Ended::Stopped);
    assert!(stopped.elapsed() < Duration::from_secs(1));
    let half = Item::Model(Output {
        content: Content::Text("The zoo".to_owned()),
        original: None,
    });
    assert_eq!(pip.conversation().items()[1..], [half]);

    let stop = Stop::default();
    let (first, second) = (reads("1", "Work/Plan.md"), reads("2", "Work/Plan.md"));
    let script = Script::new(vec![vec![first, second, finished()]]);
    let ended = ask_with(&mut pip, &script, &stop, |progress| {
        if let Progress::Called { call, .. } = progress {
            assert_eq!(call, "1");
            stop.stop();
        }
    });
    assert_eq!(ended.unwrap(), Ended::Stopped);
    let results = results(pip.conversation().items());
    assert_eq!(results.len(), 2, "each call has an answer");
    assert_eq!(results[1], "This did not run.");
}

#[test]
fn an_error_that_passes_is_tried_again_and_another_one_ends_the_turn() {
    let fixture = Fixture::new();
    turn_off(&fixture.vault).unwrap();
    let mut pip = fixture.pip();
    let piece = || Ok(Event::Text("The".to_owned()));
    let script = Script::new(vec![
        vec![piece(), Err(ModelError::Busy("Script"))],
        vec![text("The zebra."), finished()],
        vec![piece(), Err(ModelError::LimitReached("Script"))],
    ]);
    let mut shown = Vec::new();
    ask_with(&mut pip, &script, &Stop::default(), |progress| {
        shown.push(progress);
    })
    .unwrap();
    assert_eq!(shown, [Progress::Text("The".to_owned()), Progress::Again]);
    assert_eq!(pip.conversation().items().len(), 2);
    assert!(script.last().tools.is_empty(), "Pip has no access");

    let error = ask(&mut pip, &script).unwrap_err();
    let is_limit = matches!(error, TurnError::Model(ModelError::LimitReached(_)));
    assert!(is_limit, "{error}");
    assert_eq!(pip.conversation().items().len(), 4);
}

#[test]
fn pip_asks_the_person_before_it_works_for_too_long() {
    let fixture = Fixture::new();
    let mut pip = fixture.pip();
    let mut answers: Vec<Said> = (0..24)
        .map(|call| vec![reads(&call.to_string(), "Work/Plan.md"), finished()])
        .collect();
    answers.push(vec![text("Done."), finished()]);
    let script = Script::new(answers);
    assert_eq!(ask(&mut pip, &script).unwrap(), Ended::Paused);
    let ended = pip.go_on(&choice(&script), &Stop::default(), |_| {});
    assert_eq!(ended.unwrap(), Ended::Answered);
    let questions = pip.conversation().items().iter();
    assert_eq!(
        questions
            .filter(|item| matches!(item, Item::Person(_)))
            .count(),
        1
    );
}

fn asks_for(id: &str, folder: &str) -> Said {
    let folder = json!({ "folder": folder });
    vec![calls(id, "ask_for_folder", folder), finished()]
}

#[test]
fn a_folder_opens_only_when_the_person_gives_it_and_only_there() {
    let fixture = Fixture::new();
    let mut pip = fixture.pip();
    let script = Script::new(vec![
        asks_for("1", "work"),
        vec![
            calls("2", "recall", json!({ "query": "zebra" })),
            reads("3", "Work/Diary.md"),
            finished(),
        ],
        asks_for("4", "Work"),
        vec![text("Zebras."), finished()],
        asks_for("5", "Private"),
        vec![text("I cannot see that."), finished()],
        asks_for("6", "Private"),
        vec![text("Fine."), finished()],
    ]);
    assert_eq!(ask(&mut pip, &script).unwrap(), Ended::Asks);
    assert_eq!(pip.asks_for(), Some("work"));
    let go_on = |pip: &mut Pip| pip.go_on(&choice(&script), &Stop::default(), |_| {});
    pip.answer_request(Some(path("Work"))).unwrap();
    assert_eq!(pip.asks_for(), None);
    assert_eq!(go_on(&mut pip).unwrap(), Ended::Answered);
    let request = script.last();
    let seen = results(&request.items);
    assert!(seen[1].contains("Ship the zebra"), "{seen:?}");
    assert!(seen[2].contains("A secret"), "{seen:?}");
    assert!(seen[3].contains("`Work`"), "an open folder needs no answer");

    assert_eq!(ask(&mut pip, &script).unwrap(), Ended::Asks);
    pip.answer_request(None).unwrap();
    assert_eq!(go_on(&mut pip).unwrap(), Ended::Answered);
    let request = script.last();
    assert!(results(&request.items)[4].contains("did not give you a folder"));

    assert_eq!(ask(&mut pip, &script).unwrap(), Ended::Asks);
    assert_eq!(ask(&mut pip, &script).unwrap(), Ended::Answered);
    let request = script.last();
    assert_eq!(results(&request.items)[5], "This did not run.");

    let reopened = Pip::open(fixture.vault, pip.conversation().clone()).unwrap();
    assert_eq!(reopened.lent().places(), []);
}

#[test]
fn a_lent_note_that_moves_stays_lent_and_its_old_name_does_not() {
    let fixture = Fixture::new();
    let mut pip = fixture.pip();
    pip.attach(vec![path("Work/Plan.md")]).unwrap();
    fixture
        .vault
        .rename(&path("Work/Plan.md"), &path("Work/New.md"))
        .unwrap();
    pip.lent()
        .follow(&path("Work/Plan.md"), path("Work/New.md"));
    fs::write(fixture.folder.path().join("Work/Plan.md"), "Another.").unwrap();
    let script = Script::new(vec![
        vec![
            reads("1", "Work/Plan.md"),
            reads("2", "Work/New.md"),
            finished(),
        ],
        vec![text("An animal."), finished()],
    ]);
    ask(&mut pip, &script).unwrap();
    let request = script.last();
    let seen = results(&request.items);
    assert!(seen[0].starts_with("Error"), "{seen:?}");
    assert!(seen[1].contains("Ship the zebra"), "{seen:?}");
    assert_eq!(pip.conversation().attached()[0].note, path("Work/New.md"));
}
