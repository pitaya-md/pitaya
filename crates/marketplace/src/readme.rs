use std::sync::LazyLock;

use regex::{Captures, Regex};
use url::Url;

use crate::{Listing, Repository, Web, WebError};

const MAX_README: u64 = 2 * 1024 * 1024;

/// The README of the version in the list. Its links lead to the web, because its files are not here.
/// `None` when it has none.
pub fn fetch_readme(web: &dyn Web, listing: &Listing) -> Result<Option<String>, WebError> {
    let (repository, tag) = (&listing.repository, &listing.tag);
    let address = format!("https://raw.githubusercontent.com/{repository}/{tag}/README.md");
    let Ok(address) = Url::parse(&address) else {
        return Ok(None);
    };
    match web.get(&address, MAX_README) {
        Ok(text) => {
            let text = String::from_utf8_lossy(&text);
            Ok(Some(with_whole_links(&text, repository, tag)))
        }
        Err(WebError::NotFound(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

#[expect(clippy::unwrap_used, reason = "a pattern that is part of the code")]
fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap()
}

fn with_whole_links(text: &str, repository: &Repository, tag: &str) -> String {
    static INLINE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r#"(!?)\[([^\]]*)\]\(\s*<?([^)\s>]+)>?(\s+"[^"]*")?\s*\)"#));
    static REFERENCE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?m)^([ \t]{0,3}\[[^\]]+\]:[ \t]*)<?([^\s>]+)>?"));
    static PICTURE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r#"(?i)(<img\b[^>]*?\ssrc=["'])([^"']+)"#));
    static WHOLE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)^(?:[a-z][a-z0-9+.-]*:|#|//)"));
    static PICTURE_FILE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?i)\.(?:png|jpe?g|gif|webp|avif|svg)(?:[?#].*)?$"));

    let whole = |target: &str, is_picture: bool| {
        if WHOLE.is_match(target) {
            return target.to_owned();
        }
        let path = target.trim_start_matches("./").trim_start_matches('/');
        if is_picture || PICTURE_FILE.is_match(path) {
            format!("https://raw.githubusercontent.com/{repository}/{tag}/{path}")
        } else {
            format!("https://github.com/{repository}/blob/{tag}/{path}")
        }
    };
    let text = INLINE.replace_all(text, |found: &Captures<'_>| {
        let title = found.get(4).map_or("", |title| title.as_str());
        let target = whole(&found[3], &found[1] == "!");
        format!("{}[{}]({target}{title})", &found[1], &found[2])
    });
    let text = REFERENCE.replace_all(&text, |found: &Captures<'_>| {
        format!("{}{}", &found[1], whole(&found[2], false))
    });
    let text = PICTURE.replace_all(&text, |found: &Captures<'_>| {
        format!("{}{}", &found[1], whole(&found[2], true))
    });
    text.into_owned()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn links_to_files_of_the_repository_lead_to_the_web() {
        let repository = Repository::parse("ana/calendar").unwrap();
        let whole = |text| with_whole_links(text, &repository, "v1.0.0");
        assert_eq!(
            whole("![A](./a.png \"A\") [b](docs/b.md) [c](#c) [d](https://d.dev)"),
            "![A](https://raw.githubusercontent.com/ana/calendar/v1.0.0/a.png \"A\") \
             [b](https://github.com/ana/calendar/blob/v1.0.0/docs/b.md) [c](#c) [d](https://d.dev)"
        );
        assert_eq!(
            whole("[a]: a.svg\n<img width=2 src='b'>"),
            "[a]: https://raw.githubusercontent.com/ana/calendar/v1.0.0/a.svg\n\
             <img width=2 src='https://raw.githubusercontent.com/ana/calendar/v1.0.0/b'>"
        );
    }
}
