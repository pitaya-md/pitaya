use json_canvas::{Canvas, Color, Content, Preset, Side};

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
