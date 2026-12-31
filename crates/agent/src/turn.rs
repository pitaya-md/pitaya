use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use agent_tools::{INSTRUCTIONS as TOOL_INSTRUCTIONS, ToolError, Toolbox};
use jiff::Timestamp;
use language_model::{
    Call, Content, Event, Item, ModelError, Output, Provider, Request, Tool, Usage,
};
use memory::store::StoreError;

use crate::{
    INSTRUCTIONS, ModelChoice, Pip,
    folder_request::{self, ASK_FOR_FOLDER},
};

/// How often Pip may ask the model before it asks the person.
const MOST_REQUESTS: usize = 24;
const RETRY_AFTER: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(5)];
/// An error that took longer than this is not worth another wait of the person.
const LONGEST_RETRIED: Duration = Duration::from_secs(30);
/// Models can think for minutes. The connection has a limit of its own, and this one holds when it
/// does not.
const LONGEST_SILENCE: Duration = Duration::from_secs(330);
const LOOK_AGAIN: Duration = Duration::from_millis(30);
const WAITING_EVENTS: usize = 64;

/// Ends a turn from another thread.
#[derive(Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

/// For the panel, while a turn runs.
#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    /// The next piece of the answer.
    Text(String),
    /// The model begins again, so the text since the last step does not count.
    Again,
    Calls(Call),
    /// The tool of this call is done.
    Called {
        call: String,
        worked: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Answered,
    /// By the person.
    Stopped,
    /// Pip worked for long without an answer. The person decides if it goes on.
    Paused,
    /// Pip wants to read a folder. [`Pip::asks_for`] says which.
    Asks,
}

impl Ended {
    /// For the person, when the turn has no answer.
    pub fn notice(self) -> Option<&'static str> {
        match self {
            Self::Answered | Self::Asks => None,
            Self::Stopped => Some("You stopped Pip."),
            Self::Paused => {
                Some("Pip used many steps and has no answer yet. Do you want it to go on?")
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TurnError {
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error("the model says nothing")]
    Silent,
    #[error("Pip cannot use the notes: {0}")]
    Tools(#[from] ToolError),
    #[error("the model could not be asked: {0}")]
    Io(#[from] std::io::Error),
}

/// Why one request ended without an answer.
enum Failure {
    Stopped,
    Paused,
    Asks,
    Error(TurnError),
}

/// What came of one request. `text` is a text that did not end.
#[derive(Default)]
struct Received {
    outputs: Vec<Output>,
    text: String,
}

impl Stop {
    pub fn stop(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_stopped(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// Whether the time passed without a stop.
    fn wait(&self, time: Duration) -> bool {
        let end = Instant::now() + time;
        while Instant::now() < end && !self.is_stopped() {
            thread::sleep(LOOK_AGAIN);
        }
        !self.is_stopped()
    }
}

impl Pip {
    /// Asks until the model has an answer. Blocks. Whatever happens, the conversation keeps what the
    /// person saw and can go on from there.
    ///
    /// After a stop nothing that still arrives counts, and no tool starts.
    pub fn ask(
        &mut self,
        question: String,
        choice: &ModelChoice,
        stop: &Stop,
        show: impl FnMut(Progress),
    ) -> Result<Ended, TurnError> {
        self.begin(question);
        self.go_on(choice, stop, show)
    }

    /// Adds a question for [`Pip::go_on`] to ask, so that it can be kept before the answer comes.
    pub fn begin(&mut self, question: String) {
        self.toolbox.begin_run();
        self.drop_requests();
        self.conversation.items.push(Item::Person(question));
        self.conversation.limit_results();
        self.conversation.changed = Timestamp::now();
    }

    /// The person went on without an answer to them.
    fn drop_requests(&mut self) {
        self.requests.clear();
        self.conversation.answer_open_calls();
    }

    /// Continues with the last question, after [`Pip::begin`], [`Ended::Paused`], an answer to
    /// [`Ended::Asks`] or an error.
    pub fn go_on(
        &mut self,
        choice: &ModelChoice,
        stop: &Stop,
        mut show: impl FnMut(Progress),
    ) -> Result<Ended, TurnError> {
        self.drop_requests();
        let ended = self.turn(choice, stop, &mut show);
        if !matches!(ended, Err(Failure::Asks)) {
            self.drop_requests();
        }
        self.forget_what_was_lost();
        self.conversation.changed = Timestamp::now();
        match ended {
            Ok(()) => Ok(Ended::Answered),
            Err(Failure::Stopped) => Ok(Ended::Stopped),
            Err(Failure::Paused) => Ok(Ended::Paused),
            Err(Failure::Asks) => Ok(Ended::Asks),
            Err(Failure::Error(error)) => Err(error),
        }
    }

    fn turn(
        &mut self,
        choice: &ModelChoice,
        stop: &Stop,
        show: &mut dyn FnMut(Progress),
    ) -> Result<(), Failure> {
        let tools = tools(&self.toolbox).map_err(|error| Failure::Error(error.into()))?;
        self.offer(&tools);
        for _ in 0..MOST_REQUESTS {
            let calls = self.answer(choice, &tools, stop, show)?;
            if calls.is_empty() {
                return Ok(());
            }
            for call in calls {
                if stop.is_stopped() {
                    return Err(Failure::Stopped);
                }
                if call.tool == ASK_FOR_FOLDER {
                    self.request_folder(call);
                    continue;
                }
                show(Progress::Calls(call.clone()));
                let result = self.toolbox.call(&call.tool, call.arguments);
                let worked = result.is_ok();
                show(Progress::Called {
                    call: call.id.clone(),
                    worked,
                });
                self.conversation.items.push(Item::Result {
                    call: call.id,
                    text: result.unwrap_or_else(|error| format!("Error: {error}")),
                    worked,
                });
            }
            if !self.requests.is_empty() {
                return Err(Failure::Asks);
            }
        }
        Err(Failure::Paused)
    }

    /// The next answer of the model, asked for again where that can help.
    fn answer(
        &mut self,
        choice: &ModelChoice,
        tools: &[Tool],
        stop: &Stop,
        show: &mut dyn FnMut(Progress),
    ) -> Result<Vec<Call>, Failure> {
        let mut waits = RETRY_AFTER.into_iter();
        let mut was_shortened = false;
        loop {
            self.forget_what_was_lost();
            let request = Request {
                model: choice.model.clone(),
                instructions: instructions(tools),
                items: self.conversation.for_the_model(),
                tools: tools.to_vec(),
                conversation: self.conversation.id.to_string(),
            };
            let begun = Instant::now();
            let mut received = Received::default();
            let ended = receive(&choice.provider, request, stop, &mut received, show);
            let error = match ended {
                Ok(usage) => {
                    self.add(usage);
                    let calls = received.outputs.iter().filter_map(called).collect();
                    self.conversation
                        .items
                        .extend(received.outputs.into_iter().map(Item::Model));
                    return Ok(calls);
                }
                Err(Failure::Error(TurnError::Model(ModelError::TooLong))) if !was_shortened => {
                    was_shortened = true;
                    self.conversation.forget_old_results();
                    continue;
                }
                Err(error) => error,
            };
            let is_worth_it = matches!(
                &error,
                Failure::Error(TurnError::Model(error)) if error.is_temporary()
            ) && begun.elapsed() < LONGEST_RETRIED;
            if is_worth_it && let Some(wait) = waits.next() {
                if !received.is_empty() {
                    show(Progress::Again);
                }
                if stop.wait(wait) {
                    continue;
                }
                return Err(Failure::Stopped);
            }
            let is_declined = matches!(
                &error,
                Failure::Error(TurnError::Model(ModelError::Declined(_)))
            );
            if !is_declined {
                let seen = received.seen().map(Item::Model);
                self.conversation.items.extend(seen);
            }
            return Err(error);
        }
    }

    fn add(&mut self, usage: Usage) {
        let total = &mut self.conversation.usage;
        total.input += usage.input;
        total.kept += usage.kept;
        total.output += usage.output;
    }
}

impl Received {
    fn is_empty(&self) -> bool {
        self.outputs.is_empty() && self.text.is_empty()
    }

    /// The text that the person saw. A provider does not take the rest of half an answer back.
    fn seen(self) -> impl Iterator<Item = Output> {
        let rest =
            Some(Content::Text(self.text)).filter(|text| *text != Content::Text(String::new()));
        let whole = self.outputs.into_iter().map(|output| output.content);
        whole
            .filter(|content| matches!(content, Content::Text(_)))
            .chain(rest)
            .map(|content| Output {
                content,
                original: None,
            })
    }
}

fn called(output: &Output) -> Option<Call> {
    match &output.content {
        Content::Call(call) => Some(call.clone()),
        _ => None,
    }
}

fn instructions(tools: &[Tool]) -> String {
    match tools {
        [] => format!(
            "{INSTRUCTIONS}\n\nYou have no access to the notes now. The user can give it to Pip in \
             Settings, AI."
        ),
        _ => format!("{INSTRUCTIONS}\n\n{TOOL_INSTRUCTIONS}"),
    }
}

/// None while the person gives Pip nothing. It can still talk.
fn tools(toolbox: &Toolbox) -> Result<Vec<Tool>, ToolError> {
    let definitions = match toolbox.definitions() {
        Err(ToolError::Store(StoreError::Off | StoreError::NotConnected(_))) => {
            return Ok(Vec::new());
        }
        definitions => definitions?,
    };
    let definitions = definitions.map(|tool| Tool {
        name: tool.name.to_owned(),
        description: tool.description.to_owned(),
        schema: tool.schema(),
    });
    Ok(definitions.chain([folder_request::tool()]).collect())
}

/// Asks on a thread of its own, because nothing can interrupt a read from the network. After a stop
/// that thread ends with the next thing it hears, and closes the request.
fn receive(
    provider: &Arc<dyn Provider>,
    request: Request,
    stop: &Stop,
    received: &mut Received,
    show: &mut dyn FnMut(Progress),
) -> Result<Usage, Failure> {
    let (sender, events) = sync_channel(WAITING_EVENTS);
    let provider = provider.clone();
    thread::Builder::new()
        .name("model answer".to_owned())
        .spawn(move || {
            let answer = match provider.ask(&request) {
                Ok(answer) => answer,
                Err(error) => {
                    sender.send(Err(error)).ok();
                    return;
                }
            };
            for event in answer {
                if sender.send(event).is_err() {
                    return;
                }
            }
        })
        .map_err(|error| Failure::Error(error.into()))?;
    loop {
        match next(&events, stop)? {
            Event::Text(text) => {
                received.text.push_str(&text);
                show(Progress::Text(text));
            }
            Event::Output(output) => {
                if matches!(output.content, Content::Text(_)) {
                    received.text.clear();
                }
                received.outputs.push(output);
            }
            Event::Finished(usage) => return Ok(usage),
        }
    }
}

fn next(events: &Receiver<Result<Event, ModelError>>, stop: &Stop) -> Result<Event, Failure> {
    let begun = Instant::now();
    loop {
        if stop.is_stopped() {
            return Err(Failure::Stopped);
        }
        match events.recv_timeout(LOOK_AGAIN) {
            Ok(event) => return event.map_err(|error| Failure::Error(error.into())),
            Err(RecvTimeoutError::Timeout) if begun.elapsed() < LONGEST_SILENCE => {}
            Err(RecvTimeoutError::Timeout) => return Err(Failure::Error(TurnError::Silent)),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Failure::Error(ModelError::Unfinished.into()));
            }
        }
    }
}
