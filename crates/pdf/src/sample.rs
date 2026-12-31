//! Small files for tests.

/// What is on a page of 300 by 200 points: its drawing instructions, with the font `/F`, and its
/// annotations.
#[derive(Clone, Copy, Default)]
pub struct SamplePage<'a> {
    pub content: &'a str,
    pub annotations: &'a str,
    pub rotation: u16,
}

/// A page with the text `Behind a lock`, which the password `pitaya` opens.
pub const LOCKED: &[u8] = include_bytes!("../fixtures/locked.pdf");

/// A file with these pages. The name `end` leads to the last one, 50 points below its top.
pub fn sample(pages: &[SamplePage]) -> String {
    sample_with_outline(pages, &[])
}

/// The objects of the outline come after those of the pages, which are 4 and 5 for the first page, 6
/// and 7 for the next one. Its root is the first of them.
pub fn sample_with_outline(pages: &[SamplePage], outline: &[&str]) -> String {
    let first = 4;
    let ids = (0..pages.len()).map(|index| first + 2 * index);
    let kids: Vec<_> = ids.clone().map(|id| format!("{id} 0 R")).collect();
    let last = kids.last().map_or("null", String::as_str);
    let root = match outline {
        [] => String::new(),
        _ => format!("/Outlines {} 0 R", first + 2 * pages.len()),
    };
    let mut objects = vec![
        format!(
            "<</Type/Catalog/Pages 2 0 R{root}/Names<</Dests<</Names[(end)[{last}/XYZ 0 150 0]]>>>>>>"
        ),
        format!(
            "<</Type/Pages/Count {}/Kids[{}]/MediaBox[0 0 300 200]>>",
            pages.len(),
            kids.join(" ")
        ),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned(),
    ];
    for (page, id) in pages.iter().zip(ids) {
        objects.push(format!(
            "<</Type/Page/Parent 2 0 R/Rotate {}/Contents {} 0 R/Annots[{}]\
             /Resources<</Font<</F 3 0 R>>>>>>",
            page.rotation,
            id + 1,
            page.annotations
        ));
        let content = page.content;
        objects.push(format!(
            "<</Length {}>>stream\n{content}\nendstream",
            content.len()
        ));
    }
    objects.extend(outline.iter().map(|object| (*object).to_owned()));
    let mut file = String::from("%PDF-1.7\n");
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (index, object) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", file.len());
        file += &format!("{} 0 obj\n{object}\nendobj\n", index + 1);
    }
    let (size, start) = (objects.len() + 1, file.len());
    file + &table + &format!("trailer<</Size {size}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF")
}
