use comments::{Comments, LOCAL_AUTHOR, Message, Part, Thread, commented_notes, mentioned, parts};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use vault::VaultPath;

use crate::{
    CoreError, OpenVault,
    error::{failed, json, read, refused},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShownThread<'a> {
    id: &'a str,
    quote: &'a str,
    is_resolved: bool,
    messages: Vec<ShownMessage<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShownMessage<'a> {
    id: &'a str,
    /// `None` for what this device wrote without an account.
    author_id: Option<&'a str>,
    created_at: i64,
    parts: Vec<ShownPart<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShownPart<'a> {
    text: &'a str,
    is_mention: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShownNews<'a> {
    note: &'a str,
    thread: &'a str,
    is_mention: bool,
    message: ShownMessage<'a>,
}

/// Someone that a comment can mention.
#[derive(Deserialize)]
struct Person {
    id: String,
    name: String,
}

impl<'a> From<&'a Message> for ShownMessage<'a> {
    fn from(message: &'a Message) -> Self {
        let parts = parts(&message.body).into_iter().map(|part| match part {
            Part::Text(text) => ShownPart {
                text,
                is_mention: false,
            },
            Part::Mention(text) => ShownPart {
                text,
                is_mention: true,
            },
        });
        Self {
            id: &message.id,
            author_id: (message.author_id != LOCAL_AUTHOR).then_some(&message.author_id),
            created_at: message.created_at,
            parts: parts.collect(),
        }
    }
}

fn shown(comments: &Comments) -> Result<String, CoreError> {
    let mut threads: Vec<&Thread> = comments.threads.values().collect();
    threads.sort_by_key(|thread| (thread.created_at, &thread.id));
    let threads = threads.into_iter().map(|thread| {
        let messages = thread.messages().into_iter();
        ShownThread {
            id: &thread.id,
            quote: &thread.anchor.quote,
            is_resolved: thread.is_resolved(),
            messages: messages
                .filter(|message| !message.is_deleted())
                .map(ShownMessage::from)
                .collect(),
        }
    });
    json(&threads.collect::<Vec<_>>())
}

fn now() -> i64 {
    Timestamp::now().as_millisecond()
}

/// An author is the id of the account, or `None` in a vault without sync. What returns the comments
/// of a note returns the threads from the oldest to the newest, as JSON.
#[uniffi::export]
impl OpenVault {
    pub fn note_comments(&self, note: &str) -> Result<String, CoreError> {
        let note = VaultPath::parse(note)?;
        shown(&comments::read(&self.vault, &note).map_err(failed)?)
    }

    /// `people` are those that the text can mention by name.
    pub fn reply_to_comment(
        &self,
        note: &str,
        thread: &str,
        author: Option<String>,
        text: &str,
        people: &str,
    ) -> Result<String, CoreError> {
        let note = self.note_to_comment(note)?;
        let people = read::<Vec<Person>>(people)?;
        let names: Vec<_> = people.iter().map(|person| &person.name).collect();
        let body = comments::stored(text, &names);
        let mut mentions = Vec::new();
        for name in mentioned(&body) {
            let person = people.iter().find(|person| person.name == name);
            if let Some(person) = person
                && !mentions.contains(&person.id)
            {
                mentions.push(person.id.clone());
            }
        }
        let author = author.as_deref().unwrap_or(LOCAL_AUTHOR);
        let message = Message::new(author, &body, mentions, now());
        let replied = comments::change(&self.vault, &note, |comments| {
            comments.reply(thread, message.clone())
        });
        match replied.map_err(failed)? {
            (true, comments) => shown(&comments),
            (false, _) => Err(refused("This comment was deleted.")),
        }
    }

    pub fn resolve_comment(
        &self,
        note: &str,
        thread: &str,
        author: Option<String>,
        is_resolved: bool,
    ) -> Result<String, CoreError> {
        let note = self.note_to_comment(note)?;
        let author = author.as_deref().unwrap_or(LOCAL_AUTHOR);
        let changed = comments::change(&self.vault, &note, |comments| {
            if is_resolved {
                comments.resolve(thread, author, now());
            } else {
                comments.reopen(thread);
            }
        });
        shown(&changed.map_err(failed)?.1)
    }

    /// What the comments below a changed path of `.pitaya` say to a person since a time: answers
    /// where they wrote, and mentions of them. As JSON.
    pub fn comment_news(&self, path: &str, person: &str, since: i64) -> Result<String, CoreError> {
        let notes = commented_notes(&self.vault, &VaultPath::parse(path)?).map_err(failed)?;
        let mut read = Vec::with_capacity(notes.len());
        for note in notes {
            let comments = comments::read(&self.vault, &note).map_err(failed)?;
            read.push((note, comments));
        }
        let news = read.iter().flat_map(|(note, comments)| {
            let news = comments.news_for(person);
            let recent = news.filter(|news| news.message.created_at >= since);
            recent.map(|news| ShownNews {
                note: note.as_str(),
                thread: news.thread,
                is_mention: news.is_mention,
                message: news.message.into(),
            })
        });
        json(&news.collect::<Vec<_>>())
    }

    /// Whether the text of a note mentions someone by name.
    pub fn note_mentions(&self, note: &str, name: &str) -> Result<bool, CoreError> {
        let note = self.vault.read(&VaultPath::parse(note)?)?;
        let name = name.trim().to_lowercase();
        let mut names = mentioned(&note.text).into_iter();
        Ok(names.any(|mentioned| mentioned.trim().to_lowercase() == name))
    }
}

impl OpenVault {
    /// The server would refuse the comments of a person who can only read the note.
    fn note_to_comment(&self, note: &str) -> Result<VaultPath, CoreError> {
        let note = VaultPath::parse(note)?;
        if self.vault.may_write(&note) {
            return Ok(note);
        }
        Err(refused("You can read this note but not comment on it."))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use vault::StatePath;

    use super::*;

    const PEOPLE: &str = r#"[{"id":"ada","name":"Ada Lovelace"},{"id":"bo","name":"Bo"}]"#;

    fn vault_with_a_comment() -> (tempfile::TempDir, OpenVault) {
        let folder = tempfile::tempdir().unwrap();
        let open = OpenVault::new(folder.path().to_str().unwrap()).unwrap();
        let vault = &open.vault;
        vault
            .create(&VaultPath::parse("A/Note.md").unwrap(), "text")
            .unwrap();
        let comments = json!({"version": 1, "threads": {"t": {
            "id": "t",
            "anchor": {"quote": "text", "prefix": "", "suffix": "", "from": 0, "to": 4},
            "createdAt": 1,
            "createdBy": "ada",
            "messages": {"m": {"id": "m", "authorId": "ada", "body": "Why?", "createdAt": 1}},
        }}});
        let sidecar = StatePath::parse("comments/A/Note.md.json").unwrap();
        vault
            .update_state(&sidecar, |file: &mut Value| {
                *file = comments.clone();
                Some(())
            })
            .unwrap();
        (folder, open)
    }

    #[test]
    fn an_answer_reaches_those_it_mentions_and_those_who_wrote() {
        let (_folder, vault) = vault_with_a_comment();
        let author = Some("cy".to_owned());
        vault
            .reply_to_comment("A/Note.md", "t", author, "Ask @Bo", PEOPLE)
            .unwrap();

        let news = |person| {
            let path = ".pitaya/comments/A/Note.md.json";
            let news = vault.comment_news(path, person, 2).unwrap();
            let news: Value = serde_json::from_str(&news).unwrap();
            let news = news.as_array().unwrap().iter();
            news.map(|news| (news["note"].clone(), news["isMention"].clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(news("bo"), [(json!("A/Note.md"), json!(true))]);
        assert_eq!(news("ada"), [(json!("A/Note.md"), json!(false))]);
        assert!(news("cy").is_empty());
    }

    #[test]
    fn a_person_who_can_only_read_a_note_cannot_comment_on_it() {
        let (_folder, open) = vault_with_a_comment();
        let before = open.note_comments("A/Note.md").unwrap();
        open.vault.set_permission(Some(|_: &VaultPath| false));

        let author = || Some("bo".to_owned());
        let replied = open.reply_to_comment("A/Note.md", "t", author(), "Because", PEOPLE);
        assert!(replied.is_err());
        let resolved = open.resolve_comment("A/Note.md", "t", author(), true);
        assert!(resolved.is_err());
        assert_eq!(open.note_comments("A/Note.md").unwrap(), before);
    }

    #[test]
    fn comments_and_bookmarks_go_with_a_folder_that_gets_another_name() {
        let (_folder, vault) = vault_with_a_comment();
        vault.set_bookmark("A/Note.md", true).unwrap();
        vault.rename("A", "B").unwrap();

        let threads: Value =
            serde_json::from_str(&vault.note_comments("B/Note.md").unwrap()).unwrap();
        assert_eq!(threads[0]["messages"][0]["parts"][0]["text"], "Why?");
        assert!(vault.bookmarks().unwrap().contains(r#""path":"B/Note.md""#));

        vault.delete("B").unwrap();
        assert_eq!(vault.bookmarks().unwrap(), "[]");
    }
}
