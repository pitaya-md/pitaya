use std::{collections::HashSet, fs, io, path::PathBuf};

use drawing::{NotPicture, Picture};
use gpui::{
    AppContext, ClipboardEntry, ClipboardItem, Context, ExternalPaths, Image, PathPromptOptions,
    Window,
};
use jiff::Timestamp;
use language::tr;
use uuid::Uuid;
use workspace::copied_files;

use super::{DrawingBoard, Tool};

/// A larger file is not read at all.
const LARGEST_FILE: u64 = 64 << 20;
/// How much of the view a new picture takes at most.
const MOST_OF_VIEW: f64 = 0.5;
/// Between pictures that come together.
const APART: f64 = 20.;

/// Where a picture comes from.
pub(super) enum Source {
    Copied(Image),
    File(PathBuf),
    Markup(String),
}

#[derive(Debug, thiserror::Error)]
enum NotRead {
    #[error(transparent)]
    File(#[from] io::Error),
    #[error(transparent)]
    Picture(#[from] NotPicture),
}

impl Source {
    /// The pictures of a paste. Text goes first, because apps put a picture of it next to it.
    pub fn of_clipboard(item: &ClipboardItem) -> Vec<Self> {
        let files: Vec<_> = copied_files(item).into_iter().map(Self::File).collect();
        if !files.is_empty() {
            return files;
        }
        if let Some(text) = item.text().filter(|text| !text.trim().is_empty()) {
            let svg = is_svg(&text).then_some(Self::Markup(text));
            return svg.into_iter().collect();
        }
        let entries = item.entries();
        let picture = entries.iter().find_map(|entry| match entry {
            ClipboardEntry::Image(image) => Some(Self::Copied(image.clone())),
            _ => None,
        });
        picture.into_iter().collect()
    }

    fn read(self) -> Result<Picture, NotRead> {
        let bytes = match self {
            Self::Copied(image) => image.bytes,
            Self::Markup(svg) => svg.into_bytes(),
            Self::File(file) => {
                if fs::metadata(&file)?.len() > LARGEST_FILE {
                    return Err(NotPicture::TooLarge.into());
                }
                fs::read(file)?
            }
        };
        Ok(Picture::read(&bytes)?)
    }
}

fn is_svg(text: &str) -> bool {
    let text = text.trim();
    let starts = text.starts_with("<svg") || (text.starts_with("<?xml") && text.contains("<svg"));
    starts && text.ends_with("</svg>")
}

impl DrawingBoard {
    /// Where something new comes: at the pointer, or in the middle when that is out of sight.
    pub(super) fn free_place(&self) -> Option<(f64, f64)> {
        let [left, top, right, bottom] = self.camera?.area(self.view);
        let (x, y) = self.pointer;
        let is_shown = x > left && x < right && y > top && y < bottom;
        let middle = ((left + right) / 2., (top + bottom) / 2.);
        Some(if is_shown { self.pointer } else { middle })
    }

    pub(super) fn choose_pictures(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(tr!("Add").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                this.update(cx, |this, cx| {
                    let [left, top, right, bottom] = this.camera?.area(this.view);
                    let middle = ((left + right) / 2., (top + bottom) / 2.);
                    let files = paths.into_iter().map(Source::File).collect();
                    this.add_pictures(files, middle, cx);
                    Some(())
                })
                .ok();
            }
        })
        .detach();
    }

    pub(super) fn drop_files(
        &mut self,
        files: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(camera) = self.camera {
            let at = camera.scene(window.mouse_position(), self.view);
            let files = files.paths().iter().cloned().map(Source::File);
            self.add_pictures(files.collect(), at, cx);
        }
    }

    /// Reads pictures in the background, and puts them next to each other.
    pub(super) fn add_pictures(
        &mut self,
        sources: Vec<Source>,
        at: (f64, f64),
        cx: &mut Context<Self>,
    ) {
        if self.is_read_only(cx) {
            return;
        }
        let copy = self.copy.clone();
        let read = cx.background_spawn(async move {
            let read = sources.into_iter().map(Source::read);
            read.collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                let mut pictures = Vec::new();
                for picture in read {
                    match picture {
                        Ok(picture) => pictures.push(picture),
                        Err(error) => {
                            this.report(tr!("The picture was not added").as_str(), &error, cx)
                        }
                    }
                }
                // Another drawing can show by now.
                if this.problem.is_none() && this.copy == copy {
                    this.place_pictures(&pictures, at, cx);
                } else if !pictures.is_empty() {
                    let reason = tr!("the drawing is gone, or another one shows now");
                    this.report(tr!("The picture was not added").as_str(), &reason, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn place_pictures(&mut self, pictures: &[Picture], at: (f64, f64), cx: &mut Context<Self>) {
        let Some([left, top, right, bottom]) = self.camera.map(|camera| camera.area(self.view))
        else {
            return;
        };
        if pictures.is_empty() {
            return;
        }
        self.finish_writing(cx);
        let created = Timestamp::now().as_millisecond();
        let mut sheet = self.sheet.clone();
        let mut new = HashSet::new();
        let mut from = None;
        for picture in pictures {
            let (width, height) = (f64::from(picture.width), f64::from(picture.height));
            let wide = (right - left) * MOST_OF_VIEW / width;
            let scale = ((bottom - top) * MOST_OF_VIEW / height).min(wide).min(1.);
            let (width, height) = (width * scale, height * scale);
            let x = from.unwrap_or(at.0 - width / 2.);
            let y = at.1 - height / 2.;
            let id = Uuid::new_v4().to_string();
            sheet = sheet.with_picture(&id, picture, [x, y, x + width, y + height], created);
            new.insert(id);
            from = Some(x + width + APART);
        }
        self.commit(sheet.framed(&new), cx);
        self.tool = Tool::Select;
        self.selected = new;
        self.keep_selection();
        cx.notify();
    }
}
