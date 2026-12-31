use std::sync::LazyLock;

use regex::{Captures, Regex};
use url::Url;

use crate::{Repository, Web, WebError};

const MAX_README: u64 = 2 * 1024 * 1024;
const BRANCHES: [&str; 2] = ["main", "master"];

/// The README of a repository. Its links lead to the web, because its files are not here. `None`
/// when it has none.
pub fn fetch_readme(web: &dyn Web, repository: &Repository) -> Result<Option<String>, WebError> {
    for branch in BRANCHES {
        let address = format!("https://raw.githubusercontent.com/{repository}/{branch}/README.md");
        let Ok(address) = Url::parse(&address) else {
            return Ok(None);
        };
        match web.get(&address, MAX_README) {
            Ok(text) => {
                let text = String::from_utf8_lossy(&text);
                return Ok(Some(with_whole_links(&text, repository, branch)));
            }
            Err(WebError::NotFound(_)) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

#[expect(clippy::unwrap_used, reason = "a pattern that is part of the code")]
fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap()
}

fn with_whole_links(text: &str, repository: &Repository, branch: &str) -> String {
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
            format!("https://raw.githubusercontent.com/{repository}/{branch}/{path}")
        } else {
            format!("https://github.com/{repository}/blob/{branch}/{path}")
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
        let whole = |text| with_whole_links(text, &repository, "main");
        assert_eq!(
            whole("![A](./a.png \"A\") [b](docs/b.md) [c](#c) [d](https://d.dev)"),
            "![A](https://raw.githubusercontent.com/ana/calendar/main/a.png \"A\") \
             [b](https://github.com/ana/calendar/blob/main/docs/b.md) [c](#c) [d](https://d.dev)"
        );
        assert_eq!(
            whole("[a]: a.svg\n<img width=2 src='b'>"),
            "[a]: https://raw.githubusercontent.com/ana/calendar/main/a.svg\n\
             <img width=2 src='https://raw.githubusercontent.com/ana/calendar/main/b'>"
        );
    }
}
