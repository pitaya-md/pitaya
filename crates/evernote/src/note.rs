//! What a note says about itself.

use std::{io::BufRead, ops::Range};

use jiff::{Timestamp, civil::DateTime, tz::TimeZone};
use md5::{Digest, Md5};

use crate::{
    base64::Decoder,
    xml::{Part, Xml, XmlError},
};

pub(crate) type Hash = [u8; 16];

#[derive(Debug, Default)]
pub(crate) struct Note {
    pub title: String,
    pub created: Option<Timestamp>,
    pub updated: Option<Timestamp>,
    pub tags: Vec<String>,
    pub author: Option<String>,
    /// The address of the page that it was taken from.
    pub source: Option<String>,
    pub reminder: Option<Timestamp>,
    pub has_place: bool,
    /// Where its text is in the file.
    pub content: Range<u64>,
    pub content_hash: Hash,
    pub tasks: Vec<Task>,
    pub resources: Vec<Resource>,
}

/// A task, which Evernote keeps apart from the text.
#[derive(Debug, Default)]
pub(crate) struct Task {
    pub title: String,
    pub is_done: bool,
    /// The list in the text that it is in, and its place there.
    pub group: String,
    pub weight: String,
    pub due: Option<Timestamp>,
    pub due_has_hour: bool,
    pub reminder: Option<Timestamp>,
    pub done: Option<Timestamp>,
    pub repeats: bool,
    pub time_zone: Option<String>,
}

/// A file in a note.
#[derive(Clone, Debug, Default)]
pub(crate) struct Resource {
    /// Where its data is in the file.
    pub data: Range<u64>,
    /// That of the data. The text of a note names it.
    pub hash: Hash,
    /// Whether the data can be read.
    pub is_damaged: bool,
    pub kind: String,
    pub name: Option<String>,
}

impl Note {
    /// Reads a note that just began. What was read until an error stays.
    pub(crate) fn read<R: BufRead>(&mut self, xml: &mut Xml<R>) -> Result<(), XmlError> {
        let note = self;
        xml.content(|xml, part| {
            let Part::Element(name) = part else {
                return Ok(());
            };
            match name {
                "title" => note.title = one_line(&xml.text()?),
                "created" => note.created = time(&xml.text()?),
                "updated" => note.updated = time(&xml.text()?),
                "tag" => note.tags.push(one_line(&xml.text()?)),
                "content" => {
                    let mut hash = Md5::new();
                    note.content = xml.content(|xml, part| match part {
                        Part::Element(_) => xml.skip(),
                        Part::Text(text) => {
                            hash.update(text);
                            Ok(())
                        }
                    })?;
                    note.content_hash = hash.finalize().into();
                }
                "note-attributes" => note.read_attributes(xml)?,
                "task" => note.tasks.push(Task::read(xml)?),
                "resource" => note.resources.push(Resource::read(xml)?),
                _ => xml.skip()?,
            }
            Ok(())
        })?;
        Ok(())
    }

    fn read_attributes<R: BufRead>(&mut self, xml: &mut Xml<R>) -> Result<(), XmlError> {
        xml.content(|xml, part| {
            let Part::Element(name) = part else {
                return Ok(());
            };
            match name {
                "author" => self.author = filled(&xml.text()?),
                "source-url" => self.source = filled(&xml.text()?),
                "reminder-time" => self.reminder = time(&xml.text()?),
                "latitude" | "place-name" => {
                    self.has_place = true;
                    xml.skip()?;
                }
                _ => xml.skip()?,
            }
            Ok(())
        })?;
        Ok(())
    }
}

impl Task {
    fn read<R: BufRead>(xml: &mut Xml<R>) -> Result<Self, XmlError> {
        let mut task = Self::default();
        let mut changed = None;
        xml.content(|xml, part| {
            let Part::Element(name) = part else {
                return Ok(());
            };
            match name {
                "title" => task.title = one_line(&xml.text()?),
                "taskStatus" => task.is_done = xml.text()?.trim() == "completed",
                "taskGroupNoteLevelID" => task.group = one_line(&xml.text()?),
                "sortWeight" => task.weight = one_line(&xml.text()?),
                "dueDate" => task.due = time(&xml.text()?),
                "dueDateUIOption" => task.due_has_hour = xml.text()?.trim() == "date_time",
                "timeZone" => task.time_zone = filled(&xml.text()?),
                "statusUpdated" => changed = time(&xml.text()?),
                "recurrence" => task.repeats = filled(&xml.text()?).is_some(),
                "reminder" => {
                    xml.content(|xml, part| {
                        match part {
                            Part::Element("reminderDate") => {
                                task.reminder = task.reminder.or(time(&xml.text()?));
                            }
                            Part::Element(_) => xml.skip()?,
                            Part::Text(_) => {}
                        }
                        Ok(())
                    })?;
                }
                _ => xml.skip()?,
            }
            Ok(())
        })?;
        task.done = changed.filter(|_| task.is_done);
        Ok(task)
    }

    pub(crate) fn time_zone(&self) -> TimeZone {
        let named = self.time_zone.as_deref();
        let named = named.and_then(|name| TimeZone::get(name).ok());
        named.unwrap_or_else(TimeZone::system)
    }
}

impl Resource {
    fn read<R: BufRead>(xml: &mut Xml<R>) -> Result<Self, XmlError> {
        let mut resource = Self::default();
        xml.content(|xml, part| {
            let Part::Element(name) = part else {
                return Ok(());
            };
            match name {
                "data" => {
                    let mut hash = Md5::new();
                    let mut decoder = Decoder::default();
                    let mut is_damaged = false;
                    let mut add = |bytes: &[u8]| {
                        hash.update(bytes);
                        Ok(())
                    };
                    resource.data = xml.content(|xml, part| match part {
                        Part::Element(_) => xml.skip(),
                        Part::Text(text) => {
                            is_damaged |= decoder.push(text.as_bytes(), &mut add).is_err();
                            Ok(())
                        }
                    })?;
                    is_damaged |= decoder.finish(&mut add).is_err();
                    resource.is_damaged = is_damaged;
                    resource.hash = hash.finalize().into();
                }
                "mime" => resource.kind = xml.text()?.trim().to_lowercase(),
                "resource-attributes" => {
                    xml.content(|xml, part| {
                        match part {
                            Part::Element("file-name") => resource.name = filled(&xml.text()?),
                            Part::Element(_) => xml.skip()?,
                            Part::Text(_) => {}
                        }
                        Ok(())
                    })?;
                }
                _ => xml.skip()?,
            }
            Ok(())
        })?;
        Ok(resource)
    }

    /// The ending of a name for a file without one.
    pub(crate) fn ending(&self) -> &'static str {
        match &*self.kind {
            "image/png" => ".png",
            "image/jpeg" | "image/jpg" => ".jpg",
            "image/gif" => ".gif",
            "image/webp" => ".webp",
            "image/svg+xml" => ".svg",
            "image/heic" => ".heic",
            "image/tiff" => ".tiff",
            "image/bmp" => ".bmp",
            "application/pdf" => ".pdf",
            "audio/mpeg" | "audio/mp3" => ".mp3",
            "audio/wav" | "audio/x-wav" | "audio/vnd.wave" => ".wav",
            "audio/mp4" | "audio/m4a" | "audio/x-m4a" => ".m4a",
            "audio/aac" => ".aac",
            "audio/amr" => ".amr",
            "audio/ogg" => ".ogg",
            "video/mp4" => ".mp4",
            "video/quicktime" => ".mov",
            "text/plain" => ".txt",
            "text/html" => ".html",
            "text/csv" => ".csv",
            "application/zip" => ".zip",
            _ => "",
        }
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn filled(text: &str) -> Option<String> {
    Some(one_line(text)).filter(|text| !text.is_empty())
}

/// Evernote writes times as `20240131T235959Z`, always in that of Greenwich.
fn time(text: &str) -> Option<Timestamp> {
    let time = text.trim().trim_end_matches('Z').parse::<DateTime>().ok()?;
    TimeZone::UTC.to_timestamp(time).ok()
}
