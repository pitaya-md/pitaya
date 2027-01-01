/// What the full-text search keeps of a note.
pub fn search_document(note: &vault::Note) -> search::Document {
    let parsed = markdown::Document::parse(&note.text);
    let parsed = parsed.inspect_err(|error| log::debug!("{}: {error}", note.path));
    let parsed = parsed.ok();
    let frontmatter = parsed.as_ref().and_then(markdown::Document::frontmatter);
    let properties = frontmatter.and_then(|frontmatter| frontmatter.properties().ok());
    search::Document {
        id: note.path.as_str().to_owned(),
        title: note.path.split_extension().0.to_owned(),
        path: note.path.as_str().to_owned(),
        body: note.text[frontmatter.map_or(0, |frontmatter| frontmatter.range().end)..].to_owned(),
        tags: parsed
            .as_ref()
            .map(|parsed| parsed.tag_names(&note.text))
            .unwrap_or_default(),
        properties: properties.into_iter().flatten().flat_map(texts).collect(),
        modified: note.stamp.modified,
    }
}

fn texts(property: &markdown::Property) -> Vec<(String, String)> {
    let values = match &property.value {
        markdown::Value::List(items) => items.as_slice(),
        value => std::slice::from_ref(value),
    };
    let texts = values.iter().map(|value| value.to_text().into_owned());
    texts.map(|text| (property.key.clone(), text)).collect()
}
