//! The blocks of a page.

/// A block with what is right below it, without the blocks inside of it.
pub(crate) struct Block<'a> {
    /// The spaces or tabs before its bullet. Absent for text before the first bullet.
    pub indent: Option<&'a str>,
    pub lines: Vec<&'a str>,
    pub properties: Vec<(&'a str, &'a str)>,
}

/// Splits a page into blocks. Properties of the page are those of the first one.
pub(crate) fn blocks(text: &str) -> Vec<Block<'_>> {
    let mut blocks = vec![Block {
        indent: None,
        lines: Vec::new(),
        properties: Vec::new(),
    }];
    let mut fence: Option<&str> = None;
    let mut is_log = false;
    for line in text.lines() {
        let content = line.trim_start_matches([' ', '\t']);
        let indent = &line[..line.len() - content.len()];
        let bullet = content.strip_prefix('-');
        let bullet = bullet.filter(|rest| rest.is_empty() || rest.starts_with(' '));
        if let (Some(rest), None) = (bullet, fence) {
            is_log = false;
            blocks.push(Block {
                indent: Some(indent),
                lines: Vec::new(),
                properties: Vec::new(),
            });
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            fence = fence_of(rest);
            add(&mut blocks, rest, fence.is_some(), &mut is_log);
            continue;
        }
        let own = blocks.last().and_then(|block| block.indent);
        let inner = own.and_then(|own| line.strip_prefix(own)?.strip_prefix("  "));
        let line = match own {
            Some(_) => inner.unwrap_or(content),
            None => line,
        };
        let was_code = fence.is_some();
        match fence {
            Some(mark) if line.trim().starts_with(mark) => fence = None,
            Some(_) => {}
            None => fence = fence_of(line),
        }
        add(&mut blocks, line, was_code || fence.is_some(), &mut is_log);
    }
    blocks
}

fn fence_of(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let marks = [('`', "```"), ('~', "~~~")];
    marks.into_iter().find_map(|(mark, least)| {
        let length = line.len() - line.trim_start_matches(mark).len();
        // A line with the marks on both sides is code inside of a line.
        let is_open = line.starts_with(least) && !line[length..].contains(mark);
        is_open.then(|| &line[..length])
    })
}

fn add<'a>(blocks: &mut [Block<'a>], line: &'a str, is_code: bool, is_log: &mut bool) {
    let Some(block) = blocks.last_mut() else {
        return;
    };
    if is_code {
        return block.lines.push(line);
    }
    if *is_log {
        *is_log = line.trim() != ":END:";
        return;
    }
    if line.trim() == ":LOGBOOK:" {
        *is_log = true;
        block.properties.push((LOG, ""));
        return;
    }
    match property(line) {
        Some(property) => block.properties.push(property),
        None => block.lines.push(line),
    }
}

/// The name under which a block keeps that it has a log of times, which no property can have.
pub(crate) const LOG: &str = ":LOGBOOK:";

/// Reads a line such as `tags:: a, b`.
fn property(line: &str) -> Option<(&str, &str)> {
    let (name, value) = line.trim().split_once("::")?;
    let is_name = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '?' | '!');
    let is_value = value.is_empty() || value.starts_with(' ');
    (!name.is_empty() && name.chars().all(is_name) && is_value).then_some((name, value.trim()))
}
