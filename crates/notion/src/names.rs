const ID_LENGTH: usize = 32;

/// The id that Notion puts at the end of a name, after a space, and the name without it.
pub(crate) fn split_id(name: &str) -> (&str, Option<&str>) {
    let start = name.len().checked_sub(ID_LENGTH);
    let id = start.and_then(|start| Some((&name[..start.min(name.len())], name.get(start..)?)));
    match id {
        Some((before, id))
            if id.bytes().all(|byte| byte.is_ascii_hexdigit())
                && (before.is_empty() || before.ends_with(' ')) =>
        {
            (before.trim_end(), Some(id))
        }
        _ => (name, None),
    }
}
