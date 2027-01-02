use gpui::{
    App, AppContext as _, Context, IntoElement, ParentElement as _, Render, SharedString,
    Subscription, Task, Window,
};
use language::{Text, tr};
use native_ui::MarkdownApp;
use settings::{Entry, Field, Page};
use ui::{Button, ButtonVariant, Label, Tone};

use crate::{PagePart, PartPlace, SettingsRow};

const ID: &str = "general.markdown-files";
const LABEL: Text = tr!("Markdown files");
const DESCRIPTION: Text = tr!("Open any Markdown file of this computer here, without moving it.");

pub(crate) fn init(cx: &mut App) {
    let section = Field::ExcludedFiles.info().section;
    PagePart::new(Page::General, PartPlace::Rows(section), |_, window, cx| {
        cx.new(|cx| MarkdownFiles::new(window, cx))
    })
    .entries(move |_| {
        vec![Entry::new(
            ID,
            section,
            LABEL,
            Some(DESCRIPTION),
            &[tr!("default app"), tr!("open with"), tr!("double-click")],
        )]
    })
    .add(cx);
}

/// Says whether the system opens Markdown files with Pitaya, and has it do so.
struct MarkdownFiles {
    app: Option<MarkdownApp>,
    problem: Option<SharedString>,
    running: Task<()>,
    _activation: Subscription,
}

impl MarkdownFiles {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // The user can change it in the system meanwhile.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.read(cx);
            }
        });
        let mut this = Self {
            app: None,
            problem: None,
            running: Task::ready(()),
            _activation: activation,
        };
        this.read(cx);
        this
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let app = MarkdownApp::read(ui::app_id(cx), cx);
        self.running = cx.spawn(async move |this, cx| {
            let app = app.await;
            this.update(cx, |this, cx| {
                this.app = Some(app);
                cx.notify();
            })
            .ok();
        });
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        let chosen = MarkdownApp::choose_this(ui::app_id(cx), cx);
        self.running = cx.spawn(async move |this, cx| {
            let chosen = chosen.await;
            this.update(cx, |this, cx| {
                this.problem = chosen.err().map(|error| {
                    log::error!("Markdown files do not open here: {error:#}");
                    tr!("The system did not change it. {error}").into()
                });
                this.read(cx);
            })
            .ok();
        });
    }
}

impl Render for MarkdownFiles {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = SettingsRow::new(ID, LABEL)
            .description(match self.app {
                Some(MarkdownApp::Unregistered) => {
                    tr!("Install Pitaya to open the Markdown files of this computer with it.")
                }
                _ => DESCRIPTION,
            })
            .problem(self.problem.clone());
        let button = |label: Text, cx: &mut Context<Self>| {
            Button::new("markdown-files", label)
                .variant(ButtonVariant::Secondary)
                .on_click(cx.listener(|this, _, _, cx| this.choose(cx)))
        };
        match self.app {
            Some(MarkdownApp::This) => {
                row.child(Label::new(tr!("Open in Pitaya")).tone(Tone::Muted))
            }
            Some(MarkdownApp::Other) => row.child(button(tr!("Make Pitaya the Default"), cx)),
            Some(MarkdownApp::AskSystem) => row.child(button(tr!("Open System Settings"), cx)),
            Some(MarkdownApp::Unregistered) | None => row,
        }
    }
}
