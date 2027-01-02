#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use json_canvas::{Area, Canvas, Change, Color, Content, Preset, Side, edits};

const FILE: &str = r##"{
	"nodes":[
		{"id":"g","type":"group","x":-20,"y":-20,"width":700,"height":300,"label":"Plan","background":"a.png","backgroundStyle":"repeat"},
		{"id":"t","type":"text","text":"# Hi","x":0,"y":0,"width":250,"height":60,"color":"4","styleAttributes":{}},
		{"id":"f","type":"file","file":"Notes/Trip.md","subpath":"#Day 1","x":400,"y":0.5,"width":250,"height":200,"color":"#Ff0080"},
		{"id":"l","type":"link","url":"https://example.com","x":0,"y":400,"width":1e300,"height":-4},
		{"id":"n","type":"new","x":0,"y":0,"width":1,"height":1},
		{"id":"broken","type":"text","text":"no place"},
		7
	],
	"edges":[
		{"id":"1","fromNode":"t","fromSide":"right","toNode":"f","toSide":"left","label":"then"},
		{"id":"2","fromNode":"t","toNode":"l","fromEnd":"arrow","toEnd":"none"},
		{"id":"3","fromNode":"t","toNode":"broken"}
	],
	"metadata":{"version":"1.0-1.0"}
}"##;

#[test]
fn what_cannot_be_shown_takes_nothing_else_away() {
    let canvas: Canvas = FILE.parse().unwrap();
    let ids: Vec<_> = canvas.nodes.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(ids, ["g", "t", "f", "l", "n"]);
    assert_eq!(canvas.nodes[1].color, Some(Color::Preset(Preset::Green)));
    assert_eq!(canvas.nodes[2].color, Some(Color::Rgb([255, 0, 128])));
    let Content::File { path, subpath } = &canvas.nodes[2].content else {
        panic!("not a file");
    };
    assert_eq!(
        (path.as_str(), subpath.as_deref()),
        ("Notes/Trip.md", Some("Day 1"))
    );
    let link = canvas.nodes[3].area;
    assert_eq!((link.width, link.height), (1e6, 1.));
    assert_eq!(canvas.edges.len(), 2);

    let [first, second] = &canvas.edges[..] else {
        panic!("two edges");
    };
    assert!(!first.from.has_arrow && first.to.has_arrow);
    assert!(second.from.has_arrow && !second.to.has_arrow);
    let arrow = canvas.arrow(first);
    assert_eq!((arrow.from, arrow.to), ((250., 30.), (400., 100.5)));
    assert_eq!(
        canvas.arrow(second).from,
        Side::Bottom.of(&canvas.nodes[1].area)
    );
}

#[test]
fn an_empty_file_is_an_empty_canvas_and_a_broken_one_says_so() {
    for empty in ["", " \n", "{}"] {
        assert_eq!(empty.parse::<Canvas>().unwrap(), Canvas::default());
    }
    for broken in ["[]{", "{\"nodes\":[", "{\"nodes\":3}", "# A note"] {
        assert!(broken.parse::<Canvas>().is_err(), "{broken}");
    }
}

fn changed(source: &str, changes: &[Change]) -> String {
    let mut text = source.to_owned();
    for (range, new) in edits(source, changes).unwrap().into_iter().rev() {
        text.replace_range(range, &new);
    }
    text
}

fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
    Area {
        x,
        y,
        width,
        height,
    }
}

fn remove(id: &str) -> Change {
    Change::Remove { id: id.into() }
}

#[test]
fn a_change_leaves_the_rest_of_the_file_as_it_is() {
    let moved = Change::Place {
        id: "f".into(),
        area: area(-10.4, 0.5, 250., 300.),
    };
    let written = Change::Text {
        id: "t".into(),
        text: "A \"b\"\nc".into(),
    };
    let expected = FILE
        .replace(
            "\"x\":400,\"y\":0.5,\"width\":250,\"height\":200",
            "\"x\":-10,\"y\":0.5,\"width\":250,\"height\":300",
        )
        .replace("# Hi", "A \\\"b\\\"\\nc");
    assert_eq!(changed(FILE, &[moved, written]), expected);
    assert!(edits(FILE, &[remove("nobody")]).unwrap().is_empty());

    let without = |gone: &[&str]| {
        let lines = FILE
            .lines()
            .filter(|line| !gone.iter().any(|gone| line.contains(gone)));
        lines.collect::<Vec<_>>().join("\n")
    };
    let node = ["\"id\":\"f\"", "\"id\":\"1\""];
    assert_eq!(changed(FILE, &[remove("f")]), without(&node));
    let edges = changed(FILE, &[remove("2"), remove("3")]);
    let expected = without(&["\"id\":\"2\"", "\"id\":\"3\""]);
    assert_eq!(edges, expected.replace("\"then\"},", "\"then\"}"));
}

#[test]
fn what_is_new_goes_behind_the_rest_of_any_file() {
    let card = |id: &str| Change::AddText {
        id: id.into(),
        text: "New\n\"one\"".into(),
        area: area(0.4, 5., 250., 60.),
    };
    let arrow = Change::Connect {
        id: "arrow".into(),
        from: ("one".into(), Side::Right),
        to: ("two".into(), Side::Top),
    };
    let files = [
        "",
        " \n",
        "{}",
        "{ }",
        "{\"nodes\":[]}",
        "{\"mine\":{\"nodes\":[1]}}",
        "{\"edges\":[ ],\"nodes\":[\n]}",
        "{\"nodes\":[7]}",
        FILE,
    ];
    // Such a file does not open, and gets no second list.
    let broken = "{\"nodes\":null}";
    assert!(broken.parse::<Canvas>().is_err() && edits(broken, &[card("one")]).is_err());
    for file in files {
        let before: Canvas = file.parse().unwrap();
        let text = changed(file, &[card("one"), card("two"), arrow.clone()]);
        let after: Canvas = text
            .parse()
            .unwrap_or_else(|error| panic!("{error}: {text}"));
        let (nodes, edges) = (before.nodes.len(), before.edges.len());
        assert_eq!(after.nodes[..nodes], before.nodes, "{text}");
        assert_eq!(after.nodes.len(), nodes + 2);
        assert_eq!(
            after.nodes[nodes].content,
            Content::Text("New\n\"one\"".into())
        );
        assert_eq!(after.nodes[nodes].area, area(0., 5., 250., 60.));
        let edge = &after.edges[edges];
        assert_eq!((edge.from.node, edge.to.node), (nodes, nodes + 1));
        assert_eq!(
            (edge.from.side, edge.to.side),
            (Some(Side::Right), Some(Side::Top))
        );
        // Taking them away again leaves what was there.
        let text = changed(&text, &[remove("one"), remove("two")]);
        assert_eq!(text.parse::<Canvas>().unwrap(), before, "{text}");
        if file == FILE {
            assert_eq!(text, FILE);
        }
    }
}
