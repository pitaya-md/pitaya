use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use agent::ModelChoice;
use gpui::{App, AppContext, Context, Entity, Global, SharedString};
use language::tr;
use language_model::{Model, ModelError, Provider};
use language_models::{
    Account, Anthropic, ApiKey, ChatGpt, KeptKey, OpenAi, SignInError, SignOutError, Who,
};
use secrets::{Keychain, SecretError, services};

use crate::{on_own_thread, sentence};

const LONGEST_WAIT_TO_CLOSE: Duration = Duration::from_secs(1);

/// What Pip needs from outside. Tests set their own before [`init`](crate::init).
#[derive(Clone)]
pub struct PipServices {
    pub chat_gpt: Arc<ChatGpt>,
    /// Asks with the plan of `chat_gpt`.
    pub open_ai: Arc<dyn Provider>,
    pub anthropic_key: Arc<KeptKey>,
    /// Asks with `anthropic_key`.
    pub anthropic: Arc<dyn Provider>,
}

impl Global for PipServices {}

impl PipServices {
    /// The real network and keychain.
    pub fn of_the_system() -> Self {
        let keychain = Arc::new(Keychain::new(services::MODELS));
        let chat_gpt = Arc::new(ChatGpt::new(keychain.clone()));
        let anthropic_key = Arc::new(KeptKey::of_anthropic(keychain));
        Self {
            open_ai: Arc::new(OpenAi::new(chat_gpt.clone())),
            chat_gpt,
            anthropic: Arc::new(Anthropic::new(anthropic_key.clone())),
            anthropic_key,
        }
    }

    /// Who pays for the answers of Pip, if anybody does. There is one at a time, so that it is always
    /// clear which company gets the notes. Blocks.
    fn payer(&self) -> Result<Option<Payer>, SecretError> {
        if let Some(account) = self.chat_gpt.account()? {
            return Ok(Some(Payer::Plan(account)));
        }
        let has_key = self.anthropic_key.is_there()?;
        Ok(has_key.then(|| self.key()))
    }

    fn key(&self) -> Payer {
        Payer::Key {
            ends_with_the_app: self.anthropic_key.ends_with_the_app(),
        }
    }

    fn provider(&self, payer: &Payer) -> &Arc<dyn Provider> {
        match payer {
            Payer::Plan(_) => &self.open_ai,
            Payer::Key { .. } => &self.anthropic,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Payer {
    /// The ChatGPT plan of the person.
    Plan(Account),
    /// The key of the person at Anthropic.
    Key { ends_with_the_app: bool },
}

impl Payer {
    /// The keychain did not take the account or the key, so the next start asks for it again.
    pub fn ends_with_the_app(&self) -> bool {
        match self {
            Self::Plan(account) => account.ends_with_the_app,
            Self::Key { ends_with_the_app } => *ends_with_the_app,
        }
    }
}

/// The account that answers in every window of the app.
pub struct PipAccount {
    services: PipServices,
    state: AccountState,
    problem: Option<SharedString>,
    models: Vec<Model>,
    chosen: Option<String>,
    is_loading_models: bool,
    /// The person has to be told once that Pip uses their plan.
    is_new: bool,
    /// Counts the sign-ins since the app began.
    session: usize,
}

#[derive(Clone, Debug, Default)]
pub enum AccountState {
    /// The keychain did not answer yet.
    #[default]
    Unknown,
    SignedOut,
    SigningIn {
        page: SharedString,
        cancel: Arc<AtomicBool>,
    },
    /// Anthropic looks at the key that the person put in.
    CheckingKey,
    SignedIn(Payer),
    /// The keychain cannot be read.
    Failed(SharedString),
}

struct TheAccount(Entity<PipAccount>);

impl Global for TheAccount {}

impl PipAccount {
    /// Whoever asks first makes it, and it asks the keychain then.
    pub fn of_the_app(cx: &mut App) -> Entity<Self> {
        if let Some(account) = cx.try_global::<TheAccount>() {
            return account.0.clone();
        }
        let services = cx.global::<PipServices>().clone();
        let account = cx.new(|cx| {
            // GPUI gives the task of a handler only 200 ms, less than a slow server takes.
            cx.on_app_quit(|this: &mut Self, _| {
                this.cancel();
                this.services.chat_gpt.close(LONGEST_WAIT_TO_CLOSE);
                async {}
            })
            .detach();
            let mut this = Self {
                services,
                state: AccountState::Unknown,
                problem: None,
                models: Vec::new(),
                chosen: None,
                is_loading_models: false,
                is_new: false,
                session: 0,
            };
            this.refresh(cx);
            this
        });
        cx.set_global(TheAccount(account.clone()));
        account
    }

    pub fn state(&self) -> &AccountState {
        &self.state
    }

    pub fn is_signed_in(&self) -> bool {
        matches!(self.state, AccountState::SignedIn(_))
    }

    pub fn problem(&self) -> Option<&SharedString> {
        self.problem.as_ref()
    }

    pub fn models(&self) -> &[Model] {
        &self.models
    }

    pub fn is_loading_models(&self) -> bool {
        self.is_loading_models
    }

    /// The one that the person chose, or the first that the company lists.
    pub fn model(&self) -> Option<&Model> {
        let is_chosen = |model: &&Model| Some(&model.id) == self.chosen.as_ref();
        self.models.iter().find(is_chosen).or(self.models.first())
    }

    /// Nothing while nobody pays.
    pub fn payer(&self) -> Option<&Payer> {
        match &self.state {
            AccountState::SignedIn(payer) => Some(payer),
            _ => None,
        }
    }

    pub fn choice(&self) -> Option<ModelChoice> {
        Some(ModelChoice {
            provider: self.services.provider(self.payer()?).clone(),
            model: self.model()?.id.clone(),
        })
    }

    pub fn choose(&mut self, model: String, cx: &mut Context<Self>) {
        self.chosen = Some(model);
        cx.notify();
    }

    /// Who gets what Pip reads.
    pub fn company(&self) -> Option<&'static str> {
        let provider = self.services.provider(self.payer()?);
        Some(provider.company())
    }

    pub(crate) fn session(&self) -> usize {
        self.session
    }

    pub fn is_new(&self) -> bool {
        self.is_new
    }

    pub fn welcome(&mut self, cx: &mut Context<Self>) {
        self.is_new = false;
        cx.notify();
    }

    /// Asks the keychain who is signed in, and the company for the models then.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let services = self.services.clone();
        let read = cx.background_spawn(async move { services.payer() });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                if this.is_connecting() {
                    return;
                }
                this.state = match read {
                    Ok(Some(payer)) => AccountState::SignedIn(payer),
                    Ok(None) => AccountState::SignedOut,
                    Err(error) => AccountState::Failed(sentence(&error)),
                };
                if this.is_signed_in() {
                    this.load_models(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn is_connecting(&self) -> bool {
        matches!(
            self.state,
            AccountState::SigningIn { .. } | AccountState::CheckingKey
        )
    }

    pub fn load_models(&mut self, cx: &mut Context<Self>) {
        let Some(payer) = self.payer().filter(|_| !self.is_loading_models) else {
            return;
        };
        let provider = self.services.provider(payer).clone();
        let session = self.session;
        self.problem = None;
        let models = match on_own_thread("model list", move || provider.models()) {
            Ok(models) => models,
            Err(error) => return self.fail(sentence(&error), cx),
        };
        self.is_loading_models = true;
        cx.spawn(async move |this, cx| {
            let Ok(models) = models.recv().await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.is_loading_models = false;
                // Somebody else pays now, or nobody.
                if this.session != session || !this.is_signed_in() {
                    if this.is_signed_in() {
                        this.load_models(cx);
                    }
                    return;
                }
                match models {
                    Ok(models) => this.offer(models, cx),
                    Err(error) => {
                        this.fail(sentence(&error), cx);
                        this.follow(&error, cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn offer(&mut self, models: Vec<Model>, cx: &mut Context<Self>) {
        if models.is_empty() {
            self.fail(tr!("This account has no model that Pip can use").into(), cx);
        }
        self.models = models;
    }

    /// An error can say that the account is gone.
    pub(crate) fn follow(&mut self, error: &ModelError, cx: &mut Context<Self>) {
        if !matches!(error, ModelError::SignedOut(_)) {
            return;
        }
        let services = self.services.clone();
        let read = cx.background_spawn(async move { services.payer() });
        cx.spawn(async move |this, cx| {
            if let Ok(None) = read.await {
                this.update(cx, |this, cx| {
                    this.state = AccountState::SignedOut;
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    pub(crate) fn forget_problem(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        cx.notify();
    }

    fn fail(&mut self, problem: SharedString, cx: &mut Context<Self>) {
        self.problem = Some(problem);
        cx.notify();
    }

    /// Asks Anthropic if the key is good, and keeps it then.
    pub fn use_key(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.is_connecting() {
            return;
        }
        let Some(key) = ApiKey::new(key) else {
            return self.fail(tr!("This is not a key").into(), cx);
        };
        self.problem = None;
        let services = self.services.clone();
        let check = move || {
            let models = || services.anthropic.models();
            services.anthropic_key.begin(key, models)
        };
        let checked = match on_own_thread("key check", check) {
            Ok(checked) => checked,
            Err(error) => return self.fail(sentence(&error), cx),
        };
        self.state = AccountState::CheckingKey;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let Ok(checked) = checked.recv().await else {
                return;
            };
            this.update(cx, |this, cx| {
                match checked {
                    Ok(models) => {
                        this.state = AccountState::SignedIn(this.services.key());
                        this.is_new = true;
                        this.session += 1;
                        this.offer(models, cx);
                    }
                    Err(error) => {
                        this.state = AccountState::SignedOut;
                        this.problem = Some(match error {
                            ModelError::KeyRefused(company) => {
                                tr!("{company} did not accept this key").into()
                            }
                            error => sentence(&error),
                        });
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Opens the browser and waits for the person there.
    pub fn sign_in(&mut self, cx: &mut Context<Self>) {
        if self.is_connecting() {
            return;
        }
        self.problem = None;
        let account = self.services.chat_gpt.clone();
        let begun = cx.background_spawn(async move { account.sign_in(Who::Same) });
        cx.spawn(async move |this, cx| {
            let begun = begun.await;
            this.update(cx, |this, cx| match begun {
                Ok(sign_in) => this.wait_for_browser(sign_in, cx),
                Err(error) => this.fail(sentence(&error), cx),
            })
            .ok();
        })
        .detach();
    }

    fn wait_for_browser(&mut self, sign_in: language_models::SignIn, cx: &mut Context<Self>) {
        // Another click came while the first one began.
        if self.is_connecting() || self.is_signed_in() {
            return;
        }
        let page = SharedString::from(sign_in.page().to_owned());
        let is_first = sign_in.is_first();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let done = match on_own_thread("sign-in", move || sign_in.wait(&stop)) {
            Ok(done) => done,
            Err(error) => return self.fail(sentence(&error), cx),
        };
        cx.open_url(&page);
        self.state = AccountState::SigningIn { page, cancel };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let Ok(done) = done.recv().await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.state = AccountState::Unknown;
                match done {
                    Ok(()) => {
                        this.is_new = is_first;
                        this.session += 1;
                        cx.activate(true);
                    }
                    Err(SignInError::Cancelled) => {}
                    Err(error) => this.problem = Some(sentence(&error)),
                }
                this.refresh(cx);
            })
            .ok();
        })
        .detach();
    }

    pub fn cancel(&self) {
        if let AccountState::SigningIn { cancel, .. } = &self.state {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// The account or the key is out of use at once. OpenAI hears of it then, and Anthropic has nothing
    /// to hear.
    pub fn sign_out(&mut self, cx: &mut Context<Self>) {
        let services = self.services.clone();
        let is_key = matches!(self.payer(), Some(Payer::Key { .. }));
        let sign_out = move || match is_key {
            true => services
                .anthropic_key
                .remove()
                .map_err(|error| tr!("the key is still in the keychain of this computer: {error}")),
            false => services.chat_gpt.sign_out().map_err(|error| {
                if let SignOutError::StillKept(reason) = &error {
                    log::error!("the ChatGPT account could not be removed: {reason}");
                }
                error.to_string()
            }),
        };
        let done = match on_own_thread("sign-out", sign_out) {
            Ok(done) => done,
            Err(error) => return self.fail(sentence(&error), cx),
        };
        self.state = AccountState::SignedOut;
        self.models.clear();
        self.chosen = None;
        self.problem = None;
        self.is_new = false;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let Ok(Err(error)) = done.recv().await else {
                return;
            };
            this.update(cx, |this, cx| this.fail(sentence(&error), cx))
                .ok();
        })
        .detach();
    }
}
