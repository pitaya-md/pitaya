#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use pdf::{
    Error, Failure, Launch, LinkTarget, OutlineEntry, Reader, Rect,
    sample::{LOCKED, SamplePage, sample, sample_with_outline},
};
use pretty_assertions::assert_eq;
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const CHILD: &str = env!("CARGO_BIN_EXE_pdf_child");

fn child() -> Launch {
    Launch::program(CHILD.into(), [])
}

fn file(content: &str, annotations: &str) -> Vec<u8> {
    let first = SamplePage {
        content,
        annotations,
        rotation: 0,
    };
    let last = SamplePage {
        rotation: 90,
        ..SamplePage::default()
    };
    sample(&[first, last]).into_bytes()
}

fn open(text: &str, annotations: &str) -> Reader {
    Reader::open(&child(), file(text, annotations), "").unwrap()
}

#[test]
fn links_lead_to_pages_and_to_the_web_only() {
    let link = |action: &str| format!("<</Subtype/Link/Rect[10 20 60 40]{action}>>");
    let annotations = [
        link("/A<</S/URI/URI(https://pitaya.md)>>"),
        link("/A<</S/URI/URI(file:///etc/passwd)>>"),
        link("/A<</S/URI/URI(javascript:alert\\(1\\))>>"),
        link("/A<</S/Launch/F(run.command)>>"),
        link("/Dest(end)"),
        link("/Dest[7 /Fit]"),
    ];
    let page = open("", &annotations.concat()).text(0).unwrap();
    let web = "https://pitaya.md".to_owned().try_into().unwrap();
    let targets = page.links.iter().map(|link| link.target.clone());
    let end = LinkTarget::Page {
        index: 1,
        top: Some(0.),
    };
    assert_eq!(targets.collect::<Vec<_>>(), [LinkTarget::Web(web), end]);
    let Rect { top, bottom, .. } = page.links[0].bounds;
    assert_eq!((top, bottom), (160., 180.));
}

#[test]
fn the_outline_of_a_file_from_outside_ends_and_leads_to_pages_and_the_web_only() {
    let pages = [SamplePage::default(); 2];
    let outline = [
        "<</First 9 0 R>>",
        "<</Title(One \\203 \\223rst)/Dest(end)/First 10 0 R/Count 1/Next 11 0 R>>",
        "<</Title<FEFF00C10067007500610020D83CDF4A>/A<</S/Launch/F(run.command)>>/First 9 0 R>>",
        "<</Title(Two\nlines)/Dest[4 0 R/Fit]/First 12 0 R/Count -1/Next 10 0 R>>",
        "<</A<</S/URI/URI(javascript:alert\\(1\\))>>/Next 12 0 R>>",
    ];
    let file = sample_with_outline(&pages, &outline).into_bytes();
    let entries = Reader::open(&child(), file, "").unwrap().outline().unwrap();
    let entry = |title: &str, depth, is_open, page: Option<(usize, Option<f32>)>| OutlineEntry {
        title: title.to_owned(),
        depth,
        is_open,
        target: page.map(|(index, top)| LinkTarget::Page { index, top }),
    };
    let expected = [
        entry("One … ﬁrst", 0, true, Some((1, Some(50.)))),
        entry("Água 🍊", 1, false, None),
        entry("Two lines", 0, false, Some((0, None))),
        entry("", 1, false, None),
    ];
    assert_eq!(entries, expected);
}

#[test]
fn a_file_that_is_no_pdf_is_refused() {
    let opened = Reader::open(&child(), b"not a PDF".to_vec(), "");
    assert!(matches!(opened, Err(Error::Failed(Failure::Damaged))));
    let mut cut = file("", "");
    cut.truncate(60);
    assert!(Reader::open(&child(), cut, "").is_err());
}

#[test]
fn a_reader_that_takes_too_long_is_ended() {
    let mut launch = child();
    if let Launch::Program { patience, .. } = &mut launch {
        *patience = Duration::ZERO;
    }
    let opened = Reader::open(&launch, file("", ""), "");
    assert!(matches!(opened, Err(Error::TooSlow)));
}

#[test]
fn a_reader_that_needs_too_much_memory_ends() {
    let mut launch = child();
    if let Launch::Program { max_memory, .. } = &mut launch {
        *max_memory = 100 * 1024 * 1024;
    }
    let mut reader = Reader::open(&launch, file("", ""), "").unwrap();
    let page = reader.pages()[0];
    assert!(reader.draw(0, page.pixels(1.)).is_ok());
    let drawn = reader.draw(0, page.pixels(100.));
    assert!(matches!(drawn, Err(Error::Stopped)));
    assert!(matches!(reader.text(0), Err(Error::Stopped)));
}

#[test]
fn a_locked_file_opens_with_its_password_only() {
    let open = |password| Reader::open(&child(), LOCKED.to_vec(), password);
    for wrong in ["", "Pitaya"] {
        let failure = open(wrong).err();
        assert!(matches!(
            failure,
            Some(Error::Failed(Failure::NeedsPassword))
        ));
    }
    assert_eq!(
        open("pitaya").unwrap().text(0).unwrap().text,
        "Behind a lock"
    );
}

#[cfg(unix)]
#[test]
fn an_answer_that_makes_no_sense_is_refused() {
    let echo = Launch::program("/bin/sh".into(), ["-c".into(), "cat".into()]);
    let opened = Reader::open(&echo, file("", ""), "");
    assert!(matches!(opened, Err(Error::Nonsense)), "{:?}", opened.err());
}

#[test]
fn the_child_ends_when_its_pipe_closes() {
    assert!(Path::new(CHILD).exists());
    let mut child = Command::new(CHILD)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(&[1, 0, 0]).unwrap();
    assert!(child.try_wait().unwrap().is_none());
    drop(input);
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        assert!(start.elapsed() < Duration::from_secs(5), "it still runs");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_child_is_shut_in_before_a_file_comes() {
    let mut child = Command::new(CHILD)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let status = format!("/proc/{}/status", child.id());
    let start = Instant::now();
    while !std::fs::read_to_string(&status)
        .unwrap()
        .contains("\nSeccomp:\t2\n")
    {
        assert!(start.elapsed() < Duration::from_secs(5), "it is open");
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(child.stdin.take());
    child.wait().unwrap();
}

#[test]
fn an_exported_note_keeps_its_words_and_links() {
    let filler = "Words that fill the page.\n\n".repeat(40);
    let note = format!("Olá **ação** [site](https://a.example/b)\n\n{filler}## End\n\n[[#Trip]]");
    let page = export::read_page("Trip", &note, &[], &Default::default(), &mut |_| None).unwrap();
    let mut reader = Reader::open(
        &child(),
        export::pdf(&page, &export::Canceller::default()).unwrap(),
        "",
    )
    .unwrap();
    assert_eq!(reader.pages().len(), 2);
    let first = reader.text(0).unwrap();
    assert!(
        first
            .text
            .starts_with("Trip\nOlá ação site\nWords that fill")
    );
    let [link] = &first.links[..] else {
        panic!("one link on the first page");
    };
    assert!(
        matches!(&link.target, LinkTarget::Web(address) if address.as_str() == "https://a.example/b")
    );
}
