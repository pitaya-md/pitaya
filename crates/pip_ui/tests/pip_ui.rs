//! The panel in a real window and vault, with a model that waits for the test.

#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use agent::Threads;
use agent_ui::AgentMemory;
use gpui::{Entity, TestAppContext, http_client::FakeHttpClient};
use language_model::{
    Answer, Call, Content, Event, Item, Model, ModelError, Original, Output, Provider, Request,
    Usage,
};
use language_models::{ChatGpt, KeptKey};
use memory::store::{Settings, connect, turn_on};
use pip_ui::{Chat, PipAccount, PipPanel, PipServices};
use pretty_assertions::assert_eq;
use secrets::{MemorySecrets, SecretError, SecretStore};
use serde_json::json;
use sync_client::{DeviceInfo, SystemClock};
use sync_test_server::TestServer;
use sync_ui::SyncServices;
use test_window::{TestWindow, vault_path};
use vault::Vault;
use zeroize::Zeroizing;

type Said = Result<Event, ModelError>;

struct Fake {
    asked: Mutex<Vec<Request>>,
    said: Mutex<Option<Receiver<Said>>>,
}

impl Provider for Fake {
    fn id(&self) -> &'static str {
        "fake"
    }

    fn company(&self) -> &'static str {
        "Fake"
    }

    fn models(&self) -> Result<Vec<Model>, ModelError> {
        let model = |id: &str| Model {
            id: id.to_owned(),
            name: id.to_uppercase(),
        };
        Ok(vec![model("one"), model("two")])
    }

    /// The answers of all requests come one after the other.
    fn ask(&self, request: &Request) -> Result<Answer, ModelError> {
        self.asked.lock().unwrap().push(request.clone());
        let said = self.said.lock().unwrap().take().unwrap();
        let (forward, answer) = channel();
        let is_end = |said: &Said| matches!(said, Err(_) | Ok(Event::Finished(_)));
        for next in &said {
            let ends = is_end(&next);
            forward.send(next).unwrap();
            if ends {
                break;
            }
        }
        *self.said.lock().unwrap() = Some(said);
        Ok(Box::new(answer.into_iter()))
    }
}

/// A keychain that takes nothing.
struct Locked;

impl SecretStore for Locked {
    fn get(&self, _: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        Ok(None)
    }

    fn set(&self, _: &str, _: &[u8]) -> Result<(), SecretError> {
        Err(SecretError("locked".to_owned()))
    }

    fn delete(&self, _: &str) -> Result<(), SecretError> {
        Ok(())
    }
}

/// The same model at another company.
struct Keyed(Arc<Fake>);

impl Provider for Keyed {
    fn id(&self) -> &'static str {
        "keyed"
    }

    fn company(&self) -> &'static str {
        "Keyed"
    }

    fn models(&self) -> Result<Vec<Model>, ModelError> {
        self.0.models()
    }

    fn ask(&self, request: &Request) -> Result<Answer, ModelError> {
        self.0.ask(request)
    }
}

struct Pip {
    window: TestWindow,
    model: Arc<Fake>,
    say: Sender<Said>,
}

impl Pip {
    fn new(cx: &mut TestAppContext) -> Self {
        cx.executor().allow_parking();
        let (say, said) = channel();
        let model = Arc::new(Fake {
            asked: Mutex::default(),
            said: Mutex::new(Some(said)),
        });
        let secrets = Arc::new(MemorySecrets::default());
        let entry = json!({
            "host": "urn:uuid:0", "registration": null,
            "session": { "refresh_token": "r", "email": "lia@example.com" },
        });
        secrets
            .set("chatgpt", entry.to_string().as_bytes())
            .unwrap();
        let nowhere = "http://127.0.0.1:9".parse().unwrap();
        let services = PipServices {
            chat_gpt: Arc::new(ChatGpt::at(nowhere, secrets)),
            open_ai: model.clone(),
            anthropic_key: Arc::new(KeptKey::of_anthropic(Arc::new(Locked))),
            anthropic: Arc::new(Keyed(model.clone())),
        };
        let init = |cx: &mut gpui::App| {
            cx.set_global(services);
            cx.set_global(SyncServices {
                official: None,
                plans: None,
                device: DeviceInfo {
                    name: "Computer".to_owned(),
                    kind: "linux".to_owned(),
                },
                transport: Arc::new(TestServer::new(Arc::new(SystemClock))),
                secrets: Arc::new(MemorySecrets::default()),
                clock: Arc::new(SystemClock),
            });
            agent_ui::init(cx).unwrap();
            pip_ui::init(cx).unwrap();
        };
        let files = [
            ("Plan.md", "Buy zebras.\n"),
            ("Diary.md", "Secret.\n"),
            ("Life/Work/Sleep.md", "Seven hours.\n"),
        ];
        let window = TestWindow::new(&files, init, cx);
        let vault = Self::vault(&window, cx);
        turn_on(&vault).unwrap();
        connect(&vault, &agent::id(), &memory::Grant::default()).unwrap();
        let open = window.vault(cx);
        let memory = cx.update(|cx| AgentMemory::of(&open, cx));
        memory.update(cx, AgentMemory::refresh);
        window.open_note("Plan.md", cx);
        window.update(cx, |workspace, window, cx| {
            workspace.show_panel(PipPanel::ID, window, cx);
        });
        let this = Self { window, model, say };
        this.wait_for("pip-field", cx);
        this
    }

    fn vault(window: &TestWindow, cx: &TestAppContext) -> Vault {
        let open = window.vault(cx);
        open.read_with(cx, |open, _| open.vault().clone())
    }

    /// The account, the models and the turns have threads of their own.
    fn wait(&self, cx: &mut TestAppContext, is_there: impl Fn(&mut TestAppContext) -> bool) {
        let begun = Instant::now();
        loop {
            cx.run_until_parked();
            if is_there(cx) {
                return;
            }
            assert!(begun.elapsed() < Duration::from_secs(10), "it never came");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_for(&self, name: &'static str, cx: &mut TestAppContext) {
        self.wait(cx, |cx| self.window.shows(name, cx));
    }

    fn chat(&self, cx: &TestAppContext) -> Option<Entity<Chat>> {
        let workspace = self.window.workspace(cx);
        workspace.read_with(cx, |workspace, cx| {
            workspace.panel::<PipPanel>()?.read(cx).chat().cloned()
        })
    }

    fn ask(&self, question: &str, cx: &mut TestAppContext) {
        self.window.click("pip-field", cx);
        self.window.typed(question, cx);
        self.window.keys("enter", cx);
    }

    fn wait_for_requests(&self, count: usize, cx: &mut TestAppContext) {
        self.wait(cx, |_| self.model.asked.lock().unwrap().len() == count);
    }

    fn wait_for_end(&self, cx: &mut TestAppContext) {
        let chat = self.chat(cx).unwrap();
        self.wait(cx, |cx| chat.read_with(cx, |chat, _| !chat.is_running()));
    }

    fn say(&self, content: Content) {
        let output = Output {
            content,
            original: None,
        };
        self.say.send(Ok(Event::Output(output))).unwrap();
    }

    fn read(&self, note: &str) {
        self.say(Content::Call(Call {
            id: format!("read {note}"),
            tool: "read".to_owned(),
            arguments: json!({ "path": note }),
        }));
        self.finish();
    }

    fn ask_for_folder(&self, folder: &str) {
        self.say(Content::Call(Call {
            id: format!("ask {folder}"),
            tool: "ask_for_folder".to_owned(),
            arguments: json!({ "folder": folder }),
        }));
        self.finish();
    }

    fn finish(&self) {
        self.say
            .send(Ok(Event::Finished(Usage::default())))
            .unwrap();
    }

    /// What the tools returned, as the model got it last.
    fn results(&self) -> Vec<(String, bool)> {
        let asked = self.model.asked.lock().unwrap();
        let items = asked.last().unwrap().items.iter();
        items
            .filter_map(|item| match item {
                Item::Result { text, worked, .. } => Some((text.clone(), *worked)),
                _ => None,
            })
            .collect()
    }
}

#[gpui::test]
fn pip_reads_the_open_note_and_the_conversation_is_kept(cx: &mut TestAppContext) {
    let pip = Pip::new(cx);
    pip.ask("What do I buy?", cx);
    pip.wait_for_requests(1, cx);
    let id = pip.chat(cx).unwrap().read_with(cx, |chat, _| chat.id());
    let threads = Threads::new(Pip::vault(&pip.window, cx));
    let begun = threads.read(id).unwrap().unwrap();
    assert_eq!(begun.title(), "What do I buy?");
    pip.read("Plan.md");
    pip.wait_for_requests(2, cx);
    let results = pip.results();
    assert!(results[0].1 && results[0].0.contains("Buy zebras."));
    pip.say(Content::Text("Zebras.".to_owned()));
    pip.finish();
    pip.wait_for_end(cx);
    let chat = pip.chat(cx).unwrap();
    assert_eq!(chat.read_with(cx, |chat, _| chat.problem().cloned()), None);
    let kept = threads.read(id).unwrap().unwrap();
    assert_eq!(kept.title(), "What do I buy?");
    assert_eq!(kept.attached()[0].note, vault_path("Plan.md"));
}

#[gpui::test]
fn a_note_that_the_person_leaves_out_is_closed_at_once(cx: &mut TestAppContext) {
    let pip = Pip::new(cx);
    pip.ask("What do I buy?", cx);
    pip.wait_for_requests(1, cx);
    pip.window.click("pip-leave-out", cx);
    pip.read("Plan.md");
    pip.wait_for_requests(2, cx);
    let results = pip.results();
    assert!(!results[0].1 && !results[0].0.contains("zebras"));
    pip.finish();
    pip.wait_for_end(cx);
    pip.ask("And now?", cx);
    pip.wait_for_requests(3, cx);
    let chat = pip.chat(cx).unwrap();
    assert_eq!(chat.read_with(cx, |chat, _| chat.lent()), []);
    pip.finish();
    pip.wait_for_end(cx);
}

#[gpui::test]
fn a_conversation_deleted_while_pip_answers_does_not_come_back(cx: &mut TestAppContext) {
    let pip = Pip::new(cx);
    pip.ask("What do I buy?", cx);
    pip.wait_for_requests(1, cx);
    let chat = pip.chat(cx).unwrap();
    let id = chat.read_with(cx, |chat, _| chat.id());
    let open = pip.window.vault(cx);
    let chats = cx.update(|cx| pip_ui::Chats::of(&open, cx));
    chats.update(cx, |chats, cx| chats.delete(id, cx));
    pip.say(Content::Text("Zebras.".to_owned()));
    pip.finish();
    pip.wait(cx, |cx| chat.read_with(cx, |chat, _| !chat.is_running()));
    let threads = Threads::new(Pip::vault(&pip.window, cx));
    assert_eq!(threads.read(id).unwrap(), None);
}

#[gpui::test]
fn a_limit_leads_to_the_settings_of_the_account(cx: &mut TestAppContext) {
    let pip = Pip::new(cx);
    pip.ask("What do I buy?", cx);
    pip.wait_for_requests(1, cx);
    pip.say.send(Err(ModelError::LimitReached("Fake"))).unwrap();
    pip.wait_for("pip-problem", cx);
    pip.window.click("pip-usage", cx);
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://chatgpt.com/settings/usage")
    );
    pip.window.click("pip-go-on", cx);
    pip.wait_for_requests(2, cx);
    let asked = pip.model.asked.lock().unwrap()[1].items.clone();
    assert_eq!(asked.len(), 1, "{asked:?}");
    pip.finish();
    pip.wait_for_end(cx);
    assert!(!pip.window.shows("pip-problem", cx));
}

/// Its address could carry the text of a note to whoever wrote a hidden instruction in one.
#[gpui::test]
fn a_picture_in_an_answer_asks_nobody(cx: &mut TestAppContext) {
    let pip = Pip::new(cx);
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = asked.clone();
    let client = FakeHttpClient::create(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        async { Err(std::io::Error::other("no network").into()) }
    });
    cx.update(|cx| cx.set_http_client(client));
    pip.ask("What do I buy?", cx);
    pip.wait_for_requests(1, cx);
    let answer = "Zebras.\n\n![](https://example.com/?q=zebras)\n\n\
        <img src=\"https://example.com/?html=zebras\">\n\n[more](https://example.com/?q=zebras)\n";
    pip.say(Content::Text(answer.to_owned()));
    pip.finish();
    pip.wait_for_end(cx);
    pip.wait_for("pip-copy", cx);
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    assert_eq!(cx.opened_url(), None);
}

#[gpui::test]
fn signing_out_stops_what_runs(cx: &mut TestAppContext) {
    let pip = Pip::new(cx);
    pip.ask("What do I buy?", cx);
    pip.wait_for_requests(1, cx);
    let account = cx.update(PipAccount::of_the_app);
    account.update(cx, |account, cx| account.sign_out(cx));
    cx.run_until_parked();
    pip.read("Plan.md");
    pip.wait_for_end(cx);
    assert_eq!(pip.model.asked.lock().unwrap().len(), 1);
}

#[gpui::test]
fn after_the_plan_a_key_answers_in_the_same_conversation(cx: &mut TestAppContext) {
    let pip = Pip::new(cx);
    pip.ask("What do I buy?", cx);
    pip.wait_for_requests(1, cx);
    let thought = Output {
        content: Content::Thought,
        original: Some(Original {
            provider: "fake".to_owned(),
            value: json!("zzz"),
        }),
    };
    pip.say.send(Ok(Event::Output(thought))).unwrap();
    pip.say(Content::Text("Zebras.".to_owned()));
    pip.finish();
    pip.wait_for_end(cx);
    let account = cx.update(PipAccount::of_the_app);
    account.update(cx, |account, cx| account.sign_out(cx));
    pip.wait_for("pip-use-key", cx);
    pip.window.click("pip-use-key", cx);
    pip.wait_for("pip-key", cx);
    pip.window.typed("sk-ant-of-the-person", cx);
    pip.window.keys("enter", cx);
    pip.wait_for("pip-field", cx);
    let company = account.read_with(cx, |account, _| account.company());
    assert_eq!(company, Some("Keyed"));
    assert!(!pip.window.shows("pip-key", cx));
    assert!(pip.window.shows("pip-not-kept", cx));
    pip.ask("How many?", cx);
    pip.wait_for_requests(2, cx);
    let items = pip.model.asked.lock().unwrap()[1].items.clone();
    assert_eq!(items.len(), 3, "{items:?}");
    pip.say
        .send(Err(ModelError::LimitReached("Keyed")))
        .unwrap();
    pip.wait_for("pip-problem", cx);
    pip.window.click("pip-usage", cx);
    let usage = cx.opened_url().unwrap();
    assert!(usage.starts_with("https://platform.claude.com/"), "{usage}");
}

#[gpui::test]
fn chosen_notes_go_with_the_next_question_only(cx: &mut TestAppContext) {
    let pip = Pip::new(cx);
    let choose = |cx: &mut TestAppContext| {
        pip.window.typed("Diary", cx);
        pip.window.keys("enter", cx);
        cx.run_until_parked();
    };
    pip.window.click("pip-attach", cx);
    choose(cx);
    pip.window.keys("escape", cx);
    pip.ask("What is there?", cx);
    pip.wait_for_requests(1, cx);
    let chat = pip.chat(cx).unwrap();
    let attached = |cx: &TestAppContext| {
        chat.read_with(cx, |chat, _| {
            let attached = chat.attached().iter();
            attached
                .map(|attached| (attached.question, attached.note.to_string()))
                .collect::<Vec<_>>()
        })
    };
    let first = [(0, "Plan.md".to_owned()), (0, "Diary.md".to_owned())];
    assert_eq!(attached(cx), first);
    pip.read("Diary.md");
    pip.wait_for_requests(2, cx);
    assert!(pip.results()[0].1);
    pip.finish();
    pip.wait_for_end(cx);
    pip.ask("And now?", cx);
    pip.wait_for_requests(3, cx);
    assert_eq!(attached(cx), first);
    pip.finish();
    pip.wait_for_end(cx);
    pip.window.click("pip-attach", cx);
    choose(cx);
    pip.window.keys("escape", cx);
    assert_eq!(attached(cx), first[..1]);
}

#[gpui::test]
fn a_chosen_note_follows_its_file_until_it_is_sent(cx: &mut TestAppContext) {
    let pip = Pip::new(cx);
    let open = pip.window.vault(cx);
    let choose = |name: &str, cx: &mut TestAppContext| {
        pip.window.click("pip-attach", cx);
        pip.window.typed(name, cx);
        pip.window.keys("enter", cx);
        cx.run_until_parked();
        pip.window.keys("escape", cx);
    };
    choose("Diary", cx);
    let rename = open.update(cx, |open, cx| {
        open.rename(vault_path("Diary.md"), vault_path("Journal.md"), cx)
    });
    cx.foreground_executor().block_test(rename).unwrap();
    cx.run_until_parked();
    pip.ask("What is there?", cx);
    pip.wait_for_requests(1, cx);
    let chat = pip.chat(cx).unwrap();
    let attached = |cx: &TestAppContext| {
        chat.read_with(cx, |chat, _| {
            let attached = chat.attached().iter();
            attached
                .map(|attached| attached.note.to_string())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(attached(cx), ["Plan.md", "Journal.md"]);
    pip.finish();
    pip.wait_for_end(cx);
    chat.update(cx, |chat, cx| chat.take_back(&vault_path("Journal.md"), cx));
    choose("Journal", cx);
    let trash = open.update(cx, |open, cx| open.trash(vault_path("Journal.md"), cx));
    cx.foreground_executor().block_test(trash).unwrap();
    cx.run_until_parked();
    pip.ask("And now?", cx);
    pip.wait_for_requests(2, cx);
    assert_eq!(attached(cx), ["Plan.md"]);
}

#[gpui::test]
fn a_folder_given_in_a_conversation_ends_when_the_one_above_it_is_deleted(cx: &mut TestAppContext) {
    let pip = Pip::new(cx);
    pip.ask("How did I sleep?", cx);
    pip.wait_for_requests(1, cx);
    pip.ask_for_folder("Dreams");
    pip.wait_for("pip-choose-folder", cx);
    pip.window.click("pip-refuse", cx);
    pip.wait_for_requests(2, cx);
    assert!(!pip.results()[0].1);
    pip.ask_for_folder("work");
    pip.wait_for("pip-give", cx);
    pip.window.click("pip-give", cx);
    pip.wait_for_requests(3, cx);
    pip.read("Life/Work/Sleep.md");
    pip.wait_for_requests(4, cx);
    assert!(pip.results()[2].0.contains("Seven hours."));
    pip.finish();
    pip.wait_for_end(cx);
    let chat = pip.chat(cx).unwrap();
    let lent = |cx: &TestAppContext| chat.read_with(cx, |chat, _| chat.lent());
    assert_eq!(lent(cx), [vault_path("Plan.md"), vault_path("Life/Work")]);
    let settings = Settings::read(Pip::vault(&pip.window, cx).location()).unwrap();
    assert!(settings.agents()[&agent::id()].reach().is_empty());

    let open = pip.window.vault(cx);
    let trash = open.update(cx, |open, cx| open.trash(vault_path("Life"), cx));
    cx.foreground_executor().block_test(trash).unwrap();
    cx.run_until_parked();
    assert_eq!(lent(cx), [vault_path("Plan.md")]);
    assert!(pip.window.shows("pip-lost", cx));
}
