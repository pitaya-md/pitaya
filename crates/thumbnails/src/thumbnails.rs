//! Small copies of the pictures in a vault. Each one is only as large as its place on the screen,
//! and those that were not needed for the longest time go when there are too many.

mod read;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use gpui::{App, AppContext, Context, DevicePixels, RenderImage, Size};

pub use read::PictureError;

language::translations!();

/// The full size of a picture is in memory while it is read.
const MOST_AT_ONCE: usize = 2;
/// The pixels are in the memory of the app and in that of the graphics chip.
const COPIES: usize = 2;
const BYTES_PER_PIXEL: usize = 4;

/// The file of a picture in one state. A file that changed is another picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub location: PathBuf,
    pub modified: SystemTime,
    pub bytes: u64,
}

/// Where a picture shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub size: Size<DevicePixels>,
    pub fit: Fit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// The place is full. What does not fit is cut off on both sides.
    Cover,
    /// All of the picture shows.
    Whole,
}

/// The pictures that a view needs, and those that it needed before while there is room for them.
pub struct Thumbnails {
    most_bytes: usize,
    known: HashMap<PathBuf, Thumbnail>,
    /// The pictures that show now, in the order in which they are read.
    wanted: Vec<PathBuf>,
    /// Grows with every call of [`Self::show`].
    now: u64,
    reading: usize,
}

struct Thumbnail {
    picture: Picture,
    place: Place,
    state: State,
    problem: Option<PictureError>,
    /// Stays while the picture is read in another state or for another place.
    image: Option<Arc<RenderImage>>,
    last_shown: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Waiting,
    Reading,
    Done,
}

fn bytes_of(image: &RenderImage) -> usize {
    let size = image.size(0).map(|side| side.0.unsigned_abs() as usize);
    size.width * size.height * BYTES_PER_PIXEL * COPIES
}

impl Thumbnails {
    /// Keeps about as many bytes as `most_bytes`. What shows is never thrown away.
    pub fn new(most_bytes: usize, cx: &mut Context<Self>) -> Self {
        cx.on_release(|this, cx| {
            let images = this.known.drain().filter_map(|(_, known)| known.image);
            images.for_each(|image| cx.drop_image(image, None));
        })
        .detach();
        Self {
            most_bytes,
            known: HashMap::new(),
            wanted: Vec::new(),
            now: 0,
            reading: 0,
        }
    }

    /// Says which pictures show now, each only once. The entity notifies when one has been read.
    pub fn show(
        &mut self,
        pictures: impl IntoIterator<Item = (Picture, Place)>,
        cx: &mut Context<Self>,
    ) {
        self.now += 1;
        self.wanted.clear();
        for (picture, place) in pictures {
            self.wanted.push(picture.location.clone());
            let location = picture.location.clone();
            let known = self.known.entry(location).or_insert_with(|| Thumbnail {
                picture: picture.clone(),
                place,
                state: State::Waiting,
                problem: None,
                image: None,
                last_shown: 0,
            });
            known.last_shown = self.now;
            if known.picture != picture || known.place != place {
                known.picture = picture;
                known.place = place;
                known.state = State::Waiting;
            }
        }
        self.read_next(cx);
    }

    /// The small copy, once it has been read.
    pub fn image(&self, location: &Path) -> Option<&Arc<RenderImage>> {
        self.known.get(location)?.image.as_ref()
    }

    /// Why the file has no picture.
    pub fn problem(&self, location: &Path) -> Option<&PictureError> {
        self.known.get(location)?.problem.as_ref()
    }

    /// The memory that all copies need.
    pub fn bytes(&self) -> usize {
        let images = self.known.values().filter_map(|known| known.image.as_ref());
        images.map(|image| bytes_of(image)).sum()
    }

    fn read_next(&mut self, cx: &mut Context<Self>) {
        for location in &self.wanted {
            if self.reading == MOST_AT_ONCE {
                return;
            }
            let Some(known) = self.known.get_mut(location) else {
                continue;
            };
            if known.state != State::Waiting {
                continue;
            }
            known.state = State::Reading;
            self.reading += 1;
            let (picture, place, svg) = (known.picture.clone(), known.place, cx.svg_renderer());
            let read = cx.background_spawn(async move {
                let image = read::read(&picture.location, place, &svg);
                (picture, image)
            });
            cx.spawn(async move |this, cx| {
                let (picture, image) = read.await;
                this.update(cx, |this, cx| {
                    this.reading -= 1;
                    this.take(&picture, place, image, cx);
                    this.read_next(cx);
                })
                .ok();
            })
            .detach();
        }
    }

    fn take(
        &mut self,
        picture: &Picture,
        place: Place,
        image: Result<Arc<RenderImage>, PictureError>,
        cx: &mut Context<Self>,
    ) {
        let known = self.known.get_mut(&picture.location);
        let Some(known) = known.filter(|known| known.picture == *picture && known.place == place)
        else {
            return;
        };
        known.state = State::Done;
        known.problem = None;
        let before = match image {
            Ok(image) => known.image.replace(image),
            Err(error) => {
                log::warn!("cannot show {}: {error}", picture.location.display());
                known.problem = Some(error);
                known.image.take()
            }
        };
        if let Some(before) = before {
            cx.drop_image(before, None);
        }
        self.throw_away(cx);
        cx.notify();
    }

    fn throw_away(&mut self, cx: &mut App) {
        let mut bytes = self.bytes();
        while bytes > self.most_bytes {
            let old = self
                .known
                .iter()
                .filter(|(_, known)| known.image.is_some() && known.last_shown < self.now);
            let oldest = old.min_by_key(|(_, known)| known.last_shown);
            let Some(location) = oldest.map(|(location, _)| location.clone()) else {
                return;
            };
            let gone = self.known.remove(&location);
            if let Some(image) = gone.and_then(|known| known.image) {
                bytes -= bytes_of(&image);
                cx.drop_image(image, None);
            }
        }
    }
}
