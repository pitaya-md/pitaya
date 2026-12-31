use std::{sync::Arc, time::Duration};

use database_ui::DatabasePage;
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use jiff::Zoned;
use pretty_assertions::assert_eq;
use secrets::MemorySecrets;
use sharing_ui::{Draft, Reach, ShareTemplateView, Subject, TeamTemplates};
use sync::wire::{TemplateKind, TemplateShare};
use sync_client::{
    Error, OutgoingTemplate, SystemClock, TemplateReaders, TemplateSlug, VaultFiles,
};
use sync_test_server::TestServer;
use templates::{Bundle, Library, NewTemplate, ShareKey, Template, TemplateChanges};
use templates_ui::{TemplatesEvent, VaultTemplates};
use test_window::{TestWindow, vault_path};

use crate::{Owner, client, press, until};

fn meeting(body: &str) -> NewTemplate {
    NewTemplate {
        name: "Meeting".to_owned(),
        body: body.to_owned(),
        ..NewTemplate::default()
    }
}

/// The app of the owner, and what a member has on another computer.
struct Team {
    owner: Owner,
    member: VaultFiles,
    store: Entity<VaultTemplates>,
    templates: Entity<TeamTemplates>,
}

impl Team {
    fn new(server: &TestServer, cx: &mut TestAppContext) -> Self {
        let owner = Owner::new(server, cx);
        let member = owner.member(server, cx);
        let open = owner.window.vault(cx);
        let (store, templates) =
            cx.update(|cx| (VaultTemplates::of(&open, cx), TeamTemplates::of(&open, cx)));
        Self {
            member,
            owner,
            store,
            templates,
        }
    }

    fn library(&self, cx: &TestAppContext) -> Library {
        self.store.read_with(cx, |store, _| store.library().clone())
    }

    /// Changes the text of a template as the page of templates does.
    fn edit(&self, template: &Template, body: &str, cx: &mut TestAppContext) {
        let changes = TemplateChanges {
            body: Some(body.to_owned()),
            ..TemplateChanges::default()
        };
        let library = self.library(cx);
        library
            .update(&template.id, &changes, &Zoned::now())
            .unwrap();
        self.store
            .update(cx, |store, cx| store.report(TemplatesEvent::Changed, cx));
    }

    fn shared(&self) -> Vec<TemplateShare> {
        self.member.team_templates().unwrap()
    }

    /// The text that the member gets.
    fn text(&self, id: &str) -> String {
        let content = self.member.template_content(id).unwrap();
        match Bundle::parse(&content).unwrap() {
            Bundle::Note(template) => template.body,
            Bundle::Database(_) => panic!("not a note"),
        }
    }
}

fn wait(cx: &mut TestAppContext) {
    for _ in 0..30 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui::test]
fn the_team_follows_a_template_until_it_is_no_longer_shared(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let team = Team::new(&server, cx);
    let library = team.library(cx);
    let template = library.create(meeting("first"), &Zoned::now()).unwrap();
    library.create(meeting("only mine"), &Zoned::now()).unwrap();

    let key = ShareKey::Note(template.id.clone());
    let (sync, templates) = (team.owner.sync.clone(), team.templates.clone());
    let (_view, view_cx) = cx.add_window_view(|_, cx| {
        ShareTemplateView::new(
            templates.clone(),
            sync,
            Subject::of(&template),
            "Meeting",
            cx,
        )
    });
    view_cx.simulate_resize(size(px(700.), px(500.)));
    until("the answer of the server", view_cx, |cx| {
        templates.read_with(cx, |templates, _| templates.is_offered())
    });
    press("share.share", view_cx);
    until("the shared template", view_cx, |cx| {
        templates.read_with(cx, |templates, _| templates.share_of(&key).is_some())
    });
    let [shared] = &team.shared()[..] else {
        panic!("one template is shared");
    };
    assert_eq!(team.text(&shared.id), "first");
    assert!(!server.has_seen("first"));

    team.edit(&template, "second", view_cx);
    until("the change", view_cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        team.text(&shared.id) == "second"
    });

    let files = team
        .owner
        .sync
        .read_with(view_cx, |sync, _| sync.files().unwrap());
    let vault = &team.owner.vault;
    let group = files.client().create_group(vault, "Board", &[]).unwrap();
    let limited = templates.update(view_cx, |templates, cx| {
        templates.share(&template.id, Some(group.id.clone()), cx)
    });
    view_cx
        .spawn(async move |_| limited.await.unwrap())
        .detach();
    until("the limit", view_cx, |_| team.shared().is_empty());
    files.client().delete_group(vault, &group.id).unwrap();
    assert_eq!(team.shared().len(), 1);
    team.edit(&template, "for the board", view_cx);
    until("the warning", view_cx, |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        templates.read_with(cx, |templates, _| templates.problem(&key).is_some())
    });
    assert_eq!(team.text(&shared.id), "second");

    let stopped = templates.update(view_cx, |templates, cx| templates.stop(key.clone(), cx));
    view_cx
        .spawn(async move |_| stopped.await.unwrap())
        .detach();
    until("the stop", view_cx, |_| team.shared().is_empty());
    team.edit(&template, "private", view_cx);
    wait(view_cx);
    assert!(team.shared().is_empty());
    assert_eq!(library.share(&key).unwrap(), None);
}

#[gpui::test]
fn only_what_the_user_saw_is_published(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let team = Team::new(&server, cx);
    let library = team.library(cx);
    let template = library.create(meeting("first"), &Zoned::now()).unwrap();
    let key = ShareKey::Note(template.id.clone());
    let (sync, templates) = (team.owner.sync.clone(), team.templates.clone());
    let (view, view_cx) = cx.add_window_view(|_, cx| {
        ShareTemplateView::new(
            templates.clone(),
            sync,
            Subject::of(&template),
            "Meeting",
            cx,
        )
    });
    view_cx.simulate_resize(size(px(700.), px(700.)));
    until("the answer of the server", view_cx, |cx| {
        templates.read_with(cx, |templates, _| templates.is_offered())
    });
    let slug = |cx: &mut TestAppContext| {
        templates.read_with(cx, |templates, _| {
            let share = templates.share_of(&key).filter(|share| share.is_public())?;
            Some(share.slug.parse::<TemplateSlug>().unwrap())
        })
    };
    let review = |cx: &mut VisualTestContext| {
        press("share.share", cx);
        until("the review", cx, |cx| {
            view.read_with(cx, |view, _| view.review().is_some())
        });
        view.read_with(cx, |view, _| view.review().unwrap())
    };

    view.update(view_cx, |view, cx| view.choose(Reach::Link, cx));
    assert!(review(view_cx).contains("first"));
    team.edit(&template, "unseen", view_cx);
    wait(view_cx);
    assert!(slug(view_cx).is_none());
    press("review.publish", view_cx);
    until("the published template", view_cx, |cx| slug(cx).is_some());
    let slug = slug(view_cx).unwrap();
    let stranger = client(&server, Arc::new(MemorySecrets::default()));
    let text = || match Bundle::parse_public(&stranger.public_template(&slug).unwrap().1) {
        Ok(Bundle::Note(note)) => note.body,
        other => panic!("{other:?}"),
    };
    assert_eq!(text(), "first");
    assert!(team.shared().is_empty());

    team.edit(&template, "second", view_cx);
    wait(view_cx);
    assert_eq!(text(), "first");
    view.update(view_cx, |view, cx| view.choose(Reach::Link, cx));
    assert!(review(view_cx).contains("second"));
    press("review.publish", view_cx);
    until("the new version", view_cx, |_| text() == "second");

    let stopped = templates.update(view_cx, |templates, cx| templates.stop(key.clone(), cx));
    view_cx
        .spawn(async move |_| stopped.await.unwrap())
        .detach();
    until("the stop", view_cx, |_| {
        matches!(stranger.public_template(&slug), Err(Error::NotFound))
    });
}

#[gpui::test]
fn what_a_member_shares_is_in_the_lists_but_not_in_the_vault(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let team = Team::new(&server, cx);
    let content = Bundle::Note(meeting("theirs")).to_json().unwrap();
    let shared = OutgoingTemplate {
        kind: TemplateKind::Note,
        name: "Meeting",
        description: "",
        readers: TemplateReaders::Team { group_id: None },
        includes_samples: false,
        content: &content,
    };
    let shared = team.member.share_template(&shared).unwrap();
    team.templates.update(cx, TeamTemplates::ask);
    until("the template of the member", cx, |cx| {
        !team.library(cx).all_templates().unwrap().is_empty()
    });
    let library = team.library(cx);
    let template = library.all_templates().unwrap().remove(0);
    assert_eq!(library.body(&template).unwrap(), "theirs");
    assert_eq!(library.templates().unwrap(), []);

    team.member.stop_sharing_template(&shared.id).unwrap();
    team.templates.update(cx, TeamTemplates::ask);
    until("the empty list", cx, |cx| {
        team.library(cx).all_templates().unwrap().is_empty()
    });
}

#[gpui::test]
fn the_notes_of_a_shared_database_go_only_when_the_user_says_so(cx: &mut TestAppContext) {
    let server = TestServer::new(Arc::new(SystemClock));
    let team = Team::new(&server, cx);
    let window = &team.owner.window;
    let settings = "---\ndatabase:\n  version: 1\n---\n";
    window.write_outside("Books/Books.md", settings, cx);
    window.write_outside(
        "Books/Dune.md",
        "---\nauthor: Frank\n---\nprivate thoughts",
        cx,
    );
    window.open_note("Books/Books.md", cx);
    let page = |window: &TestWindow, cx: &TestAppContext| {
        window.workspace(cx).read_with(cx, |workspace, cx| {
            let item = workspace.pane().read(cx).active_item();
            item.and_then(|item| item.downcast::<DatabasePage>())
        })
    };
    until("the database", cx, |cx| {
        page(window, cx).is_some_and(|page| page.read_with(cx, |page, cx| page.ready(cx).is_some()))
    });
    until("the answer of the server", cx, |cx| {
        team.templates
            .read_with(cx, |templates, _| templates.is_offered())
    });
    window.update(cx, ShareTemplateView::open_database);
    until("the dialog", cx, |cx| window.shows("share.share", cx));
    window.click("share.share", cx);
    until("the shared database", cx, |_| !team.shared().is_empty());

    let [shared] = &team.shared()[..] else {
        panic!("one template is shared");
    };
    let content = team.member.template_content(&shared.id).unwrap();
    assert!(!String::from_utf8(content.clone()).unwrap().contains("Dune"));
    let Bundle::Database(preset) = Bundle::parse(&content).unwrap() else {
        panic!("not a database");
    };
    assert_eq!(preset.name, "Books");
    assert_eq!(preset.views[0].columns, ["author"]);

    let database = page(window, cx)
        .unwrap()
        .read_with(cx, |page, cx| page.database().read(cx).shareable(cx))
        .unwrap();
    let templates = team.templates.clone();
    cx.spawn(async move |mut cx| {
        let database = database.await.unwrap();
        let (folder, preset) = (database.folder.clone(), database.preset(true));
        let shared = templates.update(&mut cx, |templates, cx| {
            let draft = Arc::new(Draft::of_database(preset).unwrap());
            templates.share_draft(ShareKey::Database(folder), draft, Reach::Team(None), cx)
        });
        shared.await.unwrap();
    })
    .detach();
    until("the examples", cx, |_| {
        let content = team.member.template_content(&shared.id).unwrap();
        String::from_utf8(content)
            .unwrap()
            .contains("private thoughts")
    });
    assert_eq!(team.shared().len(), 1);

    window.update(cx, |workspace, _, cx| {
        let (from, to) = (vault_path("Books"), vault_path("Novels"));
        let moved = workspace
            .vault()
            .clone()
            .update(cx, |vault, cx| vault.rename(from, to, cx));
        moved.detach();
    });
    let key = ShareKey::Database(vault_path("Novels"));
    until("the share of the moved folder", cx, |cx| {
        team.templates
            .read_with(cx, |templates, _| templates.share_of(&key).is_some())
    });
}
