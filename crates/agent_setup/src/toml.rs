//! Changes one server in the settings of Codex and leaves the rest as it was, comments too.

use toml_edit::{Array, DocumentMut, Item, Table, value};

use crate::{Server, json::Changed};

const KEY: &str = "mcp_servers";

fn entry(server: &Server) -> String {
    let mut table = Table::new();
    let arguments: Array = server.arguments.iter().map(String::as_str).collect();
    table.insert("command", value(&server.command));
    table.insert("args", value(arguments));
    let mut servers = Table::new();
    servers.set_implicit(true);
    servers.insert(&server.name, Item::Table(table));
    let mut document = DocumentMut::new();
    document.insert(KEY, Item::Table(servers));
    document.to_string().trim().to_owned()
}

/// Whether the settings have exactly this server.
pub(crate) fn has(text: &str, server: &Server) -> bool {
    let found = text.parse::<DocumentMut>().ok();
    let found = found.and_then(|document| {
        let item = document.get(KEY)?.get(&server.name)?;
        let arguments = item
            .get("args")?
            .as_array()?
            .iter()
            .map(|word| word.as_str());
        let arguments: Option<Vec<_>> = arguments.collect();
        Some(item.get("command")?.as_str()? == server.command && arguments? == server.arguments)
    });
    found == Some(true)
}

/// Adds the server at the end, in place of one with the same name. Nothing when the text is not
/// valid, or has its servers in a way that cannot go on there.
pub(crate) fn add(text: &str, server: &Server) -> Option<Changed> {
    let (rest, removed) = match remove(text, &server.name) {
        Some(changed) => (changed.after, changed.removed),
        None => (text.to_owned(), String::new()),
    };
    rest.parse::<DocumentMut>().ok()?;
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let added = entry(server);
    let start = rest.trim_end_matches(['\n', '\r']);
    let present = rest[start.len()..].matches('\n').count();
    let missing = if start.is_empty() {
        0
    } else {
        2_usize.saturating_sub(present)
    };
    let (gap, lines) = (newline.repeat(missing), added.replace('\n', newline));
    let after = format!("{rest}{gap}{lines}{newline}");
    has(&after, server).then_some(Changed {
        after,
        removed,
        added,
    })
}

/// Takes out the lines of the server. Comments before and after them stay, because they may be about
/// something else. Nothing when the text is not valid or does not have the server as a table.
pub(crate) fn remove(text: &str, server: &str) -> Option<Changed> {
    let mut document = text.parse::<DocumentMut>().ok()?;
    let servers = document.get_mut(KEY)?.as_table_like_mut()?;
    servers.remove(server)?;

    let (own, parts) = (format!("[{KEY}.{server}]"), format!("[{KEY}.{server}."));
    let (mut after, mut removed) = (String::new(), String::new());
    let mut is_own = false;
    // Blank lines and comments go with what follows them.
    let mut undecided = String::new();
    for line in text.split_inclusive('\n') {
        let start = line.trim_start();
        if start.starts_with('[') {
            is_own = start.starts_with(&own) || start.starts_with(&parts);
            after.push_str(&std::mem::take(&mut undecided));
        }
        let is_plain = is_plain(line);
        match is_own {
            false => after.push_str(line),
            true if is_plain => undecided.push_str(line),
            true => {
                removed.push_str(&std::mem::take(&mut undecided));
                removed.push_str(line);
            }
        }
    }
    after.push_str(&undecided);
    let expected = document.to_string();
    let lines = |text: &str| -> Vec<String> {
        let lines = text.lines().filter(|line| !is_plain(line));
        lines.map(str::to_owned).collect()
    };
    (lines(&after) == lines(&expected)).then(|| Changed {
        after,
        removed: removed.trim_end().replace("\r\n", "\n"),
        added: String::new(),
    })
}

fn is_plain(line: &str) -> bool {
    let line = line.trim();
    line.is_empty() || line.starts_with('#')
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn server(vault: &str) -> Server {
        Server {
            name: "pitaya-notes".to_owned(),
            command: r"C:\Pitaya\pitaya.exe".to_owned(),
            arguments: ["mcp", "--vault", vault].map(str::to_owned).to_vec(),
        }
    }

    #[test]
    fn everything_else_in_the_file_stays() {
        let file = "# mine\nmodel = \"x\"   # why\n\n[mcp_servers.other]\ncommand = 'a'\nenv = { KEY = \"s3cret\" }\n\n[tui]\ntheme = \"b\" # last\n\n# the end\n";
        for file in [file.to_owned(), file.replace('\n', "\r\n"), String::new()] {
            let added = add(&file, &server("/notes")).unwrap();
            assert!(added.after.starts_with(&file));
            assert!(!added.added.contains("s3cret"));
            assert_eq!(
                add(&added.after, &server("/notes")).unwrap().after,
                added.after
            );
            let removed = remove(&added.after, "pitaya-notes").unwrap();
            assert_eq!(removed.after.trim_end(), file.trim_end());
            assert_eq!(removed.removed, added.added);
        }
        let ours = add("", &server("/notes")).unwrap().after;
        let parts = "[mcp_servers.pitaya-notes.tools]\na = 1\n";
        let next = "\n# about the next\n[tui]\ntheme = \"b\"\n";
        let removed = remove(&format!("{ours}{parts}{next}"), "pitaya-notes").unwrap();
        assert_eq!(removed.after, next);
    }

    #[test]
    fn a_file_that_cannot_take_it_is_refused() {
        for file in [
            "a = ",
            "mcp_servers = { other = { command = \"a\" } }",
            "mcp_servers = 1",
        ] {
            assert_eq!(add(file, &server("/notes")), None, "{file}");
        }
    }
}
