use drawing::{
    Drawing, Edit, Figure, NotPasted, NotPicture, Picture, Place, Sheet, Style, StyleChange,
    new_drawing,
};
use pretty_assertions::assert_eq;
use std::{collections::HashSet, io::Cursor};

const NOW: &str = "2026-01-02T00:00:00.000Z";
/// What another app wrote, with a number that would not come back the same, spaces, and an element
/// that this version does not know.
const NOTE: &str = r##"{"engine":"excalidraw", "schema":"cortex.drawing","version":1,"id":"d","title":"Plan","updatedAt":"old","later":[1, 2],"scene":{"files":{},"elements":[{"type":"rectangle","id":"box","x":0.10000000000000003,"y":0,"width":100,"height":50,"strokeColor":"#1e1e1e","version":3,"mine":{"a": 1.0}},{"type":"new thing","id":"n"},{"type":"text","id":"label","x":30,"y":15,"width":40,"height":25,"text":"Hi","fontSize":20,"containerId":"box"},{"type":"arrow","id":"arrow","x":100,"y":25,"width":100,"height":0,"points":[[0,0],[100,0]],"startBinding":{"elementId":"box"}}],"appState":{"viewBackgroundColor":"#ffffff"}}}"##;

fn ids(ids: &[&str]) -> HashSet<String> {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

fn width(text: &str, _: &drawing::Font) -> f64 {
    text.len() as f64 * 10.
}

fn ends(sheet: &Sheet) -> [(f64, f64); 2] {
    let points = sheet.points("arrow").expect("an arrow");
    points.try_into().expect("a straight one")
}

fn apply(content: &str, edits: Vec<Edit>) -> String {
    let mut content = content.to_owned();
    for (range, new) in edits.into_iter().rev() {
        content.replace_range(range, &new);
    }
    content
}

#[test]
fn a_change_leaves_the_rest_to_the_letter() {
    let sheet = Sheet::parse(NOTE).unwrap();
    assert!(sheet.edits(NOTE, NOW).unwrap().is_empty());
    let lines = NOTE.replace(r#","y":0,"#, ",\n\"y\":0,");
    let spaces = lines.replace('\n', " ");
    assert!(
        Sheet::parse(&lines)
            .unwrap()
            .is_same(&Sheet::parse(&spaces).unwrap())
    );

    let changed = sheet.moved(&ids(&["label"]), (5., 0.));
    let written = apply(NOTE, changed.edits(NOTE, NOW).unwrap());
    assert!(written.contains(r#""x":0.10000000000000003,"#));
    assert!(written.contains(r#""later":[1, 2]"#) && written.contains(r#""mine":{"a": 1.0}"#));
    assert!(written.contains(r#"{"type":"new thing","id":"n"}"#) && written.contains(NOW));
    let again = Sheet::parse(&written).unwrap();
    assert!(again.is_same(&changed));
    assert_eq!(again.text("label").unwrap().at, (35., 15.));

    let box_ = again.restyled(&ids(&["box"]), &StyleChange::StrokeWidth(4.), width);
    let written = apply(&written, box_.edits(&written, NOW).unwrap());
    assert!(written.contains(r#""mine":{"a":1.0}"#) && written.contains(r#""version":4"#));
}

#[test]
fn a_shape_takes_its_text_and_arrows_along() {
    let sheet = Sheet::parse(NOTE).unwrap();
    let together = sheet.together(&ids(&["box"]));
    assert_eq!(together, ids(&["box", "label"]));
    let moved = sheet.moved(&together, (0., 10.));
    assert_eq!(moved.text("label").unwrap().at, (30., 25.));
    assert_eq!(ends(&moved), [(100., 35.), (200., 25.)]);
    assert!(moved.without(&together).contains("arrow"));
}

#[test]
fn changes_from_two_places_come_together() {
    let before = Sheet::parse(NOTE).unwrap();
    let style = Style::default();
    let mine = before.without(&ids(&["arrow"])).with_figure(
        "mine",
        Figure::Ellipse,
        (0., 0.),
        (9., 9.),
        &style,
    );
    let theirs = before.moved(&ids(&["label"]), (1., 0.)).with_freehand(
        "theirs",
        &[(0., 0.), (5., 5.)],
        &style,
    );
    let both = mine.onto(&before, &theirs);
    assert!(both.contains("mine") && both.contains("theirs") && !both.contains("arrow"));
    assert_eq!(both.text("label").unwrap().at.0, 31.);
}

#[test]
fn a_new_drawing_holds_what_is_drawn() {
    let content = new_drawing("d", "Drawing", NOW);
    let style = Style::default();
    let sheet = Sheet::parse(&content)
        .unwrap()
        .with_figure("a", Figure::Arrow, (10., 10.), (50., 40.), &style)
        .with_text("t", (200., 200.), "One\n\"two\"", &style, width);
    let content = apply(&content, sheet.edits(&content, NOW).unwrap());
    assert!(Drawing::parse(&content).unwrap().to_svg().is_some());
    let sheet = Sheet::parse(&content).unwrap();
    assert_eq!(sheet.text("t").unwrap().text, "One\n\"two\"");
    assert_eq!(sheet.at((30., 25.), 3.), Some("a"));
    let empty = sheet.with_text("t", (0., 0.), " ", &style, width);
    assert!(!empty.contains("t"));
}

#[test]
fn elements_that_are_null_or_missing_are_written_once() {
    for scene in [r#"{"elements":null,"files":{}}"#, r#"{"files":{}}"#, "{}"] {
        let head = r#""schema":"cortex.drawing","version":1,"engine":"excalidraw","id":"d""#;
        let content = format!(r#"{{{head},"title":"","updatedAt":"","scene":{scene}}}"#);
        let sheet = Sheet::parse(&content).unwrap();
        let sheet = sheet.with_freehand("a", &[(0., 0.), (5., 5.)], &Style::default());
        let written = apply(&content, sheet.edits(&content, NOW).unwrap());
        assert_eq!(written.matches("elements").count(), 1, "{written}");
        assert!(Sheet::parse(&written).unwrap().contains("a"));
    }
}

fn two_boxes() -> Sheet {
    let style = Style::default();
    let sheet = Sheet::parse(&new_drawing("d", "", NOW)).expect("a new drawing");
    sheet
        .with_figure("a", Figure::Rectangle, (0., 0.), (100., 100.), &style)
        .with_figure("b", Figure::Ellipse, (300., 0.), (400., 100.), &style)
}

fn is_near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).hypot(a.1 - b.1) < 0.1
}

#[test]
fn text_inside_of_a_shape_gets_lines_that_fit_and_keeps_its_words() {
    let before = two_boxes();
    let words = "one two three four five six seven";
    let sheet = before
        .with_inner_text("t", "a", words, &Style::default())
        .arranged(&before, width);
    let text = |sheet: &Sheet| {
        let copy: serde_json::Value = serde_json::from_str(&sheet.copied(&ids(&["t"]))).unwrap();
        copy["elements"][0]["text"].as_str().unwrap().to_owned()
    };
    assert_eq!(text(&sheet), "one two\nthree\nfour five\nsix seven");
    assert_eq!(sheet.text("t").unwrap().text, words);
    assert_eq!(sheet.bounds(Some(&ids(&["a"]))), Some([0., 0., 100., 110.]));

    let both = sheet.together(&ids(&["a"]));
    let wide = sheet
        .fitted(&both, [0., 0., 100., 110.], [0., 0., 400., 110.], width)
        .arranged(&sheet, width);
    assert_eq!(text(&wide), words);
    assert_eq!(wide.middle("t"), Some((200., 55.)));

    // Some files have only the broken lines.
    let content = new_drawing("d", "", NOW);
    let content = apply(&content, sheet.edits(&content, NOW).unwrap());
    let content = content.replace(
        &format!(r#""originalText":"{words}""#),
        r#""originalText":"""#,
    );
    let old = Sheet::parse(&content).unwrap();
    let wide = old.fitted(&both, [0., 0., 100., 110.], [0., 0., 400., 110.], width);
    assert_eq!(text(&wide.arranged(&old, width)), text(&sheet));
}

#[test]
fn copies_are_on_their_own() {
    let before = two_boxes();
    let style = Style::default();
    let sheet = before
        .with_figure("arrow", Figure::Arrow, (90., 50.), (310., 50.), &style)
        .bound("arrow", [Some("a"), Some("b")])
        .with_inner_text("t", "a", "Hi", &style)
        .grouped(&ids(&["a", "t"]), "g")
        .arranged(&before, width);
    let mut count = 0;
    let mut new_id = || {
        count += 1;
        format!("new{count}")
    };
    let copy = sheet.copied(&ids(&["a", "t", "arrow"]));
    let (pasted, new) = sheet
        .pasted(&copy, Place::By((0., 500.)), &mut new_id)
        .unwrap();
    assert_eq!(new.len(), 3);
    assert!(pasted.without(&new).is_same(&sheet));
    let copy = pasted.copied(&new);
    for old in [r#""a""#, r#""b""#, r#""t""#, r#""g""#, r#""arrow","fill"#] {
        assert!(!copy.contains(old), "{old} in {copy}");
    }
    let mut paste = |text: &str| sheet.pasted(text, Place::At((0., 0.)), &mut new_id);
    for not_elements in ["words", "[]", r#"{"type":"other","elements":[]}"#] {
        assert_eq!(paste(not_elements).err(), Some(NotPasted::NotElements));
    }
    let elements =
        |elements: &str| format!(r#"{{"type":"excalidraw/clipboard","elements":{elements}}}"#);
    let picture = r#"[{"id":"p","type":"image","fileId":"f","x":0,"y":0}]"#;
    for nothing in [picture, "[]", "null", "[1]"] {
        assert_eq!(
            paste(&elements(nothing)).err(),
            Some(NotPasted::NothingFits)
        );
    }
    let same = r#"{"id":"same","type":"ellipse","x":0,"y":0}"#;
    let (_, new) = paste(&elements(&format!("[{same},{same}]"))).unwrap();
    assert_eq!(new.len(), 2);
    let many = elements(&format!("[{}]", vec![same; 5001].join(",")));
    assert_eq!(paste(&many).err(), Some(NotPasted::TooMany));
}

#[test]
fn a_frame_takes_what_is_inside_along_and_leaves_it_when_deleted() {
    let sheet = two_boxes().with_frame("f", (-10., -10.), (110., 110.));
    assert_eq!(sheet.with_framed(&ids(&["f"])), ids(&["f", "a"]));
    let left = sheet.deleted(&ids(&["f"]));
    assert!(left.contains("a") && left.with_framed(&ids(&["f"])) == ids(&["f"]));
    let outside = sheet.moved(&ids(&["a"]), (500., 0.)).framed(&ids(&["a"]));
    assert_eq!(outside.with_framed(&ids(&["f"])), ids(&["f"]));
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    let picture = image::RgbImage::from_fn(width, height, |x, y| [x as u8, y as u8, 9].into());
    picture
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("a PNG file");
    bytes.into_inner()
}

#[test]
fn a_picture_comes_into_the_note_and_leaves_it_with_its_last_image() {
    let other = r#""files":{"b":{"dataURL":"unused",  "n":1.0},"a":{"dataURL":"data:image/svg+xml;base64,AA"}}"#;
    let old = r#"{"type":"image","id":"old","fileId":"a","x":0,"y":0,"width":9,"height":9},"#;
    let note = NOTE.replace(r#""files":{}"#, other);
    let note = note.replace(r#""elements":["#, &format!(r#""elements":[{old}"#));
    let before = Sheet::parse(&note).unwrap();
    let picture = Picture::read(&png(30, 20)).unwrap();
    assert_eq!((picture.width, picture.height), (30, 20));
    let sheet = before.with_picture("new", &picture, [0., 0., 30., 20.], 7);
    let written = apply(&note, sheet.edits(&note, NOW).unwrap());
    assert!(written.contains(r#""b":{"dataURL":"unused",  "n":1.0}"#));
    let svg = Drawing::parse(&written).unwrap().to_svg().unwrap();
    assert!(svg.markup.contains("data:image/png;base64,"));

    // Going back takes the file out, and brings one back that this app cannot show.
    let undone = apply(&written, before.edits(&written, NOW).unwrap());
    assert!(!undone.contains("image/png") && undone.contains("image/svg+xml"));
    let without = before.without(&ids(&["old"]));
    let deleted = apply(&note, without.edits(&note, NOW).unwrap());
    assert!(!deleted.contains("image/svg+xml") && deleted.contains("unused"));
    let undone = apply(&deleted, before.edits(&deleted, NOW).unwrap());
    assert!(undone.contains("image/svg+xml") && Sheet::parse(&undone).unwrap().is_same(&before));

    // A change from elsewhere at the same time keeps the file.
    let theirs = before.moved(&ids(&["label"]), (1., 0.));
    let both = sheet.onto(&before, &theirs);
    let content = apply(&note, theirs.edits(&note, NOW).unwrap());
    let written = apply(&content, both.edits(&content, NOW).unwrap());
    assert!(written.contains("image/png"));

    for missing in [r#""files":{},"#, r#""files":null,"#, ""] {
        let note = NOTE.replace(r#""files":{},"#, missing);
        let sheet = Sheet::parse(&note).unwrap();
        let sheet = sheet.with_picture("new", &picture, [0., 0., 30., 20.], 7);
        let written = apply(&note, sheet.edits(&note, NOW).unwrap());
        assert!(written.contains("image/png"), "{missing}");
        assert!(Sheet::parse(&written).unwrap().is_same(&sheet), "{missing}");
    }
}

fn field(sheet: &Sheet, id: &str, name: &str) -> serde_json::Value {
    let note = apply(NOTE, sheet.edits(NOTE, NOW).expect("edits"));
    let note: serde_json::Value = serde_json::from_str(&note).expect("JSON");
    let elements = note["scene"]["elements"].as_array().expect("elements");
    elements.iter().find(|it| it["id"] == id).expect("it")[name].clone()
}

#[test]
fn a_picture_is_cropped_as_excalidraw_does_and_keeps_its_file() {
    let picture = Picture::read(&png(30, 20)).unwrap();
    let whole = [0., 0., 60., 40.];
    let sheet = Sheet::parse(NOTE).unwrap();
    let sheet = sheet.with_picture("new", &picture, whole, 7);
    let pixels = sheet.pixels_of("new").unwrap();
    assert_eq!(pixels, (30., 20.));
    let cropped = sheet.cropped("new", pixels, [20., 0., 60., 30.]);
    let crop = serde_json::json!({
        "x": 10.0, "y": 0.0, "width": 20.0, "height": 15.0, "naturalWidth": 30.0, "naturalHeight": 20.0,
    });
    assert_eq!(field(&cropped, "new", "crop"), crop);
    assert_eq!(cropped.straight("new").unwrap().0, [20., 0., 60., 30.]);
    assert_eq!(cropped.whole_picture("new"), Some(whole));
    let svg = cropped.picture(whole, false, |_| true).markup;
    assert!(svg.contains(r##"clip-path="url(#crop-0)"##) && svg.contains(r#"width="60.00""#));

    // It grows with the part that shows, and goes no further than the file.
    let area = [20., 0., 60., 30.];
    let larger = cropped.fitted(&ids(&["new"]), area, [20., 0., 100., 60.], width);
    assert_eq!(larger.whole_picture("new"), Some([-20., 0., 100., 80.]));
    let back = cropped.cropped("new", pixels, [-9., -9., 90., 90.]);
    assert!(field(&back, "new", "crop").is_null());
    assert_eq!(back.straight("new"), sheet.straight("new"));
    assert_eq!(
        cropped.uncropped(&ids(&["new"])).straight("new"),
        sheet.straight("new")
    );

    // What still shows of a turned picture stays where it was.
    let turned = sheet.rotated(&ids(&["new"]), (30., 20.), std::f64::consts::FRAC_PI_2);
    let part = turned.cropped("new", pixels, [0., 0., 30., 40.]);
    let [left, top, right, bottom] = part.bounds(Some(&ids(&["new"]))).unwrap();
    assert!(is_near((left, top), (10., -10.)) && is_near((right, bottom), (50., 20.)));
}

#[test]
fn a_copied_picture_comes_into_another_drawing() {
    let place = Place::By((0., 0.));
    let [one, other] = [30, 40].map(|width| {
        let picture = Picture::read(&png(width, 20)).unwrap();
        two_boxes().with_picture("same", &picture, [0., 0., 30., 20.], 7)
    });
    let mut count = 0;
    let mut new_id = || {
        count += 1;
        format!("new{count}")
    };
    let copy = one.copied(&ids(&["same"]));
    for (into, files) in [(two_boxes(), 1), (one, 1), (other, 2)] {
        let (pasted, new) = into.pasted(&copy, place, &mut new_id).unwrap();
        assert_eq!(new.len(), 1);
        let note = new_drawing("d", "Plan", "old");
        let written = apply(&note, pasted.edits(&note, NOW).unwrap());
        assert_eq!(written.matches("data:image/png").count(), files);
        let svg = Drawing::parse(&written).unwrap().to_svg().unwrap();
        let shown = svg.markup.matches("<image").count();
        assert_eq!(shown, if into.contains("same") { 2 } else { 1 });
    }
}

#[test]
fn a_picture_that_cannot_show_is_cut_and_pasted_to_the_letter() {
    let file =
        |content: &str| format!(r#"{{"id":"s", "dataURL":"data:image/svg+xml;base64,{content}"}}"#);
    let image = r#"{"type":"image","id":"i","fileId":"s","x":0,"y":0,"width":9,"height":9}"#;
    let drawing = |content: &str| {
        let note = new_drawing("d", "Plan", "old");
        let note = note.replace(
            r#""files":{}"#,
            &format!(r#""files":{{"s":{}}}"#, file(content)),
        );
        note.replace(r#""elements":[]"#, &format!(r#""elements":[{image}]"#))
    };
    let mut count = 0;
    let mut new_id = || {
        count += 1;
        format!("new{count}")
    };
    let (note, place) = (drawing("AA"), Place::By((0., 0.)));
    let sheet = Sheet::parse(&note).unwrap();
    let copy = sheet.copied(&ids(&["i"]));
    let cut = apply(
        &note,
        sheet.deleted(&ids(&["i"])).edits(&note, NOW).unwrap(),
    );
    assert!(!cut.contains("svg+xml"));
    let (pasted, _) = sheet
        .parse_again(&cut)
        .unwrap()
        .pasted(&copy, place, &mut new_id)
        .unwrap();
    let written = apply(&cut, pasted.edits(&cut, NOW).unwrap());
    assert!(written.contains(&file("AA")), "{written}");

    let other = drawing("BB");
    let (pasted, _) = Sheet::parse(&other)
        .unwrap()
        .pasted(&copy, place, &mut new_id)
        .unwrap();
    let written = apply(&other, pasted.edits(&other, NOW).unwrap());
    assert!(
        written.contains(&file("AA")) && written.contains(&file("BB")),
        "{written}"
    );
}

#[test]
fn a_picture_that_is_too_large_for_a_note_gets_smaller() {
    let picture = Picture::read(&png(3000, 1500)).unwrap();
    assert_eq!((picture.width, picture.height), (1440, 720));
    let refused = |bytes: &[u8]| Picture::read(bytes).unwrap_err();
    assert!(matches!(refused(b"words"), NotPicture::OtherKind));
    assert!(matches!(refused(&png(9, 9)[..20]), NotPicture::Broken(_)));
}

#[test]
fn links_and_locks_are_written_as_excalidraw_does() {
    let before = two_boxes();
    let sheet = before.with_link("a", " https://example.com ");
    let sheet = sheet.locked(&ids(&["b"]), true);
    let copy = sheet.copied(&ids(&["a", "b"]));
    assert!(copy.contains(r#""link":"https://example.com""#) && copy.contains(r#""locked":true"#));
    assert_eq!(sheet.ids().collect::<Vec<_>>(), ["a"]);
    assert_eq!(sheet.at((350., 0.), 5.), None);
    assert_eq!(sheet.locked_at((350., 0.), 5.), Some("b"));
    let with_text = sheet.with_inner_text("t", "b", "Hi", &Style::default());
    assert_eq!(with_text.unlocked(&ids(&["a", "b", "t"])), ids(&["a"]));
    let back = sheet.with_link("a", " ").locked(&sheet.locked_ids(), false);
    assert_eq!((back.link("a"), back.locked_ids().len()), (None, 0));
}

/// Drawn in Excalidraw 0.18.1: `moved` has a part that somebody moved, `plain` ends at two shapes,
/// and `free` at none.
const RIGHT_ANGLES: &str = include_str!("files/right-angles.json");

/// An element as it comes to the note, after checks that hold for every arrow with right angles.
fn written(sheet: &Sheet, id: &str) -> serde_json::Value {
    let note = apply(RIGHT_ANGLES, sheet.edits(RIGHT_ANGLES, NOW).expect("edits"));
    let note: serde_json::Value = serde_json::from_str(&note).expect("JSON");
    let elements = note["scene"]["elements"].as_array().expect("elements");
    let element = elements.iter().find(|it| it["id"] == id).expect("it");
    let points: Vec<(f64, f64)> =
        serde_json::from_value(element["points"].clone()).expect("points");
    let is_across: Vec<_> = points
        .windows(2)
        .map(|part| {
            let (dx, dy) = (part[1].0 - part[0].0, part[1].1 - part[0].1);
            assert!(dx.abs() < 1. || dy.abs() < 1., "{id}: {points:?}");
            dx.abs() > dy.abs()
        })
        .collect();
    assert!(
        is_across.windows(2).all(|two| two[0] != two[1]),
        "{points:?}"
    );
    for segment in element["fixedSegments"].as_array().into_iter().flatten() {
        let index = segment["index"].as_u64().expect("an index") as usize;
        assert!(index > 1 && index + 1 < points.len(), "{element}");
        assert_eq!(segment["start"], element["points"][index - 1]);
        assert_eq!(segment["end"], element["points"][index]);
    }
    element.clone()
}

#[test]
fn an_arrow_with_right_angles_follows_its_shapes_and_keeps_what_was_moved() {
    let sheet = Sheet::parse(RIGHT_ANGLES).unwrap();
    let red = sheet.restyled(&ids(&["round"]), &StyleChange::Stroke("red".into()), width);
    let red = red.arranged(&sheet, width);
    assert_eq!(red.changed_from(&sheet), ids(&["round"]));

    let old = written(&sheet, "moved");
    let line = sheet.parts("moved")[1];
    assert!(line.is_fixed);
    let down = sheet.moved(&ids(&["round"]), (40., 30.));
    let down = down.arranged(&sheet, width);
    assert_eq!(down.changed_from(&sheet), ids(&["round", "moved", "plain"]));
    let new = written(&down, "moved");
    for (name, value) in old.as_object().unwrap() {
        let changes = [
            "points",
            "width",
            "height",
            "x",
            "y",
            "version",
            "versionNonce",
            "fixedSegments",
        ];
        assert!(
            changes.contains(&name.as_str()) || new[name] == *value,
            "{name}"
        );
    }
    let part = down.parts("moved")[1];
    assert!(part.is_fixed && (part.middle.0 - line.middle.0).abs() < 0.02);
    let (before, after) = (
        sheet.points("moved").unwrap(),
        down.points("moved").unwrap(),
    );
    assert!(is_near(after[0], before[0]));
    assert!(is_near(after[1], (before[1].0 + 40., before[1].1 + 30.)));

    // Behind the part that stays, the arrow goes around.
    let behind = sheet.moved(&ids(&["round"]), (-560., 0.));
    let behind = behind.arranged(&sheet, width);
    written(&behind, "moved");
    let mut parts = behind.parts("moved").into_iter();
    assert!(parts.any(|part| part.is_fixed && (part.middle.0 - line.middle.0).abs() < 0.02));

    let free = down.with_free_part("moved", 1).arranged(&down, width);
    assert!(written(&free, "moved")["fixedSegments"].is_null());
}

#[test]
fn an_arrow_with_right_angles_that_nobody_would_draw_stays_as_it_is() {
    let steps: Vec<_> = (0..5_000)
        .map(|step| [f64::from(step / 2 * 10), f64::from((step + 1) / 2 * 10)])
        .collect();
    let part = serde_json::json!([{ "index": 3, "start": steps[2], "end": steps[3] }]);
    let huge = serde_json::json!([[0, 0], [1e300, 0], [1e300, 1e300]]);
    for (points, fixed) in [
        (serde_json::json!(steps), part),
        (huge, serde_json::Value::Null),
    ] {
        let mut note: serde_json::Value = serde_json::from_str(RIGHT_ANGLES).unwrap();
        let elements = note["scene"]["elements"].as_array_mut().unwrap();
        let arrow = elements.iter_mut().find(|it| it["id"] == "moved").unwrap();
        arrow["points"] = points;
        arrow["fixedSegments"] = fixed;
        let sheet = Sheet::parse(&note.to_string()).unwrap();
        let shape = sheet.moved(&ids(&["round"]), (40., 30.));
        let shape = shape.arranged(&sheet, width);
        assert_eq!(shape.changed_from(&sheet), ids(&["round", "plain"]));
        let pulled = [
            sheet.with_point("moved", 1, (50., 50.)),
            sheet.with_part("moved", 1, (50., 50.)),
        ];
        assert!(pulled.iter().all(|pulled| pulled.is_same(&sheet)));
    }
}

#[test]
fn a_drawing_gets_another_title_and_nothing_else_changes() {
    let sheet = Sheet::parse(NOTE).unwrap();
    let named = sheet.with_title(" The \"new\" plan ");
    let written = apply(NOTE, named.edits(NOTE, NOW).unwrap());
    let expected = NOTE
        .replace(r#""Plan""#, r#""The \"new\" plan""#)
        .replace(r#""old""#, &format!("\"{NOW}\""));
    assert_eq!(written, expected);

    // Someone else moves a shape at the same time.
    let moved = sheet.moved(&ids(&["box"]), (5., 0.));
    for joined in [named.onto(&sheet, &moved), moved.onto(&sheet, &named)] {
        assert_eq!(joined.title(), r#"The "new" plan"#);
        assert_eq!(joined.changed_from(&sheet), ids(&["box", "arrow"]));
    }
    let nameless = NOTE.replace(r#""title":"Plan","#, "");
    let sheet = Sheet::parse(&nameless).unwrap();
    assert!(sheet.edits(&nameless, NOW).unwrap().is_empty());
    let edits = sheet.with_title("Plan").edits(&nameless, NOW).unwrap();
    let written = apply(&nameless, edits);
    assert_eq!(Sheet::parse(&written).unwrap().title(), "Plan");
}
