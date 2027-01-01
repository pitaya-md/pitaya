#![allow(clippy::unwrap_used)]

use std::{fs, iter, time::UNIX_EPOCH};

use graph::{Around, Filters, Forces, Graph, Layout, Node, NodeKind, Place};
use notes_index::{Index, Snapshot};
use pretty_assertions::assert_eq;
use search::{CancelToken, Document, Filter};
use tempfile::TempDir;
use vault::Vault;

struct Notes {
    _folder: TempDir,
    files: vault::Snapshot,
    notes: Snapshot,
    words: search::Snapshot,
}

const FILES: [(&str, &str); 6] = [
    (
        "Plan.md",
        "#work #home\n[[Ideas]] [[ideas|again]] [[Plan]] ![[photo.png]]",
    ),
    ("Ideas.md", "[[Plan]] [[Not Yet]] #work/new"),
    ("Hidden/Secret.md", "[[Plan]] [[Another Secret]] #secret"),
    ("Alone.md", "nothing, see [[Secret]]"),
    ("photo.png", ""),
    ("unused.pdf", ""),
];

impl Notes {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("Hidden")).unwrap();
        for (path, text) in FILES {
            fs::write(folder.path().join(path), text).unwrap();
        }
        let (vault, _) = Vault::open(folder.path()).unwrap();
        let files = vault.snapshot();
        let mut index = Index::open(vault, &files).unwrap();
        while index.read_batch() {}
        let mut words = search::Index::new();
        let notes = FILES.iter().filter(|(path, _)| path.ends_with(".md"));
        words.insert(notes.map(|(path, text)| Document {
            id: (*path).to_owned(),
            title: (*path).to_owned(),
            path: (*path).to_owned(),
            body: (*text).to_owned(),
            tags: Vec::new(),
            properties: Vec::new(),
            modified: UNIX_EPOCH,
        }));
        Self {
            _folder: folder,
            files,
            notes: index.snapshot(),
            words: words.snapshot(),
        }
    }

    /// The graph without the files in `Hidden`.
    fn graph(&self) -> Graph {
        let files = self.files.entries();
        let files = files.filter(|entry| !entry.path().as_str().starts_with("Hidden"));
        Graph::read(files, &self.notes).with_missing(&self.notes)
    }

    fn filtered(&self, search: &str, filters: Filters) -> Graph {
        let search = Filter::parse(search).unwrap();
        let search = search
            .prepare(&self.words, &[], |_| None, &CancelToken::new())
            .unwrap();
        let filters = Filters {
            search: Some(search),
            ..filters
        };
        self.graph().filtered(&filters, &self.notes)
    }
}

fn names(graph: &Graph) -> Vec<&str> {
    let mut names: Vec<_> = graph.nodes().iter().map(|node| &*node.name).collect();
    names.sort_unstable();
    names
}

fn links(graph: &Graph) -> Vec<(&str, &str)> {
    let name = |place: u32| &*graph.nodes()[place as usize].name;
    let links = graph.links().iter();
    let mut links: Vec<_> = links.map(|link| (name(link.from), name(link.to))).collect();
    links.sort_unstable();
    links
}

const EVERYTHING: Filters = Filters {
    search: None,
    tags: true,
    attachments: true,
    missing: true,
    orphans: true,
    around: None,
};

#[test]
fn a_file_that_may_not_show_leaves_no_trace() {
    let graph = Notes::new().graph();
    assert_eq!(
        names(&graph),
        [
            "Alone.md",
            "Ideas.md",
            "Not Yet",
            "Plan.md",
            "home",
            "photo.png",
            "unused.pdf",
            "work",
            "work/new"
        ]
    );
    assert_eq!(
        links(&graph),
        [
            ("Ideas.md", "Not Yet"),
            ("Ideas.md", "Plan.md"),
            ("Ideas.md", "work/new"),
            ("Plan.md", "Ideas.md"),
            ("Plan.md", "home"),
            ("Plan.md", "photo.png"),
            ("Plan.md", "work"),
        ]
    );
}

#[test]
fn filters_leave_what_they_say() {
    let notes = Notes::new();
    let kept = |search: &str, filters: Filters| {
        let graph = notes.filtered(search, filters);
        names(&graph).join(" ")
    };
    let plain = Filters::default;
    assert_eq!(kept("", plain()), "Alone.md Ideas.md Not Yet Plan.md");
    let found = Filters {
        missing: false,
        orphans: false,
        ..plain()
    };
    assert_eq!(kept("", found.clone()), "Ideas.md Plan.md");
    assert_eq!(kept("-file:ideas", found), "");
    assert_eq!(kept("-file:ideas", plain()), "Alone.md Plan.md");
    assert_eq!(
        kept("tag:work", EVERYTHING),
        "Ideas.md Not Yet Plan.md work work/new"
    );
    assert_eq!(
        kept("-tag:work", EVERYTHING),
        "Alone.md photo.png unused.pdf"
    );
    assert_eq!(
        kept("file:.png OR nothing", EVERYTHING),
        "Alone.md photo.png"
    );
}

#[test]
fn a_layout_settles_with_links_near_their_length_and_keeps_known_places() {
    let graph = Notes::new().graph();
    let forces = Forces::default();
    let settle = |known: &dyn Fn(&Node) -> Option<Place>| {
        let mut layout = Layout::new(&graph, forces, known);
        let steps = iter::repeat_with(|| layout.step()).take(2_000).count();
        assert!(layout.is_settled(), "after {steps} steps");
        layout
    };
    let layout = settle(&|_| None);
    assert_eq!(layout.places(), settle(&|_| None).places());
    for (place, node) in layout.places().iter().zip(graph.nodes()) {
        assert!(place.x.is_finite() && place.y.is_finite(), "{}", node.name);
    }
    for link in graph.links() {
        let [from, to] = [link.from, link.to].map(|place| layout.places()[place as usize]);
        let length = (from.x - to.x).hypot(from.y - to.y);
        assert!((60. ..600.).contains(&length), "{length}");
    }
    let known = |node: &Node| (node.kind != NodeKind::Missing).then_some(Place::new(70., 30.));
    let started = Layout::new(&graph, forces, known);
    for (place, node) in started.places().iter().zip(graph.nodes()) {
        let length = (place.x - 70.).hypot(place.y - 30.);
        assert_eq!(length > 0., node.kind == NodeKind::Missing);
        assert!(length < forces.distance);
    }
}

#[test]
fn a_new_node_hardly_moves_the_others() {
    let notes = Notes::new();
    let graph = notes.graph();
    let settle = |graph: &Graph, known: &dyn Fn(&Node) -> Option<Place>| {
        let mut layout = Layout::new(graph, Forces::default(), known);
        while !layout.is_settled() {
            layout.step();
        }
        layout
    };
    let before = notes.filtered("-file:ideas", EVERYTHING);
    let old = settle(&before, &|_| None);
    let place = |node: &Node| {
        let mut nodes = before.nodes().iter();
        let index = nodes.position(|old| (old.kind, &old.name) == (node.kind, &node.name))?;
        Some(old.places()[index])
    };
    let new = settle(&graph, &place);
    let moved = graph.nodes().iter().zip(new.places());
    let moved = moved.filter_map(|(node, new)| {
        let old = place(node)?;
        Some((new.x - old.x).hypot(new.y - old.y))
    });
    let most = moved.fold(0f32, f32::max);
    assert!(most < Forces::default().distance, "{most}");
}

#[test]
fn what_is_near_a_note_follows_the_links_that_were_asked_for() {
    let notes = Notes::new();
    let graph = notes.graph();
    let mut nodes = graph.nodes().iter();
    let center = nodes.position(|node| &*node.name == "Plan.md").unwrap() as u32;
    let near = |search: &str, depth, [incoming, outgoing, neighbors]: [bool; 3]| {
        let around = Some(Around {
            center,
            depth,
            incoming,
            outgoing,
            neighbors,
        });
        let filters = Filters {
            around,
            ..Filters::default()
        };
        let near = notes.filtered(search, filters);
        let links = links(&near);
        let links: Vec<_> = links.iter().map(|(a, b)| format!("{a}>{b}")).collect();
        (names(&near).join(" "), links.join(" "))
    };
    let shows = |names: &str, links: &str| (names.to_owned(), links.to_owned());
    let (there, back) = ("Plan.md>Ideas.md", "Ideas.md>Plan.md");
    assert_eq!(
        near("", 1, [true, false, false]),
        shows("Ideas.md Plan.md", back)
    );
    assert_eq!(
        near("", 1, [false, true, false]),
        shows("Ideas.md Plan.md", there)
    );
    assert_eq!(
        near("", 1, [false, true, true]),
        shows("Ideas.md Plan.md", &format!("{back} {there}"))
    );
    assert_eq!(
        near("", 2, [false, true, false]),
        shows(
            "Ideas.md Not Yet Plan.md",
            &format!("Ideas.md>Not Yet {there}")
        )
    );
    assert_eq!(near("", 5, [false; 3]), shows("Plan.md", ""));
    assert_eq!(near("file:alone", 5, [true; 3]), shows("Plan.md", ""));
}
