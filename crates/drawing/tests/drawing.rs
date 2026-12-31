use base64ct::{Base64, Encoding};
use drawing::{Drawing, Error};
use image::{ImageFormat, Rgb, RgbImage};
use std::io::Cursor;

fn note(title: &str, elements: &str, files: &str) -> String {
    format!(
        r##"{{"schema":"pitaya.drawing","version":1,"engine":"excalidraw","id":"a","title":"{title}",
        "updatedAt":"2026-01-01T00:00:00.000Z","scene":{{"type":"excalidraw","version":2,
        "source":"pitaya","elements":[{elements}],"appState":{{"viewBackgroundColor":"#ffffff"}},
        "files":{{{files}}}}}}}"##
    )
}

fn markup(elements: &str, files: &str) -> String {
    let drawing = Drawing::parse(&note("", elements, files)).expect("a drawing");
    drawing.to_svg().map(|svg| svg.markup).unwrap_or_default()
}

#[test]
fn the_format_of_the_other_apps_is_read() {
    let element = |kind: &str| {
        format!(
            r##"{{"id":"{kind}","type":"{kind}","x":0,"y":0,"width":100,"height":50,"angle":0,
            "strokeColor":"#1e1e1e","backgroundColor":"#ffc9c9","fillStyle":"hachure",
            "strokeWidth":2,"strokeStyle":"solid","roughness":1,"opacity":100,"groupIds":[],
            "frameId":null,"roundness":{{"type":3}},"seed":7,"version":1,"isDeleted":false,
            "points":[[0,0],[100,50]],"startArrowhead":null,"endArrowhead":"arrow","text":"a < b",
            "fontSize":20,"fontFamily":5,"textAlign":"left","containerId":null,"lineHeight":1.25,
            "pressures":[],"fileId":null,"name":null}}"##
        )
    };
    for kind in [
        "rectangle",
        "diamond",
        "ellipse",
        "line",
        "arrow",
        "freedraw",
        "text",
        "image",
        "frame",
    ] {
        let drawing = Drawing::parse(&note("Plan", &element(kind), "")).unwrap();
        assert_eq!((drawing.title.as_str(), drawing.id.as_str()), ("Plan", "a"));
        assert!(!drawing.is_empty(), "{kind}");
        assert_eq!(drawing.to_svg(), drawing.to_svg(), "{kind}");
    }
    let mixed = format!(r#"{},{{"type":"new"}},{{"x":1}}"#, element("ellipse"));
    assert!(markup(&mixed, "").contains("<path"));
    assert!(
        Drawing::parse(&note("", "", ""))
            .unwrap()
            .to_svg()
            .is_none()
    );
}

#[test]
fn what_is_no_drawing_is_refused() {
    assert!(matches!(Drawing::parse("{"), Err(Error::Json(_))));
    let newer = note("", "", "").replace(r#""version":1"#, r#""version":2"#);
    assert!(matches!(Drawing::parse(&newer), Err(Error::Unsupported)));
}

#[test]
fn a_drawing_cannot_reach_files_or_add_markup() {
    let shape = r##"{"id":"i","type":"image","x":0,"y":0,"width":9,"height":9,"fileId":"f"}"##;
    for address in [
        "/etc/passwd",
        "file:///etc/passwd",
        "https://example.com/a.png",
        "data:image/svg+xml;base64,AAAA",
    ] {
        let files = format!(r#""f":{{"dataURL":"{address}"}}"#);
        assert!(!markup(shape, &files).contains("<image"), "{address}");
    }
    let inside = r#""f":{"dataURL":"data:image/png;base64,AA\"/><script/>"}"#;
    let text = r##"{"id":"t","type":"text","x":0,"y":0,"width":9,"height":9,"text":"</text><image/>",
        "strokeColor":"red"}"##;
    let color = r##"{"id":"r","type":"rectangle","x":0,"y":0,"width":9,"height":9,
        "strokeColor":"\"/><image/>","backgroundColor":"url(#x)"}"##;
    let markup = markup(&format!("{shape},{text},{color}"), inside);
    assert!(!markup.contains("<script") && !markup.contains("<image/>"));
    assert!(!markup.contains("url("));
}

#[test]
fn a_hostile_drawing_stays_cheap_and_readable() {
    let picture = r##"{"id":"i","type":"image","x":0,"y":0,"width":9,"height":9,"fileId":"f"}"##;
    let file = |content: &str| format!(r#""f":{{"dataURL":"data:image/png;base64,{content}"}}"#);
    let small = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==";
    let huge = "iVBORw0KGgoAAAANSUhEUgAA6mAAAOpgCAAAAACluSqeAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==";
    assert!(markup(picture, &file(small)).contains("<image"));
    assert!(!markup(picture, &file(huge)).contains("<image"));

    let points: Vec<_> = (0..20_000)
        .map(|index| format!("[{},{}]", index % 200, index % 2 * 5000))
        .chain(["[0,0]".to_owned()])
        .collect();
    let scribble = format!(
        r##"{{"id":"s","type":"freedraw","x":0,"y":0,"points":[{}],"strokeWidth":0.5,
        "strokeColor":"red","backgroundColor":"blue","fillStyle":"cross-hatch"}}"##,
        points.join(",")
    );
    let scribbles = [scribble.as_str(); 5].join(",");
    assert!(markup(&scribbles, "").len() < 20_000_000);

    let text = r##"{"id":"t","type":"text","x":0,"y":0,"text":"a\u000bb","strokeColor":"red"}"##;
    assert!(markup(text, "").contains(">ab</text>"));
}

#[test]
fn a_picture_shown_many_times_does_not_take_all_memory() {
    let element = |id: usize| {
        format!(r#"{{"id":"{id}","type":"image","x":0,"y":0,"width":9,"height":9,"fileId":"f"}}"#)
    };
    let elements: Vec<_> = (0..60).map(element).collect();
    let start =
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJg";
    let data = start.to_owned() + &"A".repeat(4 * 1024 * 1024);
    let file = format!(r#""f":{{"dataURL":"data:image/png;base64,{data}"}}"#);
    let markup = markup(&elements.join(","), &file);
    assert!(markup.len() < 101 * 1024 * 1024);
    assert!((1..60).contains(&markup.matches("<image").count()));
}

/// A JPEG that says how the camera was held.
fn held(jpeg: &[u8], orientation: u8) -> Vec<u8> {
    let exif = b"\xff\xe1\x00\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0";
    let rest = [orientation, 0, 0, 0, 0, 0, 0, 0];
    [&jpeg[..2], exif, &rest, &jpeg[2..]].concat()
}

#[test]
fn what_is_cropped_away_does_not_leave_the_note() {
    let picture = RgbImage::from_fn(64, 32, |x, y| match (8..24).contains(&x) && y >= 16 {
        true => Rgb([0, 0, 200]),
        false => Rgb([200, 0, 0]),
    });
    let file = |format: ImageFormat| {
        let mut bytes = Cursor::new(Vec::new());
        picture.write_to(&mut bytes, format).expect("a file");
        bytes.into_inner()
    };
    let for_others = |kind: &str, bytes: &[u8], crop: [u32; 6]| {
        let [x, y, width, height, wide, high] = crop;
        let element = format!(
            r##"{{"id":"i","type":"image","x":100,"y":0,"width":32,"height":32,"fileId":"f",
            "scale":[-1,1],"crop":{{"x":{x},"y":{y},"width":{width},"height":{height},
            "naturalWidth":{wide},"naturalHeight":{high}}}}}"##
        );
        let content = Base64::encode_string(bytes);
        let file = format!(r#""f":{{"dataURL":"data:image/{kind};base64,{content}"}}"#);
        let drawing = Drawing::parse(&note("", &element, &file)).expect("a drawing");
        let svg = drawing.to_svg().expect("a picture");
        assert!(svg.markup.contains(&content));
        let svg = drawing.to_svg_for_others(|| true).expect("a picture");
        assert!(!svg.markup.contains(&content));
        svg.markup
    };
    let (png, jpeg) = (file(ImageFormat::Png), file(ImageFormat::Jpeg));
    let crop = [8, 16, 16, 16, 64, 32];
    for (kind, bytes) in [("png", &png), ("jpeg", &jpeg), ("jpeg", &held(&jpeg, 6))] {
        let markup = for_others(kind, bytes, crop);
        assert!(markup.contains(
            r#"translate(148.00 -32.00) scale(-1 1)" x="16.00" y="32.00" width="32.00" height="32.00""#
        ));
        let (_, sent) = markup.split_once(";base64,").unwrap();
        let sent = Base64::decode_vec(sent.split_once('"').unwrap().0).unwrap();
        let sent = image::load_from_memory(&sent).unwrap().to_rgb8();
        assert_eq!(sent.dimensions(), (16, 16));
        assert!(sent.pixels().all(|it| it[2] > 150 && it[0] < 50));
    }

    // Damaged, or cropped where the photo may have been the other way round.
    let turned = [0, 0, 16, 16, 32, 64];
    for (kind, bytes, crop) in [
        ("png", &png[..png.len() / 2], crop),
        ("jpeg", &held(&jpeg, 6), turned),
        ("jpeg", &held(&jpeg, 3), crop),
        ("jpeg", &jpeg, turned),
    ] {
        assert!(!for_others(kind, bytes, crop).contains("<image"));
    }
}

const SVG_ELEMENT: &str =
    r##"{"id":"i","type":"image","x":10,"y":20,"width":60,"height":30,"fileId":"f"}"##;

fn svg_file(svg: &str) -> String {
    let content = Base64::encode_string(svg.as_bytes());
    format!(r#""f":{{"dataURL":"data:image/svg+xml;base64,{content}"}}"#)
}

/// Only what an SVG draws gets into the picture, and the file stays as it was.
#[test]
fn an_svg_shows_without_anything_else_that_is_in_it() {
    let mut png = Cursor::new(Vec::new());
    let pixels = RgbImage::from_pixel(2, 2, Rgb([1, 2, 3]));
    pixels.write_to(&mut png, ImageFormat::Png).unwrap();
    let png = Base64::encode_string(png.get_ref());
    let here = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let svg = format!(
        r##"<!DOCTYPE svg [<!ENTITY tone "#00ff00">]>
        <svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
            viewBox="0 0 20 10" onload="alert(1)">
        <style>@import url("https://example.org/a.css"); .one {{ fill: #ff0000 }}
            @font-face {{ font-family: x; src: url(https://example.org/x.woff) }}</style>
        <script>alert(2)</script>
        <defs><linearGradient id="g"><stop stop-color="#0000ff"/></linearGradient></defs>
        <rect class="one" width="5" height="5" onclick="alert(3)"/>
        <rect style="fill:&tone;" width="4" height="5"/>
        <a xlink:href="https://example.org/link"><circle fill="url(#g)" r="3" cx="9" cy="5"/></a>
        <image href="https://example.org/b.png" width="5" height="5"/>
        <image href="{here}" width="5" height="5"/><image href="file://{here}" width="5" height="5"/>
        <image xlink:href="data:image/png;base64,{png}" width="2" height="2"/>
        <foreignObject><p xmlns="http://www.w3.org/1999/xhtml">inside</p></foreignObject>
        <text x="1" y="9" font-size="4">Hidden words</text></svg>"##
    );
    let shown = markup(SVG_ELEMENT, &svg_file(&svg));
    for part in [
        "#ff0000",
        "#00ff00",
        "#0000ff",
        "data:image/png",
        r#"viewBox="0 0 20 10""#,
    ] {
        assert!(shown.contains(part), "{part}: {shown}");
    }
    for part in [
        "example.org",
        "alert",
        "Cargo",
        "script",
        "words",
        "inside",
        "@",
    ] {
        assert!(!shown.contains(part), "{part}: {shown}");
    }

    let cropped = SVG_ELEMENT.replace(
        r#""fileId""#,
        r#""crop":{"x":0,"y":0,"width":10,"height":10,"naturalWidth":20,"naturalHeight":10},"fileId""#,
    );
    let drawing = Drawing::parse(&note("", &cropped, &svg_file(&svg))).unwrap();
    assert!(drawing.to_svg().unwrap().markup.contains("#ff0000"));
    let sent = drawing.to_svg_for_others(|| true).unwrap().markup;
    assert!(!sent.contains("#ff0000"), "{sent}");
}

/// A few lines of SVG can take more memory than a computer has.
#[test]
fn an_svg_that_takes_too_much_is_a_gray_area() {
    let within = |content: &str| {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9">{content}</svg>"#)
    };
    let mut uses = r#"<path id="u0" d="M0 0h1v1z"/>"#.to_owned();
    for step in 1..12 {
        let again = format!(r##"<use href="#u{}"/>"##, step - 1).repeat(10);
        uses.push_str(&format!(r#"<g id="u{step}">{again}</g>"#));
    }
    let line = "l1 1".repeat(20_000);
    let marks = format!(
        r##"<marker id="m"><path d="M0 0{line}"/></marker><path marker-mid="url(#m)" d="M0 0{line}"/>"##
    );
    let mut fills = r#"<path id="p0" d="M0 0h1v1z"/>"#.to_owned();
    for step in 1..12 {
        let again = format!(r##"<path fill="url(#p{})" d="M0 0h1v1z"/>"##, step - 1).repeat(10);
        fills.push_str(&format!(
            r#"<pattern id="p{step}" width="1" height="1">{again}</pattern>"#
        ));
    }
    fills.push_str(r##"<path fill="url(#p11)" d="M0 0h9v9z"/>"##);
    let deep = "<g>".repeat(200_000) + &"</g>".repeat(200_000);
    let huge = Base64::encode_string(include_bytes!("../../picture_limits/src/huge.png"));
    let huge = format!(r#"<image width="9" height="9" href="data:image/png;base64,{huge}"/>"#);
    for content in [uses, marks, fills, deep, huge] {
        let shown = markup(SVG_ELEMENT, &svg_file(&within(&content)));
        assert!(!shown.contains("viewBox=\"0 0 9 9\""), "{}", &content[..60]);
    }
    let arrow = r##"<marker id="m"><path fill="#ff0000" d="M0 0h1v1z"/></marker>
        <path marker-end="url(#m)" stroke="#000" d="M0 0L5 5"/>"##;
    let shown = markup(SVG_ELEMENT, &svg_file(&within(arrow)));
    assert!(shown.contains("#ff0000"), "{shown}");
}
