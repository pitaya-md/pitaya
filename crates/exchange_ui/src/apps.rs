//! The apps that notes can come from, and the dialog that lists them.

use std::sync::{Arc, LazyLock};

use gpui::{
    App, AppContext, Context, DismissEvent, EventEmitter, FocusHandle, Focusable, FontWeight,
    Image, ImageFormat, InteractiveElement, IntoElement, ParentElement, Render, Styled, WeakEntity,
    Window, div, img,
};
use settings_ui::DialogHeader;
use ui::{Card, Label, ModalKind, rems_from_px};
use workspace::Workspace;

use crate::{
    from_notion, from_obsidian,
    parts::{frame, muted},
};

const TITLE: &str = "Import from Another App";
const ICON_SIZE: f32 = 32.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OtherApp {
    Obsidian,
    Notion,
}

impl OtherApp {
    pub const ALL: [Self; 2] = [Self::Obsidian, Self::Notion];

    pub fn name(self) -> &'static str {
        match self {
            Self::Obsidian => "Obsidian",
            Self::Notion => "Notion",
        }
    }

    /// The command that starts with this app.
    pub fn command(self) -> &'static str {
        match self {
            Self::Obsidian => "import.obsidian",
            Self::Notion => "import.notion",
        }
    }

    /// What the person needs to have.
    fn source(self) -> &'static str {
        match self {
            Self::Obsidian => "The folder of a vault, with its themes, plugins and settings",
            Self::Notion => "An export file, or your account",
        }
    }

    pub fn start(
        self,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        match self {
            Self::Obsidian => from_obsidian::choose_vault(workspace, window, cx),
            Self::Notion => from_notion::start(workspace, window, cx),
        }
    }

    /// The icon of the app as its maker draws it, which no theme changes.
    pub fn icon(self) -> impl IntoElement {
        macro_rules! icon {
            ($file:literal) => {{
                static ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
                    let drawing = include_bytes!(concat!("../assets/", $file));
                    Arc::new(Image::from_bytes(ImageFormat::Svg, drawing.to_vec()))
                });
                ICON.clone()
            }};
        }
        let icon = match self {
            Self::Obsidian => icon!("obsidian.svg"),
            Self::Notion => icon!("notion.svg"),
        };
        img(icon).flex_none().size(rems_from_px(ICON_SIZE))
    }
}

pub(crate) fn choose_app(
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let this = cx.weak_entity();
    let view = cx.new(|cx| AppList {
        workspace: this,
        focus: cx.focus_handle(),
    });
    workspace.open_modal(ModalKind::Dialog, TITLE, view, window, cx);
}

struct AppList {
    workspace: WeakEntity<Workspace>,
    focus: FocusHandle,
}

impl AppList {
    fn card(app: OtherApp, cx: &Context<Self>) -> impl IntoElement + use<> {
        let words = div()
            .flex_1()
            .min_w_0()
            .child(Label::new(app.name()).weight(FontWeight::MEDIUM))
            .child(muted(app.source().to_owned(), cx));
        let card = Card::new(app.command(), app.name())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.emit(DismissEvent);
                this.workspace
                    .update(cx, |workspace, cx| app.start(workspace, window, cx))
                    .ok();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(rems_from_px(12.))
                    .px(rems_from_px(14.))
                    .py(rems_from_px(10.))
                    .child(app.icon())
                    .child(words),
            );
        div()
            .debug_selector(move || app.command().to_owned())
            .child(card)
    }
}

impl EventEmitter<DismissEvent> for AppList {}

impl Focusable for AppList {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for AppList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let header = DialogHeader::new(TITLE, move |_, cx| {
            this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
        });
        let cards = OtherApp::ALL.map(|app| Self::card(app, cx));
        let content = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .children(cards);
        frame(&self.focus, header, content)
    }
}
