use std::{collections::HashMap, ops::Range, sync::Arc};

use gpui::{
    AnyElement, App, AppContext, AvailableSpace, Context, DevicePixels, Div, Element, Entity,
    FontWeight, ImageSource, InteractiveElement, IntoElement, ObjectFit, ParentElement, Pixels,
    ScrollStrategy, SharedString, Size, Styled, StyledImage, Subscription, UniformList,
    UniformListScrollHandle, Window, canvas, div, img, linear_color_stop, linear_gradient, px,
    size, uniform_list,
};
use notes_index::Note;
use properties::{
    Value,
    database::{RowFace, RowId},
    value_list,
};
use property_ui::tint;
use thumbnails::{Picture, Thumbnails};
use ui::{Card, ThemeContext, rems_from_px};
use vault::VaultPath;

use crate::{
    card::CardValues,
    cell::Step,
    open_database::Ready,
    page::{DatabasePage, PAGE_PADDING},
};

const LEAST_WIDTH: f32 = 230.;
const GAP: f32 = 14.;
const PICTURE_HEIGHT: f32 = 112.;
const EXCERPT_HEIGHT: f32 = 36.;
/// As many lines of the note as fit in the place of a picture.
const COVER_LINES: usize = 4;
const TITLE_HEIGHT: f32 = 20.;
const VALUES_HEIGHT: f32 = 24.;
const PADDING: f32 = 14.;
const TILE_HEIGHT: f32 = PICTURE_HEIGHT
    + EXCERPT_HEIGHT
    + TITLE_HEIGHT
    + VALUES_HEIGHT
    + 2. * PADDING
    + 2. * LINE_GAP
    + 2.;
const LINE_GAP: f32 = 6.;
const MOST_VALUES: usize = 3;
const MOST_PICTURE_BYTES: usize = 64 * 1024 * 1024;
/// A picture is read again only when its tile grows or shrinks by more device pixels than this.
const WIDTH_STEP: f32 = 128.;

/// Tiles of one size, and what the ones on the screen show of their notes.
pub(crate) struct Gallery {
    down: UniformListScrollHandle,
    columns: usize,
    /// The tile that the keyboard goes to.
    target: usize,
    /// The lines in the last frame.
    visible: Range<usize>,
    faces: HashMap<VaultPath, Face>,
    pictures: Entity<Thumbnails>,
    /// The size of a picture on the screen.
    room: Size<DevicePixels>,
    _pictures_changed: Subscription,
}

struct Face {
    /// The note in the state that was read, or is being read.
    note: Arc<Note>,
    shown: Option<RowFace>,
}

impl Gallery {
    pub fn new(cx: &mut Context<DatabasePage>) -> Self {
        let pictures = cx.new(|cx| Thumbnails::new(MOST_PICTURE_BYTES, cx));
        Self {
            down: UniformListScrollHandle::new(),
            columns: 1,
            target: 0,
            visible: 0..1,
            faces: HashMap::new(),
            _pictures_changed: cx.observe(&pictures, |_, _, cx| cx.notify()),
            pictures,
            room: Size::default(),
        }
    }

    fn show(&mut self, tile: usize) {
        let line = tile / self.columns;
        self.target = tile;
        self.visible = line..line + 1;
        self.down.scroll_to_item(line, ScrollStrategy::Nearest);
    }

    /// The tile where a step leads. A step down from the last full line goes to the last tile.
    fn after(&self, tile: usize, step: Step, count: usize) -> usize {
        let last = count.saturating_sub(1);
        match step {
            Step::Left => tile.saturating_sub(1),
            Step::Right => (tile + 1).min(last),
            Step::Up => tile.checked_sub(self.columns).unwrap_or(tile),
            Step::Down if tile / self.columns == last / self.columns => tile,
            Step::Down => (tile + self.columns).min(last),
        }
    }
}

fn columns_in(width: Pixels) -> usize {
    let room = f32::from(width) - 2. * PAGE_PADDING + GAP;
    ((room / (LEAST_WIDTH + GAP)) as usize).max(1)
}

fn room_in(width: Pixels, columns: usize, scale: f32) -> Size<DevicePixels> {
    let gaps = 2. * PAGE_PADDING + GAP * (columns - 1) as f32;
    let tile = (f32::from(width) - gaps) / columns as f32;
    let width = (tile * scale / WIDTH_STEP).ceil() * WIDTH_STEP;
    let height = (PICTURE_HEIGHT * scale).ceil();
    size(DevicePixels(width as i32), DevicePixels(height as i32))
}

fn cover_property(row: RowId, ready: &Ready) -> Option<&str> {
    let key = ready.view().cover.as_deref()?;
    let value = ready.database.row(row)?.properties.get(key);
    let source = match value_list(value).first()? {
        // YAML reads `[[picture.png]]` without quotes as a list in a list.
        Value::List(inner) => inner.first()?,
        value => value,
    };
    match source {
        Value::String(source) => Some(link_target(source)).filter(|source| !source.is_empty()),
        _ => None,
    }
}

/// What `[[target]]` or `![[target|size]]` names, or the text itself.
fn link_target(source: &str) -> &str {
    let source = source.trim();
    let link = source.strip_prefix('!').unwrap_or(source);
    let link = link.strip_prefix("[[");
    let target = link.and_then(|link| link.strip_suffix("]]"));
    target.map_or(source, |target| {
        target.split('|').next().unwrap_or(target).trim()
    })
}

impl DatabasePage {
    fn tile_count(&self, cx: &App) -> usize {
        let ready = self.ready(cx);
        ready.map_or(0, |ready| ready.evaluation.rows().len())
    }

    pub(crate) fn has_tiles(&self, cx: &App) -> bool {
        self.tile_count(cx) > 0
    }

    pub(crate) fn go_to_tile(&mut self, tile: usize, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.tile_count(cx);
        if count > 0 {
            self.gallery.show(tile.min(count - 1));
            window.focus(&self.entry, cx);
            cx.notify();
        }
    }

    fn tile_of(&self, row: &VaultPath, cx: &App) -> Option<usize> {
        let ready = self.ready(cx)?;
        let row = ready.database.id(row.as_str())?;
        let mut rows = ready.evaluation.rows().iter();
        rows.position(|other| *other == row)
    }

    /// Scrolls to a tile. Says whether the view has it.
    pub(crate) fn show_tile(&mut self, row: &VaultPath, cx: &App) -> bool {
        let tile = self.tile_of(row, cx);
        if let Some(tile) = tile {
            self.gallery.show(tile);
        }
        tile.is_some()
    }

    pub(crate) fn focus_tile(
        &mut self,
        row: &VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tile = self.tile_of(row, cx).unwrap_or(self.gallery.target);
        self.go_to_tile(tile, window, cx);
    }

    pub(crate) fn gallery_view(&self, cx: &Context<Self>) -> AnyElement {
        if !self.has_tiles(cx) {
            let title = "No notes to show";
            let text = "New makes a note in this folder. A search or a filter can hide the others.";
            return self.missing_property(title, text).into_any_element();
        }
        let page = cx.entity();
        canvas(
            move |bounds, window, cx| {
                let lines = page.update(cx, |page, cx| {
                    page.tile_lines(bounds.size.width, window.scale_factor(), cx)
                });
                let mut lines = lines.w(bounds.size.width).h(bounds.size.height).into_any();
                let room = bounds.size.map(AvailableSpace::Definite);
                lines.prepaint_as_root(bounds.origin, room, window, cx);
                lines
            },
            |_, mut lines, window, cx| lines.paint(window, cx),
        )
        .size_full()
        .into_any_element()
    }

    fn tile_lines(&mut self, width: Pixels, scale: f32, cx: &Context<Self>) -> UniformList {
        // What the sizes of the design are multiplied by.
        let unit = f32::from(cx.theme().metrics.scaled(px(1.)));
        let columns = columns_in(width / unit);
        self.gallery.room = room_in(width / unit, columns, scale * unit);
        if self.gallery.columns != columns {
            self.gallery.columns = columns;
            let line = self.gallery.target / columns;
            self.gallery.visible = line..line + 1;
        }
        let count = self.tile_count(cx);
        let target = self.gallery.target.min(count.saturating_sub(1));
        self.gallery.target = match self.gallery.visible.contains(&(target / columns)) {
            true => target,
            false => (self.gallery.visible.start * columns).min(count.saturating_sub(1)),
        };
        let lines = cx.processor(|page: &mut Self, lines: Range<usize>, _, cx| {
            page.gallery.visible = lines.clone();
            page.read_faces(lines.clone(), cx);
            page.read_pictures(lines.clone(), cx);
            lines.map(|line| page.tile_line(line, cx)).collect()
        });
        uniform_list("tiles", count.div_ceil(columns), lines).track_scroll(&self.gallery.down)
    }

    fn tiles_in(&self, lines: Range<usize>, cx: &App) -> Vec<(usize, RowId)> {
        let columns = self.gallery.columns;
        let rows = self.ready(cx).map(|ready| ready.evaluation.rows());
        let rows = rows.unwrap_or_default().iter().copied().enumerate();
        let first = lines.start * columns;
        rows.skip(first).take(lines.len() * columns).collect()
    }

    /// Reads the notes of these lines that are new or changed.
    fn read_faces(&mut self, lines: Range<usize>, cx: &mut Context<Self>) {
        let rows = self.rows.read(cx);
        let Some((ready, notes)) = rows
            .ready()
            .zip(rows.context().index.read(cx).snapshot().cloned())
        else {
            return;
        };
        let tiles = self.tiles_in(lines, cx).into_iter();
        let shown = tiles.filter_map(|(_, row)| {
            let path = ready.path(row)?;
            Some((notes.note(&path)?.clone(), path))
        });
        let shown: Vec<_> = shown.collect();
        let vault = rows.vault().read(cx).vault().clone();
        let mut wanted = Vec::new();
        for (note, path) in shown {
            let known = self.gallery.faces.get_mut(&path);
            let shown = match known {
                Some(face) if Arc::ptr_eq(&face.note, &note) => continue,
                Some(face) => face.shown.take(),
                None => None,
            };
            let face = Face {
                note: note.clone(),
                shown,
            };
            self.gallery.faces.insert(path.clone(), face);
            wanted.push((path, note));
        }
        if wanted.is_empty() {
            return;
        }
        let read = cx.background_spawn(async move {
            let faces = wanted.into_iter().filter_map(|(path, note)| {
                let text = match vault.read(&path) {
                    Ok(read) => read.text,
                    Err(error) => {
                        log::warn!("the gallery cannot read {path}: {error}");
                        return None;
                    }
                };
                let face = RowFace::read(live_index::title(&path), &text);
                Some((path, note, face))
            });
            faces.collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let faces = read.await;
            this.update(cx, |this, cx| {
                for (path, note, shown) in faces {
                    let face = this.gallery.faces.get_mut(&path);
                    if let Some(face) = face.filter(|face| Arc::ptr_eq(&face.note, &note)) {
                        face.shown = Some(shown);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The file with the picture that a property of the note names, or its text.
    fn picture_of(&self, row: RowId, cx: &App) -> Option<Picture> {
        let rows = self.rows.read(cx);
        let ready = rows.ready()?;
        let note = ready.path(row)?;
        let in_note = || {
            let face = self.gallery.faces.get(&note)?.shown.as_ref()?;
            face.cover.as_deref()
        };
        let source = cover_property(row, ready).or_else(in_note)?;
        let notes = rows.context().index.read(cx).snapshot()?;
        let file = notes.follow_destination(source, &note);
        let file = file.or_else(|| notes.follow_wiki_link(source, &note))?;
        let vault = rows.vault().read(cx);
        let stamp = vault.files().entry(file)?.stamp()?;
        Some(Picture {
            location: vault.vault().location().join(file.as_str()),
            modified: stamp.modified,
            bytes: stamp.size,
        })
    }

    fn read_pictures(&self, lines: Range<usize>, cx: &mut App) {
        let tiles = self.tiles_in(lines, cx).into_iter();
        let pictures = tiles.filter_map(|(_, row)| self.picture_of(row, cx));
        let (pictures, room) = (pictures.collect::<Vec<_>>(), self.gallery.room);
        self.gallery
            .pictures
            .update(cx, |shown, cx| shown.show(pictures, room, cx));
    }

    fn tile_line(&self, line: usize, cx: &Context<Self>) -> Div {
        let tiles = self.tiles_in(line..line + 1, cx).into_iter();
        let tiles = tiles.map(|(index, row)| self.tile(index, row, cx));
        let tiles: Vec<_> = tiles.collect();
        let empty = self.gallery.columns - tiles.len();
        let place = || div().flex_1().min_w_0();
        div()
            .flex()
            .w_full()
            .gap(rems_from_px(GAP))
            .px(rems_from_px(PAGE_PADDING))
            .pt(rems_from_px(4.))
            .pb(rems_from_px(GAP - 4.))
            .children(tiles.into_iter().map(|tile| place().children(tile)))
            .children((0..empty).map(|_| place()))
    }

    fn tile(
        &self,
        index: usize,
        row: RowId,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let rows = self.rows.read(cx);
        let ready = rows.ready()?;
        let path = ready.path(row)?;
        let pictures = self.gallery.pictures.read(cx);
        let picture = self.picture_of(row, cx).map(|picture| picture.location);
        let picture = picture.filter(|picture| pictures.problem(picture).is_none());
        let excerpt = SharedString::from(ready.database.row(row)?.excerpt.clone());

        let id = SharedString::from(path.as_str().to_owned());
        let title = SharedString::from(live_index::title(&path).to_owned());
        let theme = cx.theme();
        let words = div()
            .m(rems_from_px(16.))
            .text_size(rems_from_px(13.))
            .line_height(rems_from_px(20.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.colors.text)
            .text_ellipsis()
            .line_clamp(COVER_LINES)
            .child(excerpt.clone());
        let head = div()
            .relative()
            .w_full()
            .flex_none()
            .rounded_t(rems_from_px(9.))
            .bg(theme.colors.fill_quiet);
        let head = match picture {
            Some(picture) => {
                let selector = format!("picture {path}");
                let image = pictures.image(&picture).cloned();
                let image = image.map(|image| {
                    img(ImageSource::Render(image))
                        .absolute()
                        .inset_0()
                        .size_full()
                        .rounded_t(rems_from_px(9.))
                        .object_fit(ObjectFit::Cover)
                        .debug_selector(move || selector)
                });
                head.h(rems_from_px(PICTURE_HEIGHT)).children(image)
            }
            None => {
                let tint = tint(&title, theme);
                let [start, end] = [0.26, 0.1].map(|strength| tint.opacity(strength));
                let start = linear_color_stop(start, 0.);
                let cover = linear_gradient(135., start, linear_color_stop(end, 1.));
                head.h(rems_from_px(PICTURE_HEIGHT)).bg(cover).child(words)
            }
        };
        let field = self.name_field(&path);
        let is_named = field.is_none();
        let name = div().h(rems_from_px(TITLE_HEIGHT)).w_full().min_w_0();
        let name = match field {
            Some(field) => name.child(field),
            None => name
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.clone()),
        };
        let excerpt = div()
            .h(rems_from_px(EXCERPT_HEIGHT))
            .text_size(rems_from_px(12.))
            .line_height(rems_from_px(EXCERPT_HEIGHT / 2.))
            .text_color(theme.colors.text_secondary)
            .text_ellipsis()
            .line_clamp(2)
            .child(excerpt);
        let values = CardValues {
            hidden: ready.view().cover.as_deref(),
            most: MOST_VALUES,
        };
        let values = self.card_values(&path, values, ready, cx);
        let body = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(LINE_GAP))
            .p(rems_from_px(PADDING))
            .child(name)
            .child(excerpt)
            .child(
                div()
                    .h(rems_from_px(VALUES_HEIGHT))
                    .overflow_hidden()
                    .children(values),
            );
        let card = Card::new(id.clone(), title)
            .selected(self.is_peeked(&path))
            .child(head)
            .child(body);
        let opened = path.clone();
        let card = match is_named {
            true => card.on_click(cx.listener(move |this, click, window, cx| {
                this.click_row(&opened, click, window, cx);
            })),
            false => card,
        };
        let go = move |page: &mut Self, step, window: &mut Window, cx: &mut Context<Self>| {
            let tile = page.gallery.after(index, step, page.tile_count(cx));
            page.go_to_tile(tile, window, cx);
        };
        let place = self.note_place(id, &path, None, card, |menu, _| menu, cx);
        let cell = self.cell(self.gallery.target == index, go, cx);
        Some(cell.h(rems_from_px(TILE_HEIGHT)).w_full().child(place))
    }
}
