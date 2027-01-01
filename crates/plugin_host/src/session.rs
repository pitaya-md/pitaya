//! The event loop of one plugin's thread.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

use plugin_manifest::{Manifest, Permission};
use rusty_hermes::{ArrayBuffer, Error, Function, JsString, Object, Runtime, Value as JsValue};
use serde_json::json;

use crate::{
    bridge::{Bridge, Context},
    crypto,
    engine::{Engine, Interrupt, Interruption, engine_failure},
    host::{HostEvent, VaultChange},
    intl,
    plugin::{Input, StopReason},
    protocol::{HostMessage, Method, Topic},
    vault_path::VaultPath,
    worker::WorkerSignal,
};

/// The code that a runtime is for.
pub(crate) enum Program {
    Plugin {
        manifest: Box<Manifest>,
        source: String,
        styles: Option<String>,
    },
    Worker {
        url: String,
        name: String,
        source: String,
    },
}

/// Runs a plugin or a worker until something stops it.
pub(crate) fn run(
    program: Program,
    bridge: &Rc<Bridge>,
    inbox: &Receiver<Input>,
    interrupt: &Interrupt,
) -> StopReason {
    let result = Engine::new(bridge.context.limits, interrupt.clone()).and_then(|engine| {
        let (session, script) = Session::start(&engine, program, bridge)?;
        if let Some(Script { source, url }) = script {
            let (source, url) = (&source, &url);
            session.post(
                session.startup,
                &HostMessage::RunScript { source, url },
                None,
            )?;
        }
        session.serve(inbox)
    });
    result.err().unwrap_or(StopReason::Dropped)
}

struct Script {
    source: String,
    url: String,
}

struct Session<'engine> {
    engine: &'engine Engine,
    bridge: Rc<Bridge>,
    turn: Duration,
    startup: Duration,
    dispatch: Function<'engine>,
    fire_timer: Function<'engine>,
    flush: Function<'engine>,
    report_error: Function<'engine>,
}

impl<'engine> Session<'engine> {
    fn start(
        engine: &'engine Engine,
        program: Program,
        bridge: &Rc<Bridge>,
    ) -> Result<(Self, Option<Script>), StopReason> {
        let runtime = engine.runtime();
        let Context {
            kind,
            limits,
            platform,
            ..
        } = &*bridge.context;
        let language = &platform.language;
        let device = platform.form_factor;
        let mut platform = json!(platform);
        platform["architecture"] = json!(std::env::consts::ARCH);
        if !bridge.has(Permission::VaultRead) {
            platform["vaultPath"] = serde_json::Value::Null;
        }
        let (options, bundle, script) = match program {
            Program::Plugin {
                manifest,
                source,
                styles,
            } => {
                let url = format!("plugin:{}/main.js", manifest.id);
                let folder = VaultPath::of_plugin(&manifest.id);
                let mut manifest = json!(manifest);
                manifest["dir"] = json!(folder);
                let options = json!({ "kind": kind, "manifest": manifest, "platform": platform, "styles": styles });
                (options, Some(Script { source, url }), None)
            }
            Program::Worker { url, name, source } => {
                let options =
                    json!({ "kind": "worker", "name": name, "url": url, "platform": platform });
                (options, None, Some(Script { source, url }))
            }
        };
        let session = engine
            .run(limits.startup, |_| {
                let host = host_object(runtime, bridge, language)?;
                if let Some(bundle) = bundle {
                    host.set("loadPlugin", load_plugin(runtime, bundle)?)?;
                }
                let options = JsString::new(runtime, &options.to_string())?;
                let guest = engine
                    .guest_boot(device)?
                    .call(&[host.into(), options.into()])?;
                let guest = guest.into_object()?;
                let method = |name: &str| guest.get(name)?.into_function();
                Ok(Self {
                    engine,
                    bridge: Rc::clone(bridge),
                    turn: limits.turn,
                    startup: limits.startup,
                    dispatch: method("dispatch")?,
                    fire_timer: method("fireTimer")?,
                    flush: method("flush")?,
                    report_error: method("reportError")?,
                })
            })
            .map_err(|interruption| match interruption {
                Interruption::Thrown(error) => engine_failure(&error),
                Interruption::Stop(reason) => reason,
            })?;
        session
            .track_rejections()
            .map_err(|error| engine_failure(&error))?;
        Ok((session, script))
    }

    fn track_rejections(&self) -> rusty_hermes::Result<()> {
        let report = rusty_hermes::Persistent::new(self.report_error.duplicate()?);
        self.engine
            .runtime()
            .set_promise_rejection_tracker(Rejections(report))
    }

    fn serve(&self, inbox: &Receiver<Input>) -> Result<(), StopReason> {
        loop {
            let deadline = self.bridge.timers.borrow().next_deadline();
            let received = match deadline {
                Some(deadline) => {
                    inbox.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                }
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match received {
                Ok(input) => self.receive(input)?,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(StopReason::Dropped),
            }
            self.fire_due_timers()?;
        }
    }

    /// Fires what is due now. A timer that a callback sets waits for the next round, so timers
    /// cannot keep the application's messages out.
    fn fire_due_timers(&self) -> Result<(), StopReason> {
        let now = Instant::now();
        loop {
            let due = self.bridge.timers.borrow_mut().pop_due(now);
            let Some(id) = due else { return Ok(()) };
            self.turn(self.turn, |runtime| {
                let id = JsValue::from_number(runtime, f64::from(id));
                self.fire_timer.call(&[id]).map(drop)
            })?;
        }
    }

    fn receive(&self, input: Input) -> Result<(), StopReason> {
        match input {
            Input::Call { id, method, args } => {
                if let Some(Err(error)) = method.permission().map(|it| self.bridge.require(it)) {
                    self.bridge.deny(id, error);
                    return Ok(());
                }
                let limit = match method {
                    Method::Load | Method::Enable => self.startup,
                    _ => self.turn,
                };
                self.post(limit, &HostMessage::Call { id, method, args }, None)
            }
            Input::Answer { id, answer } => {
                let message = HostMessage::Reply {
                    id,
                    result: &answer.result,
                };
                self.post(self.turn, &message, answer.body)
            }
            Input::Event(event) => self.deliver(&event),
            Input::Message(message) => self.post(
                self.turn,
                &HostMessage::Message { from: OWNER },
                Some(message),
            ),
            // The plugin may have terminated the worker after it sent this.
            Input::Worker { id, .. } if !self.bridge.has_worker(id) => Ok(()),
            Input::Worker { id, signal } => self.receive_from_worker(id, signal),
            Input::Dropped => Err(StopReason::Dropped),
        }
    }

    fn receive_from_worker(&self, id: u32, signal: WorkerSignal) -> Result<(), StopReason> {
        match signal {
            WorkerSignal::Message(message) => {
                self.post(self.turn, &HostMessage::Message { from: id }, Some(message))
            }
            WorkerSignal::Event(event) => {
                self.bridge.event(event);
                Ok(())
            }
            WorkerSignal::Failed(failure) => {
                let failure = &failure;
                self.post(self.turn, &HostMessage::WorkerFailed { id, failure }, None)
            }
            WorkerSignal::Stopped(reason) => {
                self.bridge.forget_worker(id);
                let reason = reason.map(|reason| reason.to_string());
                self.post(self.turn, &HostMessage::WorkerStopped { id, reason }, None)
            }
        }
    }

    fn deliver(&self, event: &HostEvent) -> Result<(), StopReason> {
        let bridge = &self.bridge;
        bridge.follow(event);
        let message = match event {
            HostEvent::VaultChanged(change) => {
                let hidden = match change {
                    VaultChange::Created { entry }
                    | VaultChange::Modified { entry }
                    | VaultChange::Renamed { entry, .. } => entry.path.is_config(),
                    VaultChange::Deleted { path } => path.is_config(),
                };
                if hidden || !bridge.receives(Topic::Vault) {
                    return Ok(());
                }
                HostMessage::Vault { change }
            }
            HostEvent::MetadataChanged { path } => {
                if !bridge.has(Permission::VaultRead) {
                    return Ok(());
                }
                HostMessage::Metadata { path }
            }
            HostEvent::ActiveFileChanged { path } => {
                if !bridge.receives(Topic::ActiveFile) {
                    return Ok(());
                }
                HostMessage::ActiveFile {
                    path: path.as_ref(),
                }
            }
            HostEvent::EditorChanged { edited } => {
                if !bridge.has(Permission::EditorRead) {
                    return Ok(());
                }
                HostMessage::EditorChanged { edited: *edited }
            }
            HostEvent::LayoutChanged => HostMessage::LayoutChanged,
            HostEvent::LayoutReady { is_opening } => HostMessage::LayoutReady {
                is_opening: *is_opening,
            },
            HostEvent::ThemeChanged { name, dark_mode } => HostMessage::Theme {
                name: if bridge.receives(Topic::Theme) {
                    name
                } else {
                    ""
                },
                dark_mode: *dark_mode,
            },
            HostEvent::BookmarksChanged { bookmarks } => {
                if !bridge.receives(Topic::Bookmarks) {
                    return Ok(());
                }
                HostMessage::Bookmarks { bookmarks }
            }
            HostEvent::ViewportChanged(viewport) => HostMessage::Viewport(viewport),
            HostEvent::LeafClosed { id } => HostMessage::LeafClosed { id },
            HostEvent::LeafShown { id } => HostMessage::LeafShown { id },
            HostEvent::LeafFocused { id } => HostMessage::LeafFocused { id },
            HostEvent::LinkOpened { action, parameters } => {
                HostMessage::LinkOpened { action, parameters }
            }
            HostEvent::Dom(event) => HostMessage::DomEvent { event },
        };
        self.post(self.turn, &message, None)
    }

    fn post(
        &self,
        limit: Duration,
        message: &HostMessage<'_>,
        body: Option<Vec<u8>>,
    ) -> Result<(), StopReason> {
        let message = serde_json::to_string(message)
            .map_err(|error| StopReason::Protocol(error.to_string()))?;
        self.turn(limit, |runtime| {
            let message = JsString::new(runtime, &message)?.into();
            let body = match body {
                Some(bytes) => ArrayBuffer::from_vec(runtime, bytes)?.into(),
                None => JsValue::undefined(runtime),
            };
            self.dispatch.call(&[message, body]).map(drop)
        })
    }

    /// One pass of the event loop: the work, the microtasks it queued, and the DOM batch.
    fn turn(
        &self,
        limit: Duration,
        work: impl FnOnce(&'engine Runtime) -> rusty_hermes::Result<()>,
    ) -> Result<(), StopReason> {
        let runtime = self.engine.runtime();
        let result = self.engine.run(limit, |watch| {
            work(runtime)?;
            while let Err(error) = runtime.drain_microtasks() {
                match runtime.take_last_exception() {
                    Some(exception) if !watch.is_over() => {
                        self.report_error.call(&[exception])?;
                    }
                    _ => return Err(error),
                }
            }
            self.flush.call(&[]).map(drop)
        });
        match result {
            Ok(()) => {}
            Err(Interruption::Thrown(error)) => return Err(engine_failure(&error)),
            Err(Interruption::Stop(reason)) => return Err(reason),
        }
        if self.bridge.is_closing() {
            return Err(StopReason::Dropped);
        }
        self.bridge.take_violation().map_or(Ok(()), Err)
    }
}

struct Rejections(rusty_hermes::Persistent);

impl rusty_hermes::PromiseRejectionTracker for Rejections {
    fn unhandled(&self, runtime: &Runtime, _id: u64, error: &JsValue<'_>, _promise: &Object<'_>) {
        let reported = self
            .0
            .get(runtime)
            .and_then(JsValue::into_function)
            .and_then(|report| report.call(&[error.duplicate()?]).map(drop));
        if let Err(error) = reported {
            log::warn!("a rejection could not be reported: {error}");
        }
    }
}

/// The `GuestHost` that the guest's boot function takes.
fn host_object<'rt>(
    runtime: &'rt Runtime,
    bridge: &Rc<Bridge>,
    language: &str,
) -> rusty_hermes::Result<Object<'rt>> {
    let host = Object::new(runtime)?;

    let owner = Rc::clone(bridge);
    host.set(
        "query",
        Function::from_closure(runtime, "query", 1, move |runtime, _, args| {
            let answer = owner.query(&text(args, 0)?);
            JsString::new(runtime, &answer).map(Into::into)
        })?,
    )?;

    let owner = Rc::clone(bridge);
    host.set(
        "request",
        Function::from_closure(runtime, "request", 3, move |runtime, _, args| {
            let body = match args.get(2) {
                Some(body) if body.is_object() => {
                    Some(body.duplicate()?.into_array_buffer()?.to_vec())
                }
                _ => None,
            };
            owner.request(id(args)?, &text(args, 1)?, body);
            Ok(JsValue::undefined(runtime))
        })?,
    )?;

    let owner = Rc::clone(bridge);
    host.set(
        "emit",
        Function::from_closure(runtime, "emit", 1, move |runtime, _, args| {
            owner.emit(&text(args, 0)?);
            Ok(JsValue::undefined(runtime))
        })?,
    )?;

    let owner = Rc::clone(bridge);
    host.set(
        "setTimer",
        Function::from_closure(runtime, "setTimer", 2, move |runtime, _, args| {
            let delay =
                Duration::try_from_secs_f64(number(args, 1)? / 1_000.0).unwrap_or(Duration::ZERO);
            owner
                .timers
                .borrow_mut()
                .set(id(args)?, Instant::now(), delay);
            Ok(JsValue::undefined(runtime))
        })?,
    )?;

    let owner = Rc::clone(bridge);
    host.set(
        "clearTimer",
        Function::from_closure(runtime, "clearTimer", 1, move |runtime, _, args| {
            owner.timers.borrow_mut().clear(id(args)?);
            Ok(JsValue::undefined(runtime))
        })?,
    )?;

    let owner = Rc::clone(bridge);
    host.set(
        "now",
        Function::from_closure(runtime, "now", 0, move |runtime, _, _| {
            Ok(JsValue::from_number(runtime, owner.now()))
        })?,
    )?;

    host.set(
        "randomBytes",
        Function::from_closure(runtime, "randomBytes", 1, |runtime, _, args| {
            let length = number(args, 0)?;
            if !(0.0..=MAX_RANDOM_BYTES).contains(&length) {
                return Err(Error::js_named(
                    "QuotaExceededError",
                    "Too many random bytes",
                ));
            }
            let mut bytes = vec![0; length as usize];
            getrandom::fill(&mut bytes).map_err(|error| Error::js(error.to_string()))?;
            ArrayBuffer::from_vec(runtime, bytes).map(Into::into)
        })?,
    )?;

    host.set(
        "compute",
        Function::from_closure(runtime, "compute", 2, |runtime, _, args| {
            let operation = serde_json::from_str(&text(args, 0)?)
                .map_err(|error| Error::js_named("TypeError", error.to_string()))?;
            let data = argument(args, 1)?.duplicate()?.into_array_buffer()?;
            let answer = crypto::run(&operation, &data.to_vec())
                .map_err(|error| Error::js_named("OperationError", error.to_string()))?;
            ArrayBuffer::from_vec(runtime, answer).map(Into::into)
        })?,
    )?;

    let owner = Rc::clone(bridge);
    host.set(
        "postMessage",
        Function::from_closure(runtime, "postMessage", 2, move |runtime, _, args| {
            let message = argument(args, 1)?.duplicate()?.into_array_buffer()?;
            owner.post(id(args)?, message.to_vec());
            Ok(JsValue::undefined(runtime))
        })?,
    )?;

    host.set(
        "evaluate",
        Function::from_closure(runtime, "evaluate", 2, |runtime, _, args| {
            evaluate(runtime, &text(args, 0)?, &text(args, 1)?)?;
            Ok(JsValue::undefined(runtime))
        })?,
    )?;

    host.set("intl", intl::host_object(runtime, language)?)?;
    Ok(host)
}

/// Runs a script. The engine reports a script that it cannot parse without throwing.
fn evaluate<'rt>(
    runtime: &'rt Runtime,
    source: &str,
    url: &str,
) -> rusty_hermes::Result<JsValue<'rt>> {
    runtime
        .eval_with_url(source, url)
        .map_err(|error| match &error {
            Error::Native(message) => match message.split_once("Compiling JS failed: ") {
                Some((_, problem)) => Error::js_named("SyntaxError", problem),
                None => error,
            },
            _ => error,
        })
}

/// How `rollup-plugin-web-worker-loader` starts a function whose text becomes a worker's script.
const WORKER_TEXT: &str = "/* rollup-plugin-web-worker-loader */function () {";

/// Hermes gives the text of a function only when a directive in it asks for that.
fn keep_worker_texts(source: &str) -> String {
    source.replace(WORKER_TEXT, &format!("{WORKER_TEXT}'show source';"))
}

/// Hermes runs `eval(script)` outside the function that calls it, so the guest does it with its
/// `this`. Methods with the name stay as they are.
fn keep_this_in_eval(source: &str) -> String {
    let is_name = |character: char| character.is_alphanumeric() || "_$".contains(character);
    let mut result = String::with_capacity(source.len());
    let mut copied = 0;
    for (start, call) in source.match_indices("eval(") {
        let before = source[..start].trim_end();
        let is_part = source[..start].ends_with(|it| is_name(it) || it == '.');
        let is_method = ["function", "async", "get", "set", "static"]
            .iter()
            .any(|word| before.ends_with(word));
        let rest = &source[start + call.len()..];
        let Some((argument, after)) = rest.split_once(')') else {
            continue;
        };
        let argument = argument.trim();
        let is_variable = argument.chars().all(is_name) && !argument.is_empty();
        if is_part || is_method || !is_variable || after.trim_start().starts_with('{') {
            continue;
        }
        result.push_str(&source[copied..start]);
        result.push_str("$evalIn(this,");
        copied = start + call.len();
    }
    result.push_str(&source[copied..]);
    result
}

fn load_plugin(runtime: &Runtime, bundle: Script) -> rusty_hermes::Result<Function<'_>> {
    let bundle = RefCell::new(Some(bundle));
    Function::from_closure(runtime, "loadPlugin", 0, move |runtime, _, _| {
        let Script { source, url } = bundle
            .borrow_mut()
            .take()
            .ok_or_else(|| Error::js("The plugin is already loaded"))?;
        let script = format!(
            "(function (module, exports, require) {{{}\n}})",
            keep_this_in_eval(&keep_worker_texts(&source))
        );
        drop(source);
        evaluate(runtime, &script, &url)
    })
}

/// The id under which a worker knows the runtime that started it.
const OWNER: u32 = 0;

const MAX_RANDOM_BYTES: f64 = 65_536.0;

fn argument<'args, 'rt>(
    args: &'args [JsValue<'rt>],
    index: usize,
) -> rusty_hermes::Result<&'args JsValue<'rt>> {
    args.get(index)
        .ok_or_else(|| Error::js_named("TypeError", "An argument is missing"))
}

pub(crate) fn text(args: &[JsValue<'_>], index: usize) -> rusty_hermes::Result<String> {
    argument(args, index)?
        .duplicate()?
        .into_string()?
        .to_rust_string_lossy()
}

fn number(args: &[JsValue<'_>], index: usize) -> rusty_hermes::Result<f64> {
    argument(args, index)?
        .as_number()
        .ok_or_else(|| Error::js_named("TypeError", "The argument is not a number"))
}

fn id(args: &[JsValue<'_>]) -> rusty_hermes::Result<u32> {
    let number = number(args, 0)?;
    let id = number as u32;
    if f64::from(id) == number {
        Ok(id)
    } else {
        Err(Error::js_named("TypeError", "The id is not an integer"))
    }
}
